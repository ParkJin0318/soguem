import { useRef, useState } from "react";
import { Archive, ArrowDown, ArrowUp, Files, FolderOpen, History, MoreHorizontal, PencilLine, RefreshCw, Undo2, UploadCloud, UserMinus, UserPlus } from "lucide-react";
import { Banner, EmptyState, Heading, Item, List, ListItem, Text, TextArea, TextInput } from "../../core/designsystem/ui/index.ts";
import { useContainerReveal } from "../../core/designsystem/ui/index.ts";
import {
  GIT_INTENTS, type GitActionReply, type GitChangedFile, type GitCommitMessage, type GitRepositoryValue,
} from "../../../shared/protocol/git.ts";
import {
  Button, ConfirmDialog, ContextMenu, Empty, IconButton, Menu, VirtualList, type ContextMenuAt, type MenuItem,
} from "../../core/designsystem/index.ts";
import { useCore } from "../../core/data/hooks.ts";
import { DiffPane, useGitDiff, type DiffView } from "./diff.tsx";
import { CoAuthorField } from "./co-authors.tsx";
import { FileName, IncludeBox, PersonAvatar, StatusMark, absolute, isMenuKey, listStep, useListKeys, withClass } from "./parts.tsx";
import { HOVER_INTENT_MS } from "./dropdown.tsx";
import { Workbench } from "./workbench.tsx";
import type { Report } from "./toolbar.tsx";
import { t } from "../../../shared/i18n.ts";

export type ChangesSelection = { kind: "file"; path: string } | { kind: "files"; paths: string[] } | { kind: "stash" };

export interface CommitDraft extends GitCommitMessage {
  amend: boolean;
}

export const EMPTY_DRAFT: CommitDraft = { summary: "", description: "", amend: false };

const IDEAL_SUMMARY = 50;

function selectedPaths(selection: ChangesSelection | undefined): string[] {
  return selection?.kind === "file" ? [selection.path] : selection?.kind === "files" ? selection.paths : [];
}

