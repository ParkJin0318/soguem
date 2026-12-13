import { describe, expect, test } from "bun:test";
import { chmodSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { basename, join } from "node:path";
import { AudioGain } from "../audio-gain.ts";
import { CallDetector, suggestedTitle, type CallDetection } from "../call-detector.ts";
import { DIARIZATION_ENVIRONMENT, bundledScriptPath, diarizationSetup } from "../diarization-setup.ts";
import { meetingSetupCommand } from "../environment-setup.ts";
import { WHISPER_MODEL_MARK, transcriptionSetup } from "../native/whisper.ts";
import { resourcesDirectory } from "../resources.ts";
import { MeetingCenter } from "../meeting-center.ts";
import { MeetingDocument } from "../meeting-document.ts";
import { MeetingList, summaryPreview } from "../meeting-list.ts";
import {
  TranscriptMerger, displayName, displaySegments, isSeekable, meetingSchema, newMeeting, parseLegacy, playbackPath,
  recordedAudio, transcriptionHint, type Meeting, type TranscriptSegment,
} from "../meeting.ts";
import type {
  AudioMixing, ConferencingWindow, MeetingRecording, MeetingSummarizing, MeetingSummary, RecordedAudio, Transcribing,
} from "../ports.ts";
import { ProcessError } from "../../../core/data/process-runner.ts";
import { newRecordingPause } from "../recording-pause.ts";
import { MEETING_KIND, type LocalMeetingStore } from "../store.ts";
import { TranscriptCoverage, coverageNote, hasLoss, missingRatio, missingSeconds } from "../transcript-coverage.ts";
import { LocalTranscriptionPipeline, TranscriptRecovery } from "../transcription.ts";
import type { LocalStore } from "../../../core/data/local-store.ts";
import { fromISO, toISO } from "../../../../shared/time.ts";
import {
  CountingTranscriber, FakeAnalyzer, FakeCallSignals, FakeDiarizer, FakeProbe, FakeRecorder,
  FakeTranscriber, GapFillingTranscriber, HintRecordingTranscriber, MeddlingTranscriber, ObservableCallSignals, PassthroughMixer,
  TrackAwareTranscriber, TwoLineTranscriber, absentFileProbe, makeStore, seg, tempDirectory,
} from "./fakes.ts";
import { localDayStamp } from "../../../../shared/time-text.ts";

const at = (epochSeconds: number) => toISO(new Date(epochSeconds * 1000));
const fetchMeeting = (local: LocalStore, id: string) => local.fetch(MEETING_KIND, id, meetingSchema) ?? undefined;
const pipelineOf = (transcriber: Transcribing) => new LocalTranscriptionPipeline({ transcriber, probe: absentFileProbe });

describe("MeetingDocumentTests", () => {
  const sample = (): Meeting => newMeeting({
    title: "위젯 킥오프", startedAt: at(1_786_000_000), endedAt: at(1_786_000_000 + 3_900),
    status: "done",
    segments: [seg(0, 4, "시작하겠습니다", "나"), seg(4, 9, "네 좋습니다", "상대1")],
    speakerNames: { 상대1: "김디자이너" },
    transcript: "옛 사본",
    summary: "## 핵심 내용\n- 위젯 범위 합의",
  });

  test("transcriptUsesCurrentSpeakerNames", () => {
    const text = MeetingDocument.transcriptText(sample());
    expect(text.includes("김디자이너")).toBe(true);
    expect(text.includes("상대1")).toBe(false);
    expect(text.includes("옛 사본")).toBe(false);
  });

  test("markdownCarriesHeaderSummaryAndTranscript", () => {
    const doc = MeetingDocument.markdown(sample());
    expect(doc.startsWith("# 위젯 킥오프")).toBe(true);
    expect(doc.includes("- 길이: 1시간 5분")).toBe(true);
    expect(doc.includes("- 화자: 나, 김디자이너")).toBe(true);
    expect(doc.includes("## 요약")).toBe(true);
    expect(doc.includes("## 전사")).toBe(true);
  });

  test("durationExcludesPausedTime", () => {
    const meeting = sample();
    meeting.pausedSeconds = 600;
    expect(MeetingDocument.durationText(meeting)).toBe("55분");

    meeting.pausedSeconds = 10_000;
    expect(MeetingDocument.durationText(meeting)).toBe("0분");
  });

  test("slugStripsPathUnsafeCharacters", () => {
    const meeting = sample();
    meeting.title = "QA/검수: 2차 (긴급)";
    const slug = MeetingDocument.slug(meeting);
    expect(slug.includes("/")).toBe(false);
    expect(slug.includes(":")).toBe(false);
    expect(slug.startsWith(localDayStamp(fromISO(meeting.startedAt!)))).toBe(true);
  });

  test("fileNameIsNFCEvenWhenTitleIsNFD", () => {
    const meeting = sample();
    meeting.title = "주간 회의".normalize("NFD");
    const name = MeetingDocument.fileName(meeting);
    expect(name).toBe(name.normalize("NFC"));
    expect(name.endsWith("-주간-회의.md".normalize("NFC"))).toBe(true);
  });

  test("slugFallsBackToDateWhenTitleIsAllSymbols", () => {
    const meeting = sample();
    meeting.title = "///";
    expect(MeetingDocument.slug(meeting)).toBe(localDayStamp(fromISO(meeting.startedAt!)));
  });
});

describe("MeetingListTests", () => {
  const meeting = (title: string, date: Date, summary = "", transcript = ""): Meeting =>
    newMeeting({ title, scheduledAt: toISO(date), summary, transcript });
  const daysBefore = (now: Date, days: number) => {
    const date = new Date(now);
    date.setDate(date.getDate() - days);
    return date;
  };

  test("groupsByRecency", () => {
    const now = new Date(1_786_000_000 * 1000);
    const meetings = [
      meeting("오늘 것", now),
      meeting("어제 것", daysBefore(now, 1)),
      meeting("사흘 전", daysBefore(now, 3)),
      meeting("한 달 전", daysBefore(now, 30)),
    ];
    const sections = MeetingList.sections(meetings, now);
    expect(sections.map((section) => section.title)).toEqual(["오늘", "어제", "이번 주", "이전"]);
    expect(sections.map((section) => section.meetings.length)).toEqual([1, 1, 1, 1]);
  });

  test("flattensSectionsIntoRowsWithUniqueIDs", () => {
    const now = new Date(1_786_000_000 * 1000);
    const meetings = [meeting("오늘 것", now), meeting("어제 것", daysBefore(now, 1))];
    const rows = MeetingList.rows(meetings, now);
    const ids = rows.map(MeetingList.rowID);
    expect(ids.length).toBe(new Set(ids).size);
    const titles = rows.map((row) => (row.kind === "header" ? row.title : row.meeting.title));
    expect(titles).toEqual(["오늘", "오늘 것", "어제", "어제 것"]);
  });

  test("searchesSummaryAndTranscript", () => {
    const now = new Date();
    const meetings = [
      meeting("주간 회의", now, "## 핵심\n- QR 스캔 정리"),
      meeting("스펙 리뷰", now, "", "[00:10] 나: 카메라 권한 이야기"),
      meeting("관계 없는 회의", now),
    ];
    expect(MeetingList.filter(meetings, "QR").map((m) => m.title)).toEqual(["주간 회의"]);
    expect(MeetingList.filter(meetings, "카메라").map((m) => m.title)).toEqual(["스펙 리뷰"]);
    expect(MeetingList.filter(meetings, "  ").length).toBe(3);
  });

  test("summaryPreviewStripsMarkers", () => {
    const meeting = newMeeting({ title: "회의" });
    meeting.summary = "## 핵심 내용\n- 위젯 범위 합의 [04:12]";
    expect(summaryPreview(meeting)).toBe("위젯 범위 합의 [04:12]");
    expect(summaryPreview(newMeeting({ title: "회의" }))).toBeUndefined();
  });

  test("timecodesBecomePlayableLinks", () => {
    const linked = MeetingDocument.linkTimecodes("- 범위 합의 [04:12]\n- 권한 [1:02:03]");
    expect(linked.includes("[04:12](meeting-time:252)")).toBe(true);
    expect(linked.includes("[1:02:03](meeting-time:3723)")).toBe(true);
  });

  test("leavesNonTimecodeBracketsAlone", () => {
    const text = "이미 [04:12](meeting-time:252) 이고 [메모] 와 [99] 는 그대로";
    expect(MeetingDocument.linkTimecodes(text)).toBe(text);
  });
});

const makeCenter = (extra: Partial<ConstructorParameters<typeof MeetingCenter>[0]> = {}) => {
  const { local, store } = makeStore();
  const recorder = new FakeRecorder();
  const center = new MeetingCenter({
    store, recorder, transcription: pipelineOf(new FakeTranscriber()),
    analyzer: new FakeAnalyzer(), mixer: new PassthroughMixer(), ...extra,
  });
  return { center, local, store, recorder };
};

const bareCenter = (store: LocalMeetingStore, recorder: MeetingRecording = new FakeRecorder(), mixer: AudioMixing = new PassthroughMixer()) =>
  new MeetingCenter({ store, recorder, mixer });

describe("MeetingDatabaseOnlyTests", () => {
  test("finishedMeetingStaysInDatabaseOnly", async () => {
    const { center, local } = makeCenter();
    await center.startAdhocRecording("위젯 킥오프");
    const done = (await center.stopRecording())!;
    expect(done.status).toBe("done");
    expect(done.summary).not.toBe("");

    await center.renameMeeting(done.id, "위젯 킥오프 (수정)");
    await center.renameSpeaker(done.id, "나", "이영희");

    const stored = local.fetch(MEETING_KIND, done.id, meetingSchema)!;
    expect(stored.title).toBe("위젯 킥오프 (수정)");
    expect(stored.summary).toBe(done.summary);
    expect(Object.keys(stored).filter((key) => key.startsWith("vault"))).toEqual([]);
  });
});

describe("DiarizationSetupTests", () => {
  test("bundlesDiarizationScript", () => {
    const path = bundledScriptPath()!;
    expect(basename(path)).toBe("diarize.py");
    const text = readFileSync(path, "utf8");
    expect(text.includes("MEETING_DIARIZATION_ROOT")).toBe(true);
  });

  test("reportsMissingPiecesByName", () => {
    const root = `/tmp/없는-루트-${crypto.randomUUID()}`;
    const setup = diarizationSetup(root, {});
    expect(setup.isReady).toBe(false);
    expect(setup.scriptPath).toBeUndefined();
    expect(setup.missing.some((piece) => piece.includes("diarize.py"))).toBe(true);
    expect(setup.missing.some((piece) => piece.includes("venv"))).toBe(true);
    expect(setup.summary).toBe("화자 구분 환경이 없어 화자를 나누지 않습니다. 설정의 미팅 카드에서 설치합니다.");
  });

  test("옛 판의 venv(패키지 표식 없음)는 준비되지 않은 것으로 읽고, 설치 스크립트가 같은 표식을 남긴다", () => {
    const root = mkdtempSync(join(tmpdir(), "diarization-"));
    try {
      mkdirSync(join(root, "venv/bin"), { recursive: true });
      writeFileSync(join(root, "venv/bin/python3"), "#!/bin/sh\n");
      chmodSync(join(root, "venv/bin/python3"), 0o755);
      mkdirSync(join(root, "models/sherpa-onnx-pyannote-segmentation-3-0"), { recursive: true });
      writeFileSync(join(root, "models/sherpa-onnx-pyannote-segmentation-3-0/model.onnx"), "");
      writeFileSync(join(root, "models/3dspeaker_speech_eres2net_base_sv_zh-cn_3dspeaker_16k.onnx"), "");
      const stale = diarizationSetup(root);
      expect(stale.isReady).toBe(false);
      expect(stale.missing).toEqual(["화자 구분 패키지(onnxruntime·scipy)"]);

      writeFileSync(join(root, DIARIZATION_ENVIRONMENT), "");
      expect(diarizationSetup(root).isReady).toBe(true);
      const script = readFileSync(join(resourcesDirectory(), "setup-diarization.sh"), "utf8");
      expect(script).toContain(`touch "$ROOT/${DIARIZATION_ENVIRONMENT}"`);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  test("전사 모델은 설치 스크립트가 받아 둔 뒤 남기는 표식으로 읽는다 — 표식이 없어도 환경만 있으면 전사는 돈다", () => {
    const support = mkdtempSync(join(tmpdir(), "transcription-"));
    try {
      const venv = join(support, "transcription/venv");
      mkdirSync(join(venv, "bin"), { recursive: true });
      writeFileSync(join(venv, "bin/python"), "#!/bin/sh\n");
      expect(transcriptionSetup(support).modelReady).toBe(false);
      expect(transcriptionSetup(support).pythonPath).toBe(join(venv, "bin/python"));

      writeFileSync(join(venv, WHISPER_MODEL_MARK), "");
      expect(transcriptionSetup(support).modelReady).toBe(true);
      const script = readFileSync(join(resourcesDirectory(), "setup-transcription.sh"), "utf8");
      expect(script).toContain(`MODEL_MARK="$VENV/${WHISPER_MODEL_MARK}"`);
      expect(script).toContain('whisper_transcribe.py" --prepare');
    } finally {
      rmSync(support, { recursive: true, force: true });
    }
  });

  test("설치 명령은 번들에 든 스크립트를 그 환경이 놓일 폴더로 돌린다", () => {
    const paths = { supportDirectory: "/data", diarization: "/data/diarization" };
    for (const [environment, folder] of [["transcription", "/data"], ["diarization", "/data/diarization"]] as const) {
      const { executable, args } = meetingSetupCommand(environment, paths);
      expect(executable).toBe("/bin/bash");
      expect(args).toEqual([join(resourcesDirectory(), `setup-${environment}.sh`), folder]);
      expect(existsSync(args[0]!)).toBe(true);
      expect(readFileSync(args[0]!, "utf8")).toContain('echo "▸ ');
    }
  });

  test("화면 기록 권한은 녹음 도구에 요청을 맡기고, 도구가 없으면 던진다", () => {
    const paths = { supportDirectory: "/data", diarization: "/data/diarization" };
    const previous = process.env.MEETING_AUDIO_HELPER;
    try {
      process.env.MEETING_AUDIO_HELPER = process.execPath;
      expect(meetingSetupCommand("screenCapture", paths)).toEqual({ executable: process.execPath, args: ["screen-access", "--request"] });
    } finally {
      if (previous === undefined) delete process.env.MEETING_AUDIO_HELPER;
      else process.env.MEETING_AUDIO_HELPER = previous;
    }
  });
});

describe("TranscriptMergerTests", () => {
  test("assignsSpeakerWithLargestOverlap", () => {
    const transcript = [seg(0, 4, "안녕하세요"), seg(4, 9, "네 반갑습니다")];
    const diarization = [seg(0, 4.5, "", "S1"), seg(4.5, 10, "", "S2")];
    const merged = TranscriptMerger.merge(transcript, diarization);
    expect(merged[0]?.speaker).toBe("S1");
    expect(merged[1]?.speaker).toBe("S2");
  });

  test("keepsTranscriptWhenNoDiarization", () => {
    const transcript = [seg(0, 1, "테스트")];
    expect(TranscriptMerger.merge(transcript, [])).toEqual(transcript);
  });

  test("plainTextIncludesTimeAndSpeaker", () => {
    expect(TranscriptMerger.plainText([seg(65, 70, "진행합시다", "S1")])).toBe("[01:05] S1: 진행합시다");
  });
});

describe("AudioMixerTests", () => {
  test.skip("mixesBothTracksIntoNewFile", () => {});
  test.skip("passesThroughWhenOnlyOneFile", () => {});
  test.skip("fallsBackToReadableTrackWhenOtherIsBroken", () => {});
});

class SlowRecorder implements MeetingRecording {
  stopped = 0;
  pausedStates: boolean[] = [];

  constructor(private readonly delays: { start?: number; stop?: number }) {}

  async start(): Promise<void> {
    if (this.delays.start !== undefined) await Bun.sleep(this.delays.start);
  }

  async stop(): Promise<RecordedAudio> {
    if (this.delays.stop !== undefined) await Bun.sleep(this.delays.stop);
    this.stopped += 1;
    return recordedAudio({ systemAudioPath: "/tmp/fake.mov" });
  }

  setPaused(paused: boolean): void {
    this.pausedStates.push(paused);
  }
}

describe("MeetingCenterTests", () => {
  test("renameDuringTranscriptionIsNotClobbered", async () => {
    const box: { center?: MeetingCenter; meetingID?: string } = {};
    const { center, local } = makeCenter({
      transcription: pipelineOf(new MeddlingTranscriber(async () => {
        await box.center?.renameMeeting(box.meetingID ?? "", "스프린트 계획 회의").catch(() => {});
      })),
    });
    box.center = center;

    const meeting = await center.startAdhocRecording("미팅 7월 10일 15:00");
    box.meetingID = meeting.id;
    await center.stopRecording();

    const stored = fetchMeeting(local, meeting.id);
    expect(stored?.title).toBe("스프린트 계획 회의");
    expect(stored?.transcript === "").toBe(false);
    expect(stored?.status).toBe("done");
  });

  test("deleteDuringTranscriptionIsNotResurrected", async () => {
    const box: { center?: MeetingCenter; meetingID?: string } = {};
    const { center, local } = makeCenter({
      transcription: pipelineOf(new MeddlingTranscriber(async () => {
        await box.center?.deleteMeeting(box.meetingID ?? "").catch(() => {});
      })),
    });
    box.center = center;

    const meeting = await center.startAdhocRecording("잘못 시작한 녹음");
    box.meetingID = meeting.id;
    await center.stopRecording();

    expect(fetchMeeting(local, meeting.id)).toBeUndefined();
  });

  test("concurrentStartRecordsOnlyOneMeeting", async () => {
    const { local, store } = makeStore();
    const recorder = new FakeRecorder();
    const center = bareCenter(store, recorder);

    const settled = await Promise.allSettled([center.startAdhocRecording("미팅 A"), center.startAdhocRecording("미팅 B")]);
    const started = settled.filter((result) => result.status === "fulfilled");

    expect(started.length).toBe(1);
    expect(recorder.started.length).toBe(1);
    const stored = local.fetchAll(MEETING_KIND, meetingSchema);
    expect(stored.length).toBe(1);
    expect(stored[0]?.status).toBe("recording");
  });

  test("concurrentFinishStopsRecorderOnce", async () => {
    const { store } = makeStore();
    const recorder = new SlowRecorder({ stop: 20 });
    const center = bareCenter(store, recorder);
    await center.startAdhocRecording("미팅");

    const settled = await Promise.allSettled([center.finishRecording(), center.finishRecording()]);
    const finished = settled.filter((result) => result.status === "fulfilled" && result.value !== undefined);

    expect(finished.length).toBe(1);
    expect(recorder.stopped).toBe(1);
  });

  test("deleteRefusedWhileRecorderIsStopping", async () => {
    const { local, store } = makeStore();
    const center = bareCenter(store, new SlowRecorder({ stop: 30 }));
    const meeting = await center.startAdhocRecording("미팅");

    const finishing = center.finishRecording().catch(() => undefined);
    await Bun.sleep(5);
    await center.deleteMeeting(meeting.id);
    await finishing;

    const stored = fetchMeeting(local, meeting.id);
    expect(stored).toBeDefined();
    expect(stored?.status).toBe("transcribing");
  });

  test("deleteRemovesStaleRecordingRowFromPreviousLaunch", async () => {
    const { local, store } = makeStore();
    const center = bareCenter(store);
    const stale = newMeeting({ title: "크래시 잔재", status: "recording" });
    local.upsert(MEETING_KIND, stale);

    await center.deleteMeeting(stale.id);

    expect(fetchMeeting(local, stale.id)).toBeUndefined();
  });

  test("recoveryFailsInterruptedMeetingsButKeepsFinishedOnes", async () => {
    const { local, store } = makeStore();
    const center = bareCenter(store);
    const interrupted = [
      newMeeting({ title: "녹음 중", status: "recording" }),
      newMeeting({ title: "전사 중", status: "transcribing" }),
      newMeeting({ title: "요약 중", status: "summarizing" }),
    ];
    const kept = [newMeeting({ title: "완료", status: "done" }), newMeeting({ title: "실패", status: "failed" })];
    for (const meeting of [...interrupted, ...kept]) local.upsert(MEETING_KIND, meeting);

    await center.recoverInterruptedMeetings();

    for (const meeting of interrupted) {
      const stored = fetchMeeting(local, meeting.id);
      expect(stored?.status).toBe("failed");
      expect(stored?.failureReason).toBeDefined();
      expect(stored?.title).toBe(meeting.title);
    }
    for (const meeting of kept) {
      expect(fetchMeeting(local, meeting.id)?.status).toBe(meeting.status);
    }
  });

  test("recoveryIsNoOpWhileRecording", async () => {
    const { local, store } = makeStore();
    const center = bareCenter(store);
    const meeting = await center.startAdhocRecording("진행 중 녹음");

    await center.recoverInterruptedMeetings();

    expect(fetchMeeting(local, meeting.id)?.status).toBe("recording");
  });

  test("fullFlowProducesSummaryAndTranscriptOnly", async () => {
    const { center, recorder } = makeCenter();

    await center.startAdhocRecording("위젯 킥오프");
    expect(recorder.started.length).toBe(1);

    const finished = await center.stopRecording();
    expect(finished?.status).toBe("done");
    expect(finished?.transcript.includes("위젯 개선 건")).toBe(true);
    expect(finished?.summary).toBe("## 핵심 내용\n- 위젯 개선 논의");
    expect(finished?.mixedAudioPath).toBeDefined();
  });

  test("finishRecordingShowsTranscribingBeforeProcessing", async () => {
    const { center, local, recorder } = makeCenter();
    await center.startAdhocRecording("미팅");

    const finished = (await center.finishRecording())!;

    expect(recorder.stopped).toBe(1);
    expect(center.isRecording).toBe(false);
    expect(fetchMeeting(local, finished.meeting.id)?.status).toBe("transcribing");

    const done = await center.processRecording(finished);
    expect(done?.status).toBe("done");
  });

  test("reprocessRunsTranscriptionAgainOnFailedMeeting", async () => {
    const { center, local } = makeCenter();
    const mic = join(tempDirectory("reprocess"), "mic.caf");
    writeFileSync(mic, "audio");
    const meeting = newMeeting({ title: "실패 미팅", status: "failed", micAudioPath: mic, failureReason: "전사 실패: 깨진 JSON" });
    local.upsert(MEETING_KIND, meeting);

    const prepared = (await center.prepareReprocess(meeting.id))!;
    const mid = fetchMeeting(local, meeting.id);
    expect(mid?.status).toBe("transcribing");
    expect(mid?.failureReason).toBeUndefined();

    expect(await center.prepareReprocess(meeting.id)).toBeUndefined();

    const done = await center.processRecording(prepared);
    expect(done?.status).toBe("done");
    expect(done?.transcript.includes("위젯 개선 건")).toBe(true);
  });

  test("전사부터 다시 하면 번호 라벨의 이름은 버리고 「나」의 이름은 남긴다 — 번호가 새로 매겨진다", async () => {
    const { center, local } = makeCenter();
    const mic = join(tempDirectory("reprocess-names"), "mic.caf");
    writeFileSync(mic, "audio");
    const meeting = newMeeting({
      title: "주간 회의", status: "done", micAudioPath: mic, summary: "요약",
      segments: [seg(0, 3, "안녕하세요", "나"), seg(3, 6, "네", "화자2")],
      speakerNames: { 나: "홍길동", 화자2: "김OO", 상대1: "이OO" },
    });
    local.upsert(MEETING_KIND, meeting);

    const prepared = (await center.prepareReprocess(meeting.id, false))!;
    const done = (await center.processRecording(prepared))!;

    expect(done.speakerNames).toEqual({ 나: "홍길동" });
    expect(done.transcript.includes("김OO")).toBe(false);
  });

  test("reprocessRefusedWhenAudioFilesAreGone", async () => {
    const { center, local } = makeCenter();
    const meeting = newMeeting({
      title: "파일 없는 실패", status: "failed",
      micAudioPath: `/tmp/없음-${crypto.randomUUID()}.caf`, failureReason: "전사 실패",
    });
    local.upsert(MEETING_KIND, meeting);

    const prepared = await center.prepareReprocess(meeting.id);

    expect(prepared).toBeUndefined();
    const stored = fetchMeeting(local, meeting.id);
    expect(stored?.status).toBe("failed");
    expect(stored?.failureReason).toBe("전사 실패");
  });

  test("reprocessRefusedUnlessFailed", async () => {
    const { center } = makeCenter();
    await center.startAdhocRecording("정상 미팅");
    const done = (await center.stopRecording())!;

    expect(await center.prepareReprocess(done.id)).toBeUndefined();
  });

  test("recorderStartFailureMarksMeetingFailed", async () => {
    class FailingRecorder implements MeetingRecording {
      async start(): Promise<void> {
        throw new Error("Denied");
      }
      async stop(): Promise<RecordedAudio> {
        return recordedAudio({});
      }
    }
    const { local, store } = makeStore();
    const center = bareCenter(store, new FailingRecorder());

    await expect(center.startAdhocRecording("권한 없음")).rejects.toThrow();
    const meetings = local.fetchAll(MEETING_KIND, meetingSchema);
    expect(meetings.length).toBe(1);
    expect(meetings[0]?.status).toBe("failed");
    expect(meetings[0]?.failureReason?.includes("녹음 시작 실패")).toBe(true);
    expect(center.isRecording).toBe(false);
  });

  test("deleteMeetingRemovesAudioFiles", async () => {
    const { center, local } = makeCenter();
    const dir = tempDirectory("meeting-delete");
    const system = join(dir, "m-system.mov");
    const mic = join(dir, "m-mic.caf");
    const mixed = join(dir, "m-system.mixed.m4a");
    for (const path of [system, mic, mixed]) writeFileSync(path, "녹음");
    const meeting = newMeeting({ title: "정리 대상", systemAudioPath: system, micAudioPath: mic, mixedAudioPath: mixed });
    local.upsert(MEETING_KIND, meeting);

    await center.deleteMeeting(meeting.id);

    expect(local.fetchAll(MEETING_KIND, meetingSchema)).toEqual([]);
    for (const path of [system, mic, mixed]) expect(existsSync(path)).toBe(false);
  });

  test("renameMeetingUpdatesTitleAndRejectsEmpty", async () => {
    const { center, local } = makeCenter();
    const meeting = newMeeting({ title: "미팅 7월 10일 14:30" });
    local.upsert(MEETING_KIND, meeting);

    await center.renameMeeting(meeting.id, "  위젯 킥오프  ");
    expect(fetchMeeting(local, meeting.id)?.title).toBe("위젯 킥오프");

    await center.renameMeeting(meeting.id, "   ");
    expect(fetchMeeting(local, meeting.id)?.title).toBe("위젯 킥오프");
  });

  test("mixedAudioPathPersistsWithoutTranscription", async () => {
    const mixedPath = "/tmp/mixed-fixed.m4a";
    const fixedMixer: AudioMixing = { mixForTranscription: async () => mixedPath };
    const { store } = makeStore();
    const center = bareCenter(store, new FakeRecorder(), fixedMixer);

    await center.startAdhocRecording("전사 없음");
    const finished = await center.stopRecording();

    expect(finished?.status).toBe("done");
    expect(finished?.mixedAudioPath).toBe(mixedPath);
    expect(finished?.transcript).toBe("");
  });

  test("summaryFailureMarksMeetingFailedAndKeepsTranscript", async () => {
    const failingAnalyzer: MeetingSummarizing = { summarize: async () => { throw new Error("Down"); } };
    const { center } = makeCenter({ analyzer: failingAnalyzer });

    await center.startAdhocRecording("요약이 죽은 미팅");
    const finished = await center.stopRecording();

    expect(finished?.status).toBe("failed");
    expect(finished?.failureReason?.includes("요약 실패")).toBe(true);
    expect(finished?.transcript.includes("위젯 개선 건")).toBe(true);
  });

  test("emptySummaryIsFailureNotSilentDone", async () => {
    const blankAnalyzer: MeetingSummarizing = {
      summarize: async (): Promise<MeetingSummary> => ({ summary: "   \n  " }),
    };
    const { center } = makeCenter({ analyzer: blankAnalyzer });

    await center.startAdhocRecording("빈 요약");
    const finished = await center.stopRecording();

    expect(finished?.status).toBe("failed");
    expect(finished?.failureReason?.includes("비어 있")).toBe(true);
  });

  const audioPair = (prefix: string) => {
    const dir = tempDirectory(prefix);
    const mic = join(dir, "mic.caf");
    const mixed = join(dir, "mixed.m4a");
    for (const path of [mic, mixed]) writeFileSync(path, "녹음");
    return { mic, mixed };
  };

  test("reprocessAfterSummaryFailureSkipsTranscription", async () => {
    const transcriber = new CountingTranscriber("다시 전사됨");
    const { center, local } = makeCenter({ transcription: pipelineOf(transcriber) });
    const { mic, mixed } = audioPair("summary-retry");
    const meeting = newMeeting({
      title: "요약만 실패", status: "failed", micAudioPath: mic, mixedAudioPath: mixed,
      segments: [seg(0, 4, "이미 전사된 내용")],
      transcript: "[00:00] 이미 전사된 내용",
      failureReason: "요약 실패: 세션이 죽었습니다.",
    });
    local.upsert(MEETING_KIND, meeting);

    const prepared = (await center.prepareReprocess(meeting.id))!;
    const done = await center.processRecording(prepared);

    expect(transcriber.calls).toBe(0);
    expect(done?.status).toBe("done");
    expect(done?.transcript.includes("이미 전사된 내용")).toBe(true);
    expect(done?.summary === "").toBe(false);
  });

  test("reprocessAfterTranscriptionFailureRunsTranscriptionAgain", async () => {
    const transcriber = new CountingTranscriber("더 좋은 모델로 다시 전사");
    const { center, local } = makeCenter({ transcription: pipelineOf(transcriber) });
    const { mic, mixed } = audioPair("retranscribe");
    const meeting = newMeeting({
      title: "전사가 나빴던 미팅", status: "failed", micAudioPath: mic, mixedAudioPath: mixed,
      segments: [seg(0, 4, "옛 모델의 엉망 전사")],
      transcript: "[00:00] 옛 모델의 엉망 전사",
      failureReason: "전사 실패: 깨진 JSON",
    });
    local.upsert(MEETING_KIND, meeting);

    const prepared = (await center.prepareReprocess(meeting.id))!;
    const done = await center.processRecording(prepared);

    expect(transcriber.calls).toBe(1);
    expect(done?.transcript.includes("다시 전사")).toBe(true);
  });

  test("doneMeetingCanBeForcedToTranscribeAgain", async () => {
    const makeDoneMeeting = (local: LocalStore): Meeting => {
      const { mic, mixed } = audioPair("force-retranscribe");
      const meeting = newMeeting({
        title: "58%만 전사된 미팅", status: "done", micAudioPath: mic, mixedAudioPath: mixed,
        segments: [seg(0, 4, "구멍 뚫린 옛 전사")],
        transcript: "[00:00] 구멍 뚫린 옛 전사", summary: "옛 요약",
      });
      local.upsert(MEETING_KIND, meeting);
      return meeting;
    };
    const centerOf = (store: LocalMeetingStore, transcriber: Transcribing) => new MeetingCenter({
      store, recorder: new FakeRecorder(), transcription: pipelineOf(transcriber),
      analyzer: new FakeAnalyzer(), mixer: new PassthroughMixer(),
    });

    const first = makeStore();
    const transcriber = new CountingTranscriber("2패스까지 붙은 새 전사");
    const meeting = makeDoneMeeting(first.local);
    const prepared = (await centerOf(first.store, transcriber).prepareReprocess(meeting.id, false))!;
    expect(prepared.meeting.status).toBe("transcribing");
    const done = await centerOf(first.store, transcriber).processRecording(prepared);
    expect(transcriber.calls).toBe(1);
    expect(done?.transcript.includes("새 전사")).toBe(true);

    const second = makeStore();
    const transcriber2 = new CountingTranscriber("2패스까지 붙은 새 전사");
    const meeting2 = makeDoneMeeting(second.local);
    const prepared2 = (await centerOf(second.store, transcriber2).prepareReprocess(meeting2.id))!;
    expect(prepared2.meeting.status).toBe("summarizing");
    await centerOf(second.store, transcriber2).processRecording(prepared2);
    expect(transcriber2.calls).toBe(0);
  });

  test("playbackURLFallbackChain", () => {
    const meeting = newMeeting({
      title: "재생", systemAudioPath: "/rec/a-system.mov", micAudioPath: "/rec/a-mic.caf",
      mixedAudioPath: "/rec/a-system.mixed.m4a",
    });
    expect(playbackPath(meeting, () => true)).toBe("/rec/a-system.mixed.m4a");
    delete meeting.mixedAudioPath;
    expect(playbackPath(meeting, (path) => path === "/rec/a-system.mixed.m4a")).toBe("/rec/a-system.mixed.m4a");
    expect(playbackPath(meeting, (path) => path === "/rec/a-mic.caf")).toBe("/rec/a-mic.caf");
    expect(playbackPath(meeting, (path) => path === "/rec/a-system.mov")).toBe("/rec/a-system.mov");
    expect(playbackPath(meeting, () => false)).toBeUndefined();
  });

  test("deleteMeetingRefusesActiveRecording", async () => {
    const { center, local } = makeCenter();
    const meeting = await center.startAdhocRecording("녹음 중");

    await center.deleteMeeting(meeting.id);

    expect(fetchMeeting(local, meeting.id)).toBeDefined();
    await center.stopRecording();
  });

  test("pauseOutsideRecordingIsIgnored", async () => {
    const { center, recorder } = makeCenter();

    center.pauseRecording();
    center.resumeRecording();

    expect(recorder.pausedStates).toEqual([]);
    expect(center.isPaused).toBe(false);
  });

  test("pauseAndResumeReachRecorderOnce", async () => {
    const { center, recorder } = makeCenter();
    await center.startAdhocRecording("쉬는 시간");

    center.pauseRecording();
    center.pauseRecording();
    expect(center.isPaused).toBe(true);
    expect(center.isRecording).toBe(true);

    center.resumeRecording();
    center.resumeRecording();
    expect(center.isPaused).toBe(false);
    expect(recorder.pausedStates).toEqual([true, false]);
    await center.stopRecording();
  });

  test("finishingWhilePausedRecordsPausedSeconds", async () => {
    const { center, local, recorder } = makeCenter();
    const meeting = await center.startAdhocRecording("쉬는 시간");
    const base = new Date();
    const after = (seconds: number) => new Date(base.getTime() + seconds * 1000);

    center.pauseRecording(after(60));
    center.resumeRecording(after(90));
    center.pauseRecording(after(120));
    const end = after(180);
    const finished = (await center.finishRecording(end))!;

    expect(recorder.stopped).toBe(1);
    expect(finished.meeting.endedAt).toBe(toISO(end));
    expect(finished.meeting.pausedSeconds).toBe(90);
    expect(center.isPaused).toBe(false);
    expect(center.recordingPause).toEqual(newRecordingPause());

    const stored = fetchMeeting(local, meeting.id)!;
    expect(stored.pausedSeconds).toBe(90);
    expect(stored.status).toBe("transcribing");
  });

  test("pauseDuringFinishIsIgnored", async () => {
    const { store } = makeStore();
    const recorder = new SlowRecorder({ stop: 30 });
    const center = bareCenter(store, recorder);
    await center.startAdhocRecording("미팅");

    const finishing = center.finishRecording().catch(() => undefined);
    await Bun.sleep(5);
    center.pauseRecording();
    const finished = await finishing;

    expect(finished).toBeDefined();
    expect(recorder.pausedStates).toEqual([]);
    expect(center.isPaused).toBe(false);
  });

  test("deleteMeetingRefusedWhilePaused", async () => {
    const { center, local } = makeCenter();
    const meeting = await center.startAdhocRecording("쉬는 중");
    center.pauseRecording();

    await center.deleteMeeting(meeting.id);

    expect(fetchMeeting(local, meeting.id)).toBeDefined();
    await center.stopRecording();
  });

  test("pauseBeforeRecorderStartsStaysPaused", async () => {
    const { store } = makeStore();
    const recorder = new SlowRecorder({ start: 30 });
    const center = bareCenter(store, recorder);

    const starting = center.startAdhocRecording("미팅").catch(() => undefined);
    await Bun.sleep(5);
    center.pauseRecording();
    await starting;

    expect(center.isRecording).toBe(true);
    expect(center.isPaused).toBe(true);
    expect(recorder.pausedStates).toEqual([true]);
    await center.stopRecording();
  });

  test("failedStartClearsPauseLedger", async () => {
    class FailingRecorder implements MeetingRecording {
      async start(): Promise<void> {
        await Bun.sleep(30);
        throw new Error("Denied");
      }
      async stop(): Promise<RecordedAudio> {
        throw new Error("unused");
      }
    }
    const { store } = makeStore();
    const center = bareCenter(store, new FailingRecorder());

    const starting = center.startAdhocRecording("미팅").catch(() => undefined);
    await Bun.sleep(5);
    center.pauseRecording();
    await starting;

    expect(center.isRecording).toBe(false);
    expect(center.isPaused).toBe(false);
  });

  test("transcriptionFailureMarksMeetingFailed", async () => {
    const failingTranscriber: Transcribing = {
      transcribe: async () => { throw ProcessError.launchFailed("whisper 미설치"); },
    };
    const { center } = makeCenter({ transcription: pipelineOf(failingTranscriber), analyzer: undefined });

    await center.startAdhocRecording("미팅");
    const finished = await center.stopRecording();
    expect(finished?.status).toBe("failed");
    expect(finished?.failureReason?.includes("전사 실패")).toBe(true);
  });
});

describe("AudioGainTests", () => {
  const speech = (level: number, noise: number, seconds = 4): Float32Array => {
    const samples = new Float32Array(Math.trunc(16_000 * seconds));
    for (let index = 0; index < samples.length; index += 1) {
      const loud = Math.trunc(index / 1600) % 4 === 0;
      const amplitude = loud ? level : noise;
      samples[index] = index % 2 === 0 ? amplitude : -amplitude;
    }
    return samples;
  };
  const concat = (left: Float32Array, right: Float32Array): Float32Array => {
    const joined = new Float32Array(left.length + right.length);
    joined.set(left);
    joined.set(right, left.length);
    return joined;
  };
  const withinUnit = (samples: Float32Array) => samples.every((sample) => sample >= -1 && sample <= 1);

  test("windowedGainLiftsTheQuietHalfThatOneScalarCannot", () => {
    const loud = speech(0.30, 0.03, 60);
    const faint = speech(0.006, 0.0006, 60);

    const single = concat(loud, faint);
    AudioGain.normalize(single);
    const windowed = concat(loud, faint);
    AudioGain.normalizeWindowed(windowed);

    const quietStart = loud.length + 16_000 * 10;
    const singleQuiet = AudioGain.measure(single.subarray(quietStart)).speech;
    const windowedQuiet = AudioGain.measure(windowed.subarray(quietStart)).speech;

    expect(windowedQuiet > singleQuiet * 3).toBe(true);
    expect(windowedQuiet > 0.04).toBe(true);
  });

  test("windowedGainNeverClips", () => {
    const samples = speech(0.02, 0.002, 90);
    AudioGain.normalizeWindowed(samples);
    expect(withinUnit(samples)).toBe(true);
  });

  test("windowedGainRampsBetweenWindows", () => {
    const samples = concat(speech(0.30, 0.03, 30), speech(0.006, 0.0006, 30));
    AudioGain.normalizeWindowed(samples, 16_000, 30);

    const before = AudioGain.measure(samples.subarray(16_000 * 29, 16_000 * 30)).speech;
    const after = AudioGain.measure(samples.subarray(16_000 * 30, 16_000 * 31)).speech;
    expect(before > 0 && after > 0).toBe(true);
    expect(after / before < 20).toBe(true);
  });

  test("windowedGainFallsBackForShortAudio", () => {
    const windowed = speech(0.02, 0.002, 4);
    const single = windowed.slice();
    AudioGain.normalizeWindowed(windowed);
    AudioGain.normalize(single);
    expect(windowed).toEqual(single);
  });

  test("measureSeparatesSpeechFromNoiseFloor", () => {
    const level = AudioGain.measure(speech(0.02, 0.002));
    expect(Math.abs(level.speech - 0.02) < 0.002).toBe(true);
    expect(Math.abs(level.noise - 0.002) < 0.0005).toBe(true);
    expect(level.peak > 0.015).toBe(true);
  });

  test("speechIsDetectedAtAnyDistance", () => {
    for (const attenuation of [1, 0.25, 0.1, 0.03]) {
      const samples = speech(0.02 * attenuation, 0.002 * attenuation);
      expect(AudioGain.hasSpeech(AudioGain.measure(samples))).toBe(true);
    }
  });

  test("continuousSpeechOverAHighFloorIsStillAmplified", () => {
    const samples = speech(0.02, 0.009, 90);
    expect(AudioGain.hasSpeech(AudioGain.measure(samples))).toBe(true);
    AudioGain.normalizeWindowed(samples);
    expect(AudioGain.measure(samples).speech > 0.05).toBe(true);
    expect(withinUnit(samples)).toBe(true);
  });

  test("steadyNoiseWithoutSpeechIsStillRejected", () => {
    const hiss = Float32Array.from({ length: 16_000 * 4 }, () => Math.random() * 0.04 - 0.02);
    expect(AudioGain.hasSpeech(AudioGain.measure(hiss))).toBe(false);
  });

  test("silenceIsRejected", () => {
    expect(AudioGain.hasSpeech(AudioGain.measure(speech(0.004, 0.003)))).toBe(false);
    expect(AudioGain.hasSpeech(AudioGain.measure(new Float32Array(16_000)))).toBe(false);
  });

  test("gainLiftsQuietSpeechWithoutClipping", () => {
    const samples = speech(0.01, 0.001);
    const gain = AudioGain.factor(AudioGain.measure(samples));
    expect(gain > 3).toBe(true);
    const louder = AudioGain.amplified(samples, gain);
    expect(louder.every((sample) => Math.abs(sample) <= 1)).toBe(true);
    expect(AudioGain.measure(louder).speech > 0.05).toBe(true);
  });

  test("loudEnoughAudioIsLeftAlone", () => {
    const samples = speech(0.3, 0.02);
    expect(AudioGain.factor(AudioGain.measure(samples))).toBe(1);
    expect(AudioGain.normalized(samples)).toEqual(samples);
    const inPlace = samples.slice();
    AudioGain.normalize(inPlace);
    expect<Float32Array>(inPlace).toEqual(samples);
  });

  test("inPlaceNormalizeMatchesTheCopyingOne", () => {
    const samples = speech(0.01, 0.001);
    const inPlace = samples.slice();
    AudioGain.normalize(inPlace);
    expect<Float32Array>(inPlace).toEqual(AudioGain.normalized(samples));
  });

  test("noiseIsNotAmplified", () => {
    expect(AudioGain.factor(AudioGain.measure(speech(0.004, 0.003)))).toBe(1);
  });
});

describe("TranscriptionHintTests", () => {
  const meeting = (title: string, names: Record<string, string> = {}): Meeting => newMeeting({ title, speakerNames: names });

  test("hintCarriesTitleAndNamedSpeakers", () => {
    expect(transcriptionHint(meeting("팀 주간회의", { 상대1: "이영희", 나: "홍길동" }))).toBe("팀 주간회의. 참석자: 이영희, 홍길동");
  });

  test("hintSkipsAutoLabelsAndBlankNames", () => {
    expect(transcriptionHint(meeting("스펙 리뷰", { 상대1: "  " }))).toBe("스펙 리뷰");
    expect(transcriptionHint(meeting("   "))).toBe("");
  });

  test("pipelineMergesGlossaryWithMeetingHint", async () => {
    const transcriber = new HintRecordingTranscriber();
    const pipeline = new LocalTranscriptionPipeline({ transcriber, probe: new FakeProbe(false), glossary: "온프레미스, QR 스캔" });
    await pipeline.run({ mixed: "/tmp/m.m4a", hint: "팀 주간회의. 참석자: 이영희" });
    expect(transcriber.hints).toEqual(["팀 주간회의. 참석자: 이영희. 용어: 온프레미스, QR 스캔"]);
  });

  test("pipelinePassesNoHintWhenNothingToSay", async () => {
    const transcriber = new HintRecordingTranscriber();
    const pipeline = new LocalTranscriptionPipeline({ transcriber, probe: new FakeProbe(false) });
    await pipeline.run({ mixed: "/tmp/m.m4a", hint: "" });
    expect(transcriber.hints).toEqual([undefined]);
  });

  test("bothTracksGetTheSameHint", async () => {
    const transcriber = new HintRecordingTranscriber();
    const pipeline = new LocalTranscriptionPipeline({ transcriber, probe: new FakeProbe(true) });
    await pipeline.run({ mixed: "/tmp/m.mixed.m4a", system: "/tmp/m-system.mov", mic: "/tmp/m-mic.caf", hint: "팀 주간회의" });
    expect(transcriber.hints).toEqual(["팀 주간회의", "팀 주간회의"]);
  });
});

const tracks = { mixed: "/tmp/m.mixed.m4a", system: "/tmp/m-system.mov", mic: "/tmp/m-mic.caf" };

describe("SpeakerAttributionTests", () => {
  const speakers = (segments: TranscriptSegment[]) => segments.map((segment) => segment.speaker);

  test("onlineCallLabelsMicAsMeAndSystemAsOthers", async () => {
    const pipeline = new LocalTranscriptionPipeline({
      transcriber: new TrackAwareTranscriber({
        "m-mic.caf": [seg(0, 4, "이번 스펙 정리했습니다")],
        "m-system.mov": [seg(5, 9, "네 확인했습니다"), seg(10, 14, "그럼 다음 주에 뵙겠습니다")],
      }),
      diarizer: new FakeDiarizer({ "m-system.mov": [seg(4.5, 9.5, "", "S1"), seg(9.5, 15, "", "S2")] }),
      probe: new FakeProbe(true),
    });

    const result = await pipeline.run(tracks);

    expect(speakers(result.segments)).toEqual(["나", "상대1", "상대2"]);
    expect(result.segments[0]?.text).toBe("이번 스펙 정리했습니다");
    expect(result.diarizationNote).toBeUndefined();
  });

  test("micSegmentsShiftByStartOffset", async () => {
    const pipeline = new LocalTranscriptionPipeline({
      transcriber: new TrackAwareTranscriber({
        "m-mic.caf": [seg(0, 3, "제가 먼저 말합니다")],
        "m-system.mov": [seg(1, 4, "상대가 이어 말합니다")],
      }),
      probe: new FakeProbe(true),
    });

    const shifted = await pipeline.run({ ...tracks, micStartOffset: 2.5 });

    const mine = shifted.segments.find((segment) => segment.speaker === "나")!;
    expect(mine.start).toBe(2.5);
    expect(mine.end).toBe(5.5);
    expect(speakers(shifted.segments)).toEqual(["상대", "나"]);
  });

  test("offlineMeetingNumbersSpeakersWithoutClaimingMe", async () => {
    const pipeline = new LocalTranscriptionPipeline({
      transcriber: new TwoLineTranscriber(),
      diarizer: new FakeDiarizer({ "m-mic.caf": [seg(0, 4.5, "", "S1"), seg(4.5, 9.5, "", "S2"), seg(9.5, 15, "", "S1")] }),
      probe: new FakeProbe(false),
    });

    const result = await pipeline.run(tracks);

    expect(speakers(result.segments)).toEqual(["화자1", "화자2", "화자1"]);
    expect(result.segments.every((segment) => segment.speaker !== "나")).toBe(true);
  });

  test("diarizationFailureIsReportedNotSwallowed", async () => {
    const pipeline = new LocalTranscriptionPipeline({
      transcriber: new TwoLineTranscriber(),
      diarizer: new FakeDiarizer({}, ProcessError.launchFailed("python3 없음")),
      probe: new FakeProbe(false),
    });

    const result = await pipeline.run(tracks);

    expect(result.segments.every((segment) => segment.speaker === undefined)).toBe(true);
    expect(result.diarizationNote?.includes("실패")).toBe(true);
  });

  test("missingDiarizerIsReported", async () => {
    const pipeline = new LocalTranscriptionPipeline({ transcriber: new TwoLineTranscriber(), probe: new FakeProbe(false) });

    const result = await pipeline.run(tracks);

    expect(result.diarizationNote?.includes("설정되지 않아")).toBe(true);
  });

  test("onlineCallSplitsMeAndOtherWithoutDiarizer", async () => {
    const pipeline = new LocalTranscriptionPipeline({
      transcriber: new TrackAwareTranscriber({
        "m-mic.caf": [seg(0, 4, "이번 스펙 정리했습니다")],
        "m-system.mov": [seg(5, 9, "네 확인했습니다"), seg(10, 14, "그럼 다음 주에 뵙겠습니다")],
      }),
      probe: new FakeProbe(true),
    });

    const result = await pipeline.run(tracks);

    expect(speakers(result.segments)).toEqual(["나", "상대", "상대"]);
    expect(result.diarizationNote?.includes("한 사람으로 묶었")).toBe(true);
  });
});

describe("TranscriptRecoveryTests", () => {
  test("dropsSegmentsOverlappingWhatPassOneAlreadyHas", () => {
    const existing = [seg(0, 10, "이미 있는 말")];
    const recovered = [seg(8, 12, "가장자리에 걸린 중복"), seg(20, 25, "진짜 되찾은 말")];
    const kept = TranscriptRecovery.accept(recovered, existing, [{ start: 10, end: 30 }]);

    expect(kept.map((segment) => segment.text)).toEqual(["진짜 되찾은 말"]);
  });

  test("dropsALoopedClipButKeepsTheOthers", () => {
    const looped = Array.from({ length: 6 }, (_, index) => seg(10 + index, 11 + index, "스프레드 시트에 링크 남겨놨어요"));
    const sane = [seg(40, 45, "멀쩡한 문장")];
    const kept = TranscriptRecovery.accept([...looped, ...sane], [], [{ start: 10, end: 20 }, { start: 35, end: 50 }]);

    expect(kept.map((segment) => segment.text)).toEqual(["멀쩡한 문장"]);
  });

  test("doesNotCallThreeShortAcknowledgementsALoop", () => {
    const short = Array.from({ length: 3 }, (_, index) => seg(10 + index, 11 + index, "네."));
    expect(TranscriptRecovery.isLoop(short)).toBe(false);
  });
});

describe("TranscriptRecoveryPipelineTests", () => {
  test("secondPassFillsWhatTheFirstPassLeftEmpty", async () => {
    const pipeline = new LocalTranscriptionPipeline({ transcriber: new GapFillingTranscriber(), probe: new FakeProbe(false, 120) });
    const result = await pipeline.run({ mixed: "/tmp/m.m4a" });

    expect(result.segments.length).toBe(2);
    expect(result.segments.at(-1)?.text).toBe("되찾은 문장 0");
    expect(result.coverage && hasLoss(result.coverage)).toBe(false);
    expect((result.coverage?.recoveredSeconds ?? 0) > 100).toBe(true);
    expect(result.diarizationNote?.includes("재전사로 채웠습니다")).toBe(true);
  });

  test("loopedSecondPassChangesNothing", async () => {
    const pipeline = new LocalTranscriptionPipeline({ transcriber: new GapFillingTranscriber(8, true), probe: new FakeProbe(false, 120) });
    const result = await pipeline.run({ mixed: "/tmp/m.m4a" });

    expect(result.segments.map((segment) => segment.text)).toEqual(["1패스가 받아쓴 앞머리"]);
    expect(result.coverage?.recoveredSeconds).toBe(0);
    expect(result.coverage?.gaps).toEqual([{ start: 10, end: 120 }]);
  });

  test("transcriberWithoutClipSupportKeepsPassOne", async () => {
    const pipeline = new LocalTranscriptionPipeline({ transcriber: new FakeTranscriber(), probe: new FakeProbe(false, 120) });
    const result = await pipeline.run({ mixed: "/tmp/m.m4a" });

    expect(result.segments.length).toBe(2);
    expect(result.coverage?.gaps).toEqual([{ start: 10, end: 120 }]);
    expect(result.coverage?.recoveredSeconds).toBe(0);
  });

  test("recoveredSegmentsGetTheSameSpeakerLabels", async () => {
    const pipeline = new LocalTranscriptionPipeline({
      transcriber: new GapFillingTranscriber(),
      diarizer: new FakeDiarizer({ "m.m4a": [seg(0, 10, "", "S1"), seg(10, 120, "", "S2")] }),
      probe: new FakeProbe(false, 120),
    });
    const result = await pipeline.run({ mixed: "/tmp/m.m4a" });

    expect(result.segments.at(-1)?.speaker).toBe("화자2");
  });
});

describe("TranscriptGapRenderingTests", () => {
  const segments = [seg(0, 10, "앞머리", "화자1"), seg(120, 130, "한참 뒤", "화자2")];

  test("storedTranscriptKeepsItsShape", () => {
    const text = TranscriptMerger.plainText(segments);

    expect(text).toBe("[00:00] 화자1: 앞머리\n[02:00] 화자2: 한참 뒤");
    expect(parseLegacy(text).length).toBe(2);
  });

  test("promptCopyShowsTheHoles", () => {
    const text = TranscriptMerger.plainText(segments, {}, [{ start: 10, end: 120 }]);

    expect(text).toBe("[00:00] 화자1: 앞머리\n[00:10] ⟨전사 없음 · 110초⟩\n[02:00] 화자2: 한참 뒤");
  });

  test("keepsMinuteSecondsPastAnHour", () => {
    expect(TranscriptMerger.plainText([seg(3776, 3780, "막바지")]).startsWith("[62:56]")).toBe(true);
  });
});

describe("TranscriptCoverageTests", () => {
  test("countsGapsAtHeadMiddleAndTail", () => {
    const segments = [seg(60, 90, "여기서 시작합니다"), seg(150, 180, "다시 이어집니다")];
    const coverage = TranscriptCoverage.measure(segments, 240)!;

    expect(coverage.gaps).toEqual([{ start: 0, end: 60 }, { start: 90, end: 150 }, { start: 180, end: 240 }]);
    expect(missingSeconds(coverage)).toBe(180);
    expect(coverageNote(coverage)?.includes("3곳")).toBe(true);
  });

  test("ignoresShortPauses", () => {
    const segments = [seg(0, 10, "한 마디"), seg(18, 30, "숨 쉬고 다음 마디")];
    const coverage = TranscriptCoverage.measure(segments, 35)!;

    expect(hasLoss(coverage)).toBe(false);
    expect(coverageNote(coverage)).toBeUndefined();
  });

  test("handlesOverlappingAndUnsortedSegments", () => {
    const segments = [seg(0, 30, "길게 말합니다", "나"), seg(5, 12, "네", "상대1")];
    const coverage = TranscriptCoverage.measure([...segments].reverse(), 35);

    expect(coverage?.gaps).toEqual([]);
  });

  test("skipsMeasurementWithoutDuration", () => {
    expect(TranscriptCoverage.measure([seg(0, 5, "짧게")], 0)).toBeUndefined();
  });

  test("pipelineMeasuresAfterTranscription", async () => {
    const pipeline = new LocalTranscriptionPipeline({ transcriber: new FakeTranscriber(), probe: new FakeProbe(false, 120) });
    const result = await pipeline.run({ mixed: "/tmp/m.m4a" });

    expect(result.coverage?.gaps).toEqual([{ start: 10, end: 120 }]);
    expect((result.coverage ? missingRatio(result.coverage) : 0) > 0.9).toBe(true);
  });

  test("pipelineLeavesCoverageEmptyWhenDurationUnknown", async () => {
    const pipeline = new LocalTranscriptionPipeline({ transcriber: new FakeTranscriber(), probe: new FakeProbe(false) });
    const result = await pipeline.run({ mixed: "/tmp/m.m4a" });

    expect(result.coverage).toBeUndefined();
  });

  test("documentListsMissingRanges", () => {
    const meeting = newMeeting({
      title: "위클리", status: "done",
      segments: [seg(0, 10, "시작")],
      coverage: { duration: 120, gaps: [{ start: 10, end: 120 }], recoveredSeconds: 0 },
      summary: "## 핵심 내용",
    });
    const markdown = MeetingDocument.markdown(meeting);

    expect(markdown.includes("전사 누락:")).toBe(true);
    expect(markdown.includes("00:10 ~ 02:00")).toBe(true);
  });
});

describe("MeetingMigrationTests", () => {
  test("legacyRowWithoutNewKeysStillDecodes", () => {
    const json = `{"id":"m1","title":"7월 킥오프","scheduledAt":"2025-05-27T00:53:20Z","status":"done",
      "transcript":"[00:03] S1: 시작합시다","summary":"## 핵심 내용","micAudioPath":"/tmp/a.caf"}`;
    const meeting = meetingSchema.parse(JSON.parse(json));

    expect(meeting.title).toBe("7월 킥오프");
    expect(meeting.segments).toEqual([]);
    expect(meeting.speakerNames).toEqual({});
    expect(meeting.diarizationNote).toBeUndefined();
    expect(meeting.origin).toBeUndefined();
    expect(meeting.coverage).toBeUndefined();
    expect(meeting.pausedSeconds).toBe(0);
  });

  test("roundTripKeepsNewFields", () => {
    const meeting = newMeeting({
      title: "위클리", pausedSeconds: 90, status: "done",
      segments: [seg(0, 3, "안녕하세요", "상대1")],
      speakerNames: { 상대1: "김OO" }, diarizationNote: "건너뜀",
      origin: { appName: "Google Chrome", bundleID: "com.google.Chrome", windowTitle: "위클리 - Google Meet" },
    });
    const decoded = meetingSchema.parse(JSON.parse(JSON.stringify(meeting)));

    expect(decoded.segments).toEqual(meeting.segments);
    expect(decoded.speakerNames).toEqual({ 상대1: "김OO" });
    expect(decoded.origin?.bundleID).toBe("com.google.Chrome");
    expect(decoded.pausedSeconds).toBe(90);
  });

  test("parsesLegacyTranscriptBackIntoSegments", () => {
    const segments = parseLegacy("[00:03] S1: 시작합시다\n[01:05] S2: 네 좋습니다\n[1:02:07] S1: 마무리하죠\n형식이 없는 줄");

    expect(segments.length).toBe(4);
    expect(segments[0]?.speaker).toBe("S1");
    expect(segments[0]?.start).toBe(3);
    expect(segments[1]?.start).toBe(65);
    expect(segments[2]?.start).toBe(3727);
    expect(isSeekable(segments[3]!)).toBe(false);
    expect(segments[3]?.text).toBe("형식이 없는 줄");
  });

  test("displaySegmentsPrefersStoredSegments", () => {
    const stored = newMeeting({ title: "a", segments: [seg(0, 1, "새 경로")], transcript: "[00:00] 옛 경로" });
    expect(displaySegments(stored).map((segment) => segment.text)).toEqual(["새 경로"]);

    const legacy = newMeeting({ title: "a", transcript: "[00:00] 옛 경로" });
    expect(displaySegments(legacy).map((segment) => segment.text)).toEqual(["옛 경로"]);
  });
});

describe("SpeakerNamingTests", () => {
  test("plainTextUsesAssignedNames", () => {
    const segments = [seg(0, 3, "안녕하세요", "상대1"), seg(3, 6, "네 반갑습니다", "나")];
    const text = TranscriptMerger.plainText(segments, { 상대1: "김OO" });

    expect(text.includes("[00:00] 김OO: 안녕하세요")).toBe(true);
    expect(text.includes("[00:03] 나: 네 반갑습니다")).toBe(true);
  });

  test("renameSpeakerRewritesTranscript", async () => {
    const { local, store } = makeStore();
    const center = bareCenter(store);
    const meeting = newMeeting({
      title: "위클리", status: "done",
      segments: [seg(0, 3, "안녕하세요", "상대1")],
      transcript: "[00:00] 상대1: 안녕하세요",
    });
    local.upsert(MEETING_KIND, meeting);

    await center.renameSpeaker(meeting.id, "상대1", "김OO");

    const named = fetchMeeting(local, meeting.id)!;
    expect(named.speakerNames["상대1"]).toBe("김OO");
    expect(named.transcript).toBe("[00:00] 김OO: 안녕하세요");
    expect(displayName(named, "상대1")).toBe("김OO");

    await center.renameSpeaker(meeting.id, "상대1", "  ");
    const cleared = fetchMeeting(local, meeting.id)!;
    expect(cleared.speakerNames["상대1"]).toBeUndefined();
    expect(cleared.transcript).toBe("[00:00] 상대1: 안녕하세요");
  });

  test("concurrentRenamesKeepMappingAndTranscriptConsistent", async () => {
    const { local, store } = makeStore();
    const center = bareCenter(store);
    const meeting = newMeeting({
      title: "위클리", status: "done",
      segments: [seg(0, 3, "안녕하세요", "상대1"), seg(3, 6, "네", "상대2")],
    });
    local.upsert(MEETING_KIND, meeting);

    await Promise.all([
      center.renameSpeaker(meeting.id, "상대1", "김OO"),
      center.renameSpeaker(meeting.id, "상대2", "박OO"),
    ]);

    const stored = fetchMeeting(local, meeting.id)!;
    expect(stored.speakerNames).toEqual({ 상대1: "김OO", 상대2: "박OO" });
    expect(stored.transcript.includes("김OO") && stored.transcript.includes("박OO")).toBe(true);
  });
});

describe("CallDetectorTests", () => {
  const meet: CallDetection = { appName: "Google Chrome", bundleID: "com.google.Chrome", windowTitle: "팀 위클리 - Google Meet" };
  const meetWindow: ConferencingWindow = { appName: "Google Chrome", title: "팀 위클리 - Google Meet" };
  const after = (start: Date, seconds: number) => new Date(start.getTime() + seconds * 1000);

  const watch = (detector: CallDetector) => {
    const received: (CallDetection | undefined)[] = [];
    const stream = detector.detections();
    const collector = (async () => {
      for await (const value of stream) received.push(value);
    })();
    return { received, collector };
  };
  const detectorOf = (signals: FakeCallSignals) => new CallDetector({ signals, pollInterval: 3600 });

  test("risesOnlyAfterDebounce", async () => {
    const signals = new FakeCallSignals();
    const detector = detectorOf(signals);
    const { received, collector } = watch(detector);

    signals.set("com.google.Chrome", meetWindow);
    const start = new Date();
    await detector.tick(start);
    await detector.tick(after(start, 1));
    expect(received).toEqual([]);

    await detector.tick(after(start, 1.5));
    detector.stop();
    await collector;
    expect(received.filter((value) => value !== undefined)).toEqual([meet]);
  });

  test("micAloneIsNotACall", async () => {
    const signals = new FakeCallSignals();
    const detector = detectorOf(signals);
    const { received, collector } = watch(detector);

    signals.set(undefined, meetWindow);
    const start = new Date();
    await detector.tick(start);
    await detector.tick(after(start, 30));

    detector.stop();
    await collector;
    expect(received).toEqual([]);
  });

  test("detectsCallWithoutAnyConferencingWindow", async () => {
    const signals = new FakeCallSignals();
    const detector = detectorOf(signals);
    const { received, collector } = watch(detector);

    signals.set("com.tinyspeck.slackmacgap", undefined);
    const start = new Date();
    await detector.tick(start);
    await detector.tick(after(start, 2));
    detector.stop();
    await collector;

    const detected = received.filter((value) => value !== undefined);
    expect(detected.length).toBe(1);
    expect(suggestedTitle(detected[0]!)).toBe("Slack");
  });

  test("keepsFirstTitleWhileCallContinues", async () => {
    const signals = new FakeCallSignals();
    const detector = detectorOf(signals);
    const { received, collector } = watch(detector);

    signals.set("com.google.Chrome", meetWindow);
    const start = new Date();
    await detector.tick(start);
    await detector.tick(after(start, 2));
    signals.set("com.google.Chrome", { appName: "Google Chrome", title: "다른 탭" });
    await detector.tick(after(start, 4));
    await detector.tick(after(start, 6));
    detector.stop();
    await collector;

    expect(received.length).toBe(1);
    expect(received[0]).toEqual(meet);
  });

  test.each([[10, 1], [30, 2]])("fallsOnlyAfterLongerDebounce(gap: %d, expected: %d)", async (gap, expected) => {
    const signals = new FakeCallSignals();
    const detector = detectorOf(signals);
    const { received, collector } = watch(detector);

    const start = new Date();
    signals.set("com.google.Chrome", meetWindow);
    await detector.tick(start);
    await detector.tick(after(start, 6));

    signals.set(undefined, undefined);
    await detector.tick(after(start, 7));
    await detector.tick(after(start, 7 + gap));
    detector.stop();
    await collector;

    expect(received.length).toBe(expected);
    if (expected === 2) expect(received.at(-1)).toBeUndefined();
  });

  test("suppressedWhileRecording", async () => {
    const signals = new FakeCallSignals();
    const detector = detectorOf(signals);
    const { received, collector } = watch(detector);

    detector.setSuppressed(true);
    signals.set("com.google.Chrome", meetWindow);
    const start = new Date();
    await detector.tick(start);
    await detector.tick(after(start, 60));

    detector.stop();
    await collector;
    expect(received).toEqual([]);
  });

  test("observingDetectorWakesOnlyOnChangesAndDebounceDeadlines", async () => {
    const signals = new ObservableCallSignals();
    let clock = new Date();
    const sleeps: number[] = [];
    const detector = new CallDetector({
      signals,
      now: () => clock,
      sleep: async (seconds, signal) => {
        sleeps.push(seconds);
        if (signal.aborted) return;
        clock = after(clock, seconds);
      },
    });
    const { received, collector } = watch(detector);
    await Bun.sleep(5);
    expect(signals.observers.size).toBe(1);
    expect(signals.reads).toBe(1);
    expect(sleeps).toEqual([]);

    signals.set("com.google.Chrome", meetWindow);
    await Bun.sleep(5);
    expect(received).toEqual([meet]);
    expect(sleeps).toEqual([1.5]);

    signals.set(undefined, undefined);
    await Bun.sleep(5);
    expect(received).toEqual([meet, undefined]);
    expect(sleeps).toEqual([1.5, 15]);
    expect(signals.reads).toBe(5);

    detector.setSuppressed(true);
    signals.set("com.google.Chrome", meetWindow);
    await Bun.sleep(5);
    expect(received).toEqual([meet, undefined]);
    detector.setSuppressed(false);
    await Bun.sleep(5);
    expect(received).toEqual([meet, undefined, meet]);

    detector.stop();
    await collector;
    expect(signals.observers.size).toBe(0);
  });

  test("suggestedTitleFallsBackToAppName", () => {
    const bare: CallDetection = { appName: "Slack", bundleID: "com.tinyspeck.slackmacgap", windowTitle: "" };
    expect(suggestedTitle(bare)).toBe("Slack");
    expect(suggestedTitle(meet)).toBe("팀 위클리 - Google Meet");
  });
});

describe("MeetingListCacheTests", () => {
  const listCenter = () => {
    const { local, store } = makeStore();
    return { center: bareCenter(store), local, store };
  };

  test("unchangedRowsReuseTheSameBuffer", async () => {
    const { center } = listCenter();
    await center.startAdhocRecording("첫 미팅");
    await center.finishRecording();

    const first = await center.meetings();
    const second = await center.meetings();

    expect(first).toBe(second);
  });

  test("changedRowIsRefetched", async () => {
    const { center } = listCenter();
    const meeting = await center.startAdhocRecording("옛 제목");
    await center.finishRecording();
    await center.meetings();

    await center.renameMeeting(meeting.id, "새 제목");

    const reloaded = await center.meetings();
    expect(reloaded.find((value) => value.id === meeting.id)?.title).toBe("새 제목");
  });

  test("concurrentReadsNeverDivergeFromStore", async () => {
    const { center, local, store } = listCenter();
    const ids: string[] = [];
    for (let index = 0; index < 13; index += 1) {
      const meeting = newMeeting({
        title: `미팅 ${index}`, scheduledAt: at(1_786_000_000 + index),
        status: "summarizing", transcript: "가".repeat(2000),
      });
      ids.push(meeting.id);
      local.upsert(MEETING_KIND, meeting);
    }
    await center.meetings();

    for (let round = 0; round < 40; round += 1) {
      local.mutate(MEETING_KIND, ids[round % ids.length]!, meetingSchema, (value) => {
        value.status = round % 2 === 0 ? "done" : "summarizing";
        return true;
      });
      local.mutate(MEETING_KIND, ids[(round + 5) % ids.length]!, meetingSchema, (value) => {
        value.summary = `라운드 ${round}`;
        return true;
      });
      await Promise.all(Array.from({ length: 6 }, () => center.meetings()));
      const rival = bareCenter(store);
      const cached = await center.meetings();
      const truth = await rival.meetings();
      expect(cached).toEqual(truth);
    }
  });

  test("completedMeetingNeverStaysInProgress", async () => {
    const { center, local } = listCenter();
    const meeting = await center.startAdhocRecording("재요약 대상");
    await center.finishRecording();
    local.mutate(MEETING_KIND, meeting.id, meetingSchema, (value) => {
      value.status = "summarizing";
      return true;
    });
    expect((await center.meetings()).find((value) => value.id === meeting.id)?.status).toBe("summarizing");

    local.mutate(MEETING_KIND, meeting.id, meetingSchema, (value) => {
      value.status = "done";
      return true;
    });
    expect((await center.meetings()).find((value) => value.id === meeting.id)?.status).toBe("done");
  });

  test("addedAndDeletedRowsAreReflected", async () => {
    const { center } = listCenter();
    const first = await center.startAdhocRecording("하나");
    await center.finishRecording();
    expect((await center.meetings()).length).toBe(1);

    const second = await center.startAdhocRecording("둘");
    await center.finishRecording();
    expect((await center.meetings()).length).toBe(2);

    await center.deleteMeeting(first.id);
    expect((await center.meetings()).map((meeting) => meeting.id)).toEqual([second.id]);
  });

  test("backfillStoresSegmentsForLegacyMeetings", async () => {
    const { center, local } = listCenter();
    const legacy = newMeeting({ title: "구 미팅", status: "done", transcript: "[00:05] 나: 안녕하세요\n[00:12] 상대1: 반갑습니다" });
    local.upsert(MEETING_KIND, legacy);

    await center.backfillTranscriptSegments();

    const stored = fetchMeeting(local, legacy.id)!;
    expect(stored.segments.length).toBe(2);
    expect(stored.segments[0]?.speaker).toBe("나");
    expect(stored.segments[0]?.start).toBe(5);
    expect(stored.transcript).toBe(legacy.transcript);
  });

  test("deleteRemovesWhisperIntermediates", async () => {
    const { center, local } = listCenter();
    const dir = tempDirectory("meeting-cleanup");
    const mixed = join(dir, "m-system.mixed.m4a");
    const wav = join(dir, "m-system.mixed.16k.wav");
    const json = join(dir, "m-system.mixed.16k.json");
    for (const path of [mixed, wav, json]) writeFileSync(path, "x");
    const meeting = newMeeting({ title: "정리 대상", status: "done", mixedAudioPath: mixed });
    local.upsert(MEETING_KIND, meeting);

    await center.deleteMeeting(meeting.id);

    expect(existsSync(mixed)).toBe(false);
    expect(existsSync(wav)).toBe(false);
    expect(existsSync(json)).toBe(false);
  });
});
