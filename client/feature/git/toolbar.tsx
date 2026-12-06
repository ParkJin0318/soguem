import { useState } from "react";
import {
  ArrowDown, ArrowUp, Check, ChevronDown, CloudOff, FolderGit2, FolderTree, GitBranch, Lock, Plus, RefreshCw, Trash2, UploadCloud,
} from "lucide-react";
import { Badge, Button as ToolButton, Text, Toolbar as Bar, VStack } from "../../core/designsystem/ui/index.ts";
import {
  GIT_INTENTS, type GitActionReply, type GitBranchItem, type GitBranchesValue, type GitPullAllValue, type GitRepositoryItem, type GitRepositoryValue,
  type GitStateValue, type GitWorktreeItem, type GitWorktreePreview,
} from "../../../shared/protocol/git.ts";
import {
  Button, ConfirmDialog, ContextMenu, Dialog, Field, IconButton, Menu, Spinner, TextField, Toggle, relativeTime, type ContextMenuAt, type MenuItem,
} from "../../core/designsystem/index.ts";
import { useCore, useQuery } from "../../core/data/hooks.ts";
import { CleanupDialog, PullAllDialog } from "./cleanup.tsx";
import { PlannedPath } from "./parts.tsx";
import { Picker, PickerBody, PickerFoot, PickerGroup, PickerHead, PickerNote, PickerRow } from "./dropdown.tsx";
import { t } from "../../../shared/i18n.ts";

export interface Report {
  error: (failure: unknown) => void;
  message: (text: string) => void;
}

interface NewWorktree {
  name: string;
  branch: string;
}

export function Toolbar(props: { state: GitStateValue; report: Report; onClone: () => void }) {
  const client = useCore();
  const repository = props.state.repository;
  const [adding, setAdding] = useState<NewWorktree | null>(null);
  const [cleaning, setCleaning] = useState(false);
  const [pullAll, setPullAll] = useState<{ open: boolean; result?: GitPullAllValue }>({ open: false });
  const ready = repository !== undefined && repository.error === undefined ? repository : undefined;
  const startPullAll = () => {
    if (props.state.pullAll !== undefined) {
      setPullAll((previous) => ({ ...previous, open: true }));
      return;
    }
    setPullAll({ open: true });
    client.intent<GitPullAllValue>(GIT_INTENTS.pullAll, {}, { key: GIT_INTENTS.pullAll }).then(
      (result) => setPullAll((previous) => ({ ...previous, result })),
      (failure: unknown) => { setPullAll({ open: false }); props.report.error(failure); },
    );
  };
  const addWorktree = (id: string) => {
    if (id === props.state.selectedID) {
      setAdding({ name: "", branch: "" });
      return;
    }
    void client.intent(GIT_INTENTS.select, { id }, { key: GIT_INTENTS.select }).then(() => setAdding({ name: "", branch: "" }), props.report.error);
  };
  return (
    <Bar
      className="git-toolbar" label={t("Repository tools")} size="md" gap={1}
      startContent={(
        <>
          <RepositoryPicker state={props.state} report={props.report} onClone={props.onClone} onAddWorktree={addWorktree} onPullAll={startPullAll} />
          <PullAllDialog open={pullAll.open} value={props.state.pullAll ?? pullAll.result} onClose={() => setPullAll({ open: false })} />
          {ready !== undefined && (
            <>
              {ready.worktrees.length > 1 && <WorktreePicker repository={ready} report={props.report} onAdd={() => setAdding({ name: "", branch: "" })} />}
              <BranchPicker
                repository={ready} report={props.report} onCleanup={() => setCleaning(true)}
                onCheckoutInWorktree={(branch) => setAdding({ name: `${props.state.repositories.find((item) => item.id === props.state.selectedID)?.name ?? ready.name}-${branch.replace(/\//g, "-")}`, branch })}
              />
              <CleanupDialog open={cleaning} repository={ready} report={props.report} onClose={() => setCleaning(false)} />
              <AddWorktreeDialog repository={ready} initial={adding} report={props.report} onClose={() => setAdding(null)} />
            </>
          )}
        </>
      )}
    />
  );
}

