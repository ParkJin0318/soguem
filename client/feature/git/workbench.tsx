import type { ReactNode } from "react";
import { ResizeHandle, useEntryAnimation, useResizable } from "../../core/designsystem/ui/index.ts";
import { cn } from "../../core/designsystem/cn.ts";
import { t } from "../../../shared/i18n.ts";

const INSPECTOR_WIDTH = { default: 320, min: 260, max: 520 } as const;

export function Workbench(props: { editor: ReactNode; inspector: ReactNode; label: string }) {
  const region = useResizable({
    defaultSize: INSPECTOR_WIDTH.default, minSize: INSPECTOR_WIDTH.min, maxSize: INSPECTOR_WIDTH.max, autoSaveId: "soguem.git.inspector",
  });
  const entry = useEntryAnimation("fadeIn");
  return (
    <div className="git-workbench">
      <div className="git-editor">{props.editor}</div>
      <ResizeHandle
        className="git-inspector-handle" direction="horizontal" hasDivider isReversed isAlwaysVisible={false}
        resizable={region.props} label={t("Resize {label}", { label: props.label })}
      />
      <aside className={cn("git-inspector", entry)} aria-label={props.label} style={{ ["--git-inspector-width" as string]: `${region.size}px` }}>
        {props.inspector}
      </aside>
    </div>
  );
}

export function EntryPane(props: { className: string; children: ReactNode }) {
  const entry = useEntryAnimation("fadeIn");
  return <div className={cn(props.className, entry)}>{props.children}</div>;
}
