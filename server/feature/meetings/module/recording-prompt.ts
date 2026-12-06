import type { MeetingPrompt } from "../../../../shared/protocol/meetings.ts";
import { sameDetection, suggestedTitle, type CallDetection, type CallDetector } from "../call-detector.ts";
import type { ScheduledMeeting } from "../scheduled-meeting.ts";
import { t } from "../../../../shared/i18n.ts";

export class RecordingPrompt {
  private callRun = 0;
  private detectedCall: CallDetection | undefined;
  private dismissedCall: CallDetection | undefined;
  private scheduledMeeting: ScheduledMeeting | undefined;
  private readonly dismissedScheduleIDs = new Set<string>();

  constructor(private readonly onChange: () => void) {}

  watch(detector: CallDetector): void {
    this.callRun += 1;
    const run = this.callRun;
    this.detectedCall = undefined;
    this.dismissedCall = undefined;
    const detections = detector.detections();
    void (async () => {
      for await (const detection of detections) {
        if (run !== this.callRun) return;
        this.detectedCall = detection;
        if (detection === undefined) this.dismissedCall = undefined;
        this.onChange();
      }
    })().catch(() => {});
  }

  stop(): void {
    this.callRun += 1;
  }

  offerScheduled(meeting: ScheduledMeeting | undefined): void {
    if (meeting?.id === this.scheduledMeeting?.id && meeting?.title === this.scheduledMeeting?.title) return;
    this.scheduledMeeting = meeting;
    this.onChange();
  }

  dismiss(): void {
    this.dismissedCall = this.detectedCall;
    if (this.scheduledMeeting !== undefined) this.dismissedScheduleIDs.add(this.scheduledMeeting.id);
    this.onChange();
  }

  take(fromPrompt: boolean): { call?: CallDetection; scheduled?: ScheduledMeeting } {
    const call = fromPrompt ? this.pendingCall() : undefined;
    const scheduled = fromPrompt ? this.pendingScheduled() : undefined;
    if (scheduled !== undefined) this.dismissedScheduleIDs.add(scheduled.id);
    this.detectedCall = undefined;
    return { ...(call !== undefined ? { call } : {}), ...(scheduled !== undefined ? { scheduled } : {}) };
  }

  value(recording: boolean): MeetingPrompt | undefined {
    if (recording) return undefined;
    const scheduled = this.pendingScheduled();
    if (scheduled !== undefined) return { kind: "scheduled", title: scheduled.title, dismissLabel: t("Ignore this meeting") };
    const call = this.pendingCall();
    if (call !== undefined) return { kind: "call", title: suggestedTitle(call), dismissLabel: t("Ignore this call") };
    return undefined;
  }

  private pendingCall(): CallDetection | undefined {
    if (this.detectedCall === undefined || sameDetection(this.detectedCall, this.dismissedCall)) return undefined;
    return this.detectedCall;
  }

  private pendingScheduled(): ScheduledMeeting | undefined {
    if (this.scheduledMeeting === undefined || this.dismissedScheduleIDs.has(this.scheduledMeeting.id)) return undefined;
    return this.scheduledMeeting;
  }
}
