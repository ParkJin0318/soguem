import {
  Activity, Archive, ArchiveRestore, ArrowDown, Check, ChevronDown, Circle, Copy, Ellipsis, GitFork, History, ListChecks, Quote, RotateCw, ScrollText,
  SquarePen, Undo2,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Virtuoso, type VirtuosoHandle } from "react-virtuoso";
import { useQuery, useTopic } from "../../../core/data/hooks.ts";
import { composerState } from "../../../core/session/composer-state.ts";
import { useSession, useSessionIntent } from "../../../core/session/use-session.ts";
import {
  SESSIONS_LIST_TOPIC, SESSIONS_LIVE_TOPIC, sessionTopic,
  type LiveSessionSummary, type LiveSessionsState, type SessionHead, type SessionListState, type SessionTranscript,
} from "../../../../shared/protocol/sessions.ts";
import type { BackgroundTask } from "../../../../shared/session/background-task.ts";
import { phaseDisplayName, type LiveSessionPhase } from "../../../../shared/session/conversation-presentation.ts";
import type { ConversationItem } from "../../../../shared/session/conversation-model.ts";
import type { RewindPoint, RewindPreview, RewindScope, SessionSearchHit } from "../../../../shared/session/history.ts";
import type { TaskEntry } from "../../../../shared/session/task-entry.ts";
import { UPDATE_PLAN_FULL_NAME, WRAP_UP_FULL_NAME, type TurnAction } from "../../../../shared/session/turn-box.ts";
import { errorMessage } from "../../../../shared/strings.ts";
import { intlLocale, t } from "../../../../shared/i18n.ts";
import { expectSessionSwitch, navigate, useHeightVar, useNow } from "../hooks.ts";
import { useViewing } from "../presence.ts";
import { SessionComposer } from "./Composer.tsx";
import { Icon } from "./icons.tsx";
import { ItemView, type GroupPosition } from "./Items.tsx";
import { PageHeader } from "./PageHeader.tsx";
import { PendingStack } from "./PendingCards.tsx";
import { ConfirmSheet, Sheet, useSheetClose } from "./Sheet.tsx";
import { toast, toastError } from "./Toast.tsx";

function folderName(path: string | undefined): string | undefined {
  if (path === undefined || path === "") return undefined;
  return path.replace(/\/+$/, "").split("/").pop();
}

function findPast(live: LiveSessionsState | undefined, list: SessionListState | undefined, id: string): { hit: SessionSearchHit; archived: boolean } | undefined {
  const archived = live?.archived?.find((hit) => hit.sessionID === id);
  if (archived !== undefined) return { hit: archived, archived: true };
  const dormant = live?.dormant.find((hit) => hit.sessionID === id);
  if (dormant !== undefined) return { hit: dormant, archived: false };
  for (const row of [...(list?.pinned ?? []), ...(list?.groups ?? []).flatMap((group) => group.rows)]) {
    if (row.target.kind === "past" && row.target.hit.sessionID === id) return { hit: row.target.hit, archived: row.target.archived === true };
  }
  return undefined;
}

export function Chat({ sessionId, card }: { sessionId: string; card?: string | undefined }) {
  const live = useTopic<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
  const list = useTopic<SessionListState>(SESSIONS_LIST_TOPIC);
  const head = useTopic<SessionHead>(sessionTopic(sessionId));
  const summary = live?.sessions.find((session) => session.id === sessionId);
  if (summary !== undefined) return <LiveChat sessionId={sessionId} summary={summary} card={card} />;
  const past = live === undefined ? undefined : findPast(live, list, sessionId) ?? closedPast(head);
  if (past !== undefined) return <PastChat key={past.hit.sessionID} hit={past.hit} archived={past.archived} />;
  return (
    <div className="page chat-page">
      <PageHeader title={head?.title ?? t("Session")} />
      <div className="chat-body">
        <div className="chat-loading" role="status">
          {live === undefined
            ? <><span className="spinner" />{t("Loading the session from the Mac…")}</>
            : t("Can't find this session. It was closed or switched to another session.")}
        </div>
      </div>
    </div>
  );
}

function closedPast(head: SessionHead | undefined): { hit: SessionSearchHit; archived: boolean } | undefined {
  const sessionID = head?.status.sessionID;
  if (head === undefined || sessionID === undefined) return undefined;
  const cwd = head.status.cwd;
  return {
    hit: { sessionID, title: head.title, directoryLabel: folderName(cwd) ?? "", modifiedAt: Date.now(), agent: head.agent, ...(cwd !== undefined ? { cwd } : {}) },
    archived: false,
  };
}

interface ListContext {
  working?: { since?: number | undefined; waiting: boolean };
}

const LIST_COMPONENTS = {
  Header: () => <div className="list-top" />,
  Footer: ({ context }: { context: ListContext }) => (
    <div className="list-foot">
      {context.working !== undefined ? <WorkingLine {...context.working} /> : null}
      <div className="list-bottom" />
    </div>
  ),
};

