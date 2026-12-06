import { AsyncStream } from "./async-stream.ts";
import type { MeetingOrigin } from "./meeting.ts";
import type { CallSignaling } from "./ports.ts";

export interface CallDetection {
  readonly appName: string;
  readonly bundleID: string;
  readonly windowTitle: string;
}

export function suggestedTitle(detection: CallDetection): string {
  return detection.windowTitle === "" ? detection.appName : detection.windowTitle;
}

export function detectionOrigin(detection: CallDetection): MeetingOrigin {
  return { appName: detection.appName, bundleID: detection.bundleID, windowTitle: detection.windowTitle };
}

export function sameDetection(left: CallDetection | undefined, right: CallDetection | undefined): boolean {
  if (left === undefined || right === undefined) return left === right;
  return left.appName === right.appName && left.bundleID === right.bundleID && left.windowTitle === right.windowTitle;
}

const conferencingAppNames: Readonly<Record<string, string>> = {
  "com.google.Chrome": "Google Chrome",
  "com.apple.Safari": "Safari",
  "com.tinyspeck.slackmacgap": "Slack",
  "us.zoom.xos": "Zoom",
  "com.microsoft.teams2": "Microsoft Teams",
};

const riseSeconds = 1.5;
const fallSeconds = 15;
const pollSeconds = 1.5;

function cancellableSleep(seconds: number, signal: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    if (signal.aborted) {
      resolve();
      return;
    }
    const timer = setTimeout(done, seconds * 1000);
    function done(): void {
      clearTimeout(timer);
      signal.removeEventListener("abort", done);
      resolve();
    }
    signal.addEventListener("abort", done);
  });
}

export class CallDetector {
  private readonly signals: CallSignaling;
  private readonly pollInterval: number;
  private readonly now: () => Date;
  private readonly sleep: (seconds: number, signal: AbortSignal) => Promise<void>;
  private continuation: AsyncStream<CallDetection | undefined> | undefined;
  private polling: AbortController | undefined;
  private suppressed = false;
  private current: CallDetection | undefined;
  private candidate: CallDetection | undefined;
  private candidateSince: Date | undefined;
  private absentSince: Date | undefined;

  constructor(init: {
    signals: CallSignaling;
    pollInterval?: number;
    now?: () => Date;
    sleep?: (seconds: number, signal: AbortSignal) => Promise<void>;
  }) {
    this.signals = init.signals;
    this.pollInterval = init.pollInterval ?? pollSeconds;
    this.now = init.now ?? (() => new Date());
    this.sleep = init.sleep ?? cancellableSleep;
  }

  detections(): AsyncIterable<CallDetection | undefined> {
    const stream = new AsyncStream<CallDetection | undefined>();
    this.continuation?.finish();
    this.continuation = stream;
    this.startPolling();
    return stream;
  }

  setSuppressed(value: boolean): void {
    if (this.suppressed === value) return;
    this.suppressed = value;
    if (value) this.reset();
  }

  stop(): void {
    this.polling?.abort();
    this.polling = undefined;
    this.continuation?.finish();
    this.continuation = undefined;
  }

  private startPolling(): void {
    this.polling?.abort();
    const polling = new AbortController();
    this.polling = polling;
    void (async () => {
      while (!polling.signal.aborted) {
        await this.tick(this.now());
        await this.sleep(this.pollInterval, polling.signal);
      }
    })();
  }

  async tick(now: Date): Promise<void> {
    if (this.suppressed) return;
    const detected = await this.detect();
    if (detected !== undefined) {
      this.absentSince = undefined;
      if (!sameDetection(this.candidate, detected)) {
        this.candidate = detected;
        this.candidateSince = now;
      }
      if (!sameDetection(this.current, detected) && this.candidateSince !== undefined
        && secondsBetween(this.candidateSince, now) >= riseSeconds) {
        this.current = detected;
        this.continuation?.yield(detected);
      }
    } else {
      this.candidate = undefined;
      this.candidateSince = undefined;
      if (this.absentSince === undefined) this.absentSince = now;
      if (this.current !== undefined && secondsBetween(this.absentSince, now) >= fallSeconds) {
        this.current = undefined;
        this.continuation?.yield(undefined);
      }
    }
  }

  private async detect(): Promise<CallDetection | undefined> {
    const bundleID = await this.signals.conferencingAppOnMicrophone();
    if (bundleID === undefined) return undefined;
    const known = this.current ?? this.candidate;
    if (known !== undefined && known.bundleID === bundleID) return known;
    const window = await this.signals.conferencingWindow(bundleID);
    return {
      appName: window?.appName ?? conferencingAppNames[bundleID] ?? bundleID,
      bundleID,
      windowTitle: window?.title ?? "",
    };
  }

  private reset(): void {
    this.candidate = undefined;
    this.candidateSince = undefined;
    this.absentSince = undefined;
    if (this.current !== undefined) {
      this.current = undefined;
      this.continuation?.yield(undefined);
    }
  }
}

function secondsBetween(from: Date, to: Date): number {
  return (to.getTime() - from.getTime()) / 1000;
}