export function addLocalRepository(client: ReturnType<typeof useCore>, report: Report, initial?: string): Promise<void> {
  const shell = window.soguemShell;
  if (shell === undefined) return Promise.resolve();
  return shell.chooseDirectory(initial).then((path) => {
    if (path) return client.intent(GIT_INTENTS.addRepository, { path }, { key: GIT_INTENTS.addRepository }).then(() => undefined);
    return undefined;
  }).catch(report.error);
}

function RepositoryPicker(props: { state: GitStateValue; report: Report; onClone: () => void; onAddWorktree: (id: string) => void; onPullAll: () => void }) {
  const client = useCore();
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState("");
  const { state } = props;
  const current = state.repositories.find((item) => item.id === state.selectedID);
  const shell = window.soguemShell;
  const run = (name: string, args: unknown) => client.intent(name, args, { key: name }).catch(props.report.error);
  const close = () => {
    setOpen(false);
    setFilter("");
  };
  const needle = filter.trim().toLowerCase();
  const visible = needle === "" ? state.repositories
    : state.repositories.filter((item) => `${item.name} ${item.location} ${item.gitHub?.fullName ?? ""}`.toLowerCase().includes(needle));
  const pick = (item: GitRepositoryItem) => {
    close();
    if (item.id !== state.selectedID) void run(GIT_INTENTS.select, { id: item.id });
  };
  const addItems: MenuItem[] = [
    { label: t("Clone repository…"), onSelect: () => { close(); props.onClone(); } },
    ...(shell !== undefined ? [{ label: t("Add local repository…"), onSelect: () => { close(); void addLocalRepository(client, props.report, current?.id); } }] : []),
  ];
  const rowItems = (item: GitRepositoryItem): MenuItem[] => [
    { label: t("New worktree…"), disabled: item.missing, onSelect: () => { close(); props.onAddWorktree(item.id); } },
    { label: t("Copy name"), divider: true, onSelect: () => void navigator.clipboard.writeText(item.name) },
    { label: t("Copy path"), onSelect: () => void navigator.clipboard.writeText(item.id) },
    { label: t("View on GitHub"), divider: true, disabled: item.gitHub === undefined, onSelect: () => void window.open(item.gitHub?.webURL, "_blank", "noopener,noreferrer") },
    ...(shell !== undefined ? [{ label: t("Show in Finder"), disabled: item.missing, onSelect: () => shell.revealPath(item.id) }] : []),
    { label: t("Remove from list"), danger: true, divider: true, onSelect: () => void run(GIT_INTENTS.removeRepository, { id: item.id }) },
  ];
  return (
    <>
      <Picker
        open={open} onOpenChange={(next) => (next ? setOpen(true) : close())} label={t("Choose repository")} width={380}
        trigger={(trigger) => (
          <ToolButton
            {...trigger} className="git-tool" variant="ghost" size="md" label={current?.name ?? t("No repository")} tooltip={t("Current repository")}
            icon={<FolderGit2 size={16} />} endContent={<ChevronDown size={14} className="git-tool-chevron" />}
          />
        )}
      >
        <PickerHead>
          <TextField
            autoFocus size="sm" placeholder={t("Filter repositories")} value={filter} onChange={setFilter}
            onKeyDown={(event) => {
              const first = visible.find((item) => !item.missing);
              if (event.key === "Enter" && !event.nativeEvent.isComposing && needle !== "" && first !== undefined) pick(first);
            }}
          />
          <Menu
            align="right" items={addItems}
            trigger={(toggle) => <Button size="sm" aria-haspopup="menu" onClick={toggle}><Plus size={14} />{t("Add")}<ChevronDown size={14} /></Button>}
          />
        </PickerHead>
        <PickerBody label={t("Repositories")}>
          {(state.cloning ?? []).length > 0 && <PickerGroup>{t("Cloning")}</PickerGroup>}
          {(state.cloning ?? []).map((item) => (
            <PickerRow
              key={item.location} selected={false} disabled icon={<Spinner size={14} />} label={item.name} description={item.location} title={item.location}
              onPick={() => undefined}
            />
          ))}
          {state.repositories.length === 0 && (state.cloning ?? []).length === 0 && (
            <PickerNote>
              {t("No repositories yet. Use Add to clone a GitHub repository or add a local one.")}
            </PickerNote>
          )}
          {state.repositories.length > 0 && visible.length === 0 && <PickerNote>{t("No matching repositories.")}</PickerNote>}
          {visible.map((item) => (
            <PickerRow
              key={item.id} selected={item.id === state.selectedID} title={item.location} label={item.name}
              icon={item.id === state.selectedID ? <Check size={16} /> : <FolderGit2 size={16} />}
              description={item.missing ? t("Not found · {location}", { location: item.location }) : item.gitHub?.fullName ?? item.location}
              onPick={() => pick(item)} menu={{ label: t("Repository menu"), items: rowItems(item) }}
            />
          ))}
        </PickerBody>
        {state.repositories.length > 0 && (
          <PickerFoot>
            <Text type="supporting" color="secondary" className="git-grow">
              {state.pullAll !== undefined ? state.pullAll.title : t("Fetches, then pulls with fast-forward only.")}
            </Text>
            <Button size="sm" onClick={() => { close(); props.onPullAll(); }}>
              {state.pullAll !== undefined ? <Spinner size={14} /> : <ArrowDown size={14} />}{t("Pull all repositories")}
            </Button>
          </PickerFoot>
        )}
      </Picker>
    </>
  );
}