function WorkingLine({ since, waiting }: { since?: number | undefined; waiting: boolean }) {
  const now = useNow(1_000);
  const seconds = since === undefined ? undefined : Math.max(0, Math.round((now - since) / 1000));
  return (
    <div className="item working" role="status">
      {waiting ? <span className="dot warning pulse" aria-hidden="true" /> : <span className="spinner" aria-hidden="true" />}
      <span className={waiting ? "working-ask" : "shimmer"}>{waiting ? t("Waiting for your answer") : t({ message: "Working", context: "pwa" })}</span>
      {seconds !== undefined ? <span className="working-seconds">{t("{seconds}s", { seconds })}</span> : null}
    </div>
  );
}

function Transcript({ items, imageSession, working, onAct, dock, selectable }: {
  items: readonly ConversationItem[];
  imageSession: string | undefined;
  working: ListContext["working"];
  onAct?: ((action: TurnAction) => void) | undefined;
  dock: ReactNode;
  selectable?: ((text: string) => void) | undefined;
}) {
  const [expanded, setExpanded] = useState<Set<string>>(new Set());
  const [atBottom, setAtBottom] = useState(true);
  const [selection, setSelection] = useState<string | undefined>(undefined);
  const atBottomRef = useRef(true);
  const virtuoso = useRef<VirtuosoHandle>(null);
  const list = useRef<HTMLDivElement>(null);

  const { visible, childCounts } = useMemo(() => {
    const counts = new Map<string, number>();
    for (const item of items) if (item.parentToolUseID !== undefined) counts.set(item.parentToolUseID, (counts.get(item.parentToolUseID) ?? 0) + 1);
    return {
      visible: items.filter((item) => {
        if (item.parentToolUseID !== undefined && !expanded.has(item.parentToolUseID)) return false;
        const content = item.content;
        if (content.kind === "tool" && content.call.name === UPDATE_PLAN_FULL_NAME) return false;
        if (content.kind === "thinking" && !content.isStreaming && content.text === "") return false;
        return true;
      }),
      childCounts: counts,
    };
  }, [items, expanded]);

  const liveBox = useMemo(() => {
    if (onAct === undefined) return undefined;
    for (let index = items.length - 1; index >= 0; index -= 1) {
      const content = items[index]!.content;
      if (content.kind === "user") return undefined;
      if (content.kind === "tool" && content.call.name === WRAP_UP_FULL_NAME && items[index]!.parentToolUseID === undefined) return items[index]!.id;
    }
    return undefined;
  }, [items, onAct]);

  const groups = useMemo(() => {
    const positions = new Map<string, GroupPosition>();
    const isTool = (item: ConversationItem | undefined, parent: string | undefined) => item?.content.kind === "tool"
      && item.content.call.name !== WRAP_UP_FULL_NAME && item.parentToolUseID === parent;
    visible.forEach((item, index) => {
      if (!isTool(item, item.parentToolUseID)) return;
      const before = isTool(visible[index - 1], item.parentToolUseID);
      const after = isTool(visible[index + 1], item.parentToolUseID);
      positions.set(item.id, before && after ? "middle" : before ? "last" : after ? "first" : "solo");
    });
    return positions;
  }, [visible]);

  const known = useRef<Set<string> | undefined>(undefined);
  const animated = useRef(new Set<string>());
  if (known.current === undefined) known.current = new Set(items.map((item) => item.id));
  const newest = useMemo(() => new Set(items.slice(-3).map((item) => item.id)), [items]);
  const isFresh = (item: ConversationItem) => {
    if (item.content.kind !== "user" || !newest.has(item.id) || known.current?.has(item.id) !== false || animated.current.has(item.id)) return false;
    animated.current.add(item.id);
    return true;
  };

  const toggleChildren = useCallback((toolUseID: string) => {
    setExpanded((current) => {
      const next = new Set(current);
      if (next.has(toolUseID)) next.delete(toolUseID);
      else next.add(toolUseID);
      return next;
    });
  }, []);

  useEffect(() => {
    if (selectable === undefined) return;
    const onChange = () => {
      const current = document.getSelection();
      const text = current?.toString().trim() ?? "";
      const anchor = current?.anchorNode instanceof Element ? current.anchorNode : current?.anchorNode?.parentElement;
      const inside = anchor !== undefined && anchor !== null && anchor.closest(".chat-list .item.assistant, .chat-list .turn-box") !== null;
      setSelection(text !== "" && inside ? text.slice(0, 20_000) : undefined);
    };
    document.addEventListener("selectionchange", onChange);
    return () => document.removeEventListener("selectionchange", onChange);
  }, [selectable]);
  const quoteSelection = () => {
    if (selection === undefined || selectable === undefined) return;
    selectable(selection);
    document.getSelection()?.removeAllRanges();
    setSelection(undefined);
  };

  const toBottom = useCallback((behavior: "auto" | "smooth" = "auto") => {
    virtuoso.current?.scrollTo({ top: Number.MAX_SAFE_INTEGER, behavior });
  }, []);
  const keepBottom = useCallback(() => {
    if (atBottomRef.current) requestAnimationFrame(() => toBottom());
  }, [toBottom]);
  const dockRef = useHeightVar("--dock-h", keepBottom);
  useEffect(() => {
    const element = list.current;
    if (element === null) return;
    const observer = new ResizeObserver(keepBottom);
    observer.observe(element);
    return () => observer.disconnect();
  }, [keepBottom]);

  const context: ListContext = working === undefined ? {} : { working };

  return (
    <div className="chat-body">
      <div className="chat-list" ref={list}>
        <Virtuoso
          ref={virtuoso}
          className="chat-scroller"
          data={visible}
          initialTopMostItemIndex={Math.max(0, visible.length - 1)}
          alignToBottom
          followOutput={(bottom) => (bottom ? "smooth" : false)}
          atBottomThreshold={48}
          atBottomStateChange={(bottom) => {
            atBottomRef.current = bottom;
            setAtBottom(bottom);
          }}
          increaseViewportBy={{ top: 600, bottom: 300 }}
          computeItemKey={(_, item: ConversationItem) => item.id}
          itemContent={(_, item: ConversationItem) => (
            <ItemView
              item={item} imageSession={imageSession}
              childCount={item.content.kind === "tool" ? childCounts.get(item.content.call.toolUseID) ?? 0 : 0}
              expanded={item.content.kind === "tool" && expanded.has(item.content.call.toolUseID)} onToggleChildren={toggleChildren}
              group={groups.get(item.id) ?? "solo"} fresh={isFresh(item)}
              onAct={item.id === liveBox ? onAct : undefined}
            />
          )}
          context={context}
          components={LIST_COMPONENTS}
        />
      </div>

      <button type="button" className="jump-latest" data-shown={!atBottom} tabIndex={atBottom ? -1 : 0} aria-hidden={atBottom} onClick={() => toBottom("smooth")} aria-label={t("Jump to bottom")}>
        <Icon icon={ArrowDown} />
      </button>

      <div className="dock chrome" ref={dockRef}>
        <div className="dock-column">
          {selection !== undefined ? (
            <button type="button" className="pill quote-selection" onPointerDown={(event) => event.preventDefault()} onClick={quoteSelection}>
              <Icon icon={Quote} /><span className="pill-label">{t("Quote and ask")}</span>
            </button>
          ) : null}
          {dock}
        </div>
      </div>
    </div>
  );
}

