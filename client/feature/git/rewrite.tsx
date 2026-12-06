import { useState } from "react";
import { Check, GitBranch } from "lucide-react";
import { Text } from "../../core/designsystem/ui/index.ts";
import {
  GIT_INTENTS, type GitBranchItem, type GitBranchesValue, type GitCommitMessage, type GitRepositoryValue,
} from "../../../shared/protocol/git.ts";
import { Button, Dialog, Field, Spinner, TextArea, TextField, relativeTime } from "../../core/designsystem/index.ts";
import { useQuery } from "../../core/data/hooks.ts";
import { PickerGroup, PickerNote, PickerRow } from "./dropdown.tsx";
import { t } from "../../../shared/i18n.ts";

export interface RewriteJob {
  what?: string;
  force?: string;
  run: (changes: "stash" | undefined) => void;
}

export function useRewrite(repository: GitRepositoryValue): { begin: (job: RewriteJob) => void; dialogs: React.ReactNode } {
  const [pending, setPending] = useState<{ step: "changes" | "force"; job: RewriteJob; stash: boolean } | null>(null);
  const advance = (job: RewriteJob, stash: boolean, step: "changes" | "force" | "run") => {
    if (step === "changes" && job.what !== undefined && repository.files.length > 0) {
      setPending({ step: "changes", job, stash });
      return;
    }
    if (step !== "run" && job.force !== undefined) {
      setPending({ step: "force", job, stash });
      return;
    }
    setPending(null);
    job.run(stash ? "stash" : undefined);
  };
  const begin = (job: RewriteJob) => advance(job, false, "changes");
  const operation = pending?.job.force ?? "";
  const close = () => setPending(null);
  const canStash = repository.branch !== undefined && repository.stash === undefined;
  const dialogs = (
    <>
      <Dialog
        open={pending?.step === "changes"} onClose={close} title={t("You have uncommitted changes")}
        actions={canStash ? (
          <>
            <Button onClick={close}>{t("Close")}</Button>
            <Button variant="primary" onClick={() => { if (pending !== null) advance(pending.job, true, "force"); }}>{t("Stash changes and continue")}</Button>
          </>
        ) : <Button onClick={close}>{t("Close")}</Button>}
      >
        <Text color="secondary">
          {t("You can't {what} while the branch has changes. ", { what: pending?.job.what ?? "" })}
          {canStash ? t("You can stash your changes now and restore them later.")
            : repository.branch === undefined ? t("You can't stash changes because you're not on a branch. Commit them first.")
            : t("You already have stashed changes, so you can't stash more. Commit first or clean up the stashed changes.")}
        </Text>
        <ul className="git-dialog-files">
          {repository.files.slice(0, 8).map((file) => <li key={file.path} className="truncate">{file.path}</li>)}
          {repository.files.length > 8 && <li>{t("and {filesCount} more", { filesCount: repository.files.length - 8 })}</li>}
        </ul>
      </Dialog>
      <Dialog
        open={pending?.step === "force"} onClose={close} title={t("{operation} will require a force push", { operation })}
        actions={(
          <>
            <Button onClick={close}>{t("Cancel")}</Button>
            <Button variant="primary" onClick={() => { if (pending !== null) advance(pending.job, pending.stash, "run"); }}>{t("Begin {operation}", { operation: operation.toLowerCase(), operation2: operation })}</Button>
          </>
        )}
      >
        <Text color="secondary">
          {t("When the {operation} finishes, you'll force push to update the remote branch. Force pushing changes the history on the remote and can cause problems for others who share this branch. Continue?", { operation: operation.toLowerCase(), operation2: operation })}
        </Text>
      </Dialog>
    </>
  );
  return { begin, dialogs };
}

