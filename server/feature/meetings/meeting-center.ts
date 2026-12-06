import { existsSync, rmSync } from "node:fs";
import { fromISO, now as nowISO, toISO } from "../../../shared/time.ts";
import { MeetingSummaryPrompt } from "./meeting-summary-prompt.ts";
import { TranscriptMerger, displaySegments, namesSurvivingRetranscription, newMeeting, parseLegacy, reprocessesSummaryOnly, recordedAudio, transcriptionHint, type Meeting, type MeetingOrigin, type TranscriptSegment } from "./meeting.ts";
import { type MeetingStatus } from "../../../shared/models/meeting-status.ts";
import {
  SilentMeetingNotifier, type AudioMixing, type MeetingNotifying, type MeetingRecording,
  type MeetingStoring, type MeetingSummarizing, type RecordedAudio,
} from "./ports.ts";
import { isPaused, newRecordingPause, pauseAt, pauseTotal, resumeAt, type RecordingPause } from "./recording-pause.ts";
import { appendingPathExtension, deletingPathExtension } from "./url-paths.ts";
import type { TranscriptCoverage } from "./transcript-coverage.ts";
import type { LocalTranscriptionPipeline } from "./transcription.ts";
import { describeError, trimWhitespacesAndNewlines } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";

class RecordingError extends Error {
  readonly kind = "alreadyRecording";

  constructor() {
    super("alreadyRecording");
    this.name = "RecordingError";
  }
}

export interface FinishedRecording {
  readonly meeting: Meeting;
  readonly audio: RecordedAudio;
  readonly resumeFromSummary: boolean;
  readonly normalize?: boolean;
}

export interface ImportedRecording {
  readonly id: string;
  readonly title: string;
  readonly micPath: string;
  readonly source: string;
  readonly startedAt: Date;
  readonly duration?: number;
}

export class MeetingCenter {
  private readonly store: MeetingStoring;
  private readonly recorder: MeetingRecording;
  private readonly transcription: LocalTranscriptionPipeline | undefined;
  private readonly mixer: AudioMixing;
  private readonly analyzer: MeetingSummarizing | undefined;
  private readonly notifier: MeetingNotifying;
  private readonly glossary: string;
  private readonly summaryLanguage: string;
  private readonly hostDisplayName: string;
  private activeMeetingID: string | undefined;
  private pause = newRecordingPause();
  private cachedStamps: Record<string, string> = {};
  private cachedMeetings: Meeting[] = [];
  private cacheTicket = 0;
  private committedTicket = 0;
  private isFinishing = false;

  constructor(init: {
    store: MeetingStoring;
    recorder: MeetingRecording;
    transcription?: LocalTranscriptionPipeline | undefined;
    analyzer?: MeetingSummarizing | undefined;
    mixer: AudioMixing;
    notifier?: MeetingNotifying;
    glossary?: string;
    summaryLanguage?: string;
    hostDisplayName?: string;
  }) {
    this.store = init.store;
    this.recorder = init.recorder;
    this.transcription = init.transcription;
    this.mixer = init.mixer;
    this.analyzer = init.analyzer;
    this.notifier = init.notifier ?? new SilentMeetingNotifier();
    this.glossary = init.glossary ?? "";
    this.summaryLanguage = init.summaryLanguage ?? "ko";
    this.hostDisplayName = init.hostDisplayName ?? "meeting";
  }

  private async startRecording(meetingID: string): Promise<void> {
    if (this.activeMeetingID !== undefined) throw new RecordingError();
    this.activeMeetingID = meetingID;
    this.pause = newRecordingPause();
    if ((await this.store.meeting(meetingID)) === undefined) {
      this.clearActive();
      return;
    }
    try {
      await this.recorder.start(meetingID);
    } catch (error) {
      this.clearActive();
      await this.update(meetingID, (meeting) => {
        meeting.status = "failed";
        meeting.failureReason = t("Couldn't start recording: {error}\nMicrophone access is required. Allow {hostDisplayName} in System Settings > Privacy & Security.", { error: describeError(error), hostDisplayName: this.hostDisplayName });
      });
      throw error;
    }
    const meeting = await this.update(meetingID, (value) => {
      value.status = "recording";
      value.startedAt = nowISO();
    });
    if (meeting === undefined) {
      this.clearActive();
      return;
    }
    await this.notifier.notice(t("Recording started: {title}", { title: meeting.title }));
  }