type BranchDialog =
  | { kind: "create" }
  | { kind: "rename"; branch: GitBranchItem }
  | { kind: "delete"; branch: GitBranchItem }
  | { kind: "carry"; branch: GitBranchItem; leaveLabel: string | undefined; bringLabel: string | undefined };

function BranchPicker(props: { repository: GitRepositoryValue; report: Report; onCheckoutInWorktree: (branch: string) => void; onCleanup: () => void }) {
  const client = useCore();
  const { repository } = props;
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState("");
  const [dialog, setDialog] = useState<BranchDialog | null>(null);
  const branches = useQuery<GitBranchesValue>(GIT_INTENTS.branches, open ? { filter } : null, [repository.head, repository.branch, repository.stamp]);
  const busy = repository.busy !== undefined;
  const run = (name: string, args: unknown) => client.intent<GitActionReply | null>(name, args, { key: name });
  const fail = props.report.error;

  const checkout = (branch: GitBranchItem, changes?: "stash" | "bring") => {
    setOpen(false);
    run(GIT_INTENTS.checkout, { branch: branch.name, ...(branch.remoteOnly ? { remote: true } : {}), ...(changes !== undefined ? { changes } : {}) }).catch(fail);
  };
  const pick = (branch: GitBranchItem) => {
    if (branch.current) {
      setOpen(false);
      return;
    }
    if (branches.data?.hasChanges === true && branch.worktree === undefined) setDialog({ kind: "carry", branch, leaveLabel: branches.data.leaveLabel, bringLabel: branches.data.bringLabel });
    else checkout(branch);
  };
  const merge = (branch: GitBranchItem) => {
    setOpen(false);
    run(GIT_INTENTS.merge, { branch: branch.name, ...(branch.remoteOnly ? { remote: true } : {}) }).then((reply) => {
      if (reply?.message !== undefined) props.report.message(reply.message);
    }, fail);
  };
  const menuItems = (branch: GitBranchItem): MenuItem[] => [
    ...(branch.current ? [] : [{ label: t("Merge into {branchLabel}", { branchLabel: repository.branchLabel }), onSelect: () => merge(branch) }]),
    ...(branch.current || branch.worktree !== undefined ? [] : [{ label: t("Checkout in new worktree…"), onSelect: () => { setOpen(false); props.onCheckoutInWorktree(branch.name); } }]),
    ...(branch.worktree === undefined ? [] : [{ label: t("Switch to the {name} worktree", { name: branch.worktree.name }), onSelect: () => checkout(branch) }]),
    ...(branch.remoteOnly ? [] : [{ label: t("Rename…"), divider: true, onSelect: () => setDialog({ kind: "rename", branch }) }]),
    { label: t("Copy name"), ...(branch.remoteOnly ? { divider: true } : {}), onSelect: () => void navigator.clipboard.writeText(branch.name) },
    ...(branch.remoteOnly || branch.current || branch.worktree !== undefined ? [] : [{ label: t("Delete…"), danger: true, divider: true, onSelect: () => setDialog({ kind: "delete", branch }) }]),
  ];

  return (
    <>
      <Picker
        open={open} onOpenChange={setOpen} label={t("Choose branch")} width={380}
        trigger={(trigger) => (
          <ToolButton
            {...trigger} className="git-tool" variant="ghost" size="md" label={repository.branchLabel} tooltip={repository.branchDetail} isDisabled={busy}
            icon={<GitBranch size={16} />} endContent={<ChevronDown size={14} className="git-tool-chevron" />}
          />
        )}
      >
        <PickerHead>
          <TextField autoFocus size="sm" placeholder={t("Filter branches")} value={filter} onChange={setFilter} />
          <Button size="sm" onClick={() => setDialog({ kind: "create" })}><Plus size={14} />{t("New branch")}</Button>
        </PickerHead>
        <PickerBody label={t("Branches")}>
          {branches.error !== undefined && <PickerNote>{branches.error}</PickerNote>}
          {branches.data === undefined && branches.error === undefined && <PickerNote><Spinner /></PickerNote>}
          {branches.data !== undefined && branches.data.groups.length === 0 && <PickerNote>{t("No matching branches.")}</PickerNote>}
          {branches.data?.groups.map((group) => (
            <div key={group.title}>
              <PickerGroup>{group.title}</PickerGroup>
              {group.branches.map((branch) => (
                <PickerRow
                  key={`${branch.remoteOnly ? "remote:" : ""}${branch.name}`} selected={branch.current} label={branch.name}
                  icon={branch.current ? <Check size={16} /> : <GitBranch size={16} />}
                  description={branch.remoteOnly || branch.at !== undefined || branch.worktree !== undefined ? [
                    branch.worktree !== undefined ? t("In use in the {name} worktree", { name: branch.worktree.name }) : "",
                    branch.remoteOnly ? t("Only on the remote") : "",
                    branch.at === undefined ? "" : relativeTime(branch.at),
                  ].filter((part) => part !== "").join(" · ") : undefined}
                  onPick={() => pick(branch)} menu={{ label: t("Branch menu"), items: menuItems(branch) }}
                  mark={branch.worktree !== undefined && <span className="git-row-mark" title={branch.worktree.path}><FolderTree size={14} /></span>}
                />
              ))}
            </div>
          ))}
        </PickerBody>
        <PickerFoot>
          <Text type="supporting" color="secondary" className="git-grow">{t("Merged or remote-deleted branches, stashed changes, worktrees")}</Text>
          <Button size="sm" disabled={busy} onClick={() => { setOpen(false); props.onCleanup(); }}>{t("Clean up…")}</Button>
        </PickerFoot>
      </Picker>
      <NameDialog
        open={dialog?.kind === "create"} title={t("New branch")} confirmLabel={t("Create branch")} initial=""
        hint={repository.branch === undefined
          ? t("Creates it from the current HEAD.")
          : t("Creates it from {branch} and brings your uncommitted changes to the new branch.", { branch: repository.branch })}
        onClose={() => setDialog(null)}
        onSubmit={(name) => { setDialog(null); setOpen(false); run(GIT_INTENTS.createBranch, { name }).catch(fail); }}
      />
      <NameDialog
        open={dialog?.kind === "rename"} title={t("Rename branch")} confirmLabel={t("Rename")} initial={dialog?.kind === "rename" ? dialog.branch.name : ""}
        onClose={() => setDialog(null)}
        onSubmit={(next) => {
          if (dialog?.kind !== "rename") return;
          setDialog(null);
          run(GIT_INTENTS.renameBranch, { name: dialog.branch.name, next }).catch(fail);
        }}
      />
      <DeleteBranchDialog
        branch={dialog?.kind === "delete" ? dialog.branch : undefined} onClose={() => setDialog(null)}
        onConfirm={(branch, remote) => { setDialog(null); run(GIT_INTENTS.deleteBranch, { name: branch.name, ...(remote ? { remote } : {}) }).catch(fail); }}
      />
      <Dialog
        open={dialog?.kind === "carry"} onClose={() => setDialog(null)} title={t("You have uncommitted changes")}
        actions={<Button onClick={() => setDialog(null)}>{t("Cancel")}</Button>}
      >
        <Text color="secondary">{dialog?.kind === "carry" ? t("Choose what to do with your changes when you switch to {name}.", { name: dialog.branch.name }) : ""}</Text>
        <VStack gap={2} hAlign="stretch">
          <Button variant="primary" onClick={() => { if (dialog?.kind === "carry") checkout(dialog.branch, "stash"); setDialog(null); }}>
            {(dialog?.kind === "carry" ? dialog.leaveLabel : undefined) ?? t("Stash my changes")}
          </Button>
          <Button onClick={() => { if (dialog?.kind === "carry") checkout(dialog.branch, "bring"); setDialog(null); }}>
            {(dialog?.kind === "carry" ? dialog.bringLabel : undefined) ?? t("Bring my changes")}
          </Button>
        </VStack>
      </Dialog>
    </>
  );
}

