import { useCallback, useMemo, useRef, useState } from "react";
import { Circle, CircleCheck, CircleStop, CircleX, ListChecks, Square, SquareTerminal } from "lucide-react";
import { Collapsible, Text } from "../designsystem/ui/index.ts";
import type { TaskEntry } from "../../../shared/session/task-entry.ts";
import { backgroundHeadline, backgroundStateLabel, type BackgroundTask } from "../../../shared/session/background-task.ts";
import { DurationFormat } from "../../../shared/session/transcript-layout.ts";
import { t } from "../../../shared/i18n.ts";
import { IconButton, InlineError, Spinner, useResize } from "../designsystem/index.ts";
import { BackgroundOutput } from "./background-output.tsx";
import { Composer } from "./composer.tsx";
import { composerState, useComposer } from "./composer-state.ts";
import type { ConversationItem } from "../../../shared/session/conversation-model.ts";
import { InteractionDock } from "./interaction-cards.tsx";
import { ReviewPanel } from "./review-panel.tsx";
import { Layout, LayoutContent, LayoutPanel } from "../designsystem/ui/index.ts";
import { ResizeHandle, useResizable } from "../designsystem/ui/index.ts";
import { ExtensionPanel, SessionExtensionDocks, closeOpenSessionPanel, useOpenPanel } from "./panels.tsx";
import { TasksPanel } from "./tasks-panel.tsx";
import { SideChatPanel, useSideChat } from "./side-chat.tsx";
import { SubagentOpenerContext, tasksPanel, useTasksPanel } from "./tasks-panel-state.ts";
import { FileOpenerContext, reviewState, useReviewState } from "./review-state.ts";
import { Transcript } from "./transcript.tsx";
import { useSessionIntent, useViewingSession, type SessionView } from "./use-session.ts";
import { TurnBoxContext, type TurnBoxActions } from "./wrap-up-row.tsx";
import { WRAP_UP_FULL_NAME, type TurnAction } from "../../../shared/session/turn-box.ts";
import { DISMISS_TASK_FULL_NAME, dismissedTaskID } from "../../../shared/session/spawn-task.ts";
import type { AttachedSnippet } from "../../../shared/session/attachments.ts";
import "./sessions.css";

export interface ConversationProps {
  session: SessionView;
  directory?: string;
  place?: string;
  active: boolean;
}

const PANEL_WIDTH = { default: 460, min: 340, conversation: 360 } as const;

export function SessionWorkspace(props: ConversationProps) {
  const { session } = props;
  const review = useReviewState(session.id);
  const tasks = useTasksPanel(session.id);
  const side = useSideChat(session.id);
  const panelOpen = useOpenPanel(session.id) !== undefined || review.open || tasks.open;
  const workspace = useRef<HTMLDivElement>(null);
  const [workspaceWidth, setWorkspaceWidth] = useState(Number.POSITIVE_INFINITY);
  useResize(workspace, (element) => { if (element.clientWidth > 0) setWorkspaceWidth(element.clientWidth); });
  const region = useResizable({
    defaultSize: PANEL_WIDTH.default, minSize: PANEL_WIDTH.min, maxSize: Math.max(PANEL_WIDTH.min, workspaceWidth - PANEL_WIDTH.conversation),
    collapsible: true, isCollapsed: !panelOpen,
    autoSaveId: "soguem.session.panel",
    onCollapseChange: (collapsed) => { if (collapsed) closeOpenSessionPanel(session.id); },
  });
  const openFile = useCallback((path: string, line?: number, lineEnd?: number) => reviewState(session.id).openFile(path, line, lineEnd), [session.id]);
  const openAgent = useCallback((toolUseID: string) => tasksPanel(session.id).openAgent(toolUseID), [session.id]);
  return (
    <Layout
      ref={workspace} height="fill" className="ss-workspace" data-panel={panelOpen ? "open" : undefined}
      content={
        <LayoutContent padding={0} isScrollable={false} className="ss-workspace-main">
          <FileOpenerContext.Provider value={openFile}>
            <SubagentOpenerContext.Provider value={openAgent}>
              <Conversation {...props} />
            </SubagentOpenerContext.Provider>
          </FileOpenerContext.Provider>
        </LayoutContent>
      }
      end={
        <>
          {panelOpen && <ResizeHandle direction="horizontal" isReversed hasDivider resizable={region.props} label={t("Resize panel")} className="ss-workspace-handle" />}
          <LayoutPanel resizable={region.props} padding={0} isScrollable={false} label={t("Session panel")} className="ss-workspace-panel">
            {review.open && <ReviewPanel sessionID={session.id} isRunning={session.isRunning} active={props.active} />}
            {tasks.open && session.head !== undefined && (
              <FileOpenerContext.Provider value={openFile}>
                <SubagentOpenerContext.Provider value={openAgent}>
                  <TasksPanel sessionID={session.id} head={session.head} items={session.items} active={props.active} />
                </SubagentOpenerContext.Provider>
              </FileOpenerContext.Provider>
            )}
            {side.open && session.head !== undefined && (
              <SideChatPanel sessionID={session.id} head={session.head} isRunning={session.isRunning} active={props.active} />
            )}
            <ExtensionPanel sessionID={session.id} isRunning={session.isRunning} active={props.active} />
          </LayoutPanel>
        </>
      }
    />
  );
}