export function ChangesSidebar(props: {
  repository: GitRepositoryValue; selection: ChangesSelection | undefined; onSelect: (selection: ChangesSelection) => void;
  onOpen: () => void;
  draft: GitCommitMessage & { amend: boolean }; onDraft: (draft: CommitDraft) => void; report: Report;
  onShowHistory: () => void;
}) {
  const client = useCore();
  const { repository, draft } = props;
  const [menu, setMenu] = useState<{ at: ContextMenuAt; paths: string[]; file: GitChangedFile } | null>(null);
  const [discarding, setDiscarding] = useState<string[] | null>(null);
  const anchor = useRef<string | undefined>(undefined);
  const rowReveal = useContainerReveal();
  const [reveal, setReveal] = useState<number | undefined>(undefined);
  const busy = repository.busy !== undefined;
  const locked = busy || repository.conflict !== undefined;
  const run = (name: string, args: unknown = {}) => client.intent(name, args, { key: name }).catch(props.report.error);
  const include = (paths: string[] | undefined, value: boolean) => void run(GIT_INTENTS.include, paths === undefined ? { include: value } : { paths, include: value });
  const shell = window.soguemShell;
  const picked = new Set(selectedPaths(props.selection));
  const files = repository.files;

  const commit = () => {
    if (draft.summary.trim() === "") return;
    const coAuthors = (draft.coAuthors ?? []).map((person) => ({ name: person.name, email: person.email }));
    client.intent(GIT_INTENTS.commit, {
      summary: draft.summary, description: draft.description, ...(draft.amend ? { amend: true } : {}), ...(coAuthors.length > 0 ? { coAuthors } : {}),
    }, { key: GIT_INTENTS.commit }).then(() => props.onDraft(EMPTY_DRAFT), props.report.error);
  };
  const undo = () => {
    client.intent<GitCommitMessage>(GIT_INTENTS.undoCommit, {}, { key: GIT_INTENTS.undoCommit })
      .then((message) => props.onDraft({ ...message, amend: false }), props.report.error);
  };
  const canSubmit = draft.summary.trim() !== "" && !busy && (draft.amend ? repository.conflict === undefined : repository.canCommit);

  const pick = (file: GitChangedFile, event: { metaKey: boolean; shiftKey: boolean }) => {
    setReveal(undefined);
    if (event.shiftKey && anchor.current !== undefined) {
      const from = files.findIndex((candidate) => candidate.path === anchor.current);
      const to = files.findIndex((candidate) => candidate.path === file.path);
      if (from >= 0 && to >= 0) {
        const paths = files.slice(Math.min(from, to), Math.max(from, to) + 1).map((candidate) => candidate.path);
        props.onSelect(paths.length === 1 ? { kind: "file", path: paths[0]! } : { kind: "files", paths });
        return;
      }
    }
    anchor.current = file.path;
    if (event.metaKey) {
      const next = new Set(picked);
      if (next.has(file.path) && next.size > 1) next.delete(file.path);
      else next.add(file.path);
      const paths = files.map((candidate) => candidate.path).filter((path) => next.has(path));
      props.onSelect(paths.length === 1 ? { kind: "file", path: paths[0]! } : { kind: "files", paths });
      return;
    }
    props.onSelect({ kind: "file", path: file.path });
    props.onOpen();
  };

  const openMenu = (file: GitChangedFile, at: ContextMenuAt) => {
    const paths = picked.has(file.path) && picked.size > 1 ? files.filter((candidate) => picked.has(candidate.path)).map((candidate) => candidate.path) : [file.path];
    if (paths.length === 1 && !picked.has(file.path)) props.onSelect({ kind: "file", path: file.path });
    setMenu({ at, paths, file });
  };

  const focused = files.findIndex((file) => file.path === (anchor.current !== undefined && picked.has(anchor.current) ? anchor.current : [...picked][0]));

  const onKeyDown = (event: React.KeyboardEvent<HTMLElement>) => {
    if (isMenuKey(event)) {
      const file = files[focused];
      const row = event.currentTarget.querySelector(`[data-path="${CSS.escape(file?.path ?? "")}"]`);
      if (file !== undefined && row !== null) {
        event.preventDefault();
        openMenu(file, { button: row.getBoundingClientRect() });
      }
      return;
    }
    const next = listStep(event, focused, files.length);
    if (next !== undefined) {
      event.preventDefault();
      anchor.current = files[next]!.path;
      setReveal(next);
      props.onSelect({ kind: "file", path: files[next]!.path });
      return;
    }
    if (event.key === "Enter" && event.target === event.currentTarget && picked.size > 0) {
      event.preventDefault();
      props.onOpen();
      return;
    }
    if (event.key === " " && !locked && picked.size > 0) {
      event.preventDefault();
      const chosen = files.filter((file) => picked.has(file.path));
      include(chosen.map((file) => file.path), !chosen.every((file) => file.included === "all"));
    }
  };

  const fileMenu = (file: GitChangedFile, paths: string[]): MenuItem[] => {
    if (paths.length > 1) {
      const chosen = files.filter((candidate) => paths.includes(candidate.path));
      return [
        { label: t("Include {pathsCount, plural, one {# file} other {# files}} in commit", { pathsCount: paths.length }), disabled: locked, onSelect: () => include(paths, true) },
        { label: t("Exclude {pathsCount, plural, one {# file} other {# files}} from commit", { pathsCount: paths.length }), disabled: locked, onSelect: () => include(paths, false) },
        { label: t("Discard changes to {pathsCount, plural, one {# file} other {# files}}…", { pathsCount: paths.length }), danger: true, divider: true, disabled: busy, onSelect: () => setDiscarding(paths) },
        ...(chosen.every((candidate) => candidate.status === "untracked") ? [{ label: t("Add to .gitignore"), onSelect: () => { for (const path of paths) void run(GIT_INTENTS.ignore, { path }); } }] : []),
        { label: t("Copy path"), divider: true, onSelect: () => void navigator.clipboard.writeText(paths.join("\n")) },
      ];
    }
    return [
      ...(file.conflict !== undefined ? [
        { label: file.conflict.oursLabel, onSelect: () => void run(GIT_INTENTS.resolveConflict, { path: file.path, side: "ours" }) },
        { label: file.conflict.theirsLabel, onSelect: () => void run(GIT_INTENTS.resolveConflict, { path: file.path, side: "theirs" }) },
      ] : []),
      { label: t("Discard changes…"), danger: true, divider: file.conflict !== undefined, disabled: busy, onSelect: () => setDiscarding([file.path]) },
      ...(file.status === "untracked" ? [{ label: t("Add to .gitignore"), onSelect: () => void run(GIT_INTENTS.ignore, { path: file.path }) }] : []),
      { label: t("Copy path"), divider: true, onSelect: () => void navigator.clipboard.writeText(file.path) },
      { label: t("Copy full path"), onSelect: () => void navigator.clipboard.writeText(absolute(repository.id, file.path)) },
      ...(shell !== undefined && file.status !== "deleted" ? [
        { label: t("Show in Finder"), divider: true, onSelect: () => shell.revealPath(absolute(repository.id, file.path)) },
        { label: t("Open in default app"), onSelect: () => void shell.openPath(absolute(repository.id, file.path)) },
      ] : []),
    ];
  };
  const headMenu: MenuItem[] = [
    { label: t("Stash all changes"), disabled: locked || repository.branch === undefined || repository.stash !== undefined, onSelect: () => void run(GIT_INTENTS.stash) },
    { label: t("Discard all changes…"), danger: true, divider: true, disabled: busy, onSelect: () => setDiscarding(files.map((file) => file.path)) },
  ];

  return (
    <>
      <div className="git-changes-head">
        <IncludeBox state={repository.includeAll} disabled={locked || files.length === 0} label={t("Include all")} onChange={(value) => include(undefined, value)} />
        <Text type="supporting" color="secondary" maxLines={1} className="git-grow">{repository.changesLabel}</Text>
        <Menu align="right" items={headMenu} trigger={(toggle) => <IconButton label={t("Changes menu")} size="xs" disabled={files.length === 0} onClick={toggle}><MoreHorizontal size={14} /></IconButton>} />
      </div>
      {files.length === 0 && <NoChanges repository={repository} report={props.report} onShowHistory={props.onShowHistory} />}
      <div className="git-files-wrap git-listbox" hidden={files.length === 0} tabIndex={0} role="listbox" aria-multiselectable="true" aria-label={t({ message: "Changed files", context: "git" })} onKeyDown={onKeyDown}>
        <VirtualList
          className="git-files" items={files} itemKey={(file) => file.path} estimateSize={() => 28} overscan={12}
          {...(reveal !== undefined ? { scrollToIndex: reveal } : {})} scrollAlign="auto"
          render={(file) => (
            <Item
              as="div" role="option" aria-selected={picked.has(file.path)} isSelected={picked.has(file.path)} density="compact" data-path={file.path}
              {...withClass(rowReveal.getContainerProps({ hoverDelay: HOVER_INTENT_MS, ...(menu?.file.path === file.path ? { forceState: "active" as const } : {}) }), "git-file")}
              {...({ title: file.oldPath === undefined ? file.path : `${file.oldPath} → ${file.path}` } as object)}
              onMouseDown={(event) => { if (event.shiftKey) event.preventDefault(); }}
              onClick={(event) => pick(file, event)}
              onContextMenu={(event) => {
                event.preventDefault();
                openMenu(file, { x: event.clientX, y: event.clientY });
              }}
              startContent={<IncludeBox state={file.included} disabled={locked} label={t("Include {path}", { path: file.path })} onChange={(value) => include([file.path], value)} />}
              label={<FileName path={file.path} {...(file.oldPath !== undefined ? { oldPath: file.oldPath } : {})} />} labelLines={1}
              endContent={(
                <span className="git-file-end">
                  {file.conflict !== undefined && <Text type="supporting" color="secondary" maxLines={1} className="git-file-note" data-resolved={String(file.conflict.resolved)}>{file.conflict.label}</Text>}
                  <span className="git-row-end">
                    <span {...withClass(rowReveal.getContentRevealProps({ isRevealInverted: true }), "git-row-rest")}><StatusMark status={file.status} label={file.statusLabel} /></span>
                    <span {...withClass(rowReveal.getContentRevealProps(), "git-row-action")} onClick={(event) => event.stopPropagation()}>
                      <IconButton
                        label={t("File menu")} size="xs" tabIndex={-1} className="git-row-menu"
                        onClick={(event) => openMenu(file, { button: event.currentTarget.getBoundingClientRect() })}
                      >
                        <MoreHorizontal size={14} />
                      </IconButton>
                    </span>
                  </span>
                </span>
              )}
            />
          )}
        />
      </div>
      {repository.stash !== undefined && (
        <div className="git-stash-row">
          <Item
            density="compact" isSelected={props.selection?.kind === "stash"} onClick={() => { props.onSelect({ kind: "stash" }); props.onOpen(); }}
            startContent={<Archive size={16} />} label={repository.stash.label} endContent={<Text type="supporting" color="secondary">{t("View")}</Text>}
          />
        </div>
      )}
      {repository.conflict === undefined && (
        <CommitComposer repository={repository} draft={draft} onDraft={props.onDraft} canSubmit={canSubmit} onCommit={commit} />
      )}
      {repository.lastCommit?.recent === true && repository.lastCommit.undoable && (
        <div className="git-recent">
          <Item
            density="compact" label={repository.lastCommit.summary} description={t("Committed just now")} labelLines={1}
            {...({ title: repository.lastCommit.summary } as object)}
            {...(repository.author !== undefined ? { startContent: <PersonAvatar name={repository.author.name} {...(repository.author.avatar !== undefined ? { src: repository.author.avatar } : {})} size={24} /> } : {})}
            endContent={<Button size="sm" disabled={busy} onClick={undo}><Undo2 size={14} />{t("Undo")}</Button>}
          />
        </div>
      )}
      <ContextMenu at={menu?.at ?? null} items={menu === null ? [] : fileMenu(menu.file, menu.paths)} onClose={() => setMenu(null)} />
      <DiscardDialog paths={discarding} onClose={() => setDiscarding(null)} onConfirm={(paths) => void run(GIT_INTENTS.discard, { paths })} />
    </>
  );
}

