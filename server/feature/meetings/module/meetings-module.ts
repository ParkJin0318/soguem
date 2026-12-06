import { statSync, type Stats } from "node:fs";
import { z } from "zod";
import { detectionOrigin, suggestedTitle } from "../call-detector.ts";
import type { MeetingServices } from "../meeting-assembly.ts";
import type { FinishedRecording, MeetingCenter } from "../meeting-center.ts";
import { MeetingDocument } from "../meeting-document.ts";
import type { Meeting } from "../meeting.ts";
import type { RecordingLevels } from "../ports.ts";
import type { ScheduledMeeting } from "../scheduled-meeting.ts";
import { idArgs, parseArgs } from "./args.ts";
import { registerMeetingCliOperations } from "./cli-operations.ts";
import { LevelThrottle } from "./level-throttle.ts";
import { diarizationStatus, listRows, meetingDetail, recordingHealth, rowModel } from "./presentation.ts";
import { RecordingHealthMonitor } from "./recording-health.ts";
import { RecordingPrompt } from "./recording-prompt.ts";
import { searchValue, type MeetingRank } from "./search.ts";
import type {
  MeetingDeleteReply, MeetingDetail, MeetingDocumentReply, MeetingImportReply, MeetingItemRow, MeetingLevelEvent,
  MeetingReprocessReply, MeetingStartReply, MeetingStopReply, MeetingsHealthValue, MeetingsListValue, MeetingsSessionValue,
  RecordingPhase,
} from "../../../../shared/protocol/meetings.ts";
import { describeError, lastPathComponent } from "../../../../shared/strings.ts";
import { newID } from "../../../../shared/time.ts";
import { isImportable } from "../audio-tools.ts";
import { deletingPathExtension } from "../url-paths.ts";
import { localDayTime } from "../../../../shared/time-text.ts";
import { t } from "../../../../shared/i18n.ts";

export const MEETINGS_LIST_TOPIC = "meetings.list";
export const MEETINGS_SESSION_TOPIC = "meetings.session";
export const MEETINGS_HEALTH_TOPIC = "meetings.health";
export const MEETINGS_LEVEL_EVENT = "meetings.level";

const PROCESSING_POLL_MS = 2000;

const none = z.unknown();

export interface MeetingModuleHost {
  publish(topic: string, value: unknown): void;
  emit(topic: string, value: unknown): void;
  intent(name: string, handler: (args: unknown) => unknown): void;
  cli(name: string, handler: (args: unknown) => unknown): void;
  reload(): Promise<void>;
  notices?(): readonly string[];
  rank?: MeetingRank;
}

export class MeetingsModule {
  private readonly host: MeetingModuleHost;
  private services: MeetingServices | undefined;
  private meetings: readonly Meeting[] = [];

  private starting = false;
  private finishing = false;
  private readonly levels: LevelThrottle;
  private levelRun = 0;
  private levelIterator: AsyncIterator<RecordingLevels> | undefined;
  private readonly health: RecordingHealthMonitor;

  private readonly prompt: RecordingPrompt;

  private readonly rowCache = new WeakMap<Meeting, MeetingItemRow>();
  private readonly revisions = new Map<string, { meeting: Meeting; rev: number }>();

  private readonly background = new Set<Promise<void>>();
  private poll: ReturnType<typeof setInterval> | undefined;
  private closed = false;

  private readonly rank: MeetingRank = async (query, limit, rerank) => this.host.rank?.(query, limit, rerank);

  constructor(host: MeetingModuleHost) {
    this.host = host;
    this.levels = new LevelThrottle({
      emit: (level) => host.emit(MEETINGS_LEVEL_EVENT, { level } satisfies MeetingLevelEvent),
    });
    this.health = new RecordingHealthMonitor({ onChange: () => this.publishHealth() });
    this.prompt = new RecordingPrompt(() => this.publishSession());
    this.registerIntents();
    registerMeetingCliOperations({
      register: (name, handler) => host.cli(name, handler),
      center: () => this.services?.center,
      rank: this.rank,
      act: (run) => this.act(run),
      deleteMeeting: (id) => this.deleteMeeting(id),
    });
  }

