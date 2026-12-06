import { StatusDot } from "../../core/designsystem/index.ts";
import { useEffect, useRef } from "react";
import type { MeetingLevelEvent, RecordingClock } from "../../../shared/protocol/meetings.ts";
import { useCoreEvent } from "../../core/data/host.tsx";
import { useWidth } from "../../core/designsystem/chart/use-width.ts";
import { Text, Timer, useMediaQuery } from "../../core/designsystem/ui/index.ts";
import { elapsedSeconds } from "./helpers.ts";
import { clockText } from "../../../shared/time-text.ts";

const GAP = 2;

export function LevelMeter(props: { bars: number; height: number; barWidth?: number; active: boolean; paused?: boolean }) {
  const { bars, height, active } = props;
  const barWidth = props.barWidth ?? 2;
  const width = bars * barWidth + (bars - 1) * GAP;
  const canvas = useRef<HTMLCanvasElement>(null);
  const targets = useRef<number[]>(new Array<number>(bars).fill(0));
  const shown = useRef<number[]>(new Array<number>(bars).fill(0));
  const frame = useRef<number | undefined>(undefined);
  const reduced = useMediaQuery("(prefers-reduced-motion: reduce)");
  const paused = props.paused ?? false;
  if (targets.current.length !== bars) {
    const fit = (values: number[]) => (values.length > bars ? values.slice(values.length - bars) : [...new Array<number>(bars - values.length).fill(0), ...values]);
    targets.current = fit(targets.current);
    shown.current = fit(shown.current);
  }

  const draw = () => {
    frame.current = undefined;
    const element = canvas.current;
    const context = element?.getContext("2d");
    if (!element || !context) return;
    const scale = window.devicePixelRatio || 1;
    if (element.width !== Math.round(width * scale)) {
      element.width = Math.round(width * scale);
      element.height = Math.round(height * scale);
    }
    context.setTransform(scale, 0, 0, scale, 0, 0);
    context.clearRect(0, 0, width, height);
    context.fillStyle = getComputedStyle(element).color;
    let moving = false;
    for (let index = 0; index < bars; index += 1) {
      const target = targets.current[index] ?? 0;
      const current = shown.current[index] ?? 0;
      const next = reduced ? target : current + (target - current) * 0.35;
      shown.current[index] = Math.abs(target - next) < 0.004 ? target : next;
      if (shown.current[index] !== target) moving = true;
      const barHeight = Math.max(2, shown.current[index]! * height);
      const x = index * (barWidth + GAP);
      context.beginPath();
      context.roundRect(x, (height - barHeight) / 2, barWidth, barHeight, barWidth / 2);
      context.fill();
    }
    if (moving && active) frame.current = requestAnimationFrame(draw);
  };
  const drawRef = useRef(draw);
  drawRef.current = draw;

  useCoreEvent<MeetingLevelEvent>("meetings.level", ({ level }) => {
    targets.current.push(Math.min(Math.max(level, 0), 1));
    if (targets.current.length > bars) targets.current.shift();
    shown.current.push(0);
    if (shown.current.length > bars) shown.current.shift();
    if (active && frame.current === undefined) frame.current = requestAnimationFrame(() => drawRef.current());
  });

  useEffect(() => {
    if (active) drawRef.current();
    return () => {
      if (frame.current !== undefined) cancelAnimationFrame(frame.current);
      frame.current = undefined;
    };
  }, [active, paused, bars, height]);

  return <canvas ref={canvas} className="mt-meter" data-muted={paused} style={{ width, height }} aria-hidden="true" />;
}

export function FillMeter(props: { height: number; barWidth: number; active: boolean; paused?: boolean; className?: string }) {
  const [ref, width] = useWidth<HTMLDivElement>();
  const bars = Math.max(8, Math.floor((width + GAP) / (props.barWidth + GAP)));
  return (
    <div ref={ref} className={["mt-fill-meter", props.className].filter(Boolean).join(" ")} style={{ height: props.height }}>
      {width > 0 && <LevelMeter bars={bars} height={props.height} barWidth={props.barWidth} active={props.active} {...(props.paused !== undefined ? { paused: props.paused } : {})} />}
    </div>
  );
}

export function RecordingPulse(props: { active: boolean; label?: string }) {
  return <StatusDot role={props.active ? "red" : undefined} pulse={props.active} {...(props.label !== undefined ? { label: props.label } : {})} />;
}

export function Elapsed(props: {
  clock: RecordingClock; active: boolean; className?: string;
  type?: "body" | "large" | "supporting" | "display-2" | "display-3"; color?: "primary" | "secondary"; weight?: "normal" | "medium" | "semibold";
}) {
  const { clock, active } = props;
  const ticking = active && clock.pausedSince === undefined;
  const look = { type: props.type ?? "body", color: props.color ?? "primary", ...(props.weight !== undefined ? { weight: props.weight } : {}) } as const;
  const className = ["mt-timer", props.className].filter(Boolean).join(" ");
  return (
    <Text {...look} hasTabularNumbers className={className}>
      {ticking
        ? <Timer format="clock" startTime={Date.parse(clock.startedAt) + clock.pausedSeconds * 1000} type="inherit" color="inherit" />
        : <time>{clockText(elapsedSeconds(clock, Date.now()))}</time>}
    </Text>
  );
}