export function CherryPickDialog(props: {
  shas: readonly string[] | null; repository: GitRepositoryValue; onClose: () => void;
  onPick: (target: { branch: string; remote?: boolean; create?: boolean }) => void;
}) {
  const open = props.shas !== null;
  const count = props.shas?.length ?? 0;
  const [filter, setFilter] = useState("");
  const [picked, setPicked] = useState<GitBranchItem | null>(null);
  const [naming, setNaming] = useState<string | null>(null);
  const [seen, setSeen] = useState(false);
  if (open !== seen) {
    setSeen(open);
    if (open) {
      setFilter("");
      setPicked(null);
      setNaming(null);
    }
  }
  const branches = useQuery<GitBranchesValue>(GIT_INTENTS.branches, open ? { filter } : null, [props.repository.head, props.repository.stamp]);
  const blocked = (branch: GitBranchItem) => branch.current || branch.worktree !== undefined;
  const pick = (branch: GitBranchItem) => props.onPick({ branch: branch.name, ...(branch.remoteOnly ? { remote: true } : {}) });
  const name = naming?.trim() ?? "";
  if (naming !== null) {
    return (
      <Dialog
        open={open} onClose={props.onClose} title={t("Cherry-pick to a new branch")}
        actions={(
          <>
            <Button onClick={() => setNaming(null)}>{t("Back")}</Button>
            <Button variant="primary" disabled={name === ""} onClick={() => props.onPick({ branch: name, create: true })}>{t("Create branch and cherry-pick")}</Button>
          </>
        )}
      >
        <TextField
          autoFocus placeholder={t("Branch name")} value={naming} onChange={setNaming}
          onKeyDown={(event) => { if (event.key === "Enter" && !event.nativeEvent.isComposing && name !== "") props.onPick({ branch: name, create: true }); }}
        />
        <Text type="supporting" color="secondary">
          {t("Creates a new branch from the default branch and cherry-picks {count, plural, one {# selected commit} other {# selected commits}} onto it.", { count })}
        </Text>
      </Dialog>
    );
  }
  return (
    <Dialog
      open={open} onClose={props.onClose} title={t("Cherry-pick {count, plural, one {# commit} other {# commits}} to a branch", { count })} width={460}
      actions={(
        <>
          <Button onClick={() => setNaming(filter.trim())}>{t("Cherry-pick to a new branch")}</Button>
          <span className="git-grow" />
          <Button onClick={props.onClose}>{t("Cancel")}</Button>
          <Button variant="primary" disabled={picked === null || blocked(picked)} onClick={() => { if (picked !== null) pick(picked); }}>
            {picked === null
              ? t("Cherry-pick {count, plural, one {# commit} other {# commits}}", { count })
              : t("Cherry-pick {count, plural, one {# commit} other {# commits}} to {name}", { count, name: picked.name })}
          </Button>
        </>
      )}
    >
      <TextField autoFocus placeholder={t("Filter branches")} value={filter} onChange={setFilter} />
      <div className="git-dialog-branches" role="listbox" aria-label={t("Branches")}>
        {branches.error !== undefined && <PickerNote>{branches.error}</PickerNote>}
        {branches.data === undefined && branches.error === undefined && <PickerNote><Spinner /></PickerNote>}
        {branches.data !== undefined && branches.data.groups.length === 0 && <PickerNote>{t("No matching branches.")}</PickerNote>}
        {branches.data?.groups.map((group) => (
          <div key={group.title}>
            <PickerGroup>{group.title}</PickerGroup>
            {group.branches.map((branch) => (
              <PickerRow
                key={`${branch.remoteOnly ? "remote:" : ""}${branch.name}`} label={branch.name} disabled={blocked(branch)}
                selected={picked?.name === branch.name && picked.remoteOnly === branch.remoteOnly}
                icon={branch.current ? <Check size={16} /> : <GitBranch size={16} />}
                description={[
                  branch.current ? t("Current branch") : "",
                  branch.worktree !== undefined ? t("In use in the {name} worktree", { name: branch.worktree.name }) : "",
                  branch.remoteOnly ? t("Only on the remote") : "",
                  branch.at === undefined ? "" : relativeTime(branch.at),
                ].filter((part) => part !== "").join(" · ")}
                onPick={() => { if (!blocked(branch)) setPicked(branch); }}
                onDoubleClick={() => { if (!blocked(branch)) pick(branch); }}
              />
            ))}
          </div>
        ))}
      </div>
    </Dialog>
  );
}

export function SquashDialog(props: {
  target: { shas: string[]; onto: string } | null; onClose: () => void; onSubmit: (message: GitCommitMessage) => void;
}) {
  const open = props.target !== null;
  const count = (props.target?.shas.length ?? 0) + 1;
  const loaded = useQuery<GitCommitMessage>(GIT_INTENTS.squashMessage, props.target);
  const [draft, setDraft] = useState<GitCommitMessage | null>(null);
  const [seen, setSeen] = useState<GitCommitMessage | undefined>(undefined);
  if (loaded.data !== seen) {
    setSeen(loaded.data);
    setDraft(loaded.data ?? null);
  }
  const message = open ? draft : null;
  const submit = () => { if (message !== null && message.summary.trim() !== "") props.onSubmit(message); };
  return (
    <Dialog
      open={open} onClose={props.onClose} title={t("Squash {count, plural, one {# commit} other {# commits}}", { count })} width={520}
      actions={(
        <>
          <Button onClick={props.onClose}>{t("Cancel")}</Button>
          <Button variant="primary" disabled={message === null || message.summary.trim() === ""} onClick={submit}>{t("Squash {count, plural, one {# commit} other {# commits}}", { count })}</Button>
        </>
      )}
    >
      {loaded.error !== undefined && <Text color="secondary">{loaded.error}</Text>}
      {message === null && loaded.error === undefined && <Spinner />}
      {message !== null && (
        <>
          <Field label={t("Summary")}>
            <TextField
              autoFocus value={message.summary} onChange={(summary) => setDraft({ ...message, summary })}
              onKeyDown={(event) => { if (event.key === "Enter" && event.metaKey && !event.nativeEvent.isComposing) submit(); }}
            />
          </Field>
          <Field
            label={t("Description")}
            {...((message.coAuthors?.length ?? 0) > 0 ? { hint: t("Includes {coAuthorsCount, plural, one {# co-author} other {# co-authors}}.", { coAuthorsCount: message.coAuthors!.length }) } : {})}
          >
            <TextArea rows={8} value={message.description} onChange={(description) => setDraft({ ...message, description })} />
          </Field>
        </>
      )}
    </Dialog>
  );
}