export function NameDialog(props: {
  open: boolean; title: string; confirmLabel: string; initial: string; hint?: string; placeholder?: string; onClose: () => void; onSubmit: (name: string) => void;
}) {
  const [name, setName] = useState(props.initial);
  const [seen, setSeen] = useState(false);
  if (props.open !== seen) {
    setSeen(props.open);
    if (props.open) setName(props.initial);
  }
  const value = name.trim();
  return (
    <Dialog
      open={props.open} onClose={props.onClose} title={props.title}
      actions={(
        <>
          <Button onClick={props.onClose}>{t("Cancel")}</Button>
          <Button variant="primary" disabled={value === "" || value === props.initial} onClick={() => props.onSubmit(value)}>{props.confirmLabel}</Button>
        </>
      )}
    >
      <TextField
        autoFocus placeholder={props.placeholder ?? t("Branch name")} value={name} onChange={setName}
        onKeyDown={(event) => { if (event.key === "Enter" && !event.nativeEvent.isComposing && value !== "" && value !== props.initial) props.onSubmit(value); }}
      />
      {props.hint !== undefined && <Text type="supporting" color="secondary">{props.hint}</Text>}
    </Dialog>
  );
}

function DeleteBranchDialog(props: { branch: GitBranchItem | undefined; onClose: () => void; onConfirm: (branch: GitBranchItem, remote: boolean) => void }) {
  const [remote, setRemote] = useState(false);
  const branch = props.branch;
  return (
    <Dialog
      open={branch !== undefined} onClose={props.onClose} title={t("Delete branch")}
      actions={(
        <>
          <Button onClick={props.onClose}>{t("Cancel")}</Button>
          <Button variant="danger" onClick={() => { if (branch !== undefined) props.onConfirm(branch, remote); setRemote(false); }}><Trash2 size={14} />{t("Delete")}</Button>
        </>
      )}
    >
      <Text color="secondary">{branch === undefined ? "" : t("Deletes {name}. Any unmerged commits will be lost.", { name: branch.name })}</Text>
      {branch?.upstream !== undefined && <Toggle checked={remote} onChange={setRemote} label={t("Also delete the remote branch ({upstream})", { upstream: branch.upstream })} />}
    </Dialog>
  );
}

