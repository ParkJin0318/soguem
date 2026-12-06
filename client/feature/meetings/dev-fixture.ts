import { claimTopics, fixtureScene, later as laterBy } from "../../core/ui/fixture.ts";
import type {
  MeetingDetail, MeetingsHealthValue, MeetingsListValue, MeetingsSessionValue, RecordingClock, RecordingHealth, RecordingPhase, TranscriptLine,
} from "../../../shared/protocol/meetings.ts";
import type { CoreClient } from "../../core/data/client.ts";
import { FIXTURE_MEETING_ID } from "./fixture-route.ts";
import { minuteSecond } from "../../../shared/time-text.ts";

const installed = new WeakSet<CoreClient>();
const TITLE = "주간 싱크 — 위젯 개편";

type Fault = "micLost" | "micGaveUp" | "interrupted" | undefined;

export function install(client: CoreClient): void {
  if (installed.has(client)) return;
  installed.add(client);

  const scene = fixtureScene("recording");

  const iso = (ms: number) => new Date(ms).toISOString();
  const startedAgo = scene === "long" ? 3_787 : 754;
  const busy = scene === "busy";
  const listing = scene === "list" || scene === "failed" || scene === "setup" || busy;
  let phase: RecordingPhase = scene === "scheduled" || scene === "call" || (listing && !busy) ? "idle"
    : scene === "paused" || scene === "starting" || scene === "finishing" ? scene : "recording";
  let fault: Fault = scene === "miclost" ? "micLost" : scene === "micgaveup" ? "micGaveUp"
    : scene === "interrupted" ? "interrupted" : undefined;
  let clock: RecordingClock | undefined = phase === "idle" || phase === "starting" ? undefined : {
    meetingID: FIXTURE_MEETING_ID, title: TITLE, startedAt: iso(Date.now() - startedAgo * 1000).replace(/\.\d+Z$/, "Z"),
    pausedSeconds: 0, ...(phase === "paused" ? { pausedSince: iso(Date.now()) } : {}),
  };
  let prompt: MeetingsSessionValue["prompt"] = scene === "scheduled"
    ? { kind: "scheduled", title: "주간 싱크 · 14:00", dismissLabel: "이번 회의는 무시" }
    : scene === "call" ? { kind: "call", title: "Google Meet — 주간 싱크", dismissLabel: "이번 통화는 무시" } : undefined;

  const health = (): RecordingHealth | undefined => {
    if (phase === "idle") return undefined;
    if (phase === "starting") return { level: "ok", label: "녹음을 준비하고 있습니다", brief: "준비 중", tracks: [] };
    if (phase === "finishing") return { level: "ok", label: "녹음을 마무리하고 있습니다", brief: "마무리 중", tracks: [] };
    if (fault === "interrupted") {
      return {
        level: "error", label: "녹음이 중단되었습니다",
        detail: "녹음기가 예고 없이 끝났습니다. [녹음 종료]를 눌러 이 미팅을 닫고 다시 시작해 주십시오.", tracks: [],
      };
    }
    if (fault === "micLost") {
      return {
        level: "error", label: "마이크 입력이 끊겼습니다",
        detail: "마이크에서 5초 넘게 아무것도 넘어오지 않습니다. 입력 장치가 바뀌었거나 연결이 끊겼을 수 있습니다. 앱이 마이크를 다시 켜 보는 중일 수 있습니다. 계속되면 녹음을 종료하고 다시 시작해 주십시오.",
        tracks: [{ name: "마이크", state: "lost", label: "끊김" }, { name: "상대 소리", state: "active", label: "소리 들어옴" }],
      };
    }
    if (fault === "micGaveUp") {
      return {
        level: "error", label: "마이크 녹음을 포기합니다",
        detail: "마이크를 여러 번 다시 켜 보았지만 켜지지 않아 마이크 소리가 녹음되지 않고 있습니다. 입력 장치를 확인한 뒤 미팅 화면의 [다시 시도]를 눌러 주십시오.",
        retryMic: true,
        tracks: [{ name: "마이크", state: "lost", label: "끊김" }, { name: "상대 소리", state: "active", label: "소리 들어옴" }],
      };
    }
    if (phase === "paused") return { level: "ok", label: "일시 중지했습니다", brief: "일시 중지", tracks: [] };
    return {
      level: "ok", label: "정상적으로 녹음하고 있습니다",
      tracks: [{ name: "마이크", state: "active", label: "소리 들어옴" }, { name: "상대 소리", state: "quiet", label: "조용함" }],
    };
  };

  const { state, receive } = claimTopics(client, (topic) => topic.startsWith("meetings."), 1_000_000);

  const publish = () => {
    const recording = phase !== "idle";
    const list: MeetingsListValue = listing ? {
      count: busy ? 4 : 3,
      rows: [
        { kind: "header", id: "header-today", title: "오늘", isFirst: true },
        ...(busy && recording ? [{
          kind: "meeting" as const, id: FIXTURE_MEETING_ID, title: TITLE, status: "recording" as const, chip: { label: "녹음 중", role: "accent" as const },
          showsChip: true, metaText: "10월 21일 14:00", rev: 1,
        }] : []),
        {
          kind: "meeting", id: "fixture-imported", title: "디자인 시스템 워크숍", ...(scene === "failed"
            ? { status: "failed" as const, chip: { label: "실패", role: "red" as const }, showsChip: true }
            : { status: "done" as const, chip: { label: "완료", role: "green" as const }, showsChip: false }),
          metaText: "10월 21일 09:00 · 2시간 23분 · 화자 2", preview: "버튼 토큰과 간격 규칙을 정했다",
          lossLabel: "전사 34% 빠짐", rev: 1,
        },
        {
          kind: "meeting", id: "fixture-done", title: "주간 제품 싱크", status: "done", chip: { label: "완료", role: "green" },
          showsChip: false, metaText: "10월 21일 10:30 · 32분 · 화자 4", preview: "배포는 다음 주 화요일로 정했다", rev: 1,
        },
        { kind: "header", id: "header-yesterday", title: "어제", isFirst: false },
        {
          kind: "meeting", id: "fixture-working", title: "알림 설정 정리 미팅", status: "summarizing", chip: { label: "정리 중", role: "accent" },
          showsChip: true, metaText: "10월 20일 16:00 · 58분", rev: 1,
        },
      ],
    } : {
      count: recording ? 1 : 0,
      rows: recording ? [
        { kind: "header", id: "header-today", title: "오늘", isFirst: true },
        {
          kind: "meeting", id: FIXTURE_MEETING_ID, title: TITLE, status: "recording", chip: { label: "녹음 중", role: "accent" },
          showsChip: true, metaText: "10월 12일 14:00", rev: 1,
        },
      ] : [],
    };
    const session: MeetingsSessionValue = {
      phase, modelReady: true,
      notices: scene === "setup" ? ["전사 환경이 설치되지 않았습니다. 설정의 미팅 카드에서 설치해 주십시오."] : [],
      ...(scene === "setup" ? { diarization: { isReady: false, status: "준비되지 않음", detail: "화자 구분 모델을 받지 못했습니다.", help: "설정의 미팅 카드에서 설치합니다." } } : {}),
      ...(clock ? { recording: clock } : {}), ...(prompt ? { prompt } : {}),
    };
    const current = health();
    state("meetings.list", list);
    state("meetings.session", session);
    state("meetings.health", (current ? { recording: current } : {}) satisfies MeetingsHealthValue);
  };
  publish();
  if (scene === "drop") {
    setTimeout(() => {
      fault = "micLost";
      publish();
    }, 3000);
  }

  let tick = 0;
  setInterval(() => {
    if (phase !== "recording" && phase !== "paused") return;
    if (fault !== undefined) return;
    tick += 1;
    const phrase = Math.max(0, Math.sin(tick / 9));
    const level = phrase * (0.25 + 0.75 * Math.abs(Math.sin(tick * 1.7) * Math.cos(tick * 0.63)));
    receive({ type: "event", topic: "meetings.level", value: { level } });
  }, 60);

  const intent = client.intent.bind(client);
  const later = <T>(value: T, ms = 160): Promise<T> => laterBy(value, ms);
  const move = (next: RecordingPhase) => {
    phase = next;
    publish();
  };
  const answer = (name: string, args: unknown): Promise<unknown> | undefined => {
    switch (name) {
      case "meetings.start":
        prompt = undefined;
        move("starting");
        setTimeout(() => {
          clock = { meetingID: FIXTURE_MEETING_ID, title: TITLE, startedAt: iso(Date.now()).replace(/\.\d+Z$/, "Z"), pausedSeconds: 0 };
          move("recording");
        }, 900);
        return later({ meetingID: FIXTURE_MEETING_ID });
      case "meetings.pause":
        if (clock) clock = { ...clock, pausedSince: iso(Date.now()) };
        move("paused");
        return later(null);
      case "meetings.resume":
        if (clock?.pausedSince !== undefined) {
          const { pausedSince, ...rest } = clock;
          clock = { ...rest, pausedSeconds: rest.pausedSeconds + (Date.now() - Date.parse(pausedSince)) / 1000 };
        }
        move("recording");
        return later(null);
      case "meetings.stop":
        move("finishing");
        setTimeout(() => {
          clock = undefined;
          move("idle");
        }, 1400);
        return later({ meetingID: FIXTURE_MEETING_ID }, 1400);
      case "meetings.retryMic":
        fault = "micLost";
        publish();
        setTimeout(() => {
          fault = undefined;
          publish();
        }, 1500);
        return later(null);
      case "meetings.detail":
        return listing ? later(detail(String((args as { id?: string } | null)?.id ?? ""), scene === "failed"), 60) : undefined;
      case "meetings.search": {
        if (!listing) return undefined;
        const query = String((args as { query?: string } | null)?.query ?? "");
        const found: MeetingsListValue = {
          count: 1,
          rows: [
            { kind: "header", id: "header-today", title: "오늘", isFirst: true },
            {
              kind: "meeting", id: "fixture-imported", title: "디자인 시스템 워크숍", status: "done", chip: { label: "완료", role: "green" }, showsChip: false,
              metaText: "10월 21일 09:00 · 2시간 23분 · 화자 2", rev: 1,
              match: [{ text: "… 카드 안 여백은 16, " }, { text: query, mark: true }, { text: " 사이는 24 로 정리하겠습니다. 긴 줄이 어떻게 꺾이는지 보려고" }],
            },
          ],
        };
        return later(found, 80);
      }
      case "meetings.dismissPrompt":
        prompt = undefined;
        publish();
        return later(null);
      default:
        return undefined;
    }
  };
  client.intent = (<T>(name: string, args: unknown, options?: { key?: string }): Promise<T> =>
    (answer(name, args) as Promise<T> | undefined) ?? intent<T>(name, args, options)) as CoreClient["intent"];
}