function CommitComposer(props: { repository: GitRepositoryValue; draft: CommitDraft; onDraft: (draft: CommitDraft) => void; canSubmit: boolean; onCommit: () => void }) {
  const { repository, draft } = props;
  const body = useRef<HTMLTextAreaElement | null>(null);
  const author = repository.author;
  const coAuthors = draft.coAuthors ?? [];
  const [coOpen, setCoOpen] = useState(false);
  const showCoAuthors = coOpen || coAuthors.length > 0;
  const toggleCoAuthors = () => {
    if (showCoAuthors) {
      props.onDraft({ summary: draft.summary, description: draft.description, amend: draft.amend });
      setCoOpen(false);
    } else setCoOpen(true);
  };
  const long = draft.summary.length > IDEAL_SUMMARY;
  const committing = repository.busyAction === "commit";
  const onKeyDown = (event: React.KeyboardEvent<HTMLElement>, field: "summary" | "description") => {
    if (event.key !== "Enter" || event.nativeEvent.isComposing) return;
    if (event.metaKey) {
      event.preventDefault();
      props.onCommit();
    } else if (field === "summary" && !event.shiftKey) {
      event.preventDefault();
      body.current?.focus();
    }
  };
  return (
    <div className="git-commit">
      {draft.amend && (
        <Banner
          status="info" icon={<PencilLine size={16} />} title={t("Amending the last commit")}
          endContent={<Button size="sm" variant="ghost" onClick={() => props.onDraft(EMPTY_DRAFT)}>{t("Stop amending")}</Button>}
        />
      )}
      <div className="git-commit-summary">
        {author !== undefined && <PersonAvatar name={author.name} {...(author.avatar !== undefined ? { src: author.avatar } : {})} size={24} title={`${author.name} <${author.email}>`} />}
        <TextInput
          label={t("Commit summary")} isLabelHidden placeholder={t("Summary (required)")} size="sm" width="100%" hasSpellCheck={false} value={draft.summary}
          onChange={(summary) => props.onDraft({ ...draft, summary })} onKeyDown={(event) => onKeyDown(event, "summary")}
          {...(long ? { status: { type: "warning" as const, message: t("{summaryCount} characters. A good summary is {IDEAL_SUMMARY} characters or fewer. Put anything more in the description.", { summaryCount: draft.summary.length, IDEAL_SUMMARY }) } } : {})}
        />
        <IconButton label={showCoAuthors ? t("Remove co-authors") : t("Add co-authors")} size="sm" aria-pressed={showCoAuthors} onClick={toggleCoAuthors}>
          {showCoAuthors ? <UserMinus size={16} /> : <UserPlus size={16} />}
        </IconButton>
      </div>
      <TextArea
        ref={body} controlClassName="git-commit-body"
        label={t("Commit description")} isLabelHidden placeholder={t("Description")} size="sm" rows={3} width="100%" hasSpellCheck={false} value={draft.description}
        onChange={(description) => props.onDraft({ ...draft, description })} onKeyDown={(event) => onKeyDown(event, "description")}
      />
      {showCoAuthors && (
        <CoAuthorField
          authors={coAuthors} autoFocus={coOpen && coAuthors.length === 0} disabled={committing} onSubmit={props.onCommit}
          onChange={(next) => props.onDraft({ ...draft, coAuthors: next })}
        />
      )}
      <Button variant="primary" className="git-commit-submit" disabled={!props.canSubmit} pending={committing} onClick={props.onCommit} title="⌘↩">
        {committing ? repository.busy : draft.amend ? t("Amend last commit") : repository.commitLabel}
      </Button>
      {!draft.amend && repository.commitHint !== undefined && <Text type="supporting" color="secondary" justify="center" as="div">{repository.commitHint}</Text>}
    </div>
  );
}