  async startAdhocRecording(title: string, origin?: MeetingOrigin): Promise<Meeting> {
    const meeting = newMeeting({ title, scheduledAt: nowISO(), ...(origin === undefined ? {} : { origin }) });
    await this.store.upsertMeeting(meeting);
    try {
      await this.startRecording(meeting.id);
    } catch (error) {
      if (error instanceof RecordingError) {
        try {
          await this.store.deleteMeeting(meeting.id);
        } catch {
        }
      }
      throw error;
    }
    return (await this.store.meeting(meeting.id)) ?? meeting;
  }

  async finishRecording(endedAt?: Date): Promise<FinishedRecording | undefined> {
    const meetingID = this.activeMeetingID;
    if (meetingID === undefined || this.isFinishing) return undefined;
    this.isFinishing = true;
    let audio: RecordedAudio;
    try {
      audio = await this.recorder.stop();
    } catch (error) {
      this.isFinishing = false;
      this.clearActive();
      await this.markFailed(meetingID, t("Couldn't stop recording: {error}", { error: describeError(error) }));
      throw error;
    }
    const now = endedAt ?? new Date();
    const pausedSeconds = pauseTotal(this.pause, now);
    const meeting = await this.update(meetingID, (value) => {
      value.endedAt = toISO(now);
      value.pausedSeconds = pausedSeconds;
      assign(value, "systemAudioPath", audio.systemAudioPath);
      assign(value, "micAudioPath", audio.micPath);
      value.status = "transcribing";
    });
    this.isFinishing = false;
    this.clearActive();
    if (meeting === undefined) return undefined;
    return { meeting, audio, resumeFromSummary: false };
  }

  pauseRecording(now: Date = new Date()): void {
    if (this.activeMeetingID === undefined || this.isFinishing || isPaused(this.pause)) return;
    pauseAt(this.pause, now);
    this.recorder.setPaused?.(true);
  }

  resumeRecording(now: Date = new Date()): void {
    if (this.activeMeetingID === undefined || this.isFinishing || !isPaused(this.pause)) return;
    resumeAt(this.pause, now);
    this.recorder.setPaused?.(false);
  }

  get recordingPause(): RecordingPause {
    return { ...this.pause };
  }

  get isPaused(): boolean {
    return isPaused(this.pause);
  }

  private clearActive(): void {
    this.activeMeetingID = undefined;
    this.pause = newRecordingPause();
  }

  processRecording(finished: FinishedRecording): Promise<Meeting | undefined> {
    return this.processRecordedMeeting(finished.meeting, finished.audio, finished.resumeFromSummary, finished.normalize === true);
  }

  async createImported(input: ImportedRecording): Promise<FinishedRecording> {
    const startedAt = toISO(input.startedAt);
    const meeting = newMeeting({
      id: input.id, title: input.title, status: "transcribing", scheduledAt: startedAt, startedAt,
      ...(input.duration === undefined ? {} : { endedAt: toISO(new Date(input.startedAt.getTime() + input.duration * 1000)) }),
      micAudioPath: input.micPath, importedFrom: input.source,
    });
    await this.store.upsertMeeting(meeting);
    return { meeting, audio: recordedAudio({ micPath: input.micPath }), resumeFromSummary: false };
  }

  async stopRecording(): Promise<Meeting | undefined> {
    const finished = await this.finishRecording();
    if (finished === undefined) return undefined;
    return this.processRecording(finished);
  }

  async prepareReprocess(meetingID: string, summaryOnly?: boolean, normalize = false): Promise<FinishedRecording | undefined> {
    const meeting = await this.store.meeting(meetingID);
    if (meeting === undefined || (meeting.status !== "failed" && meeting.status !== "done")) return undefined;
    const onlySummary = normalize ? false : summaryOnly ?? reprocessesSummaryOnly(meeting);
    const existing = (path: string | undefined) => (path !== undefined && existsSync(path) ? path : undefined);
    const systemPath = existing(meeting.systemAudioPath);
    const micPath = existing(meeting.micAudioPath);
    if (systemPath === undefined && micPath === undefined) return undefined;
    const entry = meeting.status;
    const updated = await this.store.mutateMeeting(meetingID, (value) => {
      if (value.status !== entry) return false;
      value.status = onlySummary && entry === "done" ? "summarizing" : "transcribing";
      delete value.failureReason;
      delete value.failedStep;
      return true;
    });
    if (updated === undefined) return undefined;
    return {
      meeting: updated,
      audio: recordedAudio({
        ...(systemPath === undefined ? {} : { systemAudioPath: systemPath }),
        ...(micPath === undefined ? {} : { micPath }),
      }),
      resumeFromSummary: onlySummary,
      ...(normalize ? { normalize } : {}),
    };
  }