const SPEAKERS = [
  { label: "화자 1", color: "blue", name: "홍길동", placeholder: "화자 1" },
  { label: "화자 2", color: "green", name: "", placeholder: "화자 2" },
] as const;

const SAID = [
  "버튼 토큰부터 보겠습니다. 지금 높이가 세 단계인데 목록 열에서는 작은 것만 씁니다.",
  "네, 목록 열·세션·도구 막대는 28이고 본문 폼은 32로 맞추면 됩니다.",
  "간격은 4px 눈금만 쓰기로 하죠. 6은 칩 안쪽처럼 꼭 필요한 데만 남기고요.",
  "그러면 카드 안 여백은 16, 구역 사이는 24로 정리하겠습니다. 긴 줄이 어떻게 꺾이는지 보려고 이 줄은 일부러 길게 적었습니다 — 좁은 칸에서도 낱말 가운데서 끊기지 않아야 합니다.",
];

function detail(id: string, failed: boolean): MeetingDetail {
  const second = id === "fixture-done";
  const title = second ? "주간 제품 싱크" : id === "fixture-working" ? "알림 설정 정리 미팅" : "디자인 시스템 워크숍";
  const empty = { summary: {}, transcript: { lines: [], speakers: [] } };
  if (id === "fixture-working") {
    return {
      id, title, status: "summarizing", chip: { label: "정리 중", role: "accent" }, metaText: "10월 20일 16:00 · 58분",
      guidance: "요약을 만들고 있습니다. 끝나면 여기에 보입니다.", hasContent: false, canReprocess: false, hasSummary: false, hasTranscript: false, ...empty,
    };
  }
  if (failed && !second) {
    return {
      id, title, status: "failed", chip: { label: "실패", role: "red" }, metaText: "10월 21일 09:00 · 2시간 23분",
      failure: { reason: "전사에 실패했습니다.\n전사 환경이 응답하지 않았습니다.", retry: { label: "전사부터 다시", help: "녹음 파일로 전사부터 다시 합니다." } },
      hasContent: false, canReprocess: true, hasSummary: false, hasTranscript: false, ...empty,
    };
  }
  const lines: TranscriptLine[] = Array.from({ length: 60 }, (_, index): TranscriptLine => {
    const start = index * 17;
    if (index === 7) return { kind: "missing", index, start, label: `${minuteSecond(start)} ~ ${minuteSecond(start + 95)} 구간이 비었습니다 (1분 35초)` };
    const speaker = SPEAKERS[index % 3 === 0 ? 0 : 1];
    return { kind: "spoken", index, time: minuteSecond(start), start, seekable: true, speaker: speaker.label, speakerName: speaker.name || speaker.label, color: speaker.color, text: SAID[index % SAID.length]! };
  });
  return {
    id, title, status: "done", chip: { label: "완료", role: "green" }, metaText: second ? "10월 21일 10:30 · 32분 · 화자 4" : "10월 21일 09:00 · 2시간 23분 · 화자 2",
    hasContent: true, canReprocess: true, hasSummary: true, hasTranscript: true,
    audioPath: `/tmp/soguem-fixture/${id}.m4a`,
    ...(second ? {} : { normalizeRetry: { label: "음량 맞춰 다시 전사", help: "작게 잡힌 목소리 구간을 키워 전사부터 다시 합니다." } }),
    summary: {
      markdown: "## 결정 사항\n\n- 컨트롤 높이는 목록 열·세션·도구 막대에서 28, 본문 폼에서 32 로 둔다 ([02:16](#meeting-time:136))\n- 간격은 4px 눈금만 쓴다\n\n## 논의\n\n버튼 토큰과 간격 규칙을 정했다. 카드 안 여백은 16, 구역 사이는 24 다.\n\n## 할 일\n\n- [ ] 홍길동 — 토큰 표를 문서에 옮긴다\n- [ ] 화자 2 — 목록 행의 밀도를 다시 잰다\n",
    },
    transcript: {
      lines, speakers: SPEAKERS.map((speaker) => ({ ...speaker })),
      diarizationNote: "화자 구분은 자동 추정입니다.",
      ...(second ? {} : { coverageNote: "전사가 34% 비었습니다 — 작게 잡힌 구간일 수 있습니다." }),
    },
  };
}