  isRecording(): boolean {
    return this.starting || this.finishing || this.services?.center.isRecording === true;
  }

  isProcessing(): boolean {
    return this.background.size > 0;
  }

  async settled(): Promise<void> {
    while (this.background.size > 0) await Promise.allSettled([...this.background]);
  }

  install(next: MeetingServices): void {
    if (this.services === next) return;
    this.services?.callDetector.stop();
    this.services = next;
    this.prompt.watch(next.callDetector);
  }

  async bootstrapped(): Promise<void> {
    const services = this.services;
    if (services === undefined) return;
    await services.center.recoverInterruptedMeetings();
    await services.center.backfillTranscriptSegments();
  }

  async reload(): Promise<void> {
    const services = this.services;
    if (services === undefined) return;
    this.meetings = await services.center.meetings();
    this.host.publish(MEETINGS_LIST_TOPIC, this.listValue(this.meetings));
    this.publishSession();
  }

  async clientQuitting(): Promise<void> {
    if (this.services?.center.isRecording !== true) return;
    await this.stopRecording();
  }

  shutdown(): void {
    this.closed = true;
    this.stopLevels();
    this.prompt.stop();
    this.services?.callDetector.stop();
    if (this.poll !== undefined) clearInterval(this.poll);
    this.poll = undefined;
  }

  private listValue(meetings: readonly Meeting[], now: Date = new Date()): MeetingsListValue {
    return { rows: listRows(meetings, (meeting) => this.row(meeting), now), count: meetings.length };
  }

  private row(meeting: Meeting): MeetingItemRow {
    const hit = this.rowCache.get(meeting);
    if (hit !== undefined) return hit;
    const previous = this.revisions.get(meeting.id);
    const rev = previous === undefined ? 1 : previous.rev + 1;
    this.revisions.set(meeting.id, { meeting, rev });
    const row: MeetingItemRow = { ...rowModel(meeting), rev };
    this.rowCache.set(meeting, row);
    return row;
  }

  private find(id: string): Meeting | undefined {
    return this.meetings.find((meeting) => meeting.id === id);
  }

  private phase(center: MeetingCenter): RecordingPhase {
    if (this.finishing) return "finishing";
    if (this.starting) return "starting";
    if (center.isRecording) return center.isPaused ? "paused" : "recording";
    return "idle";
  }

  private publishSession(): void {
    const services = this.services;
    if (services === undefined || this.closed) return;
    const center = services.center;
    const phase = this.phase(center);
    const recording = phase === "idle" ? undefined : this.meetings.find((meeting) => meeting.status === "recording");
    const pause = center.recordingPause;
    const prompt = this.prompt.value(this.isRecording());
    const value: MeetingsSessionValue = {
      phase,
      ...(recording === undefined
        ? {}
        : {
          recording: {
            meetingID: recording.id, title: recording.title,
            startedAt: recording.startedAt ?? recording.scheduledAt,
            pausedSeconds: pause.accumulated,
            ...(pause.since === undefined ? {} : { pausedSince: pause.since.toISOString() }),
          },
        }),
      ...(prompt === undefined ? {} : { prompt }),
      modelReady: services.modelReady(),
      diarization: diarizationStatus(services.diarization),
      notices: [...(this.host.notices?.() ?? [])],
    };
    this.host.publish(MEETINGS_SESSION_TOPIC, value);
    this.publishHealth();
  }

  private publishHealth(): void {
    const services = this.services;
    if (services === undefined || this.closed) return;
    const recording = recordingHealth(this.phase(services.center), this.health.state);
    this.host.publish(MEETINGS_HEALTH_TOPIC, (recording === undefined ? {} : { recording }) satisfies MeetingsHealthValue);
  }

  offerScheduled(meeting: ScheduledMeeting | undefined): void {
    this.prompt.offerScheduled(meeting);
  }

