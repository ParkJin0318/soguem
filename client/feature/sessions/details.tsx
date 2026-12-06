import { useState } from "react";
import { Archive, ArchiveRestore, ArrowDownToLine, Ellipsis, GitBranch, ListChecks, SquarePen, Terminal, X } from "lucide-react";
import { Banner, Card, HStack, VStack } from "../../core/designsystem/ui/index.ts";
import { Text } from "../../core/designsystem/ui/index.ts";
import type { ExternalSessionRow, LiveSessionSummary } from "../../../shared/protocol/sessions.ts";
import { agentLabel } from "../../../shared/session/agent-protocol.ts";
import type { SessionSearchHit } from "../../../shared/session/history.ts";
import { taskProgressLabel } from "../../../shared/session/task-entry.ts";
import { t } from "../../../shared/i18n.ts";
import { Button, Chip, IconButton, Menu } from "../../core/designsystem/index.ts";
import { SessionWorkspace } from "../../core/session/conversation.tsx";
import { tildePath } from "../../core/session/local.ts";
import { longDayTimeText } from "../../core/designsystem/time-text.ts";
import { SessionPanelToggles } from "../../core/session/panels.tsx";
import { ReviewToggle } from "../../core/session/review-panel.tsx";
import { TasksToggle } from "../../core/session/tasks-panel.tsx";
import { SideChatToggle } from "../../core/session/side-chat.tsx";
import { conversationModel, useSession, useSessionIntent } from "../../core/session/use-session.ts";
import { PastTranscript } from "./past-transcript.tsx";
import { HeadPath, HeadTitle, SessionHead } from "./session-head.tsx";

export function LiveSessionDetail(props: {
  summary: LiveSessionSummary; active: boolean; onRestart: () => void; onClose: () => void; onError: (error: unknown) => void; onArchive: () => void;
  branch?: string;
}) {
  const { summary } = props;
  const session = useSession(summary.id);
  const intent = useSessionIntent();
  const [renaming, setRenaming] = useState(false);
  const [titleDraft, setTitleDraft] = useState("");
  const head = session.head;
  const title = head?.title ?? summary.title;
  const sessionID = head?.status.sessionID;
  const ended = head !== undefined ? !session.isRunning : !summary.isRunning;

  const agent = head?.agent ?? summary.agent;

  const resume = () => {
    if (sessionID === undefined) return;
    const entry = { sessionID, title, cwd: head?.status.cwd ?? summary.target.directory, agent };
    intent("session.resume", { id: summary.id, entry }, `session.resume:${summary.id}`)
      .then(() => intent("sessions.close", { id: summary.id }, `sessions.close:${summary.id}`))
      .catch(props.onError);
  };

  const clear = () => void intent("session.submit", { id: summary.id, text: "/clear", images: [] }).catch(props.onError);

  const model = head === undefined ? undefined : conversationModel(head, session.items);
  const progress = model === undefined ? undefined : taskProgressLabel(model);

  return (
    <>
      <SessionHead
        title={renaming ? (
          <input
            className="ss-title-input" autoFocus placeholder={t("Session title")} aria-label={t("Session title")} value={titleDraft} spellCheck={false}
            onChange={(event) => setTitleDraft(event.target.value)}
            onBlur={() => setRenaming(false)}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing) return;
              if (event.key === "Escape") setRenaming(false);
              if (event.key === "Enter") {
                setRenaming(false);
                intent("session.rename", { id: summary.id, title: titleDraft.trim() }).catch(props.onError);
              }
            }}
          />
        ) : (
          <HeadTitle title={t("Double-click to rename")} onDoubleClick={() => { setTitleDraft(title); setRenaming(true); }}>{title}</HeadTitle>
        )}
        sub={(
          <>
            <HeadPath>{tildePath(summary.target.worktreeOf ?? summary.target.directory)}</HeadPath>
            {summary.target.worktreeOf !== undefined ? (
              <span className="ss-detail-chip" title={tildePath(summary.target.directory)}>
                <Chip><GitBranch size={12} />{props.branch === undefined ? "worktree" : `worktree · ${props.branch}`}</Chip>
              </span>
            ) : props.branch !== undefined && (
              <span className="ss-detail-chip"><Chip><GitBranch size={12} />{props.branch}</Chip></span>
            )}
          </>
        )}
        facts={[
          progress !== undefined && (
            <Text type="supporting" color="secondary" hasTabularNumbers className="ss-detail-meta"><ListChecks size={12} />{progress}</Text>
          ),
        ]}
        tools={(
          <>
            <SessionPanelToggles sessionID={summary.id} />
            <TasksToggle sessionID={summary.id} head={head} />
            <SideChatToggle sessionID={summary.id} head={head} />
            <ReviewToggle sessionID={summary.id} active={props.active} />
            <span className="ss-head-wide">
              <IconButton label={t("New session in the same folder")} disabled={!session.isRunning} onClick={clear}>
                <SquarePen size={16} />
              </IconButton>
              <IconButton label={t("Archive. Ends the session and moves it to the archive")} disabled={sessionID === undefined} onClick={props.onArchive}>
                <Archive size={16} />
              </IconButton>
            </span>
            <span className="ss-head-narrow">
              <Menu
                align="right"
                items={[
                  { label: <><SquarePen size={13} />{t("New session in the same folder")}</>, onSelect: clear, disabled: !session.isRunning },
                  { label: <><Archive size={13} />{t("Archive")}</>, onSelect: props.onArchive, disabled: sessionID === undefined, divider: true },
                ]}
                trigger={(toggle) => <IconButton label={t("Session actions")} onClick={toggle}><Ellipsis size={16} /></IconButton>}
              />
            </span>
          </>
        )}
      />
      <SessionWorkspace session={session} directory={summary.target.directory} place={summary.target.label} active={props.active} />
      {ended && (
        <Banner
          className="ss-ended-bar" status="info" container="section" title={t("The session has ended.")}
          endContent={(
            <span className="ss-ended-actions">
              <Button variant="ghost" size="sm" onClick={props.onClose}>{t("Close")}</Button>
              {sessionID !== undefined ? (
                <>
                  <Button size="sm" onClick={props.onRestart}>{t("New session in the same place")}</Button>
                  <Button variant="primary" size="sm" onClick={resume}>{t("Continue")}</Button>
                </>
              ) : (
                <Button variant="primary" size="sm" onClick={props.onRestart}>{t("New session in the same place")}</Button>
              )}
            </span>
          )}
        />
      )}
    </>
  );
}

