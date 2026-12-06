import { useEffect, useState, type ReactNode } from "react";
import { SESSIONS_MOOD_TOPIC, type SessionMood } from "../../../shared/protocol/sessions.ts";
import { t } from "../../../shared/i18n.ts";
import { useTopic } from "../data/hooks.ts";
import { MASCOT_BODY, MASCOT_EYES } from "./mascot-shape.ts";
import "./mascot.css";

const RESTING: SessionMood = { kind: "resting", label: t("Resting") };

export function SessionMascot(props: { active: boolean }) {
  const mood = useTopic<SessionMood>(SESSIONS_MOOD_TOPIC) ?? RESTING;
  return <Mascot mood={mood} active={props.active} />;
}

type Gesture = "blink" | "breathe" | "look";
const GESTURE_MS: Record<Gesture, number> = { blink: 240, breathe: 3600, look: 4200 };
const RESTING_GESTURES: readonly (readonly [number, Gesture])[] = [[5000, "blink"], [6000, "breathe"], [6000, "blink"], [8000, "look"]];
const AWAKE_GESTURES: readonly (readonly [number, Gesture])[] = [[5200, "blink"]];

function still(): boolean {
  return document.documentElement.hasAttribute("data-window-idle")
    || document.visibilityState !== "visible"
    || window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

function useGesture(resting: boolean, active: boolean): Gesture | undefined {
  const [gesture, setGesture] = useState<Gesture>();
  useEffect(() => {
    if (!active) return undefined;
    const steps = resting ? RESTING_GESTURES : AWAKE_GESTURES;
    let index = 0;
    let timer: ReturnType<typeof setTimeout>;
    const wait = () => {
      const [pause, next] = steps[index % steps.length]!;
      index += 1;
      timer = setTimeout(() => {
        if (still()) { wait(); return; }
        setGesture(next);
        timer = setTimeout(() => { setGesture(undefined); wait(); }, GESTURE_MS[next]);
      }, pause);
    };
    wait();
    return () => {
      clearTimeout(timer);
      setGesture(undefined);
    };
  }, [resting, active]);
  return gesture;
}

function Layer(props: { className?: string; children: ReactNode }) {
  return (
    <span className={props.className === undefined ? "mascot-part" : `mascot-part ${props.className}`}>
      <svg className="mascot-part" viewBox="0 0 48 48" focusable="false">{props.children}</svg>
    </span>
  );
}

function Mascot(props: { mood: SessionMood; active: boolean }) {
  const [hop, setHop] = useState(0);
  const gesture = useGesture(props.mood.kind === "resting", props.active);
  return (
    <button
      type="button" className="mascot" data-mood={props.mood.kind} data-gesture={gesture} aria-label={t("soguem character · {label}", { label: props.mood.label })}
      onClick={() => setHop((count) => count + 1)}
    >
      <span className="mascot-stage" aria-hidden>
        <Layer className="mascot-shadow"><ellipse cx="24" cy="43.4" rx="13" ry="2.1" /></Layer>
        <span key={hop} className="mascot-part mascot-hop" data-hopping={hop > 0 ? "" : undefined}>
          <span className="mascot-part mascot-figure">
            <Layer><path className="mascot-body" d={MASCOT_BODY} /></Layer>
            <Eyes />
            <Props />
          </span>
        </span>
      </span>
    </button>
  );
}

function Eyes() {
  return (
    <span className="mascot-part mascot-gaze">
      <span className="mascot-part mascot-eyes-open">
        <Layer className="mascot-blink">
          {MASCOT_EYES.cx.map((cx) => <ellipse key={cx} className="mascot-eye" cx={cx} cy={MASCOT_EYES.cy} rx={MASCOT_EYES.rx} ry={MASCOT_EYES.ry} />)}
        </Layer>
      </span>
      <Layer className="mascot-eyes-happy">
        <path className="mascot-eye-line" d="M15.9 26.8 Q18.4 23 20.9 26.8" />
        <path className="mascot-eye-line" d="M27.1 26.8 Q29.6 23 32.1 26.8" />
      </Layer>
    </span>
  );
}

function Props() {
  return (
    <>
      <Layer className="mascot-prop mascot-laptop">
        <rect className="mascot-lid" x="12.6" y="29.6" width="22.8" height="12.2" rx="1.8" />
        <rect className="mascot-base" x="9.6" y="41.2" width="28.8" height="2" rx="1" />
      </Layer>
      <Layer className="mascot-prop mascot-alert">
        <path className="mascot-bubble" d="M37.4 1.6 H45 A2.4 2.4 0 0 1 47.4 4 V9.6 A2.4 2.4 0 0 1 45 12 H41.6 L39.6 14.4 L39.4 12 H37.4 A2.4 2.4 0 0 1 35 9.6 V4 A2.4 2.4 0 0 1 37.4 1.6 Z" />
        <path className="mascot-bang" d="M41.2 4.2 V8" />
        <circle className="mascot-bang-dot" cx="41.2" cy="10" r="0.9" />
      </Layer>
      <Layer className="mascot-prop mascot-drop"><path d="M38.6 14.2 C40.4 16.8 41 18 41 19 A2.4 2.4 0 0 1 36.2 19 C36.2 18 36.8 16.8 38.6 14.2 Z" /></Layer>
      <span className="mascot-part mascot-prop mascot-sparkles">
        <Layer className="mascot-spark"><path d="M40.6 4 L41.6 7.4 L45 8.4 L41.6 9.4 L40.6 12.8 L39.6 9.4 L36.2 8.4 L39.6 7.4 Z" /></Layer>
        <Layer className="mascot-spark mascot-spark-small"><path d="M8.2 9.4 L8.9 11.6 L11.1 12.3 L8.9 13 L8.2 15.2 L7.5 13 L5.3 12.3 L7.5 11.6 Z" /></Layer>
      </span>
    </>
  );
}