  private async startRecording(fromPrompt: boolean): Promise<MeetingStartReply> {
    const services = this.services;
    if (services === undefined || this.isRecording()) return {};
    const { call, scheduled } = this.prompt.take(fromPrompt);
    this.starting = true;
    services.callDetector.setSuppressed(true);
    this.publishSession();
    const title = scheduled?.title ?? (call === undefined ? undefined : suggestedTitle(call)) ?? t("Meeting {localDayTime}", { localDayTime: localDayTime(new Date()) });
    let meeting: Meeting;
    try {
      meeting = await services.center.startAdhocRecording(title, call === undefined ? undefined : detectionOrigin(call));
    } catch (error) {
      services.callDetector.setSuppressed(false);
      this.starting = false;
      await this.host.reload();
      throw new Error(t("Couldn't start recording: {error}", { error: describeError(error) }));
    }
    this.subscribeLevels(services);
    this.starting = false;
    await this.host.reload();
    return { meetingID: meeting.id };
  }

  private subscribeLevels(services: MeetingServices): void {
    this.stopLevels();
    const levels = services.recorder.levels?.();
    if (levels === undefined) return;
    const run = this.levelRun;
    const iterator = levels[Symbol.asyncIterator]();
    this.levelIterator = iterator;
    this.health.start();
    services.recorder.onMicGaveUp?.(() => {
      if (run === this.levelRun) this.health.micGaveUp();
    });
    void (async () => {
      for (;;) {
        const next = await iterator.next();
        if (run !== this.levelRun) return;
        if (next.done === true) {
          this.health.interrupted();
          return;
        }
        this.levels.push(Math.max(next.value.mic, next.value.system ?? 0));
        this.health.sample(next.value);
      }
    })().catch(() => {});
  }

  private stopLevels(): void {
    this.levelRun += 1;
    void this.levelIterator?.return?.();
    this.levelIterator = undefined;
    this.levels.stop();
    this.health.stop();
  }

  private async setPaused(paused: boolean): Promise<void> {
    const services = this.services;
    if (services === undefined || !services.center.isRecording) return;
    if (paused) services.center.pauseRecording();
    else services.center.resumeRecording();
    await this.host.reload();
  }

  private retryMic(): void {
    const services = this.services;
    if (services === undefined || !services.center.isRecording) return;
    services.recorder.retryMic?.();
    this.health.retrying();
  }

  private async stopRecording(): Promise<MeetingStopReply> {
    const services = this.services;
    if (services === undefined || this.finishing) return {};
    this.finishing = true;
    this.publishSession();
    this.stopLevels();
    let finished: FinishedRecording | undefined;
    let failure: unknown;
    try {
      finished = await services.center.finishRecording();
    } catch (error) {
      failure = error;
    }
    services.callDetector.setSuppressed(false);
    this.finishing = false;
    await this.host.reload();
    if (failure !== undefined) throw new Error(t("Couldn't stop recording: {failure}", { failure: describeError(failure) }));
    if (finished === undefined) return {};
    this.process(services.center, finished);
    return { meetingID: finished.meeting.id };
  }

  private process(center: MeetingCenter, finished: FinishedRecording): void {
    const run = (async () => {
      try {
        await center.processRecording(finished);
      } catch {
      }
      await this.host.reload();
    })().catch(() => {});
    this.background.add(run);
    this.poll ??= setInterval(() => { void this.reload().catch(() => {}); }, PROCESSING_POLL_MS);
    void run.finally(() => {
      this.background.delete(run);
      if (this.background.size === 0 && this.poll !== undefined) {
        clearInterval(this.poll);
        this.poll = undefined;
      }
    });
  }

  private async reprocess(id: string, summaryOnly: boolean | undefined, normalize: boolean): Promise<MeetingReprocessReply> {
    const center = this.services?.center;
    if (center === undefined) return { started: false };
    const prepared = await center.prepareReprocess(id, summaryOnly, normalize);
    if (prepared === undefined) return { started: false };
    await this.host.reload();
    this.process(center, prepared);
    return { started: true };
  }

