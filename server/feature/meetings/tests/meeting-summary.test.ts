import { describe, expect, test } from "bun:test";
import { rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { AgentSummarizer } from "../agent-summarizer.ts";
import { MeetingCenter } from "../meeting-center.ts";
import { summaryPreview } from "../meeting-list.ts";
import { MeetingSummaryPrompt } from "../meeting-summary-prompt.ts";
import { canReprocess, meetingSchema, newMeeting, reprocessesSummaryOnly, type Meeting } from "../meeting.ts";
import { type MeetingStatus } from "../../../../shared/models/meeting-status.ts";
import type { MeetingSummarizing } from "../ports.ts";
import { MEETING_KIND, type LocalMeetingStore } from "../store.ts";
import type { TranscriptCoverage } from "../transcript-coverage.ts";
import { LocalTranscriptionPipeline } from "../transcription.ts";
import type { LocalStore } from "../../../core/data/local-store.ts";
import {
  CountingTranscriber, FakeAnalyzer, FakeProbe, FakeRecorder, FakeTranscriber, PassthroughMixer, TrackAwareTranscriber,
  absentFileProbe, makeStore, seg, tempDirectory,
} from "./fakes.ts";

const fetchMeeting = (local: LocalStore, id: string) => local.fetch(MEETING_KIND, id, meetingSchema) ?? undefined;

describe("MeetingSummaryPromptTests", () => {
  const build = (options: { glossary?: string; names?: Record<string, string>; coverage?: TranscriptCoverage; language?: string } = {}) =>
    MeetingSummaryPrompt.build({
      title: "서버 개발자 온보딩 세션 1주차",
      transcript: "[00:00] 상대1: 저는 검색 팀 색인 담당입니다",
      glossary: options.glossary ?? "", speakerNames: options.names ?? {}, coverage: options.coverage,
      language: options.language ?? "ko",
    });

  test("asksForTheSummaryInTheMeetingLanguage", () => {
    expect(build({ language: "ko" }).includes("요약 본문은 한국어로 써라")).toBe(true);
    expect(build({ language: "en" }).includes("요약 본문은 English로 써라")).toBe(true);
    expect(build({ language: "ja" }).includes("요약 본문은 日本語로 써라")).toBe(true);
  });

  test("fallsBackToKoreanWhenLanguageIsBlank", () => {
    expect(build({ language: "  " }).includes("요약 본문은 한국어로 써라")).toBe(true);
  });

  test("warnsAboutRemainingTranscriptGaps", () => {
    const prompt = build({ coverage: { duration: 3887, gaps: [{ start: 2249, end: 2304 }], recoveredSeconds: 0 } });

    expect(prompt.includes("전사가 끊긴 자리")).toBe(true);
    expect(prompt.includes("앞뒤를 한 흐름으로 잇지 마라")).toBe(true);
    expect(prompt.includes("1곳")).toBe(true);
    expect(prompt.includes("55초")).toBe(true);
  });

  test("staysSilentWhenNothingIsMissing", () => {
    expect(build({ coverage: { duration: 600, gaps: [], recoveredSeconds: 0 } }).includes("전사가 끊긴 자리")).toBe(false);
    expect(build().includes("전사가 끊긴 자리")).toBe(false);
  });

  test("demandsChronologicalOrderInsideASection", () => {
    expect(build().includes("전사 시각 오름차순")).toBe(true);
  });

  test("namesBothAutomaticLabelSchemes", () => {
    const prompt = build();
    expect(prompt.includes("상대1")).toBe(true);
    expect(prompt.includes("화자1")).toBe(true);
  });

  test("offersConditionalSectionsWithAnOmitRule", () => {
    const prompt = build();
    for (const section of ["## 핵심 요약", "## 후속 조치", "## 핵심 메시지", "## 주요 내용", "## 주요 용어", "## Q&A", "## 결정 사항"]) {
      expect(prompt.includes(section)).toBe(true);
    }
    expect(prompt.includes("해당 없으면 그 섹션째 빼라")).toBe(true);
    expect(prompt.includes("실제로 정한 것이 있을 때만")).toBe(true);
  });

  test("demandsConcreteNumbersAndExamples", () => {
    const prompt = build();
    expect(prompt.includes("원문 그대로")).toBe(true);
    expect(prompt.includes("가입자 32만 명")).toBe(true);
    expect(prompt.includes("뭉뚱그리면")).toBe(true);
  });

  test("keepsTimecodeContractAndExemptsGlossary", () => {
    const prompt = build();
    expect(prompt.includes("[mm:ss]")).toBe(true);
    expect(prompt.includes("지어내지 마라")).toBe(true);
    expect(prompt.includes("`## 주요 용어`만 예외")).toBe(true);
  });

  test("carriesCorrectionDictionaryFromGlossaryAndNames", () => {
    const prompt = build({ glossary: "맨인더미들, 옵저버빌리티", names: { 상대1: "이영희" } });
    expect(prompt.includes("# 표기 사전")).toBe(true);
    expect(prompt.includes("이영희")).toBe(true);
    expect(prompt.includes("맨인더미들")).toBe(true);
    expect(prompt.includes("옵저버빌리티")).toBe(true);
  });

  test("sortsDictionaryAndDropsDuplicates", () => {
    const prompt = MeetingSummaryPrompt.build({
      title: "t", transcript: "x", glossary: "홍길동, 이영희, 홍길동", speakerNames: { 상대1: "이영희" },
    });
    const line = prompt.split("\n").find((value) => value.includes("이영희") && value.includes("홍길동"));
    expect(line).toBe("이영희, 홍길동");
  });

  test("omitsDictionarySectionWhenThereIsNothingToCorrect", () => {
    expect(build().includes("# 표기 사전")).toBe(false);
  });

  test("carriesTitleAndTranscript", () => {
    const prompt = build();
    expect(prompt.includes("서버 개발자 온보딩 세션 1주차")).toBe(true);
    expect(prompt.includes("저는 검색 팀 색인 담당입니다")).toBe(true);
    expect(prompt.includes("`summary` 필드")).toBe(false);
    expect(AgentSummarizer.outputSchema).toMatchObject({ required: ["summary"] });
    expect(prompt.includes("speakers")).toBe(false);
  });

  test("summaryPreviewSurvivesNewSectionNames", () => {
    const meeting = newMeeting({ title: "세미나" });
    meeting.summary = "## 핵심 요약\n\n- AI가 짠 서버 코드를 판단하는 능력이 목표 [05:48]";
    expect(summaryPreview(meeting)).toBe("AI가 짠 서버 코드를 판단하는 능력이 목표 [05:48]");
  });
});

describe("LegacyMeetingDecodeTests", () => {
  test("legacyMeetingWithSuggestionKeyStillDecodes", () => {
    const json = `{"id":"m1","title":"옛 미팅","scheduledAt":"2025-05-03T21:20:00Z","status":"done","speakerNameSuggestions":{"상대1":"이영희"}}`;
    const meeting = meetingSchema.parse(JSON.parse(json));
    expect(meeting.title).toBe("옛 미팅");
    expect("speakerNameSuggestions" in meeting).toBe(false);
  });

  test("legacyMeetingWithVaultPathsStillDecodes", () => {
    const json = `{"id":"m2","title":"옛 미팅","scheduledAt":"2026-10-01T01:00:00Z","status":"done","summary":"## 결정\\n- 금요일",`
      + `"vaultNotePath":"/vault/meetings/옛-미팅.md","vaultTranscriptPath":"/vault/meetings/transcript/옛-미팅.md"}`;
    const meeting = meetingSchema.parse(JSON.parse(json));
    expect(meeting.summary).toBe("## 결정\n- 금요일");
    expect("vaultNotePath" in meeting).toBe(false);
    expect("vaultTranscriptPath" in meeting).toBe(false);
  });
});

describe("EchoFoldingPipelineTests", () => {
  const tracks = { mixed: "/tmp/m.mixed.m4a", system: "/tmp/m-system.mov", mic: "/tmp/m-mic.caf" };

  test("foldsEchoedMicSegmentsAndKeepsTheReason", async () => {
    const pipeline = new LocalTranscriptionPipeline({
      transcriber: new TrackAwareTranscriber({
        "m-system.mov": [seg(0, 18, "저는 검색 팀에서 색인 파이프라인을 맡고 있습니다. 잘 부탁드리겠습니다.")],
        "m-mic.caf": [seg(0, 18, "저는 검색 팀에서 색인 파이브라인을 맡고 있습니다. 잘 부탁드리겠습니다.")],
      }),
      probe: new FakeProbe(true),
    });

    const result = await pipeline.run(tracks);

    expect(result.segments.length).toBe(1);
    expect(result.segments[0]?.speaker).toBe("상대");
    expect(result.diarizationNote?.includes("1줄을 중복으로 접었습니다")).toBe(true);
  });

  test("leavesGenuineMicSpeechAlone", async () => {
    const pipeline = new LocalTranscriptionPipeline({
      transcriber: new TrackAwareTranscriber({
        "m-system.mov": [seg(0, 6, "이번 VoC는 알림 설정 문의가 가장 많았습니다")],
        "m-mic.caf": [seg(6, 14, "그 건은 제가 서버 쪽이랑 오후에 미팅 잡아서 확인해 보겠습니다")],
      }),
      probe: new FakeProbe(true),
    });

    const result = await pipeline.run(tracks);

    expect(result.segments.length).toBe(2);
    expect(result.segments.map((segment) => segment.speaker)).toEqual(["상대", "나"]);
    expect(result.diarizationNote?.includes("접었습니다")).not.toBe(true);
  });
});

describe("SummaryRerunTests", () => {
  const meetingWithAudio = (status: MeetingStatus, failureReason?: string): { meeting: Meeting; dir: string } => {
    const dir = tempDirectory("rerun");
    const mic = join(dir, "mic.caf");
    const mixed = join(dir, "mixed.m4a");
    for (const path of [mic, mixed]) writeFileSync(path, "녹음");
    const meeting = newMeeting({
      title: "서버 온보딩", status, micAudioPath: mic, mixedAudioPath: mixed,
      segments: [seg(0, 4, "이미 전사된 내용")],
      transcript: "[00:00] 이미 전사된 내용",
      summary: "## 핵심 내용\n- 옛 프롬프트가 만든 요약",
      ...(failureReason === undefined ? {} : { failureReason }),
    });
    return { meeting, dir };
  };
  const centerOf = (store: LocalMeetingStore, transcriber = new FakeTranscriber() as FakeTranscriber | CountingTranscriber) =>
    new MeetingCenter({
      store, recorder: new FakeRecorder(),
      transcription: new LocalTranscriptionPipeline({ transcriber, probe: absentFileProbe }),
      analyzer: new FakeAnalyzer(), mixer: new PassthroughMixer(),
    });

  test("completedMeetingCanRerunSummaryWithoutRetranscribing", async () => {
    const { local, store } = makeStore();
    const transcriber = new CountingTranscriber("다시 전사됨");
    const center = centerOf(store, transcriber);
    const { meeting, dir } = meetingWithAudio("done");
    try {
      local.upsert(MEETING_KIND, meeting);

      expect(canReprocess(meeting)).toBe(true);
      expect(reprocessesSummaryOnly(meeting)).toBe(true);

      const prepared = (await center.prepareReprocess(meeting.id))!;
      expect(prepared.meeting.status).toBe("summarizing");
      const done = await center.processRecording(prepared);

      expect(transcriber.calls).toBe(0);
      expect(done?.status).toBe("done");
      expect(done?.transcript.includes("이미 전사된 내용")).toBe(true);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("secondRerunIsPreemptedByTheFirst", async () => {
    const { local, store } = makeStore();
    const center = centerOf(store);
    const { meeting, dir } = meetingWithAudio("done");
    try {
      local.upsert(MEETING_KIND, meeting);

      expect(await center.prepareReprocess(meeting.id)).toBeDefined();
      expect(await center.prepareReprocess(meeting.id)).toBeUndefined();
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("transcriptionFailureStillRerunsTranscription", () => {
    const { meeting, dir } = meetingWithAudio("failed", "전사 실패: 모델이 죽었습니다.");
    try {
      expect(canReprocess(meeting)).toBe(true);
      expect(reprocessesSummaryOnly(meeting)).toBe(false);
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("completedMeetingWithoutAudioCannotRerun", () => {
    const meeting = newMeeting({ title: "옛 미팅", status: "done" });
    meeting.transcript = "[00:00] 내용";
    expect(canReprocess(meeting)).toBe(false);
  });
});
