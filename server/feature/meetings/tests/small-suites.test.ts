import { describe, expect, test } from "bun:test";
import { EchoFilter } from "../echo-filter.ts";
import { SegmentLabel, meetingSchema, newMeeting, type TranscriptSegment } from "../meeting.ts";
import {
  isPaused, newRecordingPause, pauseAt, pauseTotal, resumeAt,
} from "../recording-pause.ts";
import { MEETING_KIND } from "../store.ts";
import { TranscriptRepeats } from "../transcription.ts";
import { toISO } from "../../../../shared/time.ts";
import { makeStore } from "./fakes.ts";

describe("EchoFilterTests", () => {
  const mine = (text: string, start: number, end: number): TranscriptSegment => ({ speaker: SegmentLabel.me, start, end, text });
  const theirs = (text: string, start: number, end: number): TranscriptSegment => ({ speaker: SegmentLabel.other(1), start, end, text });

  test("foldsEchoDespiteDifferingWords", () => {
    const system = [theirs("저는 검색 팀에서 색인 파이프라인을 맡고 있습니다. 잘 부탁드리겠습니다. "
      + "아마 공지에서 글로는 많이 보셨죠?", 0, 18)];
    const mic = [mine("저는 검색 팀에서 색인 파이브라인을 맡고 있습니다. 잘 부탁드리겠습니다. "
      + "아마 공지에서 글로는 많이 보셨죠?", 0, 18)];
    const result = EchoFilter.fold(mic, system);
    expect(result.folded).toBe(1);
    expect(result.kept).toEqual([]);
  });

  test("foldsLaggingEchoWithShiftedBoundaries", () => {
    const system = [theirs("제가 어제 로그를 보면서 발견한 케이스가 있어가지고 캐시 만료 처리 관련해서 "
      + "만약에 작업을 하게 된다면 범위가 어느 정도 될지는 오늘 확인 예정이고 또 배치 "
      + "서버랑 웹 작업은 금요일부터 착수할 예정입니다. 이상입니다.", 343, 359)];
    const mic = [mine("서버랑 웹 작업은 금요일부터 착수할 예정입니다. 감사합니다.", 359, 366)];
    const result = EchoFilter.fold(mic, system);
    expect(result.folded).toBe(1);
  });

  test("keepsSegmentThatMixesMyWordsWithEcho", () => {
    const system = [theirs("요즘에 데이터 팀은 바쁜 것 같긴 하고 플랫폼 쪽은 일이 어느 정도 있으세요? "
      + "혼자서 가능하시잖아요.", 992, 1004)];
    const mic = [mine("일은 많아요. 혼자서 가능하시잖아요.", 1004, 1010)];
    const result = EchoFilter.fold(mic, system);
    expect(result.folded).toBe(0);
    expect(result.kept.length).toBe(1);
  });

  test("keepsMyOwnSpeech", () => {
    const system = [theirs("네 지금 디자인 검수 진행 중이시라 이슈도 올라오고 있고 계속 추가 논의가 있어서 "
      + "변경 사항도 있고 한 상태인데요.", 180, 200)];
    const mic = [mine("아 제가 위키무서로 옮겨서 그 쓰레드의 위키무서를 올렸는데 다시 불러볼게요. 네 알겠습니다.", 185, 198)];
    const result = EchoFilter.fold(mic, system);
    expect(result.folded).toBe(0);
    expect(result.kept.length).toBe(1);
  });

  test("keepsShortBackchannel", () => {
    const result = EchoFilter.fold([mine("네 알겠습니다", 10, 12)], [theirs("네 알겠습니다", 10, 12)]);
    expect(result.folded).toBe(0);
  });

  test("keepsSameWordsSpokenMuchLater", () => {
    const system = [theirs("처음엔 200ms 만에 응답이 됐었는데 나중에 한 1년 뒤에 보니까 API 기능들이 "
      + "붙고 붙고 붙어서 4초 걸린다든지 이런 일들이 실제로 일어나거든요.", 60, 80)];
    const mic = [mine("처음엔 200ms 만에 응답이 됐었는데 나중에 한 1년 뒤에 보니까 API 기능들이 "
      + "붙고 붙고 붙어서 4초 걸린다든지 이런 일들이 실제로 일어나거든요.", 900, 920)];
    const result = EchoFilter.fold(mic, system);
    expect(result.folded).toBe(0);
  });

  test("leavesEchoFreeMeetingUntouched", () => {
    const system = [theirs("이번 VoC는 알림 설정 관련 문의가 가장 많았습니다.", 0, 6),
      theirs("웹에서는 비밀번호 재설정 플로우가 아예 없습니다.", 20, 26)];
    const mic = [mine("그 건은 제가 서버 쪽이랑 오후에 미팅 잡아서 공수 확인해 보겠습니다.", 6, 14),
      mine("iOS도 동일하게 필요한 작업인지 확인해서 공유드릴게요.", 26, 33)];
    const result = EchoFilter.fold(mic, system);
    expect(result.folded).toBe(0);
    expect(result.kept.length).toBe(2);
  });

  test("keepsEverythingWhenThereIsNoOtherTrack", () => {
    const mic = [mine("오늘 스프린트 회고 시작하겠습니다. 먼저 지난주 액션 아이템부터 보겠습니다.", 0, 8)];
    const result = EchoFilter.fold(mic, []);
    expect(result.folded).toBe(0);
    expect(result.kept.length).toBe(1);
  });

  test("noteReportsFoldedCountOnlyWhenSomethingWasFolded", () => {
    expect(EchoFilter.note(0)).toBeUndefined();
    expect(EchoFilter.note(107)?.includes("107줄")).toBe(true);
  });
});