function Conversation(props: ConversationProps) {
  const { session, active } = props;
  const { head, items } = session;
  useViewingSession(session.id, active);

  const quote = useCallback((snippet: AttachedSnippet) => composerState(session.id).addSnippet(snippet), [session.id]);

  const intent = useSessionIntent();
  const rewind = useCallback((item: ConversationItem) => {
    const text = item.content.kind === "user" ? item.content.text.trim().split("\n")[0] ?? "" : "";
    const composer = composerState(session.id);
    composer.setPicker({ kind: "rewindScope", point: { itemID: item.id, text: text === "" ? t("Message with attachments") : text.slice(0, 200), code: false } });
    composer.focus();
  }, [session.id]);
  const edit = useCallback((item: ConversationItem) => {
    void intent("session.rewind", { id: session.id, itemID: item.id, scope: "conversation" })
      .catch((error: unknown) => intent("session.addNotice", { id: session.id, notice: { kind: "error", text: t("Couldn't edit the message · {error}", { error: error instanceof Error ? error.message : String(error) }) } }).catch(() => undefined));
  }, [intent, session.id]);
  const fork = useCallback((item: ConversationItem) => {
    void intent("session.fork", { id: session.id, beforeItemID: item.id })
      .catch((error: unknown) => intent("session.addNotice", { id: session.id, notice: { kind: "error", text: t("Couldn't fork the conversation · {error}", { error: error instanceof Error ? error.message : String(error) }) } }).catch(() => undefined));
  }, [intent, session.id]);

  const turnBox = useMemo((): TurnBoxActions => {
    let liveID: string | undefined;
    const dismissedTasks = new Set<string>();
    for (const item of items) {
      if (item.content.kind !== "tool" || item.content.call.name !== DISMISS_TASK_FULL_NAME) continue;
      const taskID = dismissedTaskID(item.content.call.input);
      if (taskID !== undefined) dismissedTasks.add(taskID);
    }
    for (let index = items.length - 1; index >= 0; index -= 1) {
      const content = items[index]!.content;
      if (content.kind === "user") break;
      if (content.kind === "tool" && content.call.name === WRAP_UP_FULL_NAME) {
        liveID = content.call.toolUseID;
        break;
      }
    }
    return {
      ...(session.isRunning && liveID !== undefined ? { liveID } : {}),
      ...(session.isRunning ? {
        compose: (text: string) => {
          const composer = composerState(session.id);
          composer.edit(text);
          composer.focus();
        },
      } : {}),
      dismissedTasks,
      startTask: async (taskID, task) => {
        const cwd = session.head?.status.cwd ?? props.directory;
        await intent("sessions.spawnTask", { taskID, title: task.title, prompt: task.prompt, ...(cwd !== undefined ? { cwd } : {}) });
      },
      act: (action: TurnAction) => {
        const sent = action.kind === "reply"
          ? intent("session.submit", { id: session.id, text: action.message, images: [] })
          : intent("session.gitAction", { id: session.id, action: "commit" });
        void sent.catch(() => undefined);
      },
    };
  }, [items, session.id, session.isRunning, session.head?.status.cwd, props.directory, intent]);

  if (head === undefined) {
    return <div className="ss-conversation"><div className="empty ss-placeholder-reveal"><Spinner /></div></div>;
  }

  return (
    <div className="ss-conversation">
      <TurnBoxContext.Provider value={turnBox}>
      <Transcript
        head={head} items={items} loaded={session.loaded} place={props.place} active={active} imageSessionID={session.id} findable
        onQuote={session.isRunning ? quote : undefined} onRewind={session.isRunning ? rewind : undefined} onEdit={session.isRunning ? edit : undefined} onFork={fork}
        scrollKey={session.id} ended={!session.isRunning}
        dock={(
          <>
            {head.startError !== undefined && <div className="ss-start-error"><InlineError message={head.startError} /></div>}
            <SessionExtensionDocks sessionID={session.id} isRunning={session.isRunning} />
            <TaskPanel sessionID={session.id} tasks={head.tasks} />
            <BackgroundPanel sessionID={session.id} tasks={head.background ?? []} />
            <InteractionDock sessionID={session.id} pending={head.pending} active={active} />
            <Composer sessionID={session.id} head={head} isRunning={session.isRunning} active={active} />
          </>
        )}
      />
      </TurnBoxContext.Provider>
    </div>
  );
}

