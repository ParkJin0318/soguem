import { useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { ResizeHandle, useResizable } from "../../core/designsystem/ui/index.ts";
import { cn } from "../../core/designsystem/cn.ts";
import { useResize } from "../../core/designsystem/use-resize.ts";
import { t } from "../../../shared/i18n.ts";

const SIDE_WIDTH = { default: 480, min: 340 } as const;
const MAIN_MIN = 360;
const SETTLE_MS = 400;

export function LearningSplit(props: { main: ReactNode; side: ReactNode; className?: string; sideOpen?: boolean }) {
  const open = props.sideOpen ?? true;
  const root = useRef<HTMLDivElement>(null);
  const [room, setRoom] = useState(Number.POSITIVE_INFINITY);
  useResize(root, (element) => setRoom(element.clientWidth));
  const region = useResizable({
    defaultSize: SIDE_WIDTH.default, minSize: SIDE_WIDTH.min, maxSize: Math.max(SIDE_WIDTH.min, room - MAIN_MIN), autoSaveId: "soguem.learning.tutor",
  });

  const [shown, setShown] = useState(open);
  const [moving, setMoving] = useState(false);
  if (shown !== open) {
    setShown(open);
    setMoving(true);
  }
  useEffect(() => {
    if (!moving) return undefined;
    const timer = window.setTimeout(() => setMoving(false), SETTLE_MS);
    return () => window.clearTimeout(timer);
  }, [moving, open, region.size]);

  const reset = () => {
    setMoving(true);
    region.resize(SIDE_WIDTH.default);
  };

  return (
    <div ref={root} className={cn("ln-panes-box", props.className)}>
      <div
        className="ln-panes" data-side={open ? undefined : "closed"} data-moving={moving && !region.props.isDragging ? "" : undefined}
        data-dragging={region.props.isDragging ? "" : undefined} style={{ "--ln-panes-side": `${region.size}px` } as CSSProperties}
      >
        <div className="ln-panes-main">{props.main}</div>
        <div className="ln-panes-grip" onDoubleClick={reset}>
          <ResizeHandle
            className="ln-panes-handle" direction="horizontal" hasDivider isReversed isAlwaysVisible={false}
            resizable={region.props} label={t("Resize the tutor panel")}
          />
        </div>
        <div className="ln-panes-side" inert={!open}>
          <div className="ln-panes-side-inner">{props.side}</div>
        </div>
      </div>
    </div>
  );
}