function PhaseDot({ phase }: { phase: LiveSessionPhase | undefined }) {
  if (phase === undefined || phase.kind === "exited") return null;
  const tone = phase.kind === "awaitingDecision" ? "warning" : phase.kind === "working" ? "accent pulse" : "open";
  return <span className={`dot ${tone}`} aria-hidden="true" />;
}

type SheetName = "menu" | "rename" | "rewind";

function LiveChat({ sessionId, summary, card }: { sessionId: string; summary: LiveSessionSummary | undefined; card?: string | undefined }) {
  const session = useSession(sessionId);
  const intent = useSessionIntent();
  const [sheet, setSheet] = useState<SheetName | undefined>(undefined);
  const [archiveConfirm, setArchiveConfirm] = useState<string | undefined>(undefined);
  const { head, items, loaded, isRunning } = session;
  useViewing(sessionId);

  const turnActive = head?.status.isTurnActive === true;
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && turnActive && sheet === undefined) {
        void intent("session.interrupt", { id: sessionId }, `session.interrupt:${sessionId}`).catch(() => undefined);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [intent, sessionId, turnActive, sheet]);

  const title = head?.title ?? summary?.title ?? t("Session");
  const phase = head?.phase ?? summary?.phase;
  const stateLabel = summary?.phaseLabel ?? (phase !== undefined ? phaseDisplayName(phase) : undefined);
  const cwd = head?.status.cwd ?? summary?.target.directory;
  const place = summary?.target.label ?? folderName(cwd);
  const tasks = head?.tasks ?? [];
  const doneTasks = tasks.filter((task) => task.status === "completed").length;
  const closeSheet = (name: SheetName) => () => setSheet((current) => (current === name ? undefined : current));

  const act = useCallback((action: TurnAction) => {
    const sent = action.kind === "reply"
      ? intent("session.submit", { id: sessionId, text: action.message, images: [] })
      : intent("session.gitAction", { id: sessionId, action: "commit" });
    void sent.catch((error: unknown) => toastError(error, t("Couldn't send. Check the connection and tap again.")));
  }, [intent, sessionId]);

  const quote = useCallback((text: string) => {
    const composer = composerState(sessionId);
    composer.addSnippet({ label: t("Reply"), text });
  }, [sessionId]);

  const archive = (discardWorktree = false) => {
    intent("sessions.archive", discardWorktree ? { id: sessionId, discardWorktree } : { id: sessionId }, `sessions.archive:${sessionId}`).then((reply) => {
      if (reply !== null) {
        setArchiveConfirm(reply.confirmation);
        return;
      }
      toast(t("Archived."));
      navigate({ name: "list" }, true);
    }, (error: unknown) => toastError(error, t("Couldn't archive. Check the connection and choose again.")));
  };

  const dock = head === undefined ? null : (
    <>
      {tasks.length > 0 ? <TaskCard tasks={tasks} /> : null}
      <BackgroundCard sessionId={sessionId} tasks={head.background ?? []} running={isRunning} />
      <PendingStack sessionId={sessionId} pending={head.pending} focusCard={card} />
      {isRunning ? (
        <SessionComposer sessionId={sessionId} head={head} isRunning={isRunning} onRewind={() => setSheet("rewind")} />
      ) : (
        <EndedCard sessionId={sessionId} head={head} summary={summary} />
      )}
    </>
  );

  return (
    <div className="page chat-page">
      <PageHeader
        title={title}
        sub={(
          <>
            <PhaseDot phase={phase} />
            <span className="page-sub-text">{[stateLabel, place].filter(Boolean).join(" · ")}</span>
            {tasks.length > 0 ? <span className="page-fact"><Icon icon={ListChecks} className="small" />{t("{doneTasks}/{tasksCount} done", { doneTasks, tasksCount: tasks.length })}</span> : null}
          </>
        )}
        trailing={<button type="button" className="icon-btn" onClick={() => setSheet("menu")} aria-label={t("Session menu")}><Icon icon={Ellipsis} /></button>}
      />

      {!loaded || head === undefined ? (
        <div className="chat-body">
          <div className="chat-loading" role="status"><span className="spinner" />{t("Loading the conversation…")}</div>
        </div>
      ) : (
        <Transcript
          items={items} imageSession={sessionId} dock={dock} selectable={isRunning ? quote : undefined}
          onAct={isRunning ? act : undefined}
          working={turnActive ? { waiting: head.pending.length > 0, since: head.status.turnStartedAt } : undefined}
        />
      )}

      {sheet === "menu" ? (
        <SessionMenu
          title={title} cwd={cwd} running={isRunning} canArchive={head?.status.sessionID !== undefined} onClose={closeSheet("menu")}
          onRename={() => setSheet("rename")} onRewind={() => setSheet("rewind")} onArchive={() => archive()}
          onFork={() => {
            expectSessionSwitch();
            void intent("session.fork", { id: sessionId }).catch((error: unknown) => toastError(error, t("Couldn't fork the conversation.")));
          }}
        />
      ) : null}
      {sheet === "rename" ? <RenameSheet sessionId={sessionId} title={title} onClose={closeSheet("rename")} /> : null}
      {sheet === "rewind" ? <RewindSheet sessionId={sessionId} onClose={closeSheet("rewind")} /> : null}
      {archiveConfirm !== undefined ? (
        <ConfirmSheet
          title={t("Archive a session that still has changes?")} confirmLabel={t("Archive anyway")} tone="danger" onClose={() => setArchiveConfirm(undefined)}
          body={<p>{archiveConfirm}</p>} onConfirm={() => archive(true)}
        />
      ) : null}
    </div>
  );
}

