import { constants } from "node:os";
import { processAlive } from "../../data/process-alive.ts";

export const SIGINT: number = constants.signals.SIGINT;
export const SIGTERM: number = constants.signals.SIGTERM;
export const SIGKILL: number = constants.signals.SIGKILL;

export interface ProcessSignal {
  pid: number;
  signal: number;
}

export const ClaudeSessionTermination = {
  gracePeriod: 3,

  interruptDelay: 0.6,

  interruptStep(pid: number, busy: boolean): ProcessSignal | undefined {
    if (!(pid > 0) || !busy) return undefined;
    return { pid, signal: SIGINT };
  },

  terminateStep(pid: number): ProcessSignal | undefined {
    if (!(pid > 0)) return undefined;
    return { pid, signal: SIGTERM };
  },

  escalationSteps(pid: number, isProcessAlive: (pid: number) => boolean): ProcessSignal[] {
    if (!(pid > 0) || !isProcessAlive(pid)) return [];
    return [{ pid, signal: SIGKILL }];
  },
} as const;

const ProcessReaper = {
  run(signals: readonly ProcessSignal[]): void {
    for (const signal of signals) {
      if (!Number.isInteger(signal.pid) || signal.pid <= 0) continue;
      try {
        process.kill(signal.pid, signal.signal);
      } catch {
      }
    }
  },
} as const;

export interface TerminationSeams {
  send(signal: ProcessSignal): void;
  sleep(milliseconds: number): Promise<void>;
  isProcessAlive(pid: number): boolean;
  now(): number;
}

const liveTerminationSeams: TerminationSeams = {
  send: (signal) => ProcessReaper.run([signal]),
  sleep: (milliseconds) => new Promise((resolve) => setTimeout(resolve, milliseconds)),
  isProcessAlive: processAlive,
  now: () => Date.now(),
};

const EXIT_POLL_MS = 120;
const KILL_WAIT_SECONDS = 1;

async function waitForExit(pid: number, timeoutSeconds: number, seams: TerminationSeams): Promise<boolean> {
  const deadline = seams.now() + timeoutSeconds * 1000;
  while (seams.now() < deadline) {
    if (!seams.isProcessAlive(pid)) return true;
    await seams.sleep(EXIT_POLL_MS);
  }
  return !seams.isProcessAlive(pid);
}

export async function signalUntilExit(
  pid: number, busy: boolean, seams: TerminationSeams = liveTerminationSeams,
): Promise<boolean> {
  const interrupt = ClaudeSessionTermination.interruptStep(pid, busy);
  if (interrupt) {
    seams.send(interrupt);
    await seams.sleep(ClaudeSessionTermination.interruptDelay * 1000);
  }
  const terminate = ClaudeSessionTermination.terminateStep(pid);
  if (terminate) seams.send(terminate);
  if (await waitForExit(pid, ClaudeSessionTermination.gracePeriod, seams)) return true;
  for (const step of ClaudeSessionTermination.escalationSteps(pid, seams.isProcessAlive)) seams.send(step);
  return waitForExit(pid, KILL_WAIT_SECONDS, seams);
}
