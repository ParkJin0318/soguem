export const MARK_BODY = "M24 9.6 C34.2 9.6 41.4 18.4 42.3 28.2 C43 35.6 36.8 40.4 24 40.4 C11.2 40.4 5 35.6 5.7 28.2 C6.6 18.4 13.8 9.6 24 9.6 Z";
const EYE_SCALE = 1.12;
export const MARK_EYES = { cx: [18.4, 29.6], cy: 26, rx: 2.6 * EYE_SCALE, ry: 3.4 * EYE_SCALE } as const;
const VIEW_BOX = "4 5.5 40 40";

export function AppMark({ alert = false }: { alert?: boolean }) {
  return (
    <span className={`app-mark ${alert ? "alert" : ""}`} aria-hidden="true">
      <svg viewBox={VIEW_BOX} focusable="false">
        <path className="app-mark-body" d={MARK_BODY} />
        {MARK_EYES.cx.map((cx) => <ellipse key={cx} className="app-mark-eye" cx={cx} cy={MARK_EYES.cy} rx={MARK_EYES.rx} ry={MARK_EYES.ry} />)}
      </svg>
      <span className="app-mark-alert">!</span>
    </span>
  );
}