describe("RecordingPauseTests", () => {
  const start = new Date(1_786_000_000 * 1000);
  const after = (seconds: number) => new Date(start.getTime() + seconds * 1000);

  test("accumulatesAcrossTwoPauses", () => {
    const pause = newRecordingPause();
    pauseAt(pause, after(60));
    resumeAt(pause, after(90));
    pauseAt(pause, after(200));
    resumeAt(pause, after(260));

    expect(isPaused(pause)).toBe(false);
    expect(pause.accumulated).toBe(90);
    expect(pauseTotal(pause, after(1_000))).toBe(90);
  });

  test("openPauseCountsUpToNow", () => {
    const pause = newRecordingPause();
    pauseAt(pause, after(100));

    expect(isPaused(pause)).toBe(true);
    expect(pauseTotal(pause, after(130))).toBe(30);
  });

  test("duplicatePauseAndResumeAreNoOps", () => {
    const pause = newRecordingPause();
    resumeAt(pause, start);
    expect(pause).toEqual(newRecordingPause());

    pauseAt(pause, after(10));
    pauseAt(pause, after(20));
    resumeAt(pause, after(30));
    expect(pause.accumulated).toBe(20);
  });

  test("clampsNegativeIntervals", () => {
    const pause = newRecordingPause();
    pauseAt(pause, after(50));
    resumeAt(pause, after(40));
    expect(pause.accumulated).toBe(0);
  });
});

describe("TranscriptRepeatsTests", () => {
  const line = (text: string, start: number, speaker?: string): TranscriptSegment =>
    speaker === undefined ? { start, end: start + 5, text } : { speaker, start, end: start + 5, text };

  test("foldsConsecutiveRepeatsOfSameSpeaker", () => {
    const result = TranscriptRepeats.fold([
      line("다음 시간에는 정렬을 봅니다.", 0),
      line("시청해 주셔서 감사합니다.", 5),
      line("시청해 주셔서 감사합니다. ", 10),
      line("시청해 주셔서 감사합니다.", 15),
    ]);
    expect(result.folded).toBe(2);
    expect(result.kept.map((segment) => segment.start)).toEqual([0, 5]);
  });

  test("keepsRepeatAcrossSpeakers", () => {
    const result = TranscriptRepeats.fold([
      line("네, 맞아요.", 0, SegmentLabel.me),
      line("네, 맞아요.", 5, SegmentLabel.other(1)),
    ]);
    expect(result.folded).toBe(0);
    expect(result.kept.length).toBe(2);
  });

  test("keepsRepeatSeparatedByOtherLine", () => {
    const result = TranscriptRepeats.fold([line("질문 있나요?", 0), line("없습니다.", 5), line("질문 있나요?", 10)]);
    expect(result.folded).toBe(0);
  });

  test("emptyInputFoldsNothing", () => {
    const result = TranscriptRepeats.fold([]);
    expect(result.kept).toEqual([]);
    expect(result.folded).toBe(0);
    expect(TranscriptRepeats.note(0)).toBeUndefined();
  });
});

describe("LocalMeetingStoreTests", () => {
  test("mutateIsTestAndSet", async () => {
    const { store } = makeStore();
    const meeting = newMeeting({ title: "회의" });
    store.upsertMeeting(meeting);

    const renamed = store.mutateMeeting(meeting.id, (value) => { value.title = "바뀐 회의"; return true; });
    expect(renamed?.title).toBe("바뀐 회의");
    const untouched = store.mutateMeeting(meeting.id, () => false);
    expect(untouched).toBeUndefined();
    const missing = store.mutateMeeting("없는-id", () => true);
    expect(missing).toBeUndefined();
    expect(store.meeting(meeting.id)?.title).toBe("바뀐 회의");
  });

  test("stampsChangeOnEveryWriteAndDelete", async () => {
    const { store } = makeStore();
    const meeting = newMeeting({ title: "aaaa" });
    store.upsertMeeting(meeting);
    const first = store.meetingStamps()[meeting.id];
    store.mutateMeeting(meeting.id, (value) => { value.title = "bbbb"; return true; });
    const second = store.meetingStamps()[meeting.id];
    expect(first).not.toBe(second);

    store.deleteMeeting(meeting.id);
    expect(store.meetingStamps()[meeting.id]).toBeUndefined();
    expect(store.allMeetings()).toEqual([]);
  });

  test("readsRowsWithVerbatimKeys", async () => {
    const { local } = makeStore();
    const meeting = newMeeting({ title: "키 확인", scheduledAt: toISO(new Date(1_700_000_000 * 1000)) });
    local.upsert(MEETING_KIND, meeting);
    const object = JSON.parse(JSON.stringify(meeting)) as Record<string, unknown>;
    expect(object.id).toBe(meeting.id);
    expect(object.title).toBe("키 확인");
    expect(object.status).toBe("scheduled");
    expect(MEETING_KIND).toBe("meeting");
    expect(object.scheduledAt).toBe("2023-11-14T22:13:20Z");
    expect(local.fetch(MEETING_KIND, meeting.id, meetingSchema)).toEqual(meeting);
  });
});