function EndedCard({ sessionId, head, summary }: { sessionId: string; head: SessionHead; summary: LiveSessionSummary | undefined }) {
  const intent = useSessionIntent();
  const [busy, setBusy] = useState(false);
  const agentSessionID = head.status.sessionID;
  const directory = summary?.target.directory ?? head.status.cwd;
  const resume = () => {
    if (agentSessionID === undefined || busy) return;
    setBusy(true);
    expectSessionSwitch();
    const entry = { sessionID: agentSessionID, title: head.title, cwd: directory ?? "", agent: head.agent };
    intent("session.resume", { id: sessionId, entry }, `session.resume:${sessionId}`)
      .then(() => intent("sessions.close", { id: sessionId }, `sessions.close:${sessionId}`))
      .catch((error: unknown) => toastError(error, t("Couldn't resume the session. Make sure the Mac is awake and tap again.")))
      .finally(() => setBusy(false));
  };
  const restart = () => {
    if (directory === undefined || busy) return;
    setBusy(true);
    intent("sessions.open", { directory }, `sessions.open:${directory}`).then(
      ({ id }) => navigate({ name: "session", sessionId: id }, true),
      (error: unknown) => toastError(error, t("Couldn't open a new session. Make sure the Mac is awake and tap again.")),
    ).finally(() => setBusy(false));
  };
  return (
    <section className="resume-card" aria-labelledby="ended-title">
      <div className="resume-head">
        <Icon icon={History} className="resume-icon" />
        <div className="resume-text-box">
          <h2 id="ended-title" className="resume-title">{t("The session has ended")}</h2>
          <p className="resume-text">{head.startError !== undefined
              ? head.startError.split("\n")[0]
              : t("The conversation is kept. Continue to reopen the same conversation.")}</p>
        </div>
      </div>
      <div className="resume-actions">
        {directory !== undefined ? <button type="button" className="btn" aria-disabled={busy || undefined} onClick={restart}>{t("New session in the same folder")}</button> : null}
        <span className="spacer" />
        {agentSessionID !== undefined ? (
          <button type="button" className="btn btn-primary" aria-disabled={busy || undefined} onClick={resume}>
            {busy ? <span className="spinner" aria-hidden="true" /> : null}{t("Continue")}
          </button>
        ) : null}
      </div>
    </section>
  );
}

