import { useId, type ReactNode } from "react";
import { Info } from "lucide-react";
import { cn } from "./cn.ts";
import { FieldScope } from "./kit.tsx";
import { Banner } from "./ui/index.ts";

function HelpMark(props: { help: string }) {
  return (
    <span className="inline-flex size-4 items-center justify-center text-ink-tertiary" title={props.help} aria-label={props.help} role="img">
      <Info size={14} aria-hidden="true" />
    </span>
  );
}

export function FormRow(props: { label: string; hint?: string; help?: string; children: ReactNode }) {
  const id = useId();
  return (
    <div className="form-row">
      <div className="flex min-w-0 flex-col gap-0.5">
        <label htmlFor={id} className="flex items-center gap-1 text-body font-medium text-ink">
          <span className="truncate">{props.label}</span>
          {props.help !== undefined && <HelpMark help={props.help} />}
        </label>
        {props.hint !== undefined && <span className="text-meta text-ink-secondary">{props.hint}</span>}
      </div>
      <div className="form-control flex min-w-0">
        <FieldScope id={id}>{props.children}</FieldScope>
      </div>
    </div>
  );
}

export function ToggleRow(props: { label: string; hint?: string; help?: string; checked: boolean; onChange: (checked: boolean) => void }) {
  const id = useId();
  return (
    <div className="flex min-h-11 items-center gap-3 py-1.5" data-toggle="true">
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <label htmlFor={id} className="flex items-center gap-1 text-item text-ink">
          <span>{props.label}</span>
          {props.help !== undefined && <HelpMark help={props.help} />}
        </label>
        {props.hint !== undefined && <span className="text-body text-ink-secondary">{props.hint}</span>}
      </div>
      <button
        id={id} type="button" role="switch" aria-checked={props.checked} data-size="sm" className={cn("ui-switch")}
        onClick={() => props.onChange(!props.checked)}
      />
    </div>
  );
}

export function NoticeBar(props: { children: ReactNode }) {
  return <Banner className="notice-bar" status="info" title={<span className="selectable">{props.children}</span>} />;
}

export function ProblemRow(props: { label?: string; children: ReactNode }) {
  const body = <span className="selectable">{props.children}</span>;
  return props.label === undefined
    ? <Banner className="status-row" status="error" title={body} />
    : <Banner className="status-row" status="error" title={props.label} description={body} />;
}
