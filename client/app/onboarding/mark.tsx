import { MASCOT_BODY, MASCOT_EYES } from "../../core/session/mascot-shape.ts";

const VIEW_BOX = "4 5.5 40 40";
const EYE_SCALE = 1.12;
const EYE_RX = Number((MASCOT_EYES.rx * EYE_SCALE).toFixed(3));
const EYE_RY = Number((MASCOT_EYES.ry * EYE_SCALE).toFixed(3));

export function AppMark(props: { size?: number; motion?: "drop" | "working" | "still" }) {
  const size = props.size ?? 64;
  return (
    <span className="ob-mark" style={{ width: size, height: size }} role="img" aria-label="soguem" data-motion={props.motion ?? "still"}>
      <span className="ob-mark-figure" aria-hidden>
        <svg viewBox={VIEW_BOX} focusable="false">
          <path className="ob-mark-body" d={MASCOT_BODY} />
          {MASCOT_EYES.cx.map((cx) => <ellipse key={cx} className="ob-mark-eye" cx={cx} cy={MASCOT_EYES.cy} rx={EYE_RX} ry={EYE_RY} />)}
        </svg>
      </span>
    </span>
  );
}