function TaskCard({ tasks }: { tasks: readonly TaskEntry[] }) {
  const [open, setOpen] = useState(false);
  const done = tasks.filter((task) => task.status === "completed").length;
  const current = tasks.find((task) => task.status === "in_progress");
  return (
    <div className="dock-card">
      <button type="button" className="dock-card-head" onClick={() => setOpen(!open)} aria-expanded={open}>
        <Icon icon={ListChecks} className="dock-card-icon" />
        <span className="dock-card-title">{current !== undefined ? current.activeForm ?? current.subject : done === tasks.length ? t("All tasks done") : t({ message: "Tasks", context: "pwa" })}</span>
        <span className="dock-card-count">{done}/{tasks.length}</span>
        <Icon icon={ChevronDown} className="disclosure down" />
      </button>
      {open ? (
        <ol className="task-list">
          {tasks.map((task) => (
            <li key={task.id} className="task" data-status={task.status}>
              <span className="task-mark" aria-hidden="true">
                {task.status === "completed" ? <Icon icon={Check} className="bold" /> : task.status === "in_progress" ? <span className="spinner" /> : <Icon icon={Circle} />}
              </span>
              <span>{task.subject}</span>
              <span className="sr-only">{task.status === "completed" ? t(" (done)") : task.status === "in_progress" ? t(" (in progress)") : ""}</span>
            </li>
          ))}
        </ol>
      ) : null}
    </div>
  );
}

function BackgroundCard({ sessionId, tasks, running }: { sessionId: string; tasks: readonly BackgroundTask[]; running: boolean }) {
  const intent = useSessionIntent();
  const [open, setOpen] = useState(false);
  const [output, setOutput] = useState<BackgroundTask | undefined>(undefined);
  const shown = tasks.filter((task) => task.backgrounded && task.state === "running");
  const first = shown[0];
  if (first === undefined) return null;
  return (
    <div className="dock-card">
      <button type="button" className="dock-card-head" onClick={() => setOpen(!open)} aria-expanded={open}>
        <span className="spinner dock-card-icon" aria-hidden="true" />
        <span className="dock-card-title">{first.title}</span>
        <span className="dock-card-count">{t("Background {shownCount}", { shownCount: shown.length })}</span>
        <Icon icon={ChevronDown} className="disclosure down" />
      </button>
      {open ? (
        <ul className="background-list">
          {shown.map((task) => (
            <li key={task.id} className="background-task">
              <Icon icon={Activity} className="small" />
              <span className="background-text"><span className="background-title">{task.title}</span></span>
              <button type="button" className="btn btn-ghost small" aria-label={t("Show output of {title}", { title: task.title })} onClick={() => setOutput(task)}>
                <Icon icon={ScrollText} />{t("Output")}
              </button>
              {running ? (
                <button
                  type="button" className="btn small" aria-label={t("Stop {title}", { title: task.title })}
                  onClick={() => void intent("session.stopBackground", { id: sessionId, taskID: task.id }, `session.stopBackground:${task.id}`)
                    .catch((error: unknown) => toastError(error, t("Couldn't stop it. Tap again.")))}
                >{t({ message: "Stop", context: "worker-chip-row" })}</button>
              ) : null}
            </li>
          ))}
        </ul>
      ) : null}
      {output !== undefined ? <TaskOutputSheet sessionId={sessionId} task={output} onClose={() => setOutput(undefined)} /> : null}
    </div>
  );
}

