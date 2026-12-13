import { useEffect, useState } from "react";
import { ArrowLeft, ChevronRight, CircleCheck, CircleStop, CircleX, Layers, Square, X } from "lucide-react";
import type { SessionHead } from "../../../shared/protocol/sessions.ts";
import type { BackgroundWorkRow, BackgroundWorkState } from "../../../shared/session/background-work.ts";
import type { ConversationItem } from "../../../shared/session/conversation-model.ts";
import { subagentView } from "../../../shared/session/subagent-view.ts";
import { t } from "../../../shared/i18n.ts";
import { SegmentedControl, SegmentedControlItem, Text } from "../designsystem/ui/index.ts";
import { Chip, cn, Empty, IconButton, Spinner, useSwap } from "../designsystem/index.ts";
import { BackgroundOutput } from "./background-output.tsx";
import { PanelRow, PanelToggleButton } from "./panels.tsx";
import { tasksPanel, useTasksPanel } from "./tasks-panel-state.ts";
import { TasksTimeline } from "./tasks-timeline.tsx";
import { Transcript } from "./transcript.tsx";
import { useSessionIntent } from "./use-session.ts";

const STATE_LABELS: Record<BackgroundWorkState, string> = {
  running: t("Running"), done: t("Done"), stopped: t("Stopped"), failed: t("Failed"),
};

export function TasksToggle(props: { sessionID: string; head: SessionHead | undefined }) {
  const list = props.head?.backgroundTasks;
  const panel = useTasksPanel(props.sessionID);
  if (list === undefined && !panel.open) return null;
  const running = list?.running.length ?? 0;
  const total = (list?.running.length ?? 0) + (list?.finished.length ?? 0);
  return (
    <PanelToggleButton
      label={t("Background tasks")} pressed={panel.open} icon={running > 0 ? <Spinner size={14} /> : <Layers size={16} />}
      onToggle={() => tasksPanel(props.sessionID).toggle()}
    >
      {total > 0 && <Text type="supporting" color="secondary" hasTabularNumbers>{running > 0 ? running : total}</Text>}
    </PanelToggleButton>
  );
}

export function TasksPanel(props: {
  sessionID: string; head: SessionHead; items: readonly ConversationItem[]; active: boolean;
}) {
  const { sessionID, head, items } = props;
  const panel = useTasksPanel(sessionID);
  const state = tasksPanel(sessionID);
  const intent = useSessionIntent();
  const list = head.backgroundTasks;
  const activeAgentID = panel.agentStack.at(-1);
  const swap = useSwap(panel.view);

  if (activeAgentID !== undefined) {
    return (
      <SubagentDrilldown
        sessionID={sessionID} head={head} items={items} toolUseID={activeAgentID}
        active={props.active}
        onBack={() => state.popAgent()}
        onClose={() => state.set({ open: false })}
      />
    );
  }

  return (
    <aside className="ss-review ss-task-panel" aria-label={t("Background tasks")}>
      <div className="ss-review-head">
        <Text type="label" weight="semibold">{t("Tasks")}</Text>
        <span className="spacer" />
        <SegmentedControl label={t("View")} size="sm" value={panel.view} onChange={(value) => state.setView(value as "list" | "timeline")}>
          <SegmentedControlItem value="list" label={t("List")} />
          <SegmentedControlItem value="timeline" label={t("Timeline")} />
        </SegmentedControl>
        <IconButton size="sm" label={t("Close panel")} onClick={() => state.set({ open: false })}><X size={16} /></IconButton>
      </div>

      <div className={cn("scroll ss-task-body", swap)}>
        {list === undefined ? (
          <Empty
            title={t("No background tasks.")}
            hint={t("Subagents and background commands show up here when they run.")}
          />
        ) : panel.view === "timeline" ? (
          <TasksTimeline
            list={list} active={props.active}
            onOpenAgent={(toolUseID) => state.openAgent(toolUseID)}
            onSelectTask={(taskID) => state.showTask(taskID)}
          />
        ) : (
          <div className="ss-task-sections">
            {list.running.length > 0 && (
              <TaskSection
                title={t("Running ({runningCount})", { runningCount: list.running.length })} rows={list.running}
                sessionID={sessionID} expandedTaskID={panel.outputTaskID}
                onOpenAgent={(toolUseID) => state.openAgent(toolUseID)}
                onToggleOutput={(taskID) => state.toggleOutput(taskID)}
                onStop={(taskID) => void intent("session.stopBackground", { id: sessionID, taskID }).catch(() => undefined)}
              />
            )}
            {list.finished.length > 0 && (
              <TaskSection
                title={t("Finished ({finishedCount})", { finishedCount: list.finished.length })} rows={list.finished}
                sessionID={sessionID} expandedTaskID={panel.outputTaskID}
                onOpenAgent={(toolUseID) => state.openAgent(toolUseID)}
                onToggleOutput={(taskID) => state.toggleOutput(taskID)}
                onStop={() => undefined}
              />
            )}
          </div>
        )}
      </div>
    </aside>
  );
}