function WorktreePicker(props: { repository: GitRepositoryValue; report: Report; onAdd: () => void }) {
  const client = useCore();
  const { repository } = props;
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState("");
  const [menu, setMenu] = useState<{ at: ContextMenuAt; worktree: GitWorktreeItem } | null>(null);
  const [renaming, setRenaming] = useState<GitWorktreeItem | null>(null);
  const [removing, setRemoving] = useState<GitWorktreeItem | null>(null);
  const shell = window.soguemShell;
  const busy = repository.busy !== undefined;
  const current = repository.worktrees.find((worktree) => worktree.current);
  const run = (name: string, args: unknown) => client.intent(name, args, { key: name }).catch(props.report.error);
  const needle = filter.trim().toLowerCase();
  const visible = needle === "" ? repository.worktrees
    : repository.worktrees.filter((worktree) => `${worktree.name} ${worktree.description}`.toLowerCase().includes(needle));
  const groups = [
    { title: t("Main worktree"), items: visible.filter((worktree) => worktree.main) },
    { title: t("Other worktrees"), items: visible.filter((worktree) => !worktree.main) },
  ].filter((group) => group.items.length > 0);
  const missing = repository.worktrees.some((worktree) => worktree.missing);

  const pick = (worktree: GitWorktreeItem) => {
    if (worktree.missing) return;
    setOpen(false);
    if (!worktree.current) void run(GIT_INTENTS.switchWorktree, { path: worktree.path });
  };
  const items = (worktree: GitWorktreeItem): MenuItem[] => [
    { label: t("Rename…"), disabled: worktree.locked !== undefined || worktree.missing, onSelect: () => setRenaming(worktree) },
    { label: t("Copy name"), divider: true, onSelect: () => void navigator.clipboard.writeText(worktree.name) },
    { label: t("Copy path"), onSelect: () => void navigator.clipboard.writeText(worktree.path) },
    ...(shell !== undefined && !worktree.missing ? [{ label: t("Show in Finder"), onSelect: () => shell.revealPath(worktree.path) }] : []),
    { label: worktree.missing ? t("Prune from list") : t("Delete…"), danger: true, divider: true, disabled: worktree.locked !== undefined, onSelect: () => setRemoving(worktree) },
  ];

  return (
    <>
      <Picker
        open={open} onOpenChange={setOpen} label={t("Choose worktree")} width={400}
        trigger={(trigger) => (
          <ToolButton
            {...trigger} className="git-tool" variant="ghost" size="md" label={current?.name ?? repository.name} tooltip={t("Current worktree")} isDisabled={busy}
            icon={<FolderTree size={16} />}
            endContent={<><Badge variant="neutral" label={repository.worktrees.length} /><ChevronDown size={14} className="git-tool-chevron" /></>}
            onContextMenu={(event) => { if (current === undefined) return; event.preventDefault(); setMenu({ at: { x: event.clientX, y: event.clientY }, worktree: current }); }}
          />
        )}
      >
        <PickerHead>
          <TextField autoFocus size="sm" placeholder={t("Filter worktrees")} value={filter} onChange={setFilter} />
          <Button size="sm" onClick={() => { setOpen(false); props.onAdd(); }}><Plus size={14} />{t("New worktree")}</Button>
        </PickerHead>
        <PickerBody label={t("Worktrees")}>
          {groups.length === 0 && <PickerNote>{t("No matching worktrees.")}</PickerNote>}
          {groups.map((group) => (
            <div key={group.title}>
              <PickerGroup>{group.title}</PickerGroup>
              {group.items.map((worktree) => (
                <PickerRow
                  key={worktree.path} selected={worktree.current} disabled={worktree.missing} title={worktree.location} label={worktree.name}
                  icon={worktree.current ? <Check size={16} /> : <FolderGit2 size={16} />}
                  description={worktree.missing ? t("Folder is missing · {location}", { location: worktree.location }) : worktree.description}
                  onPick={() => pick(worktree)} menu={{ label: t("Worktree menu"), items: items(worktree) }}
                  mark={worktree.locked !== undefined && !worktree.main && <span className="git-row-mark" title={worktree.locked}><Lock size={14} /></span>}
                />
              ))}
            </div>
          ))}
        </PickerBody>
        {missing && (
          <PickerFoot>
            <Text type="supporting" color="secondary" className="git-grow">{t("Some worktrees have missing folders.")}</Text>
            <Button size="sm" onClick={() => void run(GIT_INTENTS.pruneWorktrees, {})}>{t("Clean up")}</Button>
          </PickerFoot>
        )}
      </Picker>
      <ContextMenu at={menu?.at ?? null} items={menu === null ? [] : items(menu.worktree)} onClose={() => setMenu(null)} />
      <NameDialog
        open={renaming !== null} title={t("Rename worktree")} confirmLabel={t("Rename")} initial={renaming?.name ?? ""} placeholder={t("Worktree name")}
        hint={t("Renames it within the same folder. The branch stays the same.")}
        onClose={() => setRenaming(null)}
        onSubmit={(name) => {
          if (renaming === null) return;
          const path = renaming.path;
          setRenaming(null);
          void run(GIT_INTENTS.moveWorktree, { path, name });
        }}
      />
      <RemoveWorktreeDialog
        worktree={removing} onClose={() => setRemoving(null)}
        onConfirm={(worktree, force) => { setRemoving(null); void run(GIT_INTENTS.removeWorktree, { path: worktree.path, ...(force ? { force } : {}) }); }}
      />
    </>
  );
}