  private async processRecordedMeeting(
    input: Meeting, audio: RecordedAudio, resumeFromSummary = false, normalize = false,
  ): Promise<Meeting | undefined> {
    const meetingID = input.id;
    let meeting: Meeting;

    if (!(resumeFromSummary && hasReusableTranscript(input))) {
      let audioPath: string | undefined;
      try {
        audioPath = await this.mixer.mixForTranscription({
          ...(audio.systemAudioPath === undefined ? {} : { system: audio.systemAudioPath }),
          ...(audio.micPath === undefined ? {} : { mic: audio.micPath }),
          micStartOffset: audio.micStartOffset,
        });
      } catch (error) {
        if (this.transcription !== undefined) {
          return this.markFailed(
            meetingID, t("Transcription failed: {error}", { error: describeError(error) }), (title) => t("Transcription failed: {title}", { title }));
        }
      }

      let segments: TranscriptSegment[] = [];
      let diarizationNote: string | undefined;
      let coverage: TranscriptCoverage | undefined;
      if (this.transcription !== undefined && audioPath !== undefined) {
        try {
          const result = await this.transcription.run({
            mixed: audioPath,
            ...(audio.systemAudioPath === undefined ? {} : { system: audio.systemAudioPath }),
            ...(audio.micPath === undefined ? {} : { mic: audio.micPath }),
            micStartOffset: audio.micStartOffset,
            hint: transcriptionHint(input),
            ...(normalize ? { normalize } : {}),
          });
          segments = result.segments;
          diarizationNote = result.diarizationNote;
          coverage = result.coverage;
        } catch (error) {
          return this.markFailed(
            meetingID, t("Transcription failed: {error}", { error: describeError(error) }), (title) => t("Transcription failed: {title}", { title }));
        }
      }

      const updated = await this.update(meetingID, (value) => {
        assign(value, "mixedAudioPath", audioPath);
        value.segments = segments;
        assign(value, "diarizationNote", diarizationNote);
        assign(value, "coverage", coverage);
        value.speakerNames = namesSurvivingRetranscription(value.speakerNames);
        value.transcript = TranscriptMerger.plainText(segments, value.speakerNames);
        value.status = "summarizing";
      });
      if (updated === undefined) return undefined;
      meeting = updated;
    } else {
      const updated = await this.update(meetingID, (value) => { value.status = "summarizing"; });
      if (updated === undefined) return undefined;
      meeting = updated;
    }

    let finalSummary: string | undefined;
    if (this.analyzer !== undefined && meeting.transcript !== "") {
      const prompt = MeetingSummaryPrompt.build({
        title: meeting.title,
        transcript: TranscriptMerger.plainText(displaySegments(meeting), meeting.speakerNames, meeting.coverage?.gaps ?? []),
        glossary: this.glossary, speakerNames: meeting.speakerNames,
        coverage: meeting.coverage, language: this.summaryLanguage,
      });
      try {
        const result = await this.analyzer.summarize(prompt, `미팅 요약: ${meeting.title}`);
        const produced = trimWhitespacesAndNewlines(result.summary);
        if (produced === "") {
          return await this.markFailed(
            meetingID, t("Summary failed: the summary is empty."),
            (title) => t("Summary failed: {title}", { title }), "summary");
        }
        finalSummary = produced;
      } catch (error) {
        return this.markFailed(
          meetingID, t("Summary failed: {error}", { error: describeError(error) }), (title) => t("Summary failed: {title}", { title }), "summary");
      }
    }
    const summary = finalSummary;
    const done = await this.update(meetingID, (value) => {
      if (summary !== undefined) value.summary = summary;
      value.status = "done";
    });
    if (done === undefined) return undefined;
    await this.notifier.notice(t("{title} is ready. The summary and transcript are done.", { title: done.title }));
    return done;
  }

  private async update(id: string, apply: (meeting: Meeting) => void): Promise<Meeting | undefined> {
    return this.store.mutateMeeting(id, (meeting) => {
      apply(meeting);
      return true;
    });
  }

  private async markFailed(id: string, reason: string, notice?: (title: string) => string, step?: Meeting["failedStep"]): Promise<Meeting | undefined> {
    const meeting = await this.update(id, (value) => {
      value.status = "failed";
      value.failureReason = reason;
      if (step === undefined) delete value.failedStep;
      else value.failedStep = step;
    });
    if (meeting === undefined) return undefined;
    await this.notifier.notice(notice?.(meeting.title) ?? t("Couldn't process {title}", { title: meeting.title }));
    return meeting;
  }

