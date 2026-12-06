import { t } from "../i18n.ts";

export const QUIT_CONTINUATION = {
  prompt: "The app was quit while you were working. Please continue from where you left off.",
  get display() { return t("Continuing the work that stopped while the app was closed."); },
} as const;

export const SLEEP_CONTINUATION = {
  prompt: "My computer went to sleep while you were working. Please continue from where you left off.",
  get display() { return t("Continuing the work that was cut off while the Mac was asleep."); },
} as const;

const CONTINUATIONS = [QUIT_CONTINUATION, SLEEP_CONTINUATION];

export function autoContinuationDisplay(text: string): string | undefined {
  return CONTINUATIONS.find((entry) => entry.prompt === text)?.display;
}
