import type { HTMLAttributes, ReactNode } from "react";
import { cn } from "./cn.ts";
import { useEntryAnimation, type EntryAnimationPreset } from "./ui/hooks.ts";

export function Appear(props: HTMLAttributes<HTMLDivElement> & { preset?: EntryAnimationPreset; children?: ReactNode }) {
  const { preset, className, children, ...rest } = props;
  const entry = useEntryAnimation(preset ?? "fadeIn");
  return <div {...rest} className={cn(className, entry) || undefined}>{children}</div>;
}
