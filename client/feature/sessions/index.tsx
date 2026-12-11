import {
  SESSIONS_LIST_TOPIC, SESSIONS_LIVE_TOPIC, SESSIONS_REGISTRY_TOPIC,
  type LiveSessionsState, type RegistryState, type SessionListState,
} from "../../../shared/protocol/sessions.ts";
import { cn, InlineError, useSwap } from "../../core/designsystem/index.ts";
import { useTopic } from "../../core/data/hooks.ts";
import { LiveSessionDetail, PastSessionDetail, RegistrySessionDetail } from "./details.tsx";
import { SessionHome } from "./home.tsx";
import { targetSelection } from "./session-actions.ts";
import { useSessions } from "./sessions-context.tsx";
import { WorktreesView } from "./worktrees.tsx";
import "../../core/session/sessions.css";
import "./sessions-tab.css";

export { SessionsProvider } from "./sessions-context.tsx";
export { SessionSidebar, SessionSidebarActions } from "./sidebar.tsx";

export function SessionsView({ active }: { active: boolean }) {
  const live = useTopic<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
  const list = useTopic<SessionListState>(SESSIONS_LIST_TOPIC);
  const registry = useTopic<RegistryState>(SESSIONS_REGISTRY_TOPIC);
  const { actions, listShown } = useSessions();
  const { selection, setSelection, fail, start, closeLive, archive, unarchive } = actions;

  const selectedLive = selection?.kind === "live" ? live?.sessions.find((session) => session.id === selection.id) : undefined;
  const selectedLiveRow = selectedLive === undefined ? undefined
    : [...(list?.pinned ?? []), ...(list?.groups ?? []).flatMap((group) => group.rows)].find((row) => row.key === `live:${selectedLive.id}`);
  const selectedPast = selection?.kind === "past" ? selection.hit : undefined;
  const selectedRegistry = selection?.kind === "registry"
    ? (registry?.rows.find((row) => row.key === selection.row.key) ?? selection.row)
    : undefined;
  const detailKey = selectedLive ? `live:${selectedLive.id}`
    : selectedRegistry ? `registry:${selectedRegistry.key}`
      : selectedPast ? `past:${selectedPast.sessionID}`
        : selection?.kind === "worktrees" ? selection.kind : "home";

  const swap = useSwap(detailKey);

  return (
    <div key={detailKey} className={cn("ss-detail", swap)}>
      {!listShown && actions.error !== null && (
        <div className="ss-detail-error"><InlineError message={actions.error} onDismiss={actions.clearError} /></div>
      )}
      {selectedLive ? (
        <LiveSessionDetail
          summary={selectedLive} active={active} {...(selectedLiveRow?.branch !== undefined ? { branch: selectedLiveRow.branch } : {})}
          onRestart={() => start(selectedLive.target.directory, false)} onClose={() => closeLive(selectedLive.id)} onError={fail}
          onArchive={() => archive({ id: selectedLive.id })}
        />
      ) : selection?.kind === "worktrees" ? (
        <WorktreesView revision={list} onOpen={(target) => setSelection(targetSelection(target))} />
      ) : selectedRegistry ? (
        <RegistrySessionDetail
          row={selectedRegistry}
          pending={registry?.pendingKey === selectedRegistry.key}
          onHandoff={() => actions.handoffExternal(selectedRegistry)}
          onClose={() => actions.closeExternal(selectedRegistry)}
        />
      ) : selectedPast ? (
        <PastSessionDetail
          hit={selectedPast} active={active} onResume={() => actions.resumePast(selectedPast)}
          archived={selection?.kind === "past" && selection.archived === true}
          onArchive={() => archive({ sessionID: selectedPast.sessionID })} onUnarchive={() => unarchive(selectedPast.sessionID)}
        />
      ) : (
        <SessionHome active={active} />
      )}
    </div>
  );
}