function TaskOutputSheet({ sessionId, task, onClose }: { sessionId: string; task: BackgroundTask; onClose: () => void }) {
  const result = useQuery<{ text: string; truncated?: boolean }>("session.backgroundOutput", { id: sessionId, taskID: task.id });
  const pre = useRef<HTMLPreElement>(null);
  useEffect(() => {
    if (result.data !== undefined) requestAnimationFrame(() => pre.current?.scrollTo({ top: pre.current.scrollHeight }));
  }, [result.data]);
  return (
    <Sheet
      title={task.title} onClose={onClose}
      actions={(
        <button type="button" className="btn btn-secondary block" aria-disabled={result.loading || undefined} onClick={() => { if (!result.loading) result.refetch(); }}>
          {result.loading ? <span className="spinner" aria-hidden="true" /> : <Icon icon={RotateCw} />}{t("Reload")}
        </button>
      )}
    >
      {result.error !== undefined ? <p className="field-error" role="alert">{result.error}</p> : null}
      {result.data === undefined && result.error === undefined ? <p className="sheet-note"><span className="spinner" aria-hidden="true" /> {t("Reading…")}</p> : null}
      {result.data !== undefined ? (
        <>
          <pre ref={pre} className="tool-pre task-output">{result.data.text === "" ? t("(no output yet)") : result.data.text}</pre>
          {result.data.truncated === true ? <p className="sheet-note">{t("Too long, showing the end only.")}</p> : null}
        </>
      ) : null}
    </Sheet>
  );
}

function SessionMenu({ title, cwd, running, canArchive, onClose, onRename, onRewind, onArchive, onFork }: {
  title: string; cwd: string | undefined; running: boolean; canArchive: boolean; onClose: () => void;
  onRename: () => void; onRewind: () => void; onArchive: () => void; onFork: () => void;
}) {
  return (
    <Sheet title={t("Session")} onClose={onClose}>
      <div className="menu-summary">
        <p className="menu-title">{title}</p>
        {cwd !== undefined ? <p className="menu-path"><bdi>{cwd}</bdi></p> : null}
      </div>
      <SessionMenuRows cwd={cwd} running={running} canArchive={canArchive} onRename={onRename} onRewind={onRewind} onArchive={onArchive} onFork={onFork} />
    </Sheet>
  );
}

function SessionMenuRows({ cwd, running, canArchive, onRename, onRewind, onArchive, onFork }: {
  cwd: string | undefined; running: boolean; canArchive: boolean; onRename: () => void; onRewind: () => void; onArchive: () => void; onFork: () => void;
}) {
  const close = useSheetClose();
  return (
    <div className="group">
      <button type="button" className="group-row" onClick={onRename}>
        <span className="row-tile"><Icon icon={SquarePen} /></span><span className="row-text"><span className="row-title">{t("Rename")}</span></span>
      </button>
      {running ? (
        <button type="button" className="group-row" onClick={onRewind}>
          <span className="row-tile"><Icon icon={Undo2} /></span>
          <span className="row-text"><span className="row-title">{t("Rewind")}</span><span className="row-sub">{t("Roll the conversation and code back to before a sent message")}</span></span>
        </button>
      ) : null}
      {running ? (
        <button type="button" className="group-row" onClick={() => {
          onFork();
          close();
        }}>
          <span className="row-tile"><Icon icon={GitFork} /></span>
          <span className="row-text"><span className="row-title">{t("Fork into a new session")}</span><span className="row-sub">{t("Keeps this conversation and continues in a copy")}</span></span>
        </button>
      ) : null}
      {canArchive ? (
        <button type="button" className="group-row" onClick={() => {
          onArchive();
          close();
        }}>
          <span className="row-tile"><Icon icon={Archive} /></span>
          <span className="row-text"><span className="row-title">{t("Archive")}</span><span className="row-sub">{t("Ends the session and moves it to the archive. The conversation history is kept")}</span></span>
        </button>
      ) : null}
      {cwd !== undefined ? (
        <button type="button" className="group-row" onClick={() => {
          void navigator.clipboard.writeText(cwd).then(
            () => toast(t("Copied the folder path.")),
            () => toast(t("Couldn't copy. Touch and hold the path to select it."), { tone: "error" }),
          );
          close();
        }}>
          <span className="row-tile"><Icon icon={Copy} /></span><span className="row-text"><span className="row-title">{t("Copy folder path")}</span></span>
        </button>
      ) : null}
    </div>
  );
}

function RenameSheet({ sessionId, title, onClose }: { sessionId: string; title: string; onClose: () => void }) {
  return (
    <Sheet title={t("Rename")} onClose={onClose}>
      <RenameForm sessionId={sessionId} title={title} />
    </Sheet>
  );
}

