import type { HTMLAttributes, ReactNode } from "react";
import { cn } from "./cn.ts";
import { useEntryAnimation, type EntryAnimationPreset } from "./ui/hooks.ts";

const STAGGER_STEP_MS = 40;
const STAGGER_STEPS = 3;

export function Appear(props: HTMLAttributes<HTMLDivElement> & { preset?: EntryAnimationPreset; index?: number; children?: ReactNode }) {
  const { preset, index, className, style, children, ...rest } = props;
  const entry = useEntryAnimation(preset ?? "slideUp");
  const delay = entry === undefined || index === undefined || index <= 0 ? 0 : Math.min(Math.floor(index), STAGGER_STEPS) * STAGGER_STEP_MS;
  return (
    <div {...rest} className={cn(className, entry) || undefined} style={delay > 0 ? { ...style, animationDelay: `${delay}ms`, animationFillMode: "backwards" } : style}>
      {children}
    </div>
  );
}
