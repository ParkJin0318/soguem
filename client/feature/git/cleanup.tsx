import { useState } from "react";
import { AlertCircle, Check, CircleMinus, CircleSlash, FolderTree, GitBranch, Package, RefreshCw } from "lucide-react";
import { Badge, CheckboxInput, Item, Text } from "../../core/designsystem/ui/index.ts";
import {
  GIT_INTENTS, type GitActionReply, type GitCleanupBranch, type GitCleanupValue, type GitCleanupWorktree, type GitPullAllRow, type GitPullAllValue,
  type GitRepositoryValue,
} from "../../../shared/protocol/git.ts";
import { Button, ConfirmDialog, Dialog, Empty, Spinner, relativeTime } from "../../core/designsystem/index.ts";
import { useCore, useQuery } from "../../core/data/hooks.ts";
import type { Report } from "./toolbar.tsx";
import { t } from "../../../shared/i18n.ts";

type Confirm =
  | { kind: "force"; names: string[]; forced: string[] }
  | { kind: "stashes"; shas: string[] }
  | { kind: "worktree"; worktree: GitCleanupWorktree };

export function CleanupDialog(props: { open: boolean; repository: GitRepositoryValue; report: Report; onClose: () => void }) {
  const client = useCore();
  const { repository, report } = props;
  const cleanup = useQuery<GitCleanupValue>(GIT_INTENTS.cleanup, props.open ? {} : null, [repository.head, repository.stamp, repository.remote.detail]);
  const [picked, setPicked] = useState<ReadonlyMap<string, boolean>>(new Map());
  const [stashes, setStashes] = useState<ReadonlySet<string>>(new Set());
  const [confirm, setConfirm] = useState<Confirm | null>(null);
  const [seen, setSeen] = useState(false);
  if (props.open !== seen) {
    setSeen(props.open);
    if (props.open) {
      setPicked(new Map());
      setStashes(new Set());
    }
  }
  const value = cleanup.data;
  const busy = repository.busy !== undefined;
  const branches = value?.branchGroups.flatMap((group) => group.branches).filter((branch) => !branch.kept) ?? [];
  const isChecked = (branch: GitCleanupBranch) => !branch.kept && (picked.get(branch.name) ?? branch.checked);
  const chosen = branches.filter(isChecked);
  const chosenStashes = (value?.stashes ?? []).filter((stash) => stashes.has(stash.sha));
  const run = (name: string, args: unknown) => client.intent<GitActionReply | null>(name, args, { key: name }).then((reply) => {
    if (reply?.message !== undefined) report.message(reply.message);
    cleanup.refetch();
  }, (failure: unknown) => {
    report.error(failure);
    cleanup.refetch();
  });
  const deleteBranches = (names: string[], forced: string[]) => {
    setPicked(new Map());
    void run(GIT_INTENTS.cleanupBranches, { names, ...(forced.length > 0 ? { force: forced } : {}) });
  };
  const onDeleteBranches = () => {
    const names = chosen.map((branch) => branch.name);
    const forced = chosen.filter((branch) => branch.force).map((branch) => branch.name);
    if (forced.length > 0) setConfirm({ kind: "force", names, forced });
    else deleteBranches(names, []);
  };

  return (
    <>
      <Dialog
        open={props.open} onClose={props.onClose} title={t("Clean up")} width={600}
        actions={<Button onClick={props.onClose}>{t("Close")}</Button>}
      >
        {cleanup.error !== undefined && <Text color="secondary">{cleanup.error}</Text>}
        {value === undefined && cleanup.error === undefined && <div className="git-center git-pad"><Spinner /></div>}
        {value !== undefined && (
          <>
            <div className="git-cleanup-head">
              <Text type="supporting" color="secondary" className="git-grow">{value.baseLabel}</Text>
              {value.canFetch && (
                <Button size="sm" disabled={busy} pending={repository.busyAction === "fetch"} onClick={() => void run(GIT_INTENTS.fetch, {})}>
                  <RefreshCw size={14} />{t("Fetch and refresh")}
                </Button>
              )}
            </div>
            {value.empty && <Empty title={t("Nothing to clean up.")} hint={value.branchNote} />}
            {!value.empty && (
              <section className="git-cleanup-section" aria-label={t("Branches")}>
                <div className="git-cleanup-title">
                  <Text weight="semibold" className="git-grow">{t("Branches")}</Text>
                  <Button size="sm" variant="danger" disabled={busy || chosen.length === 0} onClick={onDeleteBranches}>
                    {chosen.length === 0
                      ? t("Choose branches to delete")
                      : t("Delete {chosenCount, plural, one {# branch} other {# branches}}", { chosenCount: chosen.length })}
                  </Button>
                </div>
                <Text type="supporting" color="secondary">{value.branchNote}</Text>
                {value.branchGroups.length === 0 && <Text type="supporting" color="secondary">{t("No branches to delete.")}</Text>}
                {value.branchGroups.map((group) => (
                  <div key={group.title} className="git-cleanup-group">
                    <Text type="supporting" weight="semibold">{group.title}</Text>
                    <Text type="supporting" color="secondary">{group.detail}</Text>
                    {group.branches.map((branch) => (
                      <CleanupRow
                        key={branch.name} icon={<GitBranch size={14} />} label={branch.name}
                        description={[branch.detail, branch.at === undefined ? "" : relativeTime(branch.at)].filter((part) => part !== "").join(" · ")}
                        checked={isChecked(branch)} disabled={branch.kept || busy}
                        onChange={(next) => setPicked((previous) => new Map(previous).set(branch.name, next))}
                        mark={branch.force && !branch.kept ? <span className="ui-chip" data-tone="warning-muted"><span className="truncate">{t("Not merged")}</span></span> : undefined}
                      />
                    ))}
                  </div>
                ))}
              </section>
            )}
            {value.stashes.length > 0 && (
              <section className="git-cleanup-section" aria-label={t("Stashed changes")}>
                <div className="git-cleanup-title">
                  <CheckboxInput
                    size="sm" label={t("Select all stashed changes")} isLabelHidden isDisabled={busy}
                    value={chosenStashes.length === 0 ? false : chosenStashes.length === value.stashes.length ? true : "indeterminate"}
                    onChange={() => setStashes(chosenStashes.length === value.stashes.length ? new Set() : new Set(value.stashes.map((stash) => stash.sha)))}
                  />
                  <Text weight="semibold" className="git-grow">{t("Stashed changes")}</Text>
                  <Button size="sm" variant="danger" disabled={busy || chosenStashes.length === 0} onClick={() => setConfirm({ kind: "stashes", shas: chosenStashes.map((stash) => stash.sha) })}>
                    {chosenStashes.length === 0
                      ? t("Choose stashes to discard")
                      : t("Discard {chosenStashesCount, plural, one {# stash} other {# stashes}}", { chosenStashesCount: chosenStashes.length })}
                  </Button>
                </div>
                {value.stashes.map((stash) => (
                  <CleanupRow
                    key={stash.sha} icon={<Package size={14} />} label={stash.message}
                    description={[
                      stash.branch ?? t("Detached HEAD"), stash.name, relativeTime(stash.at),
                      stash.current ? t("Stash on the current branch") : "",
                    ].filter((part) => part !== "").join(" · ")}
                    checked={stashes.has(stash.sha)} disabled={busy}
                    onChange={(next) => setStashes((previous) => {
                      const set = new Set(previous);
                      if (next) set.add(stash.sha);
                      else set.delete(stash.sha);
                      return set;
                    })}
                    mark={stash.desktop ? <Badge variant="neutral" label="GitHub Desktop" /> : undefined}
                  />
                ))}
              </section>
            )}
            {value.worktrees.length > 0 && (
              <section className="git-cleanup-section" aria-label="worktree">
                <div className="git-cleanup-title"><Text weight="semibold" className="git-grow">worktree</Text></div>
                {value.worktrees.map((worktree) => (
                  <Item
                    key={worktree.path} as="div" density="compact" className="git-cleanup-row" {...({ title: worktree.locked ?? worktree.location } as object)}
                    startContent={<span className="git-picker-icon"><FolderTree size={14} /></span>} label={`${worktree.name} · ${worktree.description}`}
                    description={`${worktree.detail} ${worktree.locked ?? worktree.location}`}
                    endContent={(
                      <Button
                        size="sm" disabled={busy || worktree.locked !== undefined}
                        onClick={() => (worktree.action === "prune" ? void run(GIT_INTENTS.pruneWorktrees, {}) : setConfirm({ kind: "worktree", worktree }))}
                      >
                        {worktree.action === "prune" ? t("Prune") : t("Delete…")}
                      </Button>
                    )}
                  />
                ))}
              </section>
            )}
          </>
        )}
      </Dialog>
      <ConfirmDialog
        open={confirm?.kind === "force"} title={t("Delete unmerged branches too")} confirmLabel={t("Force delete")} danger onClose={() => setConfirm(null)}
        message={confirm?.kind === "force"
          ? t("{forced} {forcedCount, plural, one {has} other {have}} commits that aren't on {base}. Deleting can lose those commits (git branch -D).", { forced: confirm.forced.join(", "), forcedCount: confirm.forced.length, base: value?.base ?? t({ message: "the default branch", context: "git" }) })
          : ""}
        onConfirm={() => { if (confirm?.kind === "force") deleteBranches(confirm.names, confirm.forced); }}
      />
      <ConfirmDialog
        open={confirm?.kind === "stashes"} title={t("Discard stashed changes")} confirmLabel={t("Discard")} danger onClose={() => setConfirm(null)}
        message={confirm?.kind === "stashes"
          ? t("Discards {shasCount, plural, one {# stash} other {# stashes}}. You can't undo this.", { shasCount: confirm.shas.length })
          : ""}
        onConfirm={() => {
          if (confirm?.kind !== "stashes") return;
          setStashes(new Set());
          void run(GIT_INTENTS.cleanupStashes, { shas: confirm.shas });
        }}
      />
      <ConfirmDialog
        open={confirm?.kind === "worktree"} title={t({ message: "Delete worktree", context: "git" })} confirmLabel={t("Delete")} danger onClose={() => setConfirm(null)}
        message={confirm?.kind === "worktree"
          ? t("Deletes the folder of the {name} worktree. Branches and commits stay in the repository. It won't be deleted if it has uncommitted changes.", { name: confirm.worktree.name })
          : ""}
        onConfirm={() => { if (confirm?.kind === "worktree") void run(GIT_INTENTS.removeWorktree, { path: confirm.worktree.path }); }}
      />
    </>
  );
}