function RenameForm({ sessionId, title }: { sessionId: string; title: string }) {
  const intent = useSessionIntent();
  const close = useSheetClose();
  const [value, setValue] = useState(title);
  const [error, setError] = useState<string | undefined>(undefined);
  const input = useRef<HTMLInputElement>(null);
  return (
    <form className="sheet-form" onSubmit={(event) => {
      event.preventDefault();
      if (value.trim() === "") {
        setError(t("Enter a name of at least one character."));
        input.current?.focus();
        return;
      }
      void intent("session.rename", { id: sessionId, title: value.trim() }).then(close, (cause: unknown) => setError(t("Couldn't save: {cause}", { cause: errorMessage(cause) })));
    }}>
      <label className="field-label" htmlFor="rename-input">{t("Session name")}</label>
      <input
        ref={input} id="rename-input" className="field-input" value={value} maxLength={200} data-autofocus="" autoComplete="off" enterKeyHint="done"
        aria-invalid={error !== undefined || undefined} aria-describedby={error !== undefined ? "rename-error" : undefined}
        onChange={(event) => {
          setValue(event.target.value);
          setError(undefined);
        }}
      />
      {error !== undefined ? <p id="rename-error" className="field-error">{error}</p> : null}
      <div className="sheet-actions inline">
        <button type="button" className="btn btn-secondary" onClick={close}>{t("Cancel")}</button>
        <button type="submit" className="btn btn-primary">{t("Save")}</button>
      </div>
    </form>
  );
}

const POINT_TIME = new Intl.DateTimeFormat(intlLocale(), { dateStyle: "medium", timeStyle: "short" });

function RewindSheet({ sessionId, onClose }: { sessionId: string; onClose: () => void }) {
  const intent = useSessionIntent();
  const points = useQuery<RewindPoint[]>("session.rewindPoints", { id: sessionId });
  const [point, setPoint] = useState<RewindPoint | undefined>(undefined);
  const preview = useQuery<RewindPreview>("session.rewindPreview", point === undefined ? null : { id: sessionId, itemID: point.itemID });
  const [scope, setScope] = useState<RewindScope>("conversation");
  const [error, setError] = useState<string | undefined>(undefined);
  const [busy, setBusy] = useState(false);
  const close = useRef<() => void>(onClose);

  const files = preview.data?.changes;
  const options: { value: RewindScope; label: string; detail: string; enabled: boolean }[] = [];
  if (preview.data !== undefined) {
    const stat = preview.data.stat === undefined ? "" : ` · +${preview.data.stat.insertions} −${preview.data.stat.deletions}`;
    const code = files === undefined ? t("No code state to restore at this point")
      : files.length === 0 ? t("The code matches that point")
      : t("Restores {filesCount, plural, one {# file} other {# files}}{stat}", { filesCount: files.length, stat });
    const { turns, native } = preview.data;
    const conversation = (native ? t("Removes {turns, plural, one {# message} other {# messages}} from the conversation", { turns }) : t("Removes {turns, plural, one {# message} other {# messages}} from the conversation · the earlier conversation continues in a new session that receives it as text", { turns }));
    options.push(
      { value: "conversation", label: t("Conversation only"), detail: conversation, enabled: true },
      { value: "both", label: t("Conversation and code"), detail: `${conversation} · ${code}`, enabled: files !== undefined },
      { value: "code", label: t("Code only"), detail: code, enabled: files !== undefined && files.length > 0 },
    );
  }
  const chosen = options.find((option) => option.value === scope);

  const run = () => {
    if (point === undefined || busy || chosen?.enabled !== true) return;
    setBusy(true);
    setError(undefined);
    if (scope !== "code") expectSessionSwitch();
    intent("session.rewind", { id: sessionId, itemID: point.itemID, scope }).then(() => {
      toast(scope === "code" ? t("Rewound the code.") : t("Rewound. Edit the message and send it again."));
      close.current();
    }, (cause: unknown) => setError(t("Couldn't rewind: {cause}", { cause: errorMessage(cause) }))).finally(() => setBusy(false));
  };

  return (
    <Sheet title={point === undefined ? t("Rewind to before which message?") : t("What do you want to rewind?")} onClose={onClose}>
      <SheetCloser close={close} />
      {error !== undefined ? <p className="field-error" role="alert">{error}</p> : null}
      {point === undefined ? (
        points.error !== undefined ? <p className="field-error" role="alert">{t("Couldn't read the history: {error}", { error: points.error })}</p>
          : points.data === undefined ? <p className="sheet-note"><span className="spinner" aria-hidden="true" /> {t("Reading history…")}</p>
          : points.data.length === 0 ? <p className="sheet-note">{t("No messages to rewind to.")}</p>
          : (
            <div className="group rewind-points">
              {points.data.map((candidate) => (
                <button key={candidate.itemID} type="button" className="group-row" onClick={() => {
                  setPoint(candidate);
                  setScope("conversation");
                }}>
                  <span className="row-text">
                    <span className="row-title clamp-2">{candidate.text}</span>
                    <span className="row-sub">{[candidate.code ? t("Code checkpoint") : "", candidate.at !== undefined ? POINT_TIME.format(candidate.at) : ""].filter(Boolean).join(" · ")}</span>
                  </span>
                </button>
              ))}
            </div>
          )
      ) : (
        <>
          <blockquote className="rewind-quote">{point.text}</blockquote>
          {preview.error !== undefined ? <p className="field-error" role="alert">{t("Couldn't count what will change: {error}", { error: preview.error })}</p> : null}
          {preview.data === undefined && preview.error === undefined ? <p className="sheet-note"><span className="spinner" aria-hidden="true" /> {t("Counting what will change…")}</p> : null}
          {options.length > 0 ? (
            <div className="group" role="radiogroup" aria-label={t("What to rewind")}>
              {options.map((option) => (
                <label key={option.value} className={`group-row ${option.enabled ? "" : "disabled"}`}>
                  <span className="row-text">
                    <span className="row-title">{option.label}</span>
                    <span className="row-sub">{option.detail}</span>
                  </span>
                  <input type="radio" className="check" name="rewind-scope" value={option.value} checked={scope === option.value} disabled={!option.enabled} onChange={() => setScope(option.value)} />
                </label>
              ))}
            </div>
          ) : null}
          <div className="sheet-actions inline">
            <button type="button" className="btn btn-secondary" onClick={() => setPoint(undefined)}>{t("Another message")}</button>
            <button type="button" className="btn btn-danger" aria-disabled={busy || chosen?.enabled !== true || undefined} onClick={run}>
              {busy ? <span className="spinner" aria-hidden="true" /> : null}{t("Rewind")}
            </button>
          </div>
        </>
      )}
    </Sheet>
  );
}