function BackgroundPanel(props: { sessionID: string; tasks: readonly BackgroundTask[] }) {
  const { tasks } = props;
  const intent = useSessionIntent();
  const [open, setOpen] = useState(false);
  const [expanded, setExpanded] = useState<string | null>(null);
  if (tasks.length === 0) return null;
  const running = tasks.filter((task) => task.state === "running").length;
  const toggle = (task: BackgroundTask) => setExpanded((current) => (current === task.id ? null : task.id));
  return (
    <div className="ss-tasks-wrap">
      <Collapsible
        className="ss-tasks" chevronPosition="end" isOpen={open} onOpenChange={setOpen}
        trigger={(
          <span className="ss-tasks-head">
            {running > 0 ? <Spinner size={12} /> : <SquareTerminal size={14} />}
            <span className="truncate">{backgroundHeadline(tasks)}</span>
            <span className="spacer" />
            <Text type="supporting" color="secondary" hasTabularNumbers>{running > 0 ? t("{running} running", { running }) : t("{tasksCount}", { tasksCount: tasks.length })}</Text>
          </span>
        )}
      >
        <div className="ss-tasks-list" role="list">
          {tasks.map((task) => (
            <div key={task.id} role="listitem" className="ss-background-task">
              <div className="ss-background-line">
                <button
                  type="button" className="ss-background-row" data-state={task.state}
                  aria-expanded={expanded === task.id} title={task.summary ?? task.title} onClick={() => toggle(task)}
                >
                  <span className="ss-task-mark">
                    {task.state === "running" ? <Spinner size={12} /> : task.state === "completed" ? <CircleCheck size={14} /> : task.state === "failed" ? <CircleX size={14} /> : <CircleStop size={14} />}
                  </span>
                  <span className="truncate">{task.title}</span>
                  <span className="spacer" />
                  <Text type="supporting" color="secondary" hasTabularNumbers>
                    {task.finishedAt !== undefined ? `${backgroundStateLabel(task.state)} · ${DurationFormat.short((task.finishedAt - task.startedAt) / 1000)}` : backgroundStateLabel(task.state)}
                  </Text>
                </button>
                {task.state === "running" && (
                  <IconButton
                    size="xs" label={t("Stop {title}", { title: task.title })}
                    onClick={() => void intent("session.stopBackground", { id: props.sessionID, taskID: task.id }).catch(() => undefined)}
                  >
                    <Square size={11} />
                  </IconButton>
                )}
              </div>
              {expanded === task.id && <BackgroundOutput sessionID={props.sessionID} taskID={task.id} />}
            </div>
          ))}
        </div>
      </Collapsible>
    </div>
  );
}

function TaskPanel(props: { sessionID: string; tasks: readonly TaskEntry[] }) {
  const { tasks } = props;
  const [composer, composerSnapshot] = useComposer(props.sessionID);
  if (tasks.length === 0) return null;
  const current = tasks.find((task) => task.status === "in_progress");
  const next = tasks.find((task) => task.status === "pending");
  const headline = current ? current.activeForm ?? current.subject : next ? next.subject : t("All to-dos are done");
  const done = tasks.filter((task) => task.status === "completed").length;
  return (
    <div className="ss-tasks-wrap">
      <Collapsible
        className="ss-tasks" chevronPosition="end" isOpen={composerSnapshot.showsTasks} onOpenChange={(open) => composer.setShowsTasks(open)}
        trigger={(
          <span className="ss-tasks-head">
            <ListChecks size={14} />
            <span className="truncate">{headline}</span>
            <span className="spacer" />
            <Text type="supporting" color="secondary" hasTabularNumbers>{done}/{tasks.length}</Text>
          </span>
        )}
      >
        <div className="ss-tasks-list" role="list">
          {tasks.map((task) => (
            <div key={task.id} role="listitem" className="ss-task" data-status={task.status}>
              <span className="ss-task-mark">
                {task.status === "completed" ? <CircleCheck size={14} /> : task.status === "in_progress" ? <Spinner size={12} /> : <Circle size={14} />}
              </span>
              <span>{task.subject}</span>
            </div>
          ))}
        </div>
      </Collapsible>
    </div>
  );
}