function RemoveWorktreeDialog(props: { worktree: GitWorktreeItem | null; onClose: () => void; onConfirm: (worktree: GitWorktreeItem, force: boolean) => void }) {
  const [force, setForce] = useState(false);
  const worktree = props.worktree;
  return (
    <Dialog
      open={worktree !== null} onClose={() => { setForce(false); props.onClose(); }} title={worktree?.missing === true ? t("Prune worktree") : t({ message: "Delete worktree", context: "git" })}
      actions={(
        <>
          <Button onClick={() => { setForce(false); props.onClose(); }}>{t("Cancel")}</Button>
          <Button variant="danger" onClick={() => { if (worktree !== null) props.onConfirm(worktree, force); setForce(false); }}><Trash2 size={14} />{worktree?.missing === true ? t("Prune") : t("Delete")}</Button>
        </>
      )}
    >
      <Text color="secondary">
        {worktree === null ? "" : worktree.missing
          ? t("The folder for {name} is already gone. Only its registration in the repository is pruned.", { name: worktree.name })
          : (worktree.branch === undefined ? (worktree.current ? t("Deletes the folder of the {name} worktree. The branch and commits stay in the repository. You're viewing this worktree, so it switches to the main worktree first.", { name: worktree.name }) : t("Deletes the folder of the {name} worktree. The branch and commits stay in the repository.", { name: worktree.name })) : (worktree.current ? t("Deletes the folder of the {name} worktree. The branch ({branch}) and commits stay in the repository. You're viewing this worktree, so it switches to the main worktree first.", { name: worktree.name, branch: worktree.branch }) : t("Deletes the folder of the {name} worktree. The branch ({branch}) and commits stay in the repository.", { name: worktree.name, branch: worktree.branch })))}
      </Text>
      {worktree?.missing === false && <Toggle checked={force} onChange={setForce} label={t("Delete even with uncommitted changes")} />}
    </Dialog>
  );
}