function DiscardDialog(props: { paths: string[] | null; onClose: () => void; onConfirm: (paths: string[]) => void }) {
  const paths = props.paths;
  return (
    <ConfirmDialog
      open={paths !== null} danger confirmLabel={t("Discard changes")} onClose={props.onClose}
      title={paths?.length === 1
        ? t("Discard changes to {paths}", { paths: paths[0] })
        : t("Discard changes to {pathsCount, plural, one {# file} other {# files}}", { pathsCount: paths?.length ?? 0 })}
      message={t("The current files move to the Trash and go back to their content in the last commit.")}
      onConfirm={() => { if (paths !== null) props.onConfirm(paths); }}
    />
  );
}

export function ChangesDetail(props: {
  repository: GitRepositoryValue; selection: ChangesSelection | undefined; view: DiffView; onView: (view: DiffView) => void; report: Report;
}) {
  const { repository, selection } = props;
  if (selection?.kind === "stash" && repository.stash !== undefined) return <StashDetail repository={repository} view={props.view} onView={props.onView} report={props.report} />;
  if (selection?.kind === "files" && selection.paths.length > 1) return <MultipleFiles repository={repository} paths={selection.paths} report={props.report} />;
  const file = selection?.kind === "file" ? repository.files.find((candidate) => candidate.path === selection.path) : undefined;
  if (file === undefined) return null;
  return <WorkingDiff key={file.path} repository={repository} file={file} view={props.view} onView={props.onView} report={props.report} />;
}