  async renameMeeting(id: string, title: string): Promise<void> {
    const trimmed = trimWhitespacesAndNewlines(title);
    if (trimmed === "") return;
    await this.update(id, (meeting) => { meeting.title = trimmed; });
  }

  async renameSpeaker(meetingID: string, label: string, name: string): Promise<void> {
    const trimmed = trimWhitespacesAndNewlines(name);
    await this.update(meetingID, (meeting) => {
      if (trimmed === "") {
        delete meeting.speakerNames[label];
      } else {
        meeting.speakerNames[label] = trimmed;
      }
      meeting.transcript = TranscriptMerger.plainText(displaySegments(meeting), meeting.speakerNames);
    });
  }

  async deleteMeeting(id: string): Promise<void> {
    if (id === this.activeMeetingID) return;
    const meeting = await this.store.meeting(id);
    if (meeting === undefined) return;
    const paths = [meeting.systemAudioPath, meeting.micAudioPath, meeting.mixedAudioPath]
      .filter((path): path is string => path !== undefined);
    if (meeting.systemAudioPath !== undefined) {
      paths.push(appendingPathExtension(deletingPathExtension(meeting.systemAudioPath), "mixed.m4a"));
    }
    paths.push(...paths.flatMap((path) => {
      const base = deletingPathExtension(path);
      return [appendingPathExtension(base, "16k.wav"), appendingPathExtension(base, "16k.json")];
    }));
    for (const path of paths) {
      try {
        rmSync(path, { recursive: true, force: true });
      } catch {
      }
    }
    await this.store.deleteMeeting(id);
  }

  async recoverInterruptedMeetings(): Promise<void> {
    if (this.activeMeetingID !== undefined) return;
    const interrupted = new Set<MeetingStatus>(["recording", "transcribing", "summarizing"]);
    for (const meeting of await this.store.allMeetings()) {
      if (!interrupted.has(meeting.status)) continue;
      try {
        await this.update(meeting.id, (value) => {
          value.status = "failed";
          value.failureReason = t("The app quit, so recording and processing stopped. If the recording file is still there, you can play it.");
        });
      } catch {
      }
    }
  }

  async backfillTranscriptSegments(): Promise<void> {
    for (const meeting of await this.store.allMeetings()) {
      if (meeting.segments.length > 0 || meeting.transcript === "") continue;
      const parsed = parseLegacy(meeting.transcript);
      if (parsed.length === 0) continue;
      try {
        await this.update(meeting.id, (value) => { value.segments = parsed; });
      } catch {
      }
    }
  }

  async meetings(): Promise<Meeting[]> {
    const stamps = await this.store.meetingStamps();
    if (sameStamps(stamps, this.cachedStamps)) return this.cachedMeetings;
    const base = this.cachedStamps;
    const cached = new Map(this.cachedMeetings.map((meeting) => [meeting.id, meeting]));
    this.cacheTicket += 1;
    const ticket = this.cacheTicket;
    const fresh: Meeting[] = [];
    for (const [id, stamp] of Object.entries(stamps)) {
      const hit = cached.get(id);
      if (base[id] === stamp && hit !== undefined) {
        fresh.push(hit);
      } else {
        const row = await this.store.meeting(id);
        if (row !== undefined) fresh.push(row);
      }
    }
    if (!(ticket > this.committedTicket)) return this.cachedMeetings;
    this.committedTicket = ticket;
    this.cachedStamps = stamps;
    this.cachedMeetings = fresh.sort((left, right) => fromISO(right.scheduledAt).getTime() - fromISO(left.scheduledAt).getTime());
    return this.cachedMeetings;
  }

  get isRecording(): boolean {
    return this.activeMeetingID !== undefined;
  }
}

function assign<K extends "systemAudioPath" | "micAudioPath" | "mixedAudioPath" | "diarizationNote" | "coverage">(
  meeting: Meeting, key: K, value: Meeting[K] | undefined,
): void {
  if (value === undefined) {
    delete meeting[key];
  } else {
    meeting[key] = value;
  }
}

function hasReusableTranscript(meeting: Meeting): boolean {
  if (meeting.segments.length === 0 && meeting.transcript === "") return false;
  return meeting.mixedAudioPath !== undefined && existsSync(meeting.mixedAudioPath);
}

function sameStamps(left: Record<string, string>, right: Record<string, string>): boolean {
  const keys = Object.keys(left);
  if (keys.length !== Object.keys(right).length) return false;
  return keys.every((key) => right[key] === left[key]);
}