function AddWorktreeDialog(props: { repository: GitRepositoryValue; initial: NewWorktree | null; report: Report; onClose: () => void }) {
  const client = useCore();
  const [name, setName] = useState("");
  const [branch, setBranch] = useState("");
  const [parent, setParent] = useState<string | undefined>(undefined);
  const [pending, setPending] = useState(false);
  const [seen, setSeen] = useState<NewWorktree | null>(null);
  if (props.initial !== seen) {
    setSeen(props.initial);
    if (props.initial !== null) {
      setName(props.initial.name);
      setBranch(props.initial.branch);
      setParent(undefined);
    }
  }
  const preview = useQuery<GitWorktreePreview>(GIT_INTENTS.previewWorktree, props.initial === null || name.trim() === "" ? null : {
    name: name.trim(), ...(branch.trim() !== "" ? { branch: branch.trim() } : {}), ...(parent !== undefined ? { parent } : {}),
  }, [props.repository.head]);
  const plan = preview.data;
  const valid = name.trim() !== "" && plan !== undefined && plan.blocked === undefined && !preview.loading;
  const shell = window.soguemShell;
  const submit = () => {
    if (!valid || pending) return;
    setPending(true);
    client.intent(GIT_INTENTS.addWorktree, {
      name: name.trim(), ...(branch.trim() !== "" ? { branch: branch.trim() } : {}), ...(parent !== undefined ? { parent } : {}),
    }, { key: GIT_INTENTS.addWorktree }).then(props.onClose, props.report.error).finally(() => setPending(false));
  };
  return (
    <Dialog
      open={props.initial !== null} onClose={props.onClose} title={t("New worktree")} width={480}
      actions={(
        <>
          <Button onClick={props.onClose}>{t("Cancel")}</Button>
          <Button variant="primary" disabled={!valid} pending={pending} onClick={submit}>{t("Create worktree")}</Button>
        </>
      )}
    >
      <Field label={t("Name")}>
        <TextField
          autoFocus placeholder={t("Worktree name")} value={name} onChange={setName}
          onKeyDown={(event) => { if (event.key === "Enter" && !event.nativeEvent.isComposing) submit(); }}
        />
      </Field>
      <Field label={t("Branch")} hint={plan === undefined ? "" : plan.blocked ?? plan.hint}>
        <TextField
          placeholder={plan === undefined ? t("Branch name") : t("Leave empty for {branch}", { branch: plan.branch })} value={branch} onChange={setBranch}
          onKeyDown={(event) => { if (event.key === "Enter" && !event.nativeEvent.isComposing) submit(); }}
        />
      </Field>
      <PlannedPath
        location={plan?.location ?? `${parent ?? props.repository.worktreeHome.location}/…`} blocked={plan?.blocked !== undefined}
        {...(shell !== undefined ? { onChange: () => void shell.chooseDirectory(parent ?? props.repository.worktreeHome.path).then((path) => { if (path) setParent(path); }) } : {})}
      />
    </Dialog>
  );
}