function WorkingDiff(props: { repository: GitRepositoryValue; file: GitChangedFile; view: DiffView; onView: (view: DiffView) => void; report: Report }) {
  const client = useCore();
  const { repository, file } = props;
  const { query, showLarge } = useGitDiff({
    source: { kind: "working" }, path: file.path, ...(props.view.hideWhitespace ? { hideWhitespace: true } : {}),
  }, [repository.stamp]);
  const run = (name: string, args: unknown) => client.intent(name, args, { key: `${name}:${file.path}` }).catch(props.report.error);
  const shell = window.soguemShell;
  const full = absolute(repository.id, file.path);
  const items: MenuItem[] = [
    ...(file.conflict === undefined ? [] : [
      { label: file.conflict.oursLabel, onSelect: () => void run(GIT_INTENTS.resolveConflict, { path: file.path, side: "ours" }) },
      { label: file.conflict.theirsLabel, onSelect: () => void run(GIT_INTENTS.resolveConflict, { path: file.path, side: "theirs" }) },
    ]),
    { label: t("Copy path"), divider: file.conflict !== undefined, onSelect: () => void navigator.clipboard.writeText(file.path) },
    ...(shell !== undefined && file.status !== "deleted" ? [
      { label: t("Show in Finder"), onSelect: () => shell.revealPath(full) },
      { label: t("Open in default app"), onSelect: () => void shell.openPath(full) },
    ] : []),
  ];
  const locked = repository.busy !== undefined || repository.conflict !== undefined;
  return (
    <DiffPane
      path={file.path}
      title={<><StatusMark status={file.status} label={file.statusLabel} /><FileName path={file.path} {...(file.oldPath !== undefined ? { oldPath: file.oldPath } : {})} /></>}
      query={query} onShowLarge={showLarge} view={props.view} onView={props.onView}
      actions={(
        <>
          {file.conflict !== undefined && <Menu align="right" items={items.slice(0, 2)} trigger={(toggle) => <Button size="sm" onClick={toggle}>{t("Resolve conflict")}</Button>} />}
          <Menu align="right" items={file.conflict === undefined ? items : items.slice(2)} trigger={(toggle) => <IconButton label={t("File menu")} size="sm" onClick={toggle}><MoreHorizontal size={16} /></IconButton>} />
        </>
      )}
      {...(shell !== undefined && file.status !== "deleted" ? { onOpenFile: () => void shell.openPath(full) } : {})}
      onOpenSubmodule={(path) => void client.intent(GIT_INTENTS.addRepository, { path }, { key: GIT_INTENTS.addRepository }).catch(props.report.error)}
      {...(locked ? {} : {
        onInclude: (lines: number[], include: boolean, version: string) => void run(GIT_INTENTS.includeLines, { path: file.path, version, lines, include }),
        onDiscard: (lines: number[], version: string) => void run(GIT_INTENTS.discardLines, { path: file.path, version, lines }),
      })}
    />
  );
}

