export interface RecordingPause {
  accumulated: number;
  since?: Date;
}

export function newRecordingPause(): RecordingPause {
  return { accumulated: 0 };
}

export function isPaused(pause: RecordingPause): boolean {
  return pause.since !== undefined;
}

export function pauseAt(pause: RecordingPause, now: Date): void {
  if (pause.since !== undefined) return;
  pause.since = now;
}

export function resumeAt(pause: RecordingPause, now: Date): void {
  if (pause.since === undefined) return;
  pause.accumulated += Math.max(0, secondsBetween(pause.since, now));
  delete pause.since;
}

export function pauseTotal(pause: RecordingPause, now: Date): number {
  return pause.accumulated + (pause.since === undefined ? 0 : Math.max(0, secondsBetween(pause.since, now)));
}

function secondsBetween(from: Date, to: Date): number {
  return (to.getTime() - from.getTime()) / 1000;
}
