import { createContext, use, useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type HTMLAttributes, type ReactNode } from "react";
import { cn } from "../cn.ts";

const RISE_STEPS = 12;
const RISE_SEATS = 40;
const RISE_BATCH_MS = 160;
const RISE_STEP_MS = 40;
const RISE_MS = 240;
const RISE_SLACK_MS = 120;
const FRESH_MS = 1_800;
const POP_MS = 400;

export interface RiseProps { className?: string; style?: CSSProperties }

interface RiseSeats { open: boolean; next: number; taken: Map<string, number>; timer: ReturnType<typeof setTimeout> | undefined }
interface RiseClaim { seats: RiseSeats | null; index: number }

const RiseContext = createContext<RiseSeats | null>(null);
const NO_RISE: RiseProps = Object.freeze({});

function openSeats(from: number = 0): RiseSeats {
  return { open: true, next: Math.max(0, from), taken: new Map(), timer: undefined };
}

function takeSeat(seats: RiseSeats | null, id: string): RiseClaim | undefined {
  if (seats === null || !seats.open) return undefined;
  const had = seats.taken.get(id);
  if (had !== undefined) return { seats, index: had };
  if (seats.taken.size >= RISE_SEATS) return undefined;
  const index = seats.next++;
  seats.taken.set(id, index);
  return { seats, index };
}

function closeSoon(seats: RiseSeats): void {
  if (!seats.open || seats.timer !== undefined) return;
  seats.timer = setTimeout(() => {
    seats.open = false;
    seats.taken.clear();
  }, RISE_BATCH_MS);
}

export function riseStyle(index: number): CSSProperties {
  return { "--ui-i": Math.max(0, Math.min(Math.floor(index), RISE_STEPS)) } as CSSProperties;
}

export function RiseScope(props: { on?: unknown; off?: boolean; from?: number; children?: ReactNode }) {
  const [held, setHeld] = useState(() => ({ on: props.on, seats: openSeats(props.from) }));
  if (!Object.is(held.on, props.on)) setHeld({ on: props.on, seats: openSeats(props.from) });
  return <RiseContext value={props.off === true ? null : held.seats}>{props.children}</RiseContext>;
}

export function useRise(index?: number): RiseProps {
  const seats = use(RiseContext);
  const id = useId();
  const [claim, setClaim] = useState<RiseClaim | undefined>(() => (index === undefined ? takeSeat(seats, id) : { seats: null, index }));
  useEffect(() => {
    if (claim === undefined) return undefined;
    if (claim.seats !== null) closeSoon(claim.seats);
    const timer = setTimeout(() => setClaim(undefined), Math.min(claim.index, RISE_STEPS) * RISE_STEP_MS + RISE_MS + RISE_SLACK_MS);
    return () => clearTimeout(timer);
  }, [claim]);
  return claim === undefined ? NO_RISE : { className: "ui-rise", style: riseStyle(claim.index) };
}

export function useRiseTogether(): boolean {
  const seats = use(RiseContext);
  const [rising, setRising] = useState(() => seats !== null && seats.open);
  useEffect(() => {
    if (!rising) return undefined;
    if (seats !== null) closeSoon(seats);
    const timer = setTimeout(() => setRising(false), RISE_STEPS * RISE_STEP_MS + RISE_MS + RISE_SLACK_MS);
    return () => clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [rising]);
  return rising;
}

export function Rise(props: HTMLAttributes<HTMLDivElement> & { index?: number }) {
  const { index, className, style, ...rest } = props;
  const rise = useRise(index);
  return <div {...rest} className={cn(className, rise.className) || undefined} style={rise.style === undefined ? style : { ...style, ...rise.style }} />;
}

export function useSwap(on: unknown): string | undefined {
  const [held, setHeld] = useState({ on, turn: 0 });
  if (!Object.is(held.on, on)) setHeld({ on, turn: held.turn + 1 });
  return held.turn === 0 ? undefined : held.turn % 2 === 1 ? "ui-swap" : "ui-swap ui-swap-again";
}

export function Swap(props: HTMLAttributes<HTMLDivElement> & { on: unknown }) {
  const { on, className, ...rest } = props;
  return <div {...rest} className={cn(className, useSwap(on)) || undefined} />;
}

export function replaySwap(element: Element | null): void {
  if (element === null) return;
  const again = element.classList.contains("ui-swap") && !element.classList.contains("ui-swap-again");
  element.classList.add("ui-swap");
  element.classList.toggle("ui-swap-again", again);
}

export function useSwapPanel(value: string, panelOf: () => string | null | undefined): void {
  const shown = useRef(value);
  const find = useRef(panelOf);
  find.current = panelOf;
  useLayoutEffect(() => {
    if (shown.current === value) return;
    shown.current = value;
    const id = find.current();
    if (id != null && id !== "") replaySwap(document.getElementById(id));
  }, [value]);
}

export function usePop(on: boolean): string | undefined {
  const [held, setHeld] = useState({ on, popped: false });
  if (held.on !== on) setHeld({ on, popped: on });
  const popped = held.popped;
  useEffect(() => {
    if (!popped) return undefined;
    const timer = setTimeout(() => setHeld((now) => (now.popped ? { on: now.on, popped: false } : now)), POP_MS);
    return () => clearTimeout(timer);
  }, [popped]);
  return popped ? "ui-check-pop" : undefined;
}

export function useFresh(ids: readonly string[], scope: string = "", ms: number = FRESH_MS): ReadonlySet<string> {
  const known = useRef<{ scope: string; ids: Set<string> } | undefined>(undefined);
  const [fresh, setFresh] = useState<ReadonlySet<string>>(new Set());
  const key = ids.join("\n");
  useEffect(() => {
    const before = known.current;
    known.current = { scope, ids: new Set(ids) };
    if (before === undefined || before.scope !== scope) return undefined;
    const added = ids.filter((id) => !before.ids.has(id));
    if (added.length === 0) return undefined;
    setFresh(new Set(added));
    const timer = window.setTimeout(() => setFresh(new Set()), ms);
    return () => window.clearTimeout(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [key, scope, ms]);
  return fresh;
}

export function ProgressRing(props: { value: number; size?: number; stroke?: number; label?: string; className?: string; children?: ReactNode }) {
  const size = props.size ?? 36;
  const stroke = props.stroke ?? 3;
  const radius = (size - stroke) / 2;
  const around = 2 * Math.PI * radius;
  const value = Math.max(0, Math.min(1, Number.isFinite(props.value) ? props.value : 0));
  return (
    <span
      className={cn("ui-ring", props.className)} style={{ width: size, height: size }} role="img" aria-label={props.label}
      {...(value >= 1 ? { "data-done": "" } : {})}
    >
      <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} aria-hidden="true">
        <circle className="ui-ring-track" cx={size / 2} cy={size / 2} r={radius} strokeWidth={stroke} />
        <circle
          className="ui-ring-value" cx={size / 2} cy={size / 2} r={radius} strokeWidth={stroke}
          strokeDasharray={around} strokeDashoffset={around * (1 - value)}
        />
      </svg>
      {props.children !== undefined && <span className="ui-ring-label">{props.children}</span>}
    </span>
  );
}