function TaskSection(props: {
  title: string; rows: readonly BackgroundWorkRow[]; sessionID: string; expandedTaskID?: string;
  onOpenAgent: (toolUseID: string) => void; onToggleOutput: (taskID: string) => void; onStop: (taskID: string) => void;
}) {
  return (
    <div className="ss-task-section">
      <Text as="div" type="supporting" color="tertiary" className="ss-task-section-head">{props.title}</Text>
      {props.rows.map((row) => (
        <TaskRow
          key={row.id} row={row} sessionID={props.sessionID} expanded={props.expandedTaskID === row.id}
          onOpenAgent={props.onOpenAgent} onToggleOutput={props.onToggleOutput} onStop={props.onStop}
        />
      ))}
    </div>
  );
}

function TaskRow(props: {
  row: BackgroundWorkRow; sessionID: string; expanded: boolean;
  onOpenAgent: (toolUseID: string) => void; onToggleOutput: (taskID: string) => void; onStop: (taskID: string) => void;
}) {
  const { row, expanded } = props;

  const icon = row.state === "running" ? <Spinner size={12} />
    : row.state === "done" ? <CircleCheck size={14} className="ss-added" />
      : row.state === "failed" ? <CircleX size={14} className="ss-removed" />
        : <CircleStop size={14} />;

  return (
    <div className="ss-task-item">
      <PanelRow
        label={row.title}
        {...(row.detail !== undefined ? { description: row.detail } : {})}
        startContent={icon}
        onActivate={() => {
          if (row.opensTranscript && row.toolUseID !== undefined) props.onOpenAgent(row.toolUseID);
          else props.onToggleOutput(row.id);
        }}
        endContent={(
          <span className="ss-task-end">
            <Chip>{row.badge}</Chip>
            <Text type="supporting" color="secondary">{STATE_LABELS[row.state]}</Text>
            {row.canStop && (
              <IconButton size="xs" label={t("Stop {title}", { title: row.title })} onClick={(event) => { event.stopPropagation(); props.onStop(row.id); }}>
                <Square size={11} />
              </IconButton>
            )}
            {row.opensTranscript && <ChevronRight size={14} />}
          </span>
        )}
      />
      {expanded && !row.opensTranscript && <BackgroundOutput sessionID={props.sessionID} taskID={row.id} />}
    </div>
  );
}

function SubagentDrilldown(props: {
  sessionID: string; head: SessionHead; items: readonly ConversationItem[]; toolUseID: string;
  active: boolean; onBack: () => void; onClose: () => void;
}) {
  const { sessionID, head, items, toolUseID } = props;
  const intent = useSessionIntent();
  const [fetched, setFetched] = useState<ConversationItem[] | undefined>(undefined);
  const [loading, setLoading] = useState(false);

  const running = head.backgroundTasks?.running.some((row) => row.toolUseID === toolUseID) === true;
  const view = subagentView(items, toolUseID, { running, ...(fetched !== undefined ? { fetched } : {}) });

  useEffect(() => {
    setFetched(undefined);
    if (view?.needsFetch !== true) return;
    let cancelled = false;
    setLoading(true);
    intent("session.subagentTranscript", { id: sessionID, toolUseID }).then(
      (loaded) => { if (!cancelled) { setFetched(loaded); setLoading(false); } },
      () => { if (!cancelled) { setFetched([]); setLoading(false); } },
    );
    return () => { cancelled = true; };
  }, [intent, sessionID, toolUseID, view?.needsFetch]);

  return (
    <aside className="ss-review ss-task-panel" aria-label={t("Subagent conversation")}>
      <div className="ss-review-head">
        <IconButton size="sm" label={t("Back to tasks")} onClick={props.onBack}><ArrowLeft size={16} /></IconButton>
        <div className="min-w-0 flex-1">
          <Text as="div" type="label" weight="semibold" maxLines={1}>{view?.title ?? t("Subagent")}</Text>
          {view?.subtitle !== undefined && <Text as="div" type="supporting" color="secondary" maxLines={1}>{view.subtitle}</Text>}
        </div>
        <IconButton size="sm" label={t("Close panel")} onClick={props.onClose}><X size={16} /></IconButton>
      </div>
      <div className="ss-task-transcript">
        {loading && (view?.items.length ?? 0) === 0 ? (
          <div className="empty"><Spinner /></div>
        ) : view === undefined ? (
          <Empty title={t("Couldn't find the subagent's history.")} />
        ) : (
          <Transcript
            head={{ ...head, phase: running ? { kind: "working" } : { kind: "exited", code: 0 } }}
            items={view.items} loaded active={props.active} ended={!running} scrollKey={`subagent:${sessionID}:${toolUseID}`}
          />
        )}
      </div>
    </aside>
  );
}