  private async importFile(path: string): Promise<MeetingImportReply> {
    const services = this.services;
    if (services === undefined) throw new Error(t("The app is still starting up. Try again in a moment."));
    if (!isImportable(path)) throw new Error(t("You can only import audio or video files."));
    let stats: Stats;
    try {
      stats = statSync(path);
    } catch {
      throw new Error(t("Couldn't find the file."));
    }
    if (!stats.isFile()) throw new Error(t("Couldn't find the file."));
    const id = newID();
    const micPath = await services.audioTools.importTrack(path, id);
    const duration = await services.probe.duration(micPath);
    const finished = await services.center.createImported({
      id, title: deletingPathExtension(lastPathComponent(path)).normalize("NFC"), micPath, source: path,
      startedAt: stats.birthtimeMs > 0 ? stats.birthtime : stats.mtime,
      ...(duration === undefined ? {} : { duration }),
    });
    await this.host.reload();
    this.process(services.center, finished);
    return { meetingID: id };
  }

  private async act(run: (center: MeetingCenter) => Promise<void>): Promise<void> {
    const center = this.services?.center;
    if (center === undefined) return;
    try {
      await run(center);
    } finally {
      await this.host.reload();
    }
  }

  private async deleteMeeting(id: string): Promise<MeetingDeleteReply> {
    await this.act((center) => center.deleteMeeting(id));
    return { deleted: this.find(id) === undefined };
  }

  private async detail(id: string): Promise<MeetingDetail> {
    const services = this.services;
    const meeting = services === undefined ? undefined : (await services.center.meetings()).find((candidate) => candidate.id === id);
    if (meeting === undefined) throw new Error(t("Couldn't find the meeting."));
    return meetingDetail(meeting);
  }

  private document(id: string, kind: "summary" | "transcript" | "markdown"): MeetingDocumentReply {
    const meeting = this.find(id);
    if (meeting === undefined) throw new Error(t("Couldn't find the meeting."));
    const text = kind === "summary"
      ? meeting.summary
      : kind === "transcript" ? MeetingDocument.transcriptText(meeting) : MeetingDocument.markdown(meeting);
    return { text, fileName: MeetingDocument.fileName(meeting) };
  }

  private registerIntents(): void {
    const intent = <A, R>(name: string, schema: z.ZodType<A>, handler: (args: A) => R): void => {
      this.host.intent(name, (args) => handler(parseArgs(name, schema, args)));
    };
    intent("meetings.detail", idArgs, ({ id }) => this.detail(id));
    intent("meetings.search", z.object({ query: z.string(), rerank: z.boolean().optional() }), ({ query, rerank }) =>
      searchValue(this.meetings, query, { rank: this.rank, rerank: rerank !== false, row: (meeting) => this.row(meeting) }));
    intent("meetings.document", z.object({ id: z.string(), kind: z.enum(["summary", "transcript", "markdown"]) }),
      ({ id, kind }) => this.document(id, kind));

    intent("meetings.start", z.object({ fromPrompt: z.boolean().optional() }).optional(),
      (args) => this.startRecording(args?.fromPrompt === true));
    intent("meetings.pause", none, () => this.setPaused(true));
    intent("meetings.resume", none, () => this.setPaused(false));
    intent("meetings.stop", none, () => this.stopRecording());
    intent("meetings.retryMic", none, () => this.retryMic());
    intent("meetings.dismissPrompt", none, () => this.prompt.dismiss());

    intent("meetings.reprocess", z.object({ id: z.string(), summaryOnly: z.boolean().optional(), normalize: z.boolean().optional() }),
      ({ id, summaryOnly, normalize }) => this.reprocess(id, summaryOnly, normalize === true));
    intent("meetings.import", z.object({ path: z.string().min(1) }), ({ path }) => this.importFile(path));
    intent("meetings.rename", z.object({ id: z.string(), title: z.string() }),
      ({ id, title }) => this.act((center) => center.renameMeeting(id, title)));
    intent("meetings.renameSpeaker", z.object({ id: z.string(), label: z.string(), name: z.string() }),
      ({ id, label, name }) => this.act((center) => center.renameSpeaker(id, label, name)));
    intent("meetings.delete", idArgs, ({ id }) => this.deleteMeeting(id));
  }

  async allMeetings(): Promise<Meeting[] | undefined> {
    return this.services?.center.meetings();
  }

}