export function RemoteButton(props: { repository: GitRepositoryValue; report: Report }) {
  const client = useCore();
  const { repository } = props;
  const remote = repository.remote;
  const [forcing, setForcing] = useState(false);
  const busy = repository.busy;
  const fail = props.report.error;
  const run = (name: string, args: unknown = {}) => client.intent<GitActionReply | null>(name, args, { key: name }).then((reply) => {
    if (reply?.message !== undefined) props.report.message(reply.message);
  }, fail);
  const primary = () => {
    switch (remote.kind) {
      case "fetch": return run(GIT_INTENTS.fetch);
      case "pull": return run(GIT_INTENTS.pull);
      case "push":
      case "publish": return run(GIT_INTENTS.push);
      case "none": return undefined;
    }
  };
  const icon = busy !== undefined ? <Spinner size={14} />
    : remote.kind === "pull" ? <ArrowDown size={16} />
    : remote.kind === "push" ? <ArrowUp size={16} />
    : remote.kind === "publish" ? <UploadCloud size={16} />
    : remote.kind === "none" ? <CloudOff size={16} />
    : <RefreshCw size={16} />;
  const more: MenuItem[] = [
    { label: t("Fetch"), onSelect: () => void run(GIT_INTENTS.fetch) },
    ...(remote.behind > 0 ? [{ label: t("Pull"), onSelect: () => void run(GIT_INTENTS.pull) }] : []),
    ...(remote.ahead > 0 && remote.kind !== "push" ? [{ label: t("Push"), onSelect: () => void run(GIT_INTENTS.push) }] : []),
    ...(remote.diverged ? [{ label: t("Force push…"), danger: true, divider: true, onSelect: () => setForcing(true) }] : []),
  ];
  return (
    <div className="git-remote">
      <ToolButton
        className="git-tool" variant="secondary" size="md" label={busy ?? remote.label} tooltip={remote.detail} icon={icon}
        isDisabled={busy !== undefined || !remote.enabled} onClick={() => void primary()}
        {...(remote.ahead > 0 || remote.behind > 0 ? {
          endContent: (
            <span className="git-tool-counts">
              {remote.behind > 0 && <Badge variant="neutral" label={`↓${remote.behind}`} />}
              {remote.ahead > 0 && <Badge variant="neutral" label={`↑${remote.ahead}`} />}
            </span>
          ),
        } : {})}
      />
      <Menu
        align="right" items={more}
        trigger={(toggle) => (
          <IconButton label={t("Remote menu")} size="md" disabled={busy !== undefined || remote.kind === "none"} onClick={toggle}><ChevronDown size={16} /></IconButton>
        )}
      />
      <ConfirmDialog
        open={forcing} title={t("Force push")} confirmLabel={t("Force push")} danger onClose={() => setForcing(false)}
        message={t("This overwrites commits that exist only on the remote branch. If someone else pushed commits in the meantime, it doesn't push (--force-with-lease).")}
        onConfirm={() => void run(GIT_INTENTS.push, { force: true })}
      />
    </div>
  );
}