function CleanupRow(props: {
  icon: React.ReactNode; label: string; description: string; checked: boolean; disabled: boolean; mark?: React.ReactNode | undefined; onChange: (checked: boolean) => void;
}) {
  return (
    <Item
      as="div" density="compact" className="git-cleanup-row" isDisabled={props.disabled} label={props.label} description={props.description}
      onClick={() => { if (!props.disabled) props.onChange(!props.checked); }}
      startContent={(
        <span className="git-cleanup-start" onClick={(event) => event.stopPropagation()}>
          <CheckboxInput size="sm" label={props.label} isLabelHidden isDisabled={props.disabled} value={props.checked} onChange={() => props.onChange(!props.checked)} />
          <span className="git-picker-icon">{props.icon}</span>
        </span>
      )}
      {...(props.mark !== undefined ? { endContent: props.mark } : {})}
    />
  );
}

const PULL_ICONS: Record<GitPullAllRow["status"], React.ReactNode> = {
  waiting: <CircleMinus size={14} />,
  running: <Spinner size={14} />,
  updated: <Check size={14} />,
  current: <Check size={14} />,
  skipped: <CircleSlash size={14} />,
  failed: <AlertCircle size={14} />,
};

export function PullAllDialog(props: { open: boolean; value: GitPullAllValue | undefined; onClose: () => void }) {
  const value = props.value;
  return (
    <Dialog open={props.open} onClose={props.onClose} title={t("Pull all repositories")} width={560} actions={<Button onClick={props.onClose}>{t("Close")}</Button>}>
      {value === undefined ? <div className="git-center git-pad"><Spinner /></div> : (
        <>
          <Text type="supporting" color="secondary">{value.title}</Text>
          <div className="git-cleanup-section" role="list" aria-label={t("Repositories")}>
            {value.rows.map((row) => (
              <Item
                key={row.id} as="div" role="listitem" density="compact" className="git-cleanup-row" {...({ title: row.detail === undefined ? row.location : `${row.location}\n${row.detail}` } as object)}
                startContent={<span className="git-pull-icon" data-status={row.status}>{PULL_ICONS[row.status]}</span>}
                label={row.name} description={row.detail === undefined ? row.label : `${row.label} · ${row.detail}`}
              />
            ))}
          </div>
        </>
      )}
    </Dialog>
  );
}
