import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { CoreServices } from "../../../app/assembly.ts";
import { AppHost, type AppModule, type HostServer } from "../../../core/host/host.ts";
import { MeetingPromptScheduler } from "../app/prompt-scheduler.ts";
import { scheduledPromptWindow, type PromptWindow } from "../app/meeting-prompt-window.ts";
import { install, type MeetingsModule } from "../install.ts";
import {
  MEETINGS_HEALTH_TOPIC, MEETINGS_LEVEL_EVENT, MEETINGS_LIST_TOPIC, MEETINGS_SESSION_TOPIC,
} from "../module/meetings-module.ts";
import type { CalendarSeam } from "../../../core/host/seams.ts";
import type {
  MeetingDeleteReply, MeetingDetail, MeetingDocumentReply, MeetingImportReply, MeetingItemRow, MeetingReprocessReply,
  MeetingStartReply, MeetingStopReply, MeetingsHealthValue, MeetingsListValue, MeetingsSessionValue,
} from "../../../../shared/protocol/meetings.ts";
import { scheduleFromICS, type CalendarSchedule } from "../../../../shared/calendar/calendar-schedule.ts";
import { AsyncStream } from "../async-stream.ts";
import { CallDetector } from "../call-detector.ts";
import { diarizationSetup } from "../diarization-setup.ts";
import type { MeetingServices } from "../meeting-assembly.ts";
import { MeetingCenter } from "../meeting-center.ts";
import { newMeeting, recordedAudio, type Meeting } from "../meeting.ts";
import { LevelThrottle } from "../module/level-throttle.ts";
import type {
  MeetingRecording, MeetingSummarizing, MeetingSummary, RecordedAudio, RecordingLevels, TrackProbing, Transcribing,
} from "../ports.ts";
import { LocalMeetingStore, MEETING_KIND } from "../store.ts";
import { LocalTranscriptionPipeline } from "../transcription.ts";
import { newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import { LocalStore } from "../../../core/data/local-store.ts";
import { toISO } from "../../../../shared/time.ts";
import { CLI_INTENT_PREFIX, type IntentHandler } from "../../../../shared/protocol/daemon.ts";
import { APP_OPERATIONS as CLI, type AppMeeting, type AppMeetingDocument, type AppMeetingExport } from "../../../../tools/src/app/protocol.ts";
import type { KnowledgeSearchArgs } from "../../../../shared/protocol/knowledge.ts";
import {
  CopyingFfmpeg, FakeAnalyzer, FakeCallSignals, FakeProbe, FakeTranscriber, PassthroughMixer, absentFileProbe, seg, tempDirectory,
} from "./fakes.ts";
import { FfmpegAudioTools } from "../audio-tools.ts";

class FakeServer implements HostServer {
  published: { topic: string; value: unknown }[] = [];
  emitted: { topic: string; value: unknown }[] = [];
  intents = new Map<string, IntentHandler>();

  publish(topic: string, value: unknown): void {
    this.published.push({ topic, value: structuredClone(value) });
  }

  emit(topic: string, value: unknown): void {
    this.emitted.push({ topic, value });
  }

  registerIntent(name: string, handler: IntentHandler): void {
    if (this.intents.has(name)) throw new Error(`dup ${name}`);
    this.intents.set(name, handler);
  }

  last<T>(topic: string): T {
    return this.published.findLast((entry) => entry.topic === topic)?.value as T;
  }

  count(topic: string): number {
    return this.published.filter((entry) => entry.topic === topic).length;
  }

  events<T>(topic: string): T[] {
    return this.emitted.filter((entry) => entry.topic === topic).map((entry) => entry.value as T);
  }

  run<T>(name: string, args?: unknown): Promise<T> {
    return this.intents.get(name)!(args) as Promise<T>;
  }
}

class FileRecorder implements MeetingRecording {
  started: string[] = [];
  stopped = 0;
  pausedStates: boolean[] = [];
  failStart: Error | undefined;
  failStop: Error | undefined;
  gate: Promise<void> | undefined;
  feed = new AsyncStream<RecordingLevels>();

  constructor(private readonly directory: string) {}

  async start(meetingID: string): Promise<void> {
    await this.gate;
    if (this.failStart !== undefined) throw this.failStart;
    this.started.push(meetingID);
  }

  async stop(): Promise<RecordedAudio> {
    if (this.failStop !== undefined) throw this.failStop;
    this.stopped += 1;
    const micPath = join(this.directory, `${this.started.at(-1)}.caf`);
    writeFileSync(micPath, "pcm");
    return recordedAudio({ micPath });
  }

  setPaused(paused: boolean): void {
    this.pausedStates.push(paused);
  }

  levels(): AsyncIterable<RecordingLevels> {
    this.feed = new AsyncStream<RecordingLevels>();
    return this.feed;
  }
}

class GatedAnalyzer implements MeetingSummarizing {
  calls = 0;
  private release: (() => void) | undefined;
  private readonly gate = new Promise<void>((resolve) => { this.release = resolve; });

  open(): void {
    this.release?.();
  }

  async summarize(): Promise<MeetingSummary> {
    this.calls += 1;
    await this.gate;
    return { summary: "## 핵심 내용\n- 다시 만든 요약" };
  }
}

interface Harness {
  server: FakeServer;
  store: LocalStore;
  host: AppHost;
  module: MeetingsModule;
  recorder: FileRecorder;
  signals: FakeCallSignals;
  detector: CallDetector;
  directory: string;
  overview: { schedule: CalendarSchedule | undefined; loads: number };
  assembles: number;
  ffmpeg: CopyingFfmpeg;
  services: () => MeetingServices;
  put(meeting: Meeting): Meeting;
}

const harnesses: Harness[] = [];
afterEach(async () => {
  for (const harness of harnesses.splice(0)) {
    await harness.module.settled();
    await harness.host.shutdown();
  }
});

function make(options: {
  analyzer?: MeetingSummarizing;
  transcriber?: Transcribing;
  notices?: string[];
  now?: () => Date;
  probe?: TrackProbing;
} = {}): Harness {
  const server = new FakeServer();
  const store = LocalStore.temporary();
  const directory = tempDirectory("meetings-module");
  const recorder = new FileRecorder(directory);
  const signals = new FakeCallSignals();
  let current: MeetingServices | undefined;
  const harness = { assembles: 0, ffmpeg: new CopyingFfmpeg() } as Harness;

  const build = (): MeetingServices => {
    const detector = new CallDetector({
      signals,
      sleep: (_seconds, signal) => new Promise((resolve) => signal.addEventListener("abort", () => resolve())),
    });
    harness.detector = detector;
    const audioTools = new FfmpegAudioTools(harness.ffmpeg, directory);
    const center = new MeetingCenter({
      store: new LocalMeetingStore(store), recorder,
      transcription: new LocalTranscriptionPipeline({
        transcriber: options.transcriber ?? new FakeTranscriber(), probe: absentFileProbe, normalizer: audioTools,
      }),
      analyzer: options.analyzer ?? new FakeAnalyzer(), mixer: new PassthroughMixer(),
    });
    return {
      center, recorder, callDetector: detector,
      diarization: diarizationSetup(join(directory, "diarization"), {}),
      audioTools, probe: options.probe ?? absentFileProbe,
      modelReady: () => true,
    };
  };

  const host = new AppHost({
    server, store, home: directory,
    assemble: () => {
      harness.assembles += 1;
      current = build();
      return {
        sources: [], meetingNotices: options.notices ?? [], router: { handle: async () => true },
        meetings: current,
      } as unknown as CoreServices;
    },
    defaultSettings: () => newIntegrationSettings({ soguemRepoPath: "/default" }),
  });

  const overview = { schedule: undefined as CalendarSchedule | undefined, loads: 0 };
  host.use({
    name: "calendar",
    calendarSchedule: () => overview.schedule,
    loadCalendar: () => { overview.loads += 1; },
  } satisfies CalendarSeam as AppModule);
  const module = install(host, options.now === undefined ? {} : { now: options.now });
  host.use(module);

  Object.assign(harness, {
    server, store, host, module, recorder, signals, directory, overview,
    services: () => current!,
    put: (meeting: Meeting) => { store.upsert(MEETING_KIND, meeting); return meeting; },
  });
  harnesses.push(harness);
  return harness;
}

const at = (seconds: number) => toISO(new Date(seconds * 1000));
const session = (h: Harness) => h.server.last<MeetingsSessionValue>(MEETINGS_SESSION_TOPIC);
const list = (h: Harness) => h.server.last<MeetingsListValue>(MEETINGS_LIST_TOPIC);
const health = (h: Harness) => h.server.last<MeetingsHealthValue>(MEETINGS_HEALTH_TOPIC);
const meetingRows = (value: MeetingsListValue) => value.rows.filter((row): row is MeetingItemRow => row.kind === "meeting");

async function raiseCall(h: Harness, title = "주간 회의"): Promise<void> {
  h.signals.set("us.zoom.xos", { appName: "Zoom", title });
  const start = new Date();
  await h.detector.tick(start);
  await h.detector.tick(new Date(start.getTime() + 2000));
  await Bun.sleep(5);
}

describe("bootstrap — 이전 실행이 남긴 행", () => {
  test("녹음·정리 중으로 남은 행을 첫 스냅샷 전에 실패로 닫는다", async () => {
    const h = make();
    h.put(newMeeting({ title: "끊긴 녹음", status: "recording", scheduledAt: at(1_786_000_000) }));
    h.put(newMeeting({ title: "끊긴 정리", status: "summarizing", scheduledAt: at(1_786_000_100) }));
    h.put(newMeeting({ title: "끝난 미팅", status: "done", scheduledAt: at(1_786_000_200) }));
    await h.host.bootstrap();

    const first = h.server.published.find((entry) => entry.topic === MEETINGS_LIST_TOPIC)!.value as MeetingsListValue;
    expect(meetingRows(first).map((row) => [row.title, row.status])).toEqual([
      ["끝난 미팅", "done"], ["끊긴 정리", "failed"], ["끊긴 녹음", "failed"],
    ]);
    expect(session(h).phase).toBe("idle");
  });

  test("세그먼트 도입 전 전사를 세그먼트로 채운다", async () => {
    const h = make();
    const legacy = h.put(newMeeting({ title: "옛 미팅", status: "done", transcript: "[00:05] 나: 시작합니다" }));
    await h.host.bootstrap();
    const detail = await h.server.run<MeetingDetail>("meetings.detail", { id: legacy.id });
    expect(detail.transcript.lines).toEqual([
      { kind: "spoken", index: 0, time: "00:05", start: 5, seekable: true, speaker: "나", speakerName: "나", color: "purple", text: "시작합니다" },
    ]);
  });
});

describe("meetings.list — 평평한 행", () => {
  test("날짜 머리도 같은 배열의 한 행이고 라벨은 미리 계산돼 있다", async () => {
    const h = make();
    const today = new Date();
    const midnight = new Date(today.getFullYear(), today.getMonth(), today.getDate());
    const started = new Date(Math.max(midnight.getTime(), today.getTime() - 3_000_000));
    h.put(newMeeting({
      title: "오늘 미팅", status: "done", scheduledAt: toISO(started), startedAt: toISO(started),
      endedAt: toISO(new Date(started.getTime() + 2_520_000)),
      segments: [seg(0, 2, "안녕하세요", "나"), seg(2, 4, "네", "상대")], summary: "## 핵심\n- 위젯 범위 확정",
    }));
    h.put(newMeeting({ title: "오래된 미팅", status: "failed", scheduledAt: at(1_700_000_000) }));
    await h.host.bootstrap();

    const value = list(h);
    expect(value.count).toBe(2);
    expect(value.rows.map((row) => row.kind)).toEqual(["header", "meeting", "header", "meeting"]);
    expect(value.rows[0]).toEqual({ kind: "header", id: "header-오늘", title: "오늘", isFirst: true });
    expect(value.rows[2]).toMatchObject({ kind: "header", title: "이전", isFirst: false });
    const [recent, old] = meetingRows(value);
    expect(recent).toMatchObject({
      title: "오늘 미팅", status: "done", chip: { label: "완료", role: "green" }, showsChip: false, preview: "위젯 범위 확정", rev: 1,
    });
    expect(recent!.metaText).toMatch(/^\d+월 \d+일 \d{2}:\d{2} · 42분 · 화자 2$/);
    expect(old).toMatchObject({ chip: { label: "실패", role: "red" }, showsChip: true });
    expect(old!.preview).toBeUndefined();
  });

  test("바뀐 것이 없으면 다시 발행하지 않고, 바뀐 행만 rev 가 오른다", async () => {
    const h = make();
    const kept = h.put(newMeeting({ title: "그대로", status: "done", scheduledAt: at(1_700_000_000) }));
    const changed = h.put(newMeeting({ title: "바뀔 미팅", status: "done", scheduledAt: at(1_700_000_100) }));
    await h.host.bootstrap();
    const before = h.server.count(MEETINGS_LIST_TOPIC);
    await h.host.reload();
    expect(h.server.count(MEETINGS_LIST_TOPIC)).toBe(before);

    await h.server.run("meetings.rename", { id: changed.id, title: "바뀐 미팅" });
    const rows = meetingRows(list(h));
    expect(rows.find((row) => row.id === changed.id)).toMatchObject({ title: "바뀐 미팅", rev: 2 });
    expect(rows.find((row) => row.id === kept.id)!.rev).toBe(1);
  });

  test("meetings.search 는 지식 검색이 없으면 제목·요약·전사에서 낱말로 찾아 한 줄로 세우고, 걸린 자리를 싣는다", async () => {
    const h = make();
    h.put(newMeeting({ title: "위젯 킥오프", status: "done", scheduledAt: at(1_700_000_000) }));
    h.put(newMeeting({ title: "주간 회의", status: "done", scheduledAt: at(1_700_000_100), transcript: "[00:01] 위젯 얘기도 했다" }));
    h.put(newMeeting({ title: "면담", status: "done", scheduledAt: at(1_700_000_200), summary: "연봉" }));
    await h.host.bootstrap();
    const found = await h.server.run<MeetingsListValue>("meetings.search", { query: " 위젯 " });
    expect(found.count).toBe(2);
    expect(found.rows.map((row) => (row.kind === "header" ? `#${row.title}` : row.title))).toEqual(["#관련도 순 · 2건", "주간 회의", "위젯 킥오프"]);
    const [weekly, kickoff] = meetingRows(found);
    expect(weekly!.match).toEqual([{ text: "[00:01] " }, { text: "위젯", mark: true }, { text: " 얘기도 했다" }]);
    expect(kickoff!.match).toBeUndefined();
    expect((await h.server.run<MeetingsListValue>("meetings.search", { query: "없는말" })).rows).toEqual([]);
  });

  test("meetings.search 는 지식 검색이 뜻으로 찾은 순위가 먼저이고, 타자마다 묻는 검색은 재순위를 건너뛴다", async () => {
    const h = make();
    const asked: KnowledgeSearchArgs[] = [];
    h.host.use({
      name: "knowledge", register() {}, unregister() {}, changed() {},
      search: async (args: KnowledgeSearchArgs) => {
        asked.push(args);
        return { mode: "hybrid", reranked: args.rerank !== false, hits: [{ rank: 1, id: `meeting:${pay.id}`, source: "meeting", sourceLabel: "미팅", title: "면담", heading: "면담", snippet: "연봉 협상 정리", text: "" }] };
      },
    } as never);
    h.put(newMeeting({ title: "위젯 킥오프", status: "done", scheduledAt: at(1_700_000_000) }));
    const pay = h.put(newMeeting({ title: "면담", status: "done", scheduledAt: at(1_700_000_200), summary: "연봉 협상 정리" }));
    await h.host.bootstrap();
    const found = await h.server.run<MeetingsListValue>("meetings.search", { query: "보상 협상", rerank: false });
    expect(meetingRows(found).map((row) => [row.title, row.match])).toEqual([["면담", [{ text: "연봉 " }, { text: "협상", mark: true }, { text: " 정리" }]]]);
    expect(asked).toEqual([{ query: "보상 협상", sources: ["meeting"], k: 30, rerank: false }]);
  });
});

describe("meetings.session — 녹음", () => {
  test("시작 → 일시 중지 → 재개 → 종료가 단계로 보이고 종료 뒤 전사·요약이 뒤에서 돈다", async () => {
    const analyzer = new GatedAnalyzer();
    const h = make({ analyzer });
    await h.host.bootstrap();
    expect(session(h)).toMatchObject({ phase: "idle", modelReady: true, notices: [] });

    const { meetingID } = await h.server.run<MeetingStartReply>("meetings.start");
    expect(meetingID).toBeString();
    expect(h.recorder.started).toEqual([meetingID!]);
    const recording = session(h);
    expect(recording.phase).toBe("recording");
    expect(recording.recording).toMatchObject({ meetingID, pausedSeconds: 0 });
    expect(recording.recording!.title).toMatch(/^미팅 \d+월 \d+일 \d{2}:\d{2}$/);
    expect(recording.recording!.pausedSince).toBeUndefined();
    expect(h.module.isRecording()).toBe(true);
    expect(meetingRows(list(h))[0]).toMatchObject({ id: meetingID, chip: { label: "녹음 중", role: "accent" }, showsChip: true });

    await h.server.run("meetings.pause");
    expect(session(h).phase).toBe("paused");
    expect(session(h).recording!.pausedSince).toBeString();
    expect(h.recorder.pausedStates).toEqual([true]);
    await h.server.run("meetings.resume");
    expect(session(h).phase).toBe("recording");
    expect(session(h).recording!.pausedSince).toBeUndefined();
    expect(h.recorder.pausedStates).toEqual([true, false]);

    const stopped = await h.server.run<MeetingStopReply>("meetings.stop");
    expect(stopped.meetingID).toBe(meetingID!);
    expect(session(h).phase).toBe("idle");
    expect(session(h).recording).toBeUndefined();
    expect(h.module.isRecording()).toBe(false);
    expect(meetingRows(list(h))[0]!.chip.label).toBe("정리 중");

    analyzer.open();
    await h.module.settled();
    expect(meetingRows(list(h))[0]).toMatchObject({ status: "done", showsChip: false, preview: "다시 만든 요약" });
  });

  test("누르는 중에는 '준비 중'이고 그 사이의 두 번째 시작은 미팅을 하나 더 만들지 않는다", async () => {
    const h = make();
    await h.host.bootstrap();
    let open: () => void = () => {};
    h.recorder.gate = new Promise<void>((resolve) => { open = resolve; });

    const first = h.server.run<MeetingStartReply>("meetings.start");
    await Bun.sleep(5);
    expect(session(h).phase).toBe("starting");
    expect(session(h).recording).toBeUndefined();
    expect(h.module.isRecording()).toBe(true);
    expect(await h.server.run<MeetingStartReply>("meetings.start")).toEqual({});

    open();
    const reply = await first;
    expect(h.recorder.started).toEqual([reply.meetingID!]);
    expect(list(h).count).toBe(1);
    expect(await h.server.run<MeetingStartReply>("meetings.start")).toEqual({});
    expect(list(h).count).toBe(1);
    await h.server.run("meetings.stop");
  });

  test("녹음기가 시작하지 못하면 사유를 돌려주고 실패 미팅을 남긴다", async () => {
    const h = make();
    await h.host.bootstrap();
    h.recorder.failStart = new Error("마이크를 열 수 없습니다");
    await expect(h.server.run("meetings.start")).rejects.toThrow("녹음 시작 실패: 마이크를 열 수 없습니다");
    await Bun.sleep(10);
    expect(session(h).phase).toBe("idle");
    expect(h.module.isRecording()).toBe(false);
    const [row] = meetingRows(list(h));
    expect(row).toMatchObject({ status: "failed", chip: { label: "실패", role: "red" } });
    const detail = await h.server.run<MeetingDetail>("meetings.detail", { id: row!.id });
    expect(detail.failure!.reason).toStartWith("녹음 시작 실패: 마이크를 열 수 없습니다");
    expect(detail.failure!.retry).toBeUndefined();
  });

  test("녹음기가 닫지 못하면 사유를 돌려주고 녹음 상태에서 빠져나온다", async () => {
    const h = make();
    await h.host.bootstrap();
    await h.server.run("meetings.start");
    h.recorder.failStop = new Error("파일을 닫지 못했습니다");
    await expect(h.server.run("meetings.stop")).rejects.toThrow("녹음 종료 실패: 파일을 닫지 못했습니다");
    await Bun.sleep(10);
    expect(session(h).phase).toBe("idle");
    expect(meetingRows(list(h))[0]!.status).toBe("failed");
  });

  test("녹음 중이 아닐 때의 일시 중지·종료는 아무 일도 하지 않는다", async () => {
    const h = make();
    await h.host.bootstrap();
    await h.server.run("meetings.pause");
    expect(await h.server.run<MeetingStopReply>("meetings.stop")).toEqual({});
    expect(h.recorder.pausedStates).toEqual([]);
    expect(h.recorder.stopped).toBe(0);
    expect(session(h).phase).toBe("idle");
  });

  test("녹음 중에는 설정 저장이 재조립을 건너뛴다", async () => {
    const h = make();
    await h.host.bootstrap();
    expect(h.assembles).toBe(1);
    await h.server.run("meetings.start");
    await h.host.saveSettings(newIntegrationSettings({ soguemRepoPath: "/changed" }));
    expect(h.assembles).toBe(1);
    await h.server.run("meetings.stop");
    await h.module.settled();
    await h.host.saveSettings(newIntegrationSettings({ soguemRepoPath: "/changed-again" }));
    expect(h.assembles).toBe(2);
  });

  test("조립의 열화 안내와 화자 구분 상태를 싣는다", async () => {
    const h = make({ notices: ["오디오 헬퍼를 찾지 못했습니다."] });
    await h.host.bootstrap();
    const value = session(h);
    expect(value.notices).toEqual(["오디오 헬퍼를 찾지 못했습니다."]);
    expect(value.diarization!.isReady).toBe(false);
    expect(value.diarization!.status).toBe("미설치");
    expect(value.diarization!.detail).toBe("설정의 미팅 카드에서 설치합니다.");
  });
});

describe("meetings.level · meetings.health — 레벨과 녹음 상태", () => {
  test("미터는 두 트랙 가운데 큰 쪽을 그린다 — 듣기만 하는 통화에서도 막대가 선다", async () => {
    const h = make();
    await h.host.bootstrap();
    await h.server.run("meetings.start");
    const levels = () => h.server.events<{ level: number }>(MEETINGS_LEVEL_EVENT).map((event) => event.level);
    h.recorder.feed.yield({ mic: 0, system: 0.6 });
    await Bun.sleep(80);
    expect(levels()).toEqual([0.6]);
    h.recorder.feed.yield({ mic: 0.5, system: 0.2 });
    await Bun.sleep(80);
    expect(levels()).toEqual([0.6, 0.5]);
    h.recorder.feed.yield({ mic: 0.3 });
    await Bun.sleep(80);
    expect(levels()).toEqual([0.6, 0.5, 0.3]);
    await h.server.run("meetings.stop");
  });

  test("레벨은 사건으로만 나가고 주제에는 실리지 않는다", async () => {
    const h = make();
    await h.host.bootstrap();
    await h.server.run("meetings.start");
    const sessions = h.server.count(MEETINGS_SESSION_TOPIC);
    h.recorder.feed.yield({ mic: 0.4 });
    await Bun.sleep(5);
    expect(h.server.events<{ level: number }>(MEETINGS_LEVEL_EVENT)).toEqual([{ level: 0.4 }]);
    expect(h.server.count(MEETINGS_SESSION_TOPIC)).toBe(sessions);

    for (const level of [0.1, 0.9, 0.3, 0.2]) h.recorder.feed.yield({ mic: level });
    await Bun.sleep(80);
    expect(h.server.events<{ level: number }>(MEETINGS_LEVEL_EVENT)).toEqual([{ level: 0.4 }, { level: 0.9 }]);

    await h.server.run("meetings.stop");
    h.recorder.feed.yield({ mic: 0.7 });
    await Bun.sleep(5);
    expect(h.server.events(MEETINGS_LEVEL_EVENT).length).toBe(2);
  });

  test("LevelThrottle — 초당 20번을 넘지 않는다", () => {
    let now = 1000;
    const timers: { callback: () => void; at: number }[] = [];
    const out: number[] = [];
    const throttle = new LevelThrottle({
      emit: (level) => out.push(level),
      now: () => now,
      setTimer: (callback, ms) => {
        const timer = { callback, at: now + ms };
        timers.push(timer);
        return () => { timers.splice(timers.indexOf(timer), 1); };
      },
    });
    for (let tick = 0; tick < 200; tick += 1) {
      throttle.push(tick / 200);
      now += 5;
      for (const timer of timers.filter((candidate) => candidate.at <= now)) {
        timers.splice(timers.indexOf(timer), 1);
        timer.callback();
      }
    }
    expect(out.length).toBeLessThanOrEqual(21);
    expect(out.length).toBeGreaterThanOrEqual(19);
    expect(out).toEqual([...out].sort((left, right) => left - right));

    throttle.push(0.5);
    throttle.stop();
    expect(timers).toEqual([]);
  });

  test("녹음 상태 — 단계의 문구와 트랙별 소리 유무를 싣고, 녹음기가 죽으면 오류로 바뀐다", async () => {
    const h = make();
    await h.host.bootstrap();
    expect(health(h)).toEqual({});

    await h.server.run("meetings.start");
    expect(health(h)).toEqual({
      recording: { level: "ok", label: "정상적으로 녹음하고 있습니다", tracks: [{ name: "마이크", state: "quiet", label: "조용함" }] },
    });

    const sessions = h.server.count(MEETINGS_SESSION_TOPIC);
    h.recorder.feed.yield({ mic: 0.4, system: 0 });
    await Bun.sleep(5);
    expect(health(h).recording!.tracks).toEqual([
      { name: "마이크", state: "active", label: "소리 들어옴" },
      { name: "상대 소리", state: "quiet", label: "조용함" },
    ]);
    h.recorder.feed.yield({ mic: 0, system: 0.2 });
    await Bun.sleep(5);
    expect(health(h).recording!.tracks.map((track) => track.state)).toEqual(["active", "active"]);

    const published = h.server.count(MEETINGS_HEALTH_TOPIC);
    h.recorder.feed.yield({ mic: 0.3, system: 0.1 });
    await Bun.sleep(5);
    expect(h.server.count(MEETINGS_HEALTH_TOPIC)).toBe(published);
    expect(h.server.count(MEETINGS_SESSION_TOPIC)).toBe(sessions);

    await h.server.run("meetings.pause");
    expect(health(h)).toEqual({ recording: { level: "ok", label: "일시 중지했습니다", brief: "일시 중지", tracks: [] } });
    await h.server.run("meetings.resume");
    expect(health(h).recording!.label).toBe("정상적으로 녹음하고 있습니다");

    h.recorder.feed.finish();
    await Bun.sleep(5);
    expect(health(h).recording).toMatchObject({ level: "error", label: "녹음이 중단되었습니다", tracks: [] });
    expect(health(h).recording!.detail).toContain("[녹음 종료]");
    expect(session(h).phase).toBe("recording");

    await h.server.run("meetings.stop");
    expect(health(h)).toEqual({});
  });

  test("사람이 끝낸 종료는 녹음 중단으로 읽지 않는다", async () => {
    const h = make();
    await h.host.bootstrap();
    await h.server.run("meetings.start");
    await h.server.run("meetings.stop");
    await Bun.sleep(5);
    const levels = h.server.published
      .filter((entry) => entry.topic === MEETINGS_HEALTH_TOPIC)
      .map((entry) => (entry.value as MeetingsHealthValue).recording?.level);
    expect(levels).not.toContain("error");
    expect(health(h)).toEqual({});
  });
});

describe("위젯 — 통화 감지와 시작 무렵의 일정", () => {
  test("통화가 잡히면 위젯이 뜨고 [x] 로 닫으면 같은 통화에는 다시 뜨지 않는다", async () => {
    const h = make();
    await h.host.bootstrap();
    expect(session(h).prompt).toBeUndefined();
    await raiseCall(h);
    expect(session(h).prompt).toEqual({ kind: "call", title: "주간 회의", dismissLabel: "이번 통화는 무시" });

    await h.server.run("meetings.dismissPrompt");
    expect(session(h).prompt).toBeUndefined();
    await h.detector.tick(new Date(Date.now() + 5000));
    await Bun.sleep(5);
    expect(session(h).prompt).toBeUndefined();
  });

  test("위젯의 [녹음] 은 통화의 제목과 출처로 시작하고 녹음 중에는 위젯을 내린다", async () => {
    const h = make();
    await h.host.bootstrap();
    await raiseCall(h, "분기 리뷰");
    const { meetingID } = await h.server.run<MeetingStartReply>("meetings.start", { fromPrompt: true });
    expect(session(h).prompt).toBeUndefined();
    expect(session(h).recording!.title).toBe("분기 리뷰");
    const saved = new LocalMeetingStore(h.store).meeting(meetingID!)!;
    expect(saved.origin).toEqual({ appName: "Zoom", bundleID: "us.zoom.xos", windowTitle: "분기 리뷰" });
    await h.server.run("meetings.stop");
  });

  test("목록의 [녹음 시작] 은 떠 있는 통화의 제목을 쓰지 않는다", async () => {
    const h = make();
    await h.host.bootstrap();
    await raiseCall(h, "분기 리뷰");
    await h.server.run("meetings.start");
    expect(session(h).recording!.title).toStartWith("미팅 ");
    await h.server.run("meetings.stop");
  });

  const ics = (start: string) => [
    "BEGIN:VCALENDAR", "BEGIN:VEVENT", "UID:standup-1", "SUMMARY:데일리 스탠드업",
    `DTSTART:${start}`, "DTEND:20260930T013000Z", "END:VEVENT", "END:VCALENDAR",
  ].join("\r\n");

  test("일정 시작 1분 전부터 위젯이 뜨고 일정이 통화보다 앞선다. [x] 뒤에는 그 회차를 다시 띄우지 않는다", async () => {
    let now = new Date("2026-09-30T00:58:00Z");
    const h = make({ now: () => now });
    h.overview.schedule = scheduleFromICS(ics("20260930T010000Z"));
    await h.host.bootstrap();
    expect(session(h).prompt).toBeUndefined();

    now = new Date("2026-09-30T00:59:30Z");
    h.overview.schedule = scheduleFromICS(ics("20260930T010000Z"));
    await h.host.reload();
    expect(session(h).prompt).toEqual({ kind: "scheduled", title: "데일리 스탠드업", dismissLabel: "이번 회의는 무시" });
    const published = h.server.count(MEETINGS_SESSION_TOPIC);
    await h.host.reload();
    expect(h.server.count(MEETINGS_SESSION_TOPIC)).toBe(published);

    await raiseCall(h, "다른 창 제목");
    expect(session(h).prompt!.kind).toBe("scheduled");

    await h.server.run("meetings.dismissPrompt");
    expect(session(h).prompt).toBeUndefined();
    h.overview.schedule = scheduleFromICS(ics("20260930T010000Z"));
    await h.host.reload();
    expect(session(h).prompt).toBeUndefined();
  });

  test("설정에서 일정 위젯을 끄면 떠 있던 위젯이 내려가고, 다시 켜면 고친 앞뒤 길이로 뜬다", async () => {
    let now = new Date("2026-09-30T00:59:30Z");
    const h = make({ now: () => now });
    h.overview.schedule = scheduleFromICS(ics("20260930T010000Z"));
    await h.host.bootstrap();
    expect(session(h).prompt?.kind).toBe("scheduled");

    await h.host.saveSettings({ ...h.host.settings, scheduledPromptEnabled: false });
    expect(session(h).prompt).toBeUndefined();

    now = new Date("2026-09-30T00:55:00Z");
    await h.host.saveSettings({ ...h.host.settings, scheduledPromptEnabled: true });
    expect(session(h).prompt).toBeUndefined();
    await h.host.saveSettings({ ...h.host.settings, scheduledPromptLeadMinutes: 10 });
    expect(session(h).prompt).toEqual({ kind: "scheduled", title: "데일리 스탠드업", dismissLabel: "이번 회의는 무시" });
  });

  test("일정 위젯을 꺼도 통화 감지 위젯은 뜬다", async () => {
    const now = new Date("2026-09-30T00:59:30Z");
    const h = make({ now: () => now });
    h.overview.schedule = scheduleFromICS(ics("20260930T010000Z"));
    await h.host.bootstrap();
    await h.host.saveSettings({ ...h.host.settings, scheduledPromptEnabled: false });
    await raiseCall(h, "다른 창 제목");
    expect(session(h).prompt?.kind).toBe("call");
  });

  test("위젯의 [녹음] 은 일정 제목으로 시작하고 그 회차를 다시 띄우지 않는다", async () => {
    const now = new Date("2026-09-30T01:00:30Z");
    const h = make({ now: () => now });
    h.overview.schedule = scheduleFromICS(ics("20260930T010000Z"));
    await h.host.bootstrap();
    expect(session(h).prompt!.kind).toBe("scheduled");
    await h.server.run("meetings.start", { fromPrompt: true });
    expect(session(h).recording!.title).toBe("데일리 스탠드업");
    await h.server.run("meetings.stop");
    await h.module.settled();
    expect(session(h).prompt).toBeUndefined();
  });

  test("MeetingPromptScheduler — 경계까지 자되 길게 자지 않고, 깨어나면 피드를 다시 당긴다", () => {
    let now = new Date("2026-09-30T00:00:00Z");
    const schedule = scheduleFromICS(ics("20260930T010000Z"));
    const offered: (string | undefined)[] = [];
    const sleeps: number[] = [];
    let refreshes = 0;
    let wake: () => void = () => {};
    const scheduler = new MeetingPromptScheduler({
      schedule: () => schedule,
      refresh: () => { refreshes += 1; },
      offer: (meeting) => offered.push(meeting?.title),
      now: () => now,
      setTimer: (callback, seconds) => { sleeps.push(seconds); wake = callback; return () => {}; },
    });
    scheduler.start();
    expect(offered).toEqual([undefined]);
    expect(sleeps).toEqual([60]);

    now = new Date("2026-09-30T00:58:40Z");
    wake();
    expect(refreshes).toBe(1);
    expect(sleeps.at(-1)).toBe(20);

    now = new Date("2026-09-30T00:59:00Z");
    wake();
    expect(offered.at(-1)).toBe("데일리 스탠드업");

    const evaluated = offered.length;
    scheduler.inputsMayHaveChanged();
    expect(offered.length).toBe(evaluated);

    now = new Date("2026-09-30T01:03:00Z");
    wake();
    expect(offered.at(-1)).toBeUndefined();
    scheduler.stop();
  });

  test("MeetingPromptScheduler — 끄면 위젯을 내리고 깨지 않는다. 창 설정이 바뀌면 다시 잰다", () => {
    const now = new Date("2026-09-30T00:50:00Z");
    const schedule = scheduleFromICS(ics("20260930T010000Z"));
    const offered: (string | undefined)[] = [];
    const sleeps: number[] = [];
    let window: PromptWindow | null = { lead: 600, trail: 180 };
    let refreshes = 0;
    const scheduler = new MeetingPromptScheduler({
      schedule: () => schedule,
      window: () => window,
      refresh: () => { refreshes += 1; },
      offer: (meeting) => offered.push(meeting?.title),
      now: () => now,
      setTimer: (_callback, seconds) => { sleeps.push(seconds); return () => {}; },
    });
    scheduler.start();
    expect(offered).toEqual(["데일리 스탠드업"]);

    window = { lead: 600, trail: 180 };
    scheduler.inputsMayHaveChanged();
    expect(offered.length).toBe(1);

    window = null;
    const timers = sleeps.length;
    scheduler.inputsMayHaveChanged();
    expect(offered.at(-1)).toBeUndefined();
    expect(sleeps.length).toBe(timers);
    expect(refreshes).toBe(0);

    window = { lead: 60, trail: 180 };
    scheduler.inputsMayHaveChanged();
    expect(offered.at(-1)).toBeUndefined();
    expect(sleeps.at(-1)).toBe(60);
    scheduler.stop();
  });

  test("scheduledPromptWindow — 끄면 null, 분을 초로 풀고 범위 밖은 자른다", () => {
    const base = newIntegrationSettings();
    expect(scheduledPromptWindow(base)).toEqual({ lead: 60, trail: 180 });
    expect(scheduledPromptWindow({ ...base, scheduledPromptEnabled: false })).toBeNull();
    expect(scheduledPromptWindow({ ...base, scheduledPromptLeadMinutes: -5, scheduledPromptTrailMinutes: 0 })).toEqual({ lead: 0, trail: 60 });
    expect(scheduledPromptWindow({ ...base, scheduledPromptLeadMinutes: 999, scheduledPromptTrailMinutes: 999 })).toEqual({ lead: 7200, trail: 7200 });
  });
});

describe("미팅 한 건 — 조회와 고치기", () => {
  async function finished(h: Harness): Promise<string> {
    await h.host.bootstrap();
    const { meetingID } = await h.server.run<MeetingStartReply>("meetings.start");
    await h.server.run("meetings.stop");
    await h.module.settled();
    return meetingID!;
  }

  test("meetings.detail — 요약·전사·화자·재처리 여부가 라벨까지 계산돼 온다", async () => {
    const h = make();
    const id = await finished(h);
    const detail = await h.server.run<MeetingDetail>("meetings.detail", { id });
    expect(detail).toMatchObject({
      id, status: "done", chip: { label: "완료", role: "green" },
      hasContent: true, canReprocess: true, hasSummary: true, hasTranscript: true,
      summary: { markdown: "## 핵심 내용\n- 위젯 개선 논의" },
    });
    expect(detail.metaText).toMatch(/^\d+월 \d+일 \d{2}:\d{2} · 0분$/);
    expect(detail.guidance).toBeUndefined();
    expect(detail.failure).toBeUndefined();
    expect(detail.audioPath).toEndWith(".caf");
    expect(detail.transcript.lines.map((line) => (line.kind === "spoken" ? `${line.time} ${line.text}` : line.label))).toEqual([
      "00:00 위젯 개선 건 논의합시다", "00:05 다음 주까지 스펙 정리하겠습니다",
    ]);
    expect(detail.transcript.speakers).toEqual([]);
  });

  test("meetings.import — 파일을 녹음 폴더로 구워 들이고 녹음한 미팅과 같은 길로 전사·요약한다", async () => {
    const h = make({ probe: new FakeProbe(false, 90) });
    await h.host.bootstrap();
    const source = join(h.directory, "워크숍 녹화.m4a".normalize("NFD"));
    writeFileSync(source, "audio");
    const { meetingID } = await h.server.run<MeetingImportReply>("meetings.import", { path: source });
    await h.module.settled();
    const detail = await h.server.run<MeetingDetail>("meetings.detail", { id: meetingID });
    expect(detail.title).toBe("워크숍 녹화");
    expect(detail.status).toBe("done");
    expect(detail.metaText).toContain(" · 1분 · ");
    expect(detail.metaText).toEndWith(`${"워크숍 녹화.m4a".normalize("NFD")}에서 가져옴`);
    expect(detail.hasTranscript).toBe(true);
    const call = h.ffmpeg.calls[0]!;
    expect(call[call.indexOf("-i") + 1]).toBe(source);
    expect(call.at(-1)).toBe(join(h.directory, `${meetingID}-mic.m4a`));
  });

  test("meetings.import — 오디오·영상이 아니거나 없는 파일은 들이지 않는다", async () => {
    const h = make();
    await h.host.bootstrap();
    const text = join(h.directory, "notes.txt");
    writeFileSync(text, "x");
    await expect(h.server.run("meetings.import", { path: text })).rejects.toThrow("오디오나 영상 파일만 가져올 수 있습니다.");
    await expect(h.server.run("meetings.import", { path: join(h.directory, "없음.m4a") })).rejects.toThrow("파일을 찾지 못했습니다.");
    expect(h.ffmpeg.calls).toEqual([]);
  });

  test("meetings.reprocess — normalize 면 음량을 맞춘 사본으로 전사부터 다시 한다", async () => {
    const h = make();
    const id = await finished(h);
    const detail = await h.server.run<MeetingDetail>("meetings.detail", { id });
    expect(detail.normalizeRetry?.label).toBe("음량 맞춰 다시 전사");
    const reply = await h.server.run<MeetingReprocessReply>("meetings.reprocess", { id, normalize: true });
    expect(reply.started).toBe(true);
    await h.module.settled();
    expect(h.ffmpeg.calls.some((call) => call.includes("dynaudnorm"))).toBe(true);
    const after = await h.server.run<MeetingDetail>("meetings.detail", { id });
    expect(after.status).toBe("done");
  });

  test("없는 미팅의 상세는 던진다", async () => {
    const h = make();
    await h.host.bootstrap();
    await expect(h.server.run("meetings.detail", { id: "없는-id" })).rejects.toThrow("미팅을 찾을 수 없습니다.");
    await expect(h.server.run("meetings.detail", {})).rejects.toThrow("잘못된 인자입니다 (meetings.detail): id");
  });

  test("빠진 구간은 그 시각의 줄 앞에 끼워지고 타임코드는 재생 링크가 된다", async () => {
    const h = make();
    const meeting = h.put(newMeeting({
      title: "긴 강의", status: "done",
      segments: [seg(0, 5, "앞머리"), seg(60, 65, "뒷부분", "상대1")],
      coverage: { duration: 120, gaps: [{ start: 5, end: 60 }, { start: 65, end: 120 }], recoveredSeconds: 0 },
      diarizationNote: "모델이 없습니다", summary: "- [01:00] 뒷부분 시작\n- [참고] 링크 아님",
    }));
    await h.host.bootstrap();
    const detail = await h.server.run<MeetingDetail>("meetings.detail", { id: meeting.id });
    expect(detail.transcript.lines.map((line) => [line.kind, line.index, line.start])).toEqual([
      ["spoken", 0, 0], ["missing", -1, 5], ["spoken", 1, 60], ["missing", -2, 65],
    ]);
    expect(detail.transcript.lines[1]).toMatchObject({ label: "00:05 ~ 01:00 · 55초 동안 전사가 없습니다" });
    expect(detail.transcript.diarizationNote).toBe("화자 구분을 건너뛰었습니다: 모델이 없습니다");
    expect(detail.transcript.coverageNote).toStartWith("전사가 2곳에서 110초를 비웠습니다");
    expect(detail.summary.markdown).toBe("- [01:00](#meeting-time:60) 뒷부분 시작\n- [참고] 링크 아님");
    expect(detail.canReprocess).toBe(false);
  });

  test("요약의 정본은 앱 DB — 옛 행이 쥔 vault 노트는 읽지 않는다", async () => {
    const h = make();
    const notes = join(h.directory, "notes");
    mkdirSync(notes, { recursive: true });
    const notePath = join(notes, "note.md");
    writeFileSync(notePath, "---\ntype: meeting\n---\n# 제목\n\n## 결정\n- 노트 쪽 요약\n");
    const legacy = h.put({ ...newMeeting({ title: "옛 미팅", status: "done", summary: "앱 사본" }), vaultNotePath: notePath } as Meeting);
    const empty = h.put(newMeeting({ title: "요약 없음", status: "scheduled" }));
    await h.host.bootstrap();

    const detail = await h.server.run<MeetingDetail>("meetings.detail", { id: legacy.id });
    expect(detail.summary).toEqual({ markdown: "앱 사본" });
    expect("notePath" in detail).toBe(false);
    const blank = await h.server.run<MeetingDetail>("meetings.detail", { id: empty.id });
    expect(blank.summary).toEqual({});
    expect(blank.hasContent).toBe(false);
    expect(blank.guidance).toBe("녹음이 시작되지 않은 미팅입니다. 필요 없으면 위 삭제 버튼으로 정리해 주십시오.");
    expect(() => h.server.run("meetings.openNote", { id: legacy.id })).toThrow();
  });

  test("화자 이름 — 사람이 붙인 이름은 전사에 바로 보인다", async () => {
    const h = make();
    const meeting = h.put(newMeeting({
      title: "면담", status: "done", segments: [seg(0, 2, "안녕하세요", "나"), seg(2, 4, "반갑습니다", "상대")],
    }));
    await h.host.bootstrap();
    const before = await h.server.run<MeetingDetail>("meetings.detail", { id: meeting.id });
    expect(before.transcript.speakers[1]).toMatchObject({ label: "상대", name: "", placeholder: "참석자 이름" });
    expect(before.transcript.lines[1]).toMatchObject({ speakerName: "상대" });

    await h.server.run("meetings.renameSpeaker", { id: meeting.id, label: "나", name: " 진행자 " });
    const renamed = await h.server.run<MeetingDetail>("meetings.detail", { id: meeting.id });
    expect(renamed.transcript.lines[0]).toMatchObject({ speaker: "나", speakerName: "진행자" });
    expect(renamed.metaText).toEndWith("진행자, 상대");

    await h.server.run("meetings.renameSpeaker", { id: meeting.id, label: "나", name: "" });
    expect((await h.server.run<MeetingDetail>("meetings.detail", { id: meeting.id })).transcript.lines[0]).toMatchObject({ speakerName: "나" });
  });

  test("meetings.reprocess — 선점한 한 번만 돌고, 녹음 파일이 없으면 시작하지 않는다", async () => {
    const analyzer = new GatedAnalyzer();
    const h = make({ analyzer });
    await h.host.bootstrap();
    const { meetingID } = await h.server.run<MeetingStartReply>("meetings.start");
    await h.server.run("meetings.stop");
    analyzer.open();
    await h.module.settled();
    expect(analyzer.calls).toBe(1);

    const [first, second] = await Promise.all([
      h.server.run<MeetingReprocessReply>("meetings.reprocess", { id: meetingID, summaryOnly: true }),
      h.server.run<MeetingReprocessReply>("meetings.reprocess", { id: meetingID, summaryOnly: true }),
    ]);
    expect([first.started, second.started].sort()).toEqual([false, true]);
    await h.module.settled();
    expect(analyzer.calls).toBe(2);
    expect(meetingRows(list(h))[0]!.status).toBe("done");

    const noAudio = h.put(newMeeting({ title: "파일 없음", status: "failed", failureReason: "전사 실패: 파일 없음" }));
    await h.host.reload();
    expect(await h.server.run<MeetingReprocessReply>("meetings.reprocess", { id: noAudio.id })).toEqual({ started: false });
    expect(await h.server.run<MeetingReprocessReply>("meetings.reprocess", { id: "없는-id" })).toEqual({ started: false });
  });

  test("실패한 미팅은 사유와 다시 처리 버튼의 문구를 싣는다", async () => {
    const h = make();
    const audio = join(h.directory, "kept.caf");
    writeFileSync(audio, "pcm");
    const summaryFailed = h.put(newMeeting({ title: "요약 실패", status: "failed", micAudioPath: audio, failureReason: "요약 실패: 시간 초과" }));
    const transcribeFailed = h.put(newMeeting({ title: "전사 실패", status: "failed", micAudioPath: audio, failureReason: "전사 실패: 모델 없음" }));
    await h.host.bootstrap();
    expect((await h.server.run<MeetingDetail>("meetings.detail", { id: summaryFailed.id })).failure).toEqual({
      reason: "요약 실패: 시간 초과", retry: { label: "요약 다시", help: "전사는 그대로 두고 요약만 다시 만듭니다." },
    });
    expect((await h.server.run<MeetingDetail>("meetings.detail", { id: transcribeFailed.id })).failure).toEqual({
      reason: "전사 실패: 모델 없음", retry: { label: "다시 처리", help: "남은 녹음 파일로 전사부터 다시 처리합니다." },
    });
  });

  test("meetings.rename — 빈 제목은 무시한다", async () => {
    const h = make();
    const meeting = h.put(newMeeting({ title: "원래 제목", status: "done" }));
    await h.host.bootstrap();
    await h.server.run("meetings.rename", { id: meeting.id, title: "   " });
    expect(meetingRows(list(h))[0]!.title).toBe("원래 제목");
    await h.server.run("meetings.rename", { id: meeting.id, title: " 새 제목 " });
    expect(meetingRows(list(h))[0]!.title).toBe("새 제목");
  });

  test("meetings.document — 복사·저장용 본문과 파일 이름", async () => {
    const h = make();
    const meeting = h.put(newMeeting({
      title: "위젯 킥오프", status: "done", scheduledAt: at(1_786_000_000), startedAt: at(1_786_000_000),
      segments: [seg(0, 2, "시작합니다", "나")], summary: "## 핵심\n- 범위 확정",
    }));
    await h.host.bootstrap();
    const run = (kind: string) => h.server.run<MeetingDocumentReply>("meetings.document", { id: meeting.id, kind });
    expect((await run("summary")).text).toBe("## 핵심\n- 범위 확정");
    expect((await run("transcript")).text).toBe("[00:00] 나: 시작합니다");
    const markdown = await run("markdown");
    expect(markdown.text).toStartWith("# 위젯 킥오프\n");
    expect(markdown.text).toContain("## 전사\n\n[00:00] 나: 시작합니다");
    expect(markdown.fileName).toMatch(/^\d{4}-\d{2}-\d{2}-위젯-킥오프\.md$/);
    await expect(h.server.run("meetings.document", { id: meeting.id, kind: "pdf" })).rejects.toThrow("잘못된 인자입니다 (meetings.document): kind");
  });

  test("meetings.delete — 행과 녹음 파일을 함께 지운다. 녹음 중인 미팅은 지우지 않는다", async () => {
    const h = make();
    const id = await finished(h);
    const audio = (await h.server.run<MeetingDetail>("meetings.detail", { id })).audioPath!;
    expect(await Bun.file(audio).exists()).toBe(true);
    expect(await h.server.run<MeetingDeleteReply>("meetings.delete", { id })).toEqual({ deleted: true });
    expect(list(h)).toEqual({ rows: [], count: 0 });
    expect(await Bun.file(audio).exists()).toBe(false);

    const { meetingID } = await h.server.run<MeetingStartReply>("meetings.start");
    expect(await h.server.run<MeetingDeleteReply>("meetings.delete", { id: meetingID })).toEqual({ deleted: false });
    expect(list(h).count).toBe(1);
    await h.server.run("meetings.stop");
  });
});

describe("CLI · 미팅", () => {
  const cli = <R>(h: Harness, operation: string, args: unknown = {}) => h.server.run<R>(`${CLI_INTENT_PREFIX}${operation}`, args);

  function seeded(h: Harness): { weekly: Meeting; interview: Meeting } {
    const weekly = h.put(newMeeting({
      title: "주간 회의", status: "done", scheduledAt: at(2_000_000_000),
      startedAt: at(2_000_000_000), endedAt: at(2_000_000_000 + 1830), pausedSeconds: 30,
      summary: "## 결정\n- 금요일에 올린다",
      segments: [seg(0, 2, "안녕하세요", "나"), seg(2, 4, "위젯 범위를 정하죠", "상대1")],
      transcript: "[00:00] 나: 안녕하세요\n[00:02] 상대1: 위젯 범위를 정하죠",
    }));
    const interview = h.put(newMeeting({ title: "면담", status: "scheduled", scheduledAt: at(1_900_000_000) }));
    return { weekly, interview };
  }

  test("목록은 최근 순이고 검색어·상한을 받는다 — 길이는 멈춘 시간을 뺀 초다", async () => {
    const h = make();
    const { weekly, interview } = seeded(h);
    await h.host.bootstrap();
    const all = await cli<AppMeeting[]>(h, CLI.meetingList);
    expect(all.map((meeting) => meeting.id)).toEqual([weekly.id, interview.id]);
    expect(all[0]).toEqual({
      id: weekly.id, title: "주간 회의", status: "done", scheduledAt: weekly.scheduledAt,
      startedAt: weekly.startedAt!, endedAt: weekly.endedAt!, durationSeconds: 1800,
      hasSummary: true, hasTranscript: true,
    });
    expect(all[1]).toMatchObject({ hasSummary: false, hasTranscript: false });
    expect((await cli<AppMeeting[]>(h, CLI.meetingList, { query: "위젯" })).map((meeting) => meeting.id)).toEqual([weekly.id]);
    expect(await cli<AppMeeting[]>(h, CLI.meetingList, { limit: 1 })).toHaveLength(1);
  });

  test("요약은 앱 DB 의 것, 전사는 붙인 이름으로, all 은 둘을 잇는다", async () => {
    const h = make();
    const { weekly } = seeded(h);
    await h.host.bootstrap();
    const summary = await cli<AppMeetingDocument>(h, CLI.meetingShow, { id: weekly.id.slice(0, 8) });
    expect(summary.text).toBe("## 결정\n- 금요일에 올린다");
    expect(summary.speakers).toEqual([{ label: "나" }, { label: "상대1" }]);

    const named = await cli<AppMeetingDocument>(h, CLI.meetingRenameSpeaker, { id: weekly.id, label: "상대1", name: " 홍길동 " });
    expect(named.speakers).toEqual([{ label: "나" }, { label: "상대1", name: "홍길동" }]);
    expect(named.text).toContain("홍길동: 위젯 범위를 정하죠");

    const all = await cli<AppMeetingDocument>(h, CLI.meetingShow, { id: weekly.id, part: "all" });
    expect(all.text).toStartWith("## 요약\n\n## 결정\n- 금요일에 올린다\n\n## 전사\n\n");
    expect(all.text).toContain("홍길동: 위젯 범위를 정하죠");

    const cleared = await cli<AppMeetingDocument>(h, CLI.meetingRenameSpeaker, { id: weekly.id, label: "상대1", name: "" });
    expect(cleared.speakers[1]).toEqual({ label: "상대1" });
    expect(cli(h, CLI.meetingRenameSpeaker, { id: weekly.id, label: "화자9", name: "누구" }))
      .rejects.toThrow("없는 화자 라벨입니다: 화자9 (있는 라벨: 나, 상대1)");
  });

  test("내보내기는 markdown 한 장과 파일 이름을 돌려주고 앱의 미팅은 그대로 둔다", async () => {
    const h = make();
    const { weekly } = seeded(h);
    await h.host.bootstrap();
    await cli(h, CLI.meetingRenameSpeaker, { id: weekly.id, label: "상대1", name: "홍길동" });
    const exported = await cli<AppMeetingExport>(h, CLI.meetingExport, { id: weekly.id.slice(0, 8) });
    expect(exported.meeting).toMatchObject({ id: weekly.id, title: "주간 회의" });
    expect(exported.fileName).toMatch(/^\d{4}-\d{2}-\d{2}-주간-회의\.md$/);
    expect(exported.markdown).toStartWith("# 주간 회의\n");
    expect(exported.markdown).toContain("- 화자: 나, 홍길동");
    expect(exported.markdown).toContain("## 요약\n\n## 결정\n- 금요일에 올린다");
    expect(exported.markdown).toContain("홍길동: 위젯 범위를 정하죠");
    expect((await cli<AppMeeting[]>(h, CLI.meetingList)).map((meeting) => meeting.id)).toContain(weekly.id);
    await expect(cli(h, CLI.meetingExport, { id: "없는미팅" })).rejects.toThrow("없는 미팅 id 입니다: 없는미팅");
  });

  test("이름 바꾸기는 목록 주제까지 갱신하고 빈 제목은 거절한다", async () => {
    const h = make();
    const { interview } = seeded(h);
    await h.host.bootstrap();
    expect(await cli<AppMeeting>(h, CLI.meetingRename, { id: interview.id, title: " 1:1 면담 " })).toMatchObject({ title: "1:1 면담" });
    expect(meetingRows(list(h)!).map((row) => row.title)).toContain("1:1 면담");
    await expect(cli(h, CLI.meetingRename, { id: interview.id, title: "  " })).rejects.toThrow("제목을 입력해 주십시오.");
    await expect(cli(h, CLI.meetingShow, { id: "없는미팅" })).rejects.toThrow("없는 미팅 id 입니다: 없는미팅");
  });

  test("삭제는 지운 미팅을 돌려주고 녹음 중인 미팅은 까닭과 함께 거절한다", async () => {
    const h = make();
    const { interview } = seeded(h);
    await h.host.bootstrap();
    expect(await cli<AppMeeting>(h, CLI.meetingDelete, { id: interview.id })).toMatchObject({ id: interview.id, title: "면담" });
    expect((await cli<AppMeeting[]>(h, CLI.meetingList)).map((meeting) => meeting.id)).not.toContain(interview.id);

    const { meetingID } = await h.server.run<MeetingStartReply>("meetings.start");
    await expect(cli(h, CLI.meetingDelete, { id: meetingID })).rejects.toThrow("녹음 중인 미팅은 지울 수 없습니다.");
    await h.server.run("meetings.stop");
  });
});