function SheetCloser({ close }: { close: { current: () => void } }) {
  close.current = useSheetClose();
  return null;
}

function PastChat({ hit, archived }: { hit: SessionSearchHit; archived: boolean }) {
  const intent = useSessionIntent();
  const [busy, setBusy] = useState(false);
  const transcript = useQuery<SessionTranscript>(
    "sessions.transcript", hit.cwd === undefined ? null : { sessionID: hit.sessionID, cwd: hit.cwd, ...(hit.agent !== undefined ? { agent: hit.agent } : {}) },
  );
  const resume = () => {
    if (hit.cwd === undefined || busy) return;
    setBusy(true);
    intent("sessions.resumePast", {
      sessionID: hit.sessionID, cwd: hit.cwd, title: hit.title, ...(hit.agent !== undefined ? { agent: hit.agent } : {}),
    }, `sessions.resumePast:${hit.sessionID}`).then(
      ({ id }) => navigate({ name: "session", sessionId: id }, true),
      (error: unknown) => toastError(error, t("Couldn't resume the session. Make sure the Mac is awake and tap again.")),
    ).finally(() => setBusy(false));
  };
  const unarchive = () => {
    void intent("sessions.unarchive", { sessionID: hit.sessionID }, `sessions.unarchive:${hit.sessionID}`).then(
      () => toast(t("Unarchived.")),
      (error: unknown) => toastError(error, t("Couldn't unarchive. Tap again.")),
    );
  };
  const dock = (
    <div className="composer-wrap">
      <section className="resume-card" aria-labelledby="resume-title">
        <div className="resume-head">
          <Icon icon={History} className="resume-icon" />
          <div className="resume-text-box">
            <h2 id="resume-title" className="resume-title">{archived ? t("Archived session") : t("Past session")}</h2>
            <p className="resume-text">
              {hit.cwd === undefined
                ? t("Can't resume because the folder this session ran in is unknown.")
                : t("Read only. Continue to reopen the conversation in this folder.")}
            </p>
          </div>
        </div>
        <div className="resume-actions">
          {archived ? <button type="button" className="btn has-leading-icon" onClick={unarchive}><Icon icon={ArchiveRestore} />{t("Unarchive")}</button> : null}
          <span className="spacer" />
          {hit.cwd !== undefined ? (
            <button type="button" className="btn btn-primary" aria-disabled={busy || undefined} onClick={resume}>
              {busy ? <span className="spinner" aria-hidden="true" /> : null}{busy ? t("Opening…") : t("Continue")}
            </button>
          ) : null}
        </div>
      </section>
    </div>
  );
  return (
    <div className="page chat-page">
      <PageHeader
        title={hit.title}
        sub={<span className="page-sub-text">{[archived ? t({ message: "Archive", context: "pwa" }) : t("Past session"), hit.directoryLabel].filter((part) => part !== "").join(" · ")}</span>}
      />
      {transcript.data !== undefined ? (
        <Transcript items={transcript.data.items} imageSession={undefined} working={undefined} dock={dock} />
      ) : (
        <div className="chat-body">
          <div className="chat-loading" role="status">
            {transcript.error !== undefined
              ? t("Couldn't read the past conversation: {error}", { error: transcript.error })
              : hit.cwd === undefined ? t("The folder this session ran in is unknown.")
              : <><span className="spinner" />{t("Reading the past conversation…")}</>}
          </div>
          <div className="dock chrome"><div className="dock-column">{dock}</div></div>
        </div>
      )}
    </div>
  );
}
