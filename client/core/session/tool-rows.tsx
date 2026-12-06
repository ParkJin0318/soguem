import { memo, useState, type ReactNode } from "react";
import { Code, FileText, Hand, PlusSquare, type LucideIcon } from "lucide-react";
import { Card, Icon } from "../designsystem/ui/index.ts";
import type { ToolCall } from "../../../shared/session/conversation-model.ts";
import { toolRunState } from "../../../shared/session/conversation-presentation.ts";
import { t } from "../../../shared/i18n.ts";
import { jobj } from "../../../shared/session/json-value.ts";
import { ToolCatalog, type ToolDisplay } from "../../../shared/session/tool-catalog.ts";
import { ToolPresentation } from "../../../shared/session/tool-presentation.ts";
import {
  DurationFormat, editSummaryAdded, editSummaryRemoved, fileName as summaryFileName,
  type EditSummary, type ToolGroup,
} from "../../../shared/session/transcript-layout.ts";
import { CopyButton, Spinner, useNow } from "../designsystem/index.ts";
import { CodeBlock, CodeText, DiffView, OutputLines } from "./code.tsx";
import { prettyJSON } from "./local.ts";
import { useFileOpener } from "./review-state.ts";
import { SessionImages } from "./session-image.tsx";

type HeaderState = { kind: "running"; detail?: string } | { kind: "waiting" } | { kind: "done" } | { kind: "failed" };

function ToolHeader(props: {
  verb: string;
  target?: string;
  badge?: string;
  state: HeaderState;
  duration?: number;
  startedAt?: number;
  active?: boolean;
  isExpanded: boolean;
  onToggle: () => void;
  group?: boolean;
}) {
  const kind = props.state.kind;
  return (
    <button type="button" className="ss-tool-head" aria-expanded={props.isExpanded} onClick={props.onToggle}>
      <span className="ss-tool-status" data-state={kind}>
        {kind === "running" ? <Spinner size={12} />
          : kind === "waiting" ? <Hand size={12} />
          : kind === "failed" ? <Icon icon="error" size="xsm" color="inherit" />
          : <Icon icon={props.group === true ? "wrench" : "success"} size="xsm" color="inherit" />}
      </span>
      <span className="ss-tool-verb">{props.verb}</span>
      {props.target !== undefined && props.target !== "" && <span className="ss-tool-target truncate">{props.target}</span>}
      {props.badge !== undefined && <span className="ss-tool-badge" data-added={props.badge.startsWith("+")}>{props.badge}</span>}
      {props.state.kind === "running" && (
        <span className="ss-tool-state">
          {props.state.detail !== undefined && <span className="ss-tool-progress">{props.state.detail}</span>}
          {props.startedAt !== undefined && <RunningElapsed startedAt={props.startedAt} active={props.active !== false} />}
        </span>
      )}
      {kind === "waiting" && <span className="ss-tool-state ss-tool-waiting">{t("Awaiting approval")}</span>}
      {props.duration !== undefined && props.duration >= 0.5 && kind === "done" && (
        <span className="ss-tool-duration">{DurationFormat.short(props.duration)}</span>
      )}
      <span className="ss-tool-chevron"><Icon icon="chevronDown" size="xsm" color="inherit" /></span>
    </button>
  );
}

const ELAPSED_AFTER_SECONDS = 3;

export function RunningElapsed(props: { startedAt: number; active: boolean }) {
  const now = useNow(props.active, 1000);
  const seconds = Math.floor((now - props.startedAt) / 1000);
  if (seconds < ELAPSED_AFTER_SECONDS) return null;
  return <span className="ss-digits">{seconds < 60 ? t("{seconds}s", { seconds }) : DurationFormat.short(seconds)}</span>;
}

function headerState(call: ToolCall): HeaderState {
  const state = toolRunState(call);
  return state.kind === "composing" ? { kind: "running" } : state;
}

export const ToolCallRow = memo(function ToolCallRow(props: {
  call: ToolCall;
  duration?: number;
  startedAt?: number;
  active?: boolean;
  isExpanded: boolean;
  onToggle: (id: string) => void;
}) {
  const { call } = props;
  const display = ToolCatalog.display(call);
  const isExpanded = props.isExpanded;
  const failedTail = !isExpanded && call.state === "failed" && call.result !== undefined && call.result !== "";
  return (
    <div className="ss-tool">
      <ToolHeader
        verb={display.verb} target={display.target} badge={display.badge}
        state={headerState(call)} duration={props.duration} isExpanded={isExpanded}
        startedAt={props.startedAt} active={props.active}
        onToggle={() => props.onToggle(call.toolUseID)}
      />
      {isExpanded && (
        <div className="ss-tool-body">
          <ToolBody call={call} display={display} />
          <SessionImages images={call.resultImages} />
        </div>
      )}
      {failedTail && <div className="ss-tool-body"><OutputLines text={call.result!} isError tailLines={4} /></div>}
    </div>
  );
});

export const ToolGroupRow = memo(function ToolGroupRow(props: { group: ToolGroup; isExpanded: boolean; onToggle: (id: string) => void }) {
  const { group } = props;
  return (
    <div className="ss-tool">
      <ToolHeader
        verb={group.summary} target={group.isRunning ? group.activity : undefined} group
        state={group.isRunning ? { kind: "running" } : group.hasFailure ? { kind: "failed" } : { kind: "done" }}
        duration={group.duration} isExpanded={props.isExpanded} onToggle={() => props.onToggle(group.id)}
      />
    </div>
  );
});