function MultipleFiles(props: { repository: GitRepositoryValue; paths: string[]; report: Report }) {
  const client = useCore();
  const [discarding, setDiscarding] = useState<string[] | null>(null);
  const { repository, paths } = props;
  const chosen = repository.files.filter((file) => paths.includes(file.path));
  const locked = repository.busy !== undefined || repository.conflict !== undefined;
  const run = (name: string, args: unknown) => client.intent(name, args, { key: name }).catch(props.report.error);
  const included = chosen.filter((file) => file.included !== "none").length;
  return (
    <div className="git-panel">
      <EmptyState
        isCompact icon={<Files size={24} />} title={t("{chosenCount, plural, one {# file} other {# files}} selected", { chosenCount: chosen.length })}
        description={included === 0 ? t("All excluded from the commit.")
          : included === chosen.length ? t("All included in the commit.")
          : t("{included} included in the commit.", { included })}
        actions={(
          <>
            <Button disabled={locked} onClick={() => void run(GIT_INTENTS.include, { paths, include: true })}>{t("Include in commit")}</Button>
            <Button disabled={locked} onClick={() => void run(GIT_INTENTS.include, { paths, include: false })}>{t("Exclude from commit")}</Button>
            <Button disabled={repository.busy !== undefined} onClick={() => setDiscarding(paths)}>{t("Discard changes…")}</Button>
          </>
        )}
      />
      <DiscardDialog paths={discarding} onClose={() => setDiscarding(null)} onConfirm={(targets) => void run(GIT_INTENTS.discard, { paths: targets })} />
    </div>
  );
}

const REMOTE_VERBS: Record<GitRepositoryValue["remote"]["kind"], string> = {
  none: "", fetch: t("Fetch"), pull: t("Pull"), push: t("Push"), publish: t("Publish"),
};

function NoChanges(props: { repository: GitRepositoryValue; report: Report; onShowHistory: () => void }) {
  const client = useCore();
  const { repository } = props;
  const remote = repository.remote;
  const shell = window.soguemShell;
  const runRemote = () => {
    const name = remote.kind === "pull" ? GIT_INTENTS.pull : remote.kind === "fetch" ? GIT_INTENTS.fetch : GIT_INTENTS.push;
    client.intent<GitActionReply | null>(name, {}, { key: name }).then((reply) => {
      if (reply?.message !== undefined) props.report.message(reply.message);
    }, props.report.error);
  };
  const remoteIcon = remote.kind === "pull" ? <ArrowDown size={16} /> : remote.kind === "push" ? <ArrowUp size={16} /> : remote.kind === "publish" ? <UploadCloud size={16} /> : <RefreshCw size={16} />;
  return (
    <div className="git-panel" data-align="start">
      <Heading level={3}>{t("No local changes")}</Heading>
      <Text color="secondary">{t("Files you edit show up here. Here are some things to do in the meantime.")}</Text>
      <List className="git-suggests" hasDividers>
        {remote.kind !== "none" && remote.enabled && (
          <ListItem
            startContent={<span className="git-suggest-icon">{remoteIcon}</span>} label={remote.label}
            description={[
              remote.ahead > 0 ? t("{ahead, plural, one {# commit} other {# commits}} to push · ", { ahead: remote.ahead }) : "",
              remote.behind > 0 ? t("{behind, plural, one {# commit} other {# commits}} to pull · ", { behind: remote.behind }) : "",
              remote.detail,
            ].join("")}
            endContent={(
              <Button size="sm" variant={remote.kind === "fetch" ? "default" : "primary"} disabled={repository.busy !== undefined} onClick={runRemote}>
                {REMOTE_VERBS[remote.kind]}
              </Button>
            )}
          />
        )}
        <ListItem
          startContent={<span className="git-suggest-icon"><History size={16} /></span>} label={t("View history")}
          description={repository.lastCommit === undefined ? t("No commits yet.") : t("Last commit · {summary}", { summary: repository.lastCommit.summary })}
          endContent={<Button size="sm" onClick={props.onShowHistory}>{t("Open")}</Button>}
        />
        {shell !== undefined && (
          <ListItem
            startContent={<span className="git-suggest-icon"><FolderOpen size={16} /></span>} label={t("Show in Finder")} description={repository.id}
            endContent={<Button size="sm" onClick={() => shell.revealPath(repository.id)}>{t("Open")}</Button>}
          />
        )}
      </List>
    </div>
  );
}

