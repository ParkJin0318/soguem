import { useEffect, useRef, useState } from "react";
import { useMediaQuery } from "../designsystem/ui/hooks.ts";

export const PACE = { stepChars: 22, targetLagMs: 550, minStepMs: 25, maxStepMs: 150, rejoinAboveChars: 600 } as const;

const WORD_REACH = 24;

export function paceStep(text: string, shown: number): { end: number; wait: number } {
  const backlog = text.length - shown;
  if (backlog <= 0) return { end: text.length, wait: 0 };
  const wait = Math.min(PACE.maxStepMs, Math.max(PACE.minStepMs, (PACE.targetLagMs * PACE.stepChars) / backlog));
  const chars = Math.max(PACE.stepChars, Math.ceil((backlog * PACE.minStepMs) / PACE.targetLagMs));
  let end = Math.min(text.length, shown + chars);
  if (end < text.length && !/\s/.test(text[end - 1]!)) {
    const rest = text.slice(end, end + WORD_REACH + 1);
    const gap = rest.search(/\s/);
    if (gap >= 0) end += gap;
    else if (end + rest.length >= text.length) {
      const back = text.lastIndexOf(" ", end - 1);
      const line = text.lastIndexOf("\n", end - 1);
      const boundary = Math.max(back, line) + 1;
      if (boundary > shown) end = boundary;
    }
  }
  const code = text.charCodeAt(end - 1);
  if (end < text.length && code >= 0xd800 && code <= 0xdbff) end += 1;
  return { end, wait };
}

export function usePacedText(text: string, streaming: boolean, active: boolean): { text: string; streaming: boolean } {
  const [shown, setShown] = useState(text.length);
  const latest = useRef(text);
  const previous = useRef(text);
  const current = useRef(shown);
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  const reduced = useMediaQuery("(prefers-reduced-motion: reduce)");
  const paced = active && !reduced;

  latest.current = text;
  const reveal = (end: number): void => {
    current.current = end;
    setShown(end);
  };

  useEffect(() => {
    const arrived = text.length - previous.current.length;
    previous.current = text;
    const backlog = text.length - current.current;
    const join = !paced || backlog < 0
      || (arrived > PACE.rejoinAboveChars && backlog > PACE.rejoinAboveChars)
      || (!streaming && backlog > PACE.rejoinAboveChars);
    if (join) {
      clearTimeout(timer.current);
      timer.current = undefined;
      reveal(text.length);
      return;
    }
    if (timer.current !== undefined || backlog === 0) return;
    const tick = (): void => {
      timer.current = undefined;
      const full = latest.current;
      if (current.current >= full.length) return;
      const step = paceStep(full, current.current);
      reveal(step.end);
      if (step.end < full.length) timer.current = setTimeout(tick, step.wait);
    };
    tick();
  }, [text, streaming, paced]);

  useEffect(() => () => {
    clearTimeout(timer.current);
    timer.current = undefined;
  }, []);

  const visible = Math.min(shown, text.length);
  return { text: visible >= text.length ? text : text.slice(0, visible), streaming: streaming || visible < text.length };
}