function ToolBody(props: { call: ToolCall; display: ToolDisplay }) {
  const { call, display } = props;
  const failed = call.state === "failed";
  switch (display.body) {
    case "shell": {
      const command = ToolPresentation.command(call.input, call.facts) ?? "";
      return (
        <div className="vstack">
          <div className="code-surface ss-command">
            <span className="ss-command-prompt">$</span>
            <span className="ss-command-text selectable">{command}</span>
            <span className="ss-command-copy"><CopyButton text={command} /></span>
          </div>
          {call.result !== undefined && call.result !== "" && <OutputLines text={call.result} isError={failed} />}
        </div>
      );
    }
    case "diff": {
      const path = ToolCatalog.callPath(call);
      const lines = ToolCatalog.diffLines(call);
      return (
        <div className="vstack">
          {path !== undefined && <PathLine path={path} line={ToolCatalog.callLine(call)} />}
          {lines !== undefined && <DiffView lines={lines} />}
          {failed && call.result !== undefined && <OutputLines text={call.result} isError />}
        </div>
      );
    }
    case "read":
      return <ReadPreview call={call} />;
    case "search": case "web": case "tasks": case "generic": {
      const object = jobj(call.input);
      return (
        <div className="vstack">
          {call.state === "composing" && call.partialInput !== ""
            ? <CodeText text={call.partialInput} />
            : display.body === "generic" && object !== undefined && Object.keys(object).length > 0
              ? <CodeText text={prettyJSON(call.input)} />
              : null}
          {call.result !== undefined && call.result !== "" && <OutputLines text={call.result} isError={failed} />}
        </div>
      );
    }
  }
}

function PathLine(props: { path: string; line?: number | undefined }) {
  const open = useFileOpener();
  if (open === undefined) return <div className="ss-path selectable" title={props.path}><bdi>{props.path}</bdi></div>;
  return (
    <button
      type="button" className="ss-path ss-path-link" title={props.line === undefined ? t("View whole file") : t("View file · line {line}", { line: props.line })}
      onClick={() => open(props.path, props.line)}
    >
      <bdi>{props.path}</bdi>
    </button>
  );
}

function ReadPreview(props: { call: ToolCall }) {
  const { call } = props;
  const path = ToolCatalog.callPath(call);
  if (path === undefined && (call.result === undefined || call.result === "")) return null;
  return (
    <div className="vstack">
      {path !== undefined && <PathLine path={path} line={ToolCatalog.callLine(call)} />}
      {call.result !== undefined && call.result !== "" && <OutputLines text={call.result} isError={call.state === "failed"} />}
    </div>
  );
}

export function renderCode(code: string, language: string | undefined): ReactNode {
  return <CodeBlock code={code} language={language} />;
}

const COLLAPSED_FILES = 3;

export const EditSummaryCard = memo(function EditSummaryCard(props: { summary: EditSummary }) {
  const { summary } = props;
  const [showAll, setShowAll] = useState(false);
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set());
  const files = showAll ? summary.files : summary.files.slice(0, COLLAPSED_FILES);
  const toggle = (path: string) => setExpanded((previous) => {
    const next = new Set(previous);
    if (!next.delete(path)) next.add(path);
    return next;
  });
  return (
    <Card className="ss-edits" padding={0}>
      <EditRow icon={PlusSquare} title={t("Edited {filesCount, plural, one {# file} other {# files}}", { filesCount: summary.files.length })} added={editSummaryAdded(summary)} removed={editSummaryRemoved(summary)} expanded={showAll} onClick={() => setShowAll((value) => !value)} />
      {files.map((file) => {
        const name = summaryFileName(file);
        const open = expanded.has(file.path);
        return (
          <div key={file.path}>
            <EditRow icon={/\.(md|txt|rst)$/i.test(name) ? FileText : Code} title={name} hint={file.path} added={file.added} removed={file.removed} expanded={open} onClick={() => toggle(file.path)} />
            {open && (
              <div className="ss-edits-diffs">
                {file.calls.map((call) => {
                  const lines = ToolCatalog.diffLines(call);
                  return lines === undefined ? null : <DiffView key={call.toolUseID} lines={lines} />;
                })}
              </div>
            )}
          </div>
        );
      })}
      {summary.files.length > COLLAPSED_FILES && !showAll && (
        <EditRow title={t("Show {filesCount} more", { filesCount: summary.files.length - COLLAPSED_FILES })} onClick={() => setShowAll(true)} />
      )}
    </Card>
  );
});

function EditRow(props: { icon?: LucideIcon; title: string; hint?: string; added?: number; removed?: number; expanded?: boolean; onClick: () => void }) {
  const Icon_ = props.icon;
  return (
    <button type="button" className="ss-edits-row" title={props.hint} aria-expanded={props.expanded === true} onClick={props.onClick}>
      <span className="ss-edits-icon">{Icon_ && <Icon_ size={14} />}</span>
      <span className="truncate ss-edits-title">{props.title}</span>
      <span className="spacer" />
      {props.added !== undefined && props.removed !== undefined && (
        <span className="ss-edits-stats"><span className="ss-added">+{props.added}</span> <span className="ss-removed">−{props.removed}</span></span>
      )}
      <span className="ss-tool-chevron"><Icon icon="chevronDown" size="xsm" color="inherit" /></span>
    </button>
  );
}