function StashDetail(props: { repository: GitRepositoryValue; view: DiffView; onView: (view: DiffView) => void; report: Report }) {
  const client = useCore();
  const stash = props.repository.stash!;
  const [path, setPath] = useState<string | undefined>(stash.files[0]?.path);
  const [dropping, setDropping] = useState(false);
  const selected = stash.files.find((file) => file.path === path) ?? stash.files[0];
  const { query, showLarge } = useGitDiff(selected === undefined ? null : {
    source: { kind: "stash" }, path: selected.path, ...(props.view.hideWhitespace ? { hideWhitespace: true } : {}),
  }, [props.repository.stamp]);
  const run = (name: string) => client.intent(name, {}, { key: name }).catch(props.report.error);
  const busy = props.repository.busy !== undefined;
  const keys = useListKeys(stash.files.length, selected === undefined ? -1 : stash.files.indexOf(selected), (index) => setPath(stash.files[index]!.path));
  return (
    <>
      <Workbench
        label={t("Stashed changes")}
        editor={selected === undefined ? <Empty title={t("No stashed files.")} />
          : <DiffPane key={selected.path} path={selected.path} title={<FileName path={selected.path} />} query={query} onShowLarge={showLarge} view={props.view} onView={props.onView} />}
        inspector={(
          <>
            <div className="git-inspector-head">
              <div className="git-inspector-title">
                <span className="git-inspector-icon"><Archive size={16} /></span>
                <Heading level={3} className="git-detail-title">{stash.label}</Heading>
              </div>
              {props.repository.files.length > 0 && (
                <Banner
                  status="info"
                  title={t("You can't restore while you have uncommitted changes. Commit or discard them first.")}
                />
              )}
            </div>
            <div className="git-inspector-files">
              <div className="git-inspector-caption">
                <Text type="label">{t("Stashed files")}</Text>
                <Text type="supporting" color="secondary" hasTabularNumbers>{stash.files.length}</Text>
              </div>
              <div className="git-inspector-list git-listbox" role="listbox" aria-label={t("Stashed files")} {...keys}>
                {stash.files.map((file) => (
                  <Item
                    key={file.path} as="div" role="option" aria-selected={file.path === selected?.path} isSelected={file.path === selected?.path} density="compact" className="git-file"
                    onClick={() => setPath(file.path)} label={<FileName path={file.path} />} labelLines={1}
                    endContent={<Text type="supporting" color="secondary" className="git-file-note">{file.statusLabel}</Text>}
                  />
                ))}
              </div>
            </div>
            <div className="git-inspector-actions">
              <Button variant="primary" size="sm" disabled={busy || props.repository.files.length > 0} onClick={() => void run(GIT_INTENTS.restoreStash)}>{t("Restore")}</Button>
              <Button size="sm" disabled={busy} onClick={() => setDropping(true)}>{t("Discard…")}</Button>
            </div>
          </>
        )}
      />
      <ConfirmDialog
        open={dropping} title={t("Discard stashed changes")} confirmLabel={t("Discard")} danger onClose={() => setDropping(false)}
        message={t("This deletes the stashed changes. You can't undo this.")}
        onConfirm={() => void run(GIT_INTENTS.dropStash)}
      />
    </>
  );
}
