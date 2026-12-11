import { useState } from "react";
import { Brush, FolderOpen, GitBranch, Trash2 } from "lucide-react";
import { CheckboxInput } from "../../core/designsystem/ui/index.ts";
import { Item } from "../../core/designsystem/ui/index.ts";
import { Text } from "../../core/designsystem/ui/index.ts";
import type { SessionRowTarget, SessionWorktreeList, SessionWorktreeRow } from "../../../shared/protocol/sessions.ts";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { Button, Chip, ConfirmDialog, Dialog, Empty, IconButton, InlineError, RiseScope, Spinner } from "../../core/designsystem/index.ts";
import { useQuery } from "../../core/data/hooks.ts";
import { tildePath } from "../../core/session/local.ts";
import { longDayTimeText } from "../../core/designsystem/time-text.ts";
import { useSessionIntent } from "../../core/session/use-session.ts";
import { HeadTitle, SessionHead } from "./session-head.tsx";

const OWNER_STATES: Record<NonNullable<SessionWorktreeRow["owner"]>["state"], string> = {
  open: t("Open session"), dormant: t("Session from a previous run"), archived: t("Archived session"),
};

export function WorktreesView(props: {
  revision: unknown;
  onOpen: (target: SessionRowTarget) => void;
}) {
  const intent = useSessionIntent();
  const query = useQuery<SessionWorktreeList>("sessions.worktrees", {}, [props.revision]);
  const [error, setError] = useState<string | null>(null);
  const [confirming, setConfirming] = useState<{ path: string; message: string } | null>(null);
  const [cleaning, setCleaning] = useState(false);
  const [includeDirty, setIncludeDirty] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const fail = (failure: unknown) => setError(errorMessage(failure));
  const shell = window.soguemShell;
  const list = query.data;

  const remove = (path: string, discard = false) => {
    setError(null);
    intent("sessions.worktree.remove", discard ? { path, discard } : { path }, `sessions.worktree.remove:${path}`).then((reply) => {
      if (reply !== null) setConfirming({ path, message: reply.confirmation });
      else query.refetch();
    }, fail);
  };
  const cleanup = () => {
    setError(null);
    setCleaning(false);
    intent("sessions.worktrees.cleanup", { includeDirty }, "sessions.worktrees.cleanup").then(({ removed, kept }) => {
      setNotice(kept > 0
        ? t("Deleted {removed, plural, one {# worktree} other {# worktrees}} and kept {kept}.", { removed, kept })
        : t("Deleted {removed, plural, one {# worktree} other {# worktrees}}.", { removed }));
      query.refetch();
    }, fail);
  };

  const groups = list?.groups ?? [];
  return (
    <>
      <SessionHead
        title={<HeadTitle>worktree</HeadTitle>} toolsLabel={t("Worktree actions")}
        sub={<span className="caption truncate">{t("Repo copies opened as worktrees from the Sessions tab")}</span>}
        {...(query.loading ? { meta: <Spinner size={12} /> } : {})}
        tools={(
          <Button size="sm" disabled={list === undefined || list.removable === 0} onClick={() => { setIncludeDirty(false); setCleaning(true); }}>
            <Brush size={16} />{t("Clean up…")}
          </Button>
        )}
      />
      <div className="scroll">
        <div className="readable ss-manage">
          <RiseScope>
          <Text as="div" type="supporting" color="secondary">{t("When you archive or close a session, its worktree is deleted too if it has no changes. The conversation stays.")}</Text>
          {error !== null && <InlineError message={error} onDismiss={() => setError(null)} />}
          {query.error !== undefined && <InlineError message={query.error} onRetry={query.refetch} />}
          {notice !== null && <Text as="div" type="supporting" color="secondary" role="status">{notice}</Text>}
          {list !== undefined && groups.length === 0 && (
            <Empty
              title={t("No worktrees.")}
              hint={t("Turn on “Start in worktree” in the new session menu to open a repo copy for each session.")}
            />
          )}
          {groups.map((group) => (
            <section key={group.directory} className="ss-manage-group">
              <div className="ss-manage-group-head">
                <Text type="label" weight="medium" maxLines={1}>{group.title}</Text>
                <span className="caption truncate ss-truncate-head"><bdi>{tildePath(group.directory)}</bdi></span>
              </div>
              <div className="ss-manage-rows" role="list">
                {group.worktrees.map((worktree) => (
                  <Item
                    key={worktree.path} as="div" role="listitem" density="compact" className="ss-manage-row"
                    label={(
                      <span className="ss-worktree-label">
                        <Chip><GitBranch size={12} />{worktree.branch ?? t("Detached HEAD")}</Chip>
                        <span className="truncate caption" title={worktree.path}>
                          <bdi>{worktree.path.startsWith(`${group.directory}/`) ? worktree.path.slice(group.directory.length + 1) : tildePath(worktree.path)}</bdi>
                        </span>
                      </span>
                    )}
                    description={(
                      <span className="ss-worktree-facts">
                        <span className="truncate">
                          {worktree.owner !== undefined ? (
                            <button type="button" className="ss-worktree-owner" onClick={() => props.onOpen(worktree.owner!.target)}>
                              {OWNER_STATES[worktree.owner.state]} · {worktree.owner.title}
                            </button>
                          ) : t("No session using it")}
                          {worktree.createdAt !== undefined ? t(" · created {createdAt}", { createdAt: longDayTimeText(worktree.createdAt) }) : ""}
                        </span>
                        {worktree.unsaved !== undefined && <span className="ss-worktree-unsaved">{worktree.unsaved}</span>}
                      </span>
                    )}
                    endContent={(
                      <span className="ss-manage-actions">
                        {shell !== undefined && (
                          <IconButton label={t("Show in Finder")} onClick={() => shell.revealPath(worktree.path)}><FolderOpen size={16} /></IconButton>
                        )}
                        <IconButton label={worktree.locked ?? t("Delete")} disabled={worktree.locked !== undefined} onClick={() => remove(worktree.path)}>
                          <Trash2 size={16} />
                        </IconButton>
                      </span>
                    )}
                  />
                ))}
              </div>
            </section>
          ))}
          </RiseScope>
        </div>
      </div>
      <ConfirmDialog
        open={confirming !== null} title={t("Delete worktree with changes")} message={confirming?.message} confirmLabel={t("Delete anyway")} danger
        onConfirm={() => { if (confirming !== null) remove(confirming.path, true); }} onClose={() => setConfirming(null)}
      />
      <Dialog
        open={cleaning} onClose={() => setCleaning(false)} title={t("Clean up worktrees")}
        actions={(
          <>
            <Button onClick={() => setCleaning(false)}>{t("Cancel")}</Button>
            <Button variant={includeDirty ? "danger" : "primary"} onClick={cleanup}>
              {t("Delete {removable, plural, one {# worktree} other {# worktrees}}", { removable: list === undefined ? 0 : includeDirty ? list.removable : list.removable - list.dirty })}
            </Button>
          </>
        )}
      >
        <Text as="div" color="secondary">{t("Deletes worktrees that no open session uses. Sessions and conversations stay, and commits on their branches stay in the original repo.")}</Text>
        {list !== undefined && list.dirty > 0 && (
          <CheckboxInput
            size="sm" value={includeDirty} onChange={(checked) => setIncludeDirty(checked)}
            label={t("Also delete {dirty, plural, one {# worktree} other {# worktrees}} with unsaved work", { dirty: list.dirty })}
            description={t("Those changes will be lost.")}
          />
        )}
      </Dialog>
    </>
  );
}