export function PastSessionDetail(props: {
  hit: SessionSearchHit; active: boolean; onResume: () => void; archived: boolean; onArchive: () => void; onUnarchive: () => void;
}) {
  const { hit } = props;
  return (
    <>
      <SessionHead
        title={<HeadTitle>{hit.title}</HeadTitle>}
        sub={(
          <>
            <HeadPath>{hit.cwd === undefined ? hit.directoryLabel : tildePath(hit.cwd)}</HeadPath>
            {hit.agent !== undefined && <span className="ss-detail-chip"><Chip>{agentLabel(hit.agent)}</Chip></span>}
          </>
        )}
        facts={[
          <Text type="supporting" color="secondary" className="ss-detail-meta">{longDayTimeText(hit.modifiedAt)}</Text>,
        ]}
        tools={(
          <>
            {props.archived
              ? <Button size="sm" onClick={props.onUnarchive}><ArchiveRestore size={16} />{t({ message: "Unarchive", context: "sessions" })}</Button>
              : <IconButton label={t("Move to archive")} onClick={props.onArchive}><Archive size={16} /></IconButton>}
            {hit.cwd !== undefined && <Button variant="primary" size="sm" onClick={props.onResume}>{t("Continue")}</Button>}
          </>
        )}
      />
      <PastTranscript hit={hit} active={props.active} onResume={hit.cwd === undefined ? undefined : props.onResume} />
    </>
  );
}

export function RegistrySessionDetail(props: {
  row: ExternalSessionRow;
  pending: boolean;
  onHandoff: () => void;
  onClose: () => void;
}) {
  const { row } = props;
  return (
    <>
      <SessionHead
        title={<HeadTitle>{row.displayName}</HeadTitle>}
        sub={(
          <>
            <HeadPath>{row.cwd === "" ? row.directoryLabel : tildePath(row.cwd)}</HeadPath>
            <span className="ss-detail-chip"><Chip>{agentLabel(row.agent)}</Chip></span>
            {row.pid !== undefined && <span className="ss-detail-chip"><Chip>PID {row.pid}</Chip></span>}
          </>
        )}
        facts={[
          <Text type="supporting" color="secondary" className="ss-detail-meta">
            {row.status === "busy" ? t("Running") : t({ message: "Idle", context: "sessions" })}
            {row.startedAt !== undefined ? ` · ${longDayTimeText(row.startedAt)}` : ""}
          </Text>,
        ]}
        tools={(
          <>
            {row.canClose && (
              <Button variant="ghost" size="sm" pending={props.pending} onClick={props.onClose}><X size={15} />{t("End")}</Button>
            )}
            {row.canHandoff && (
              <Button variant="primary" size="sm" pending={props.pending} onClick={props.onHandoff}>
                <ArrowDownToLine size={15} />{t("Bring into app")}
              </Button>
            )}
          </>
        )}
      />
      <div className="scroll" style={{ padding: "24px", flex: 1 }}>
        <Card padding={5} style={{ maxWidth: 560 }}>
          <VStack gap={3}>
            <HStack gap={2} vAlign="center">
              <Terminal size={18} />
              <Text type="label" weight="semibold">{t("A {agent} session running elsewhere", { agent: agentLabel(row.agent) })}</Text>
            </HStack>
            <Text type="body" color="secondary">
              {row.pid !== undefined
                ? t("This session is running outside the app, such as in a terminal. Choose “Bring into app” to safely end the original process and continue the conversation in this app.")
                : t("This session is active outside the app. Choose “Bring into app” to continue the conversation in this app's Sessions tab.")}
            </Text>
            <Text type="supporting" color="tertiary" className="selectable">{t("Session ID · {sessionID}", { sessionID: row.sessionID })}</Text>
            <HStack gap={2}>
              {row.canHandoff && (
                <Button variant="primary" size="sm" pending={props.pending} onClick={props.onHandoff}>
                  <ArrowDownToLine size={15} />{t("Bring into app")}
                </Button>
              )}
              {row.canClose && (
                <Button variant="ghost" size="sm" pending={props.pending} onClick={props.onClose}>
                  <X size={15} />{t("End original session")}
                </Button>
              )}
            </HStack>
          </VStack>
        </Card>
      </div>
    </>
  );
}
