import { useEffect, useMemo, useRef, useState } from "react";
import { ArrowUp, ChevronDown, MoreHorizontal, Tag } from "lucide-react";
import { useContainerReveal } from "../../core/designsystem/ui/index.ts";
import { Badge, Banner, Code, Heading, Item, Link, MetadataList, MetadataListItem, Text, Timestamp } from "../../core/designsystem/ui/index.ts";
import {
  GIT_INTENTS, type GitActionReply, type GitCommitDetailValue, type GitCommitFile, type GitCommitItem, type GitCommitMessage, type GitCommitRangeValue,
  type GitDiffSource, type GitHistoryValue, type GitRepositoryValue,
} from "../../../shared/protocol/git.ts";
import {
  Button, ConfirmDialog, ContextMenu, CopyButton, Empty, IconButton, InlineError, Spinner, VirtualList, type ContextMenuAt, type MenuItem,
} from "../../core/designsystem/index.ts";
import { useCore, useQuery } from "../../core/data/hooks.ts";
import { DiffPane, useGitDiff, type DiffView } from "./diff.tsx";
import { AvatarStack, FileName, PersonAvatar, RichText, STACKED, StatusMark, isMenuKey, listStep, useListKeys, withClass } from "./parts.tsx";
import { HOVER_INTENT_MS } from "./dropdown.tsx";
import { CherryPickDialog, SquashDialog, useRewrite } from "./rewrite.tsx";
import { EntryPane, Workbench } from "./workbench.tsx";
import { NameDialog, type Report } from "./toolbar.tsx";
import { t } from "../../../shared/i18n.ts";

export function HistorySidebar(props: {
  repository: GitRepositoryValue;
  selected: readonly string[];
  onSelect: (shas: string[]) => void;
  onOpen: () => void;
  onAmend: (message: GitCommitMessage) => void;
  onUndone: (message: GitCommitMessage) => void;
  onReset: () => void;
  report: Report;
}) {
  const client = useCore();
  const { repository } = props;
  const first = useQuery<GitHistoryValue>(GIT_INTENTS.history, { skip: 0 }, [repository.head, repository.remote.ahead, repository.stamp]);
  const [extra, setExtra] = useState<{ commits: GitCommitItem[]; more: boolean } | null>(null);
  const [loading, setLoading] = useState(false);
  const [menu, setMenu] = useState<{ at: ContextMenuAt; commit: GitCommitItem } | null>(null);
  const [branchFrom, setBranchFrom] = useState<GitCommitItem | null>(null);
  const [tagOn, setTagOn] = useState<GitCommitItem | null>(null);
  const [untag, setUntag] = useState<string | null>(null);
  const [resetTo, setResetTo] = useState<GitCommitItem | null>(null);
  const [undoing, setUndoing] = useState<GitCommitItem | null>(null);
  const [checkingOut, setCheckingOut] = useState<GitCommitItem | null>(null);
  const [cherry, setCherry] = useState<string[] | null>(null);
  const [squashing, setSquashing] = useState<{ shas: string[]; onto: string } | null>(null);
  const [reorder, setReorder] = useState<{ shas: string[]; at: number } | null>(null);
  const [reveal, setReveal] = useState<number | undefined>(undefined);
  const anchor = useRef<string | undefined>(undefined);
  const listbox = useRef<HTMLDivElement>(null);
  const rewrite = useRewrite(repository);
  const rowReveal = useContainerReveal();
  useEffect(() => setExtra(null), [first.data]);
  const commits = useMemo(() => [...(first.data?.commits ?? []), ...(extra?.commits ?? [])], [first.data, extra]);
  const more = extra?.more ?? first.data?.more ?? false;
  const slots = Math.min(STACKED, Math.max(1, ...commits.map((commit) => commit.people.length)));
  const indexOf = (sha: string) => commits.findIndex((commit) => commit.sha === sha);
  const inList = (shas: readonly string[]) => [...shas].filter((sha) => indexOf(sha) >= 0).sort((a, b) => indexOf(a) - indexOf(b));

  useEffect(() => {
    if (first.data === undefined || commits.length === 0) return;
    if (!props.selected.some((sha) => commits.some((commit) => commit.sha === sha))) props.onSelect([commits[0]!.sha]);
  }, [commits, first.data, props.selected, props.onSelect]);
  useEffect(() => setReorder(null), [first.data]);

  const loadMore = () => {
    setLoading(true);
    client.intent<GitHistoryValue>(GIT_INTENTS.history, { skip: commits.length }).then(
      (page) => setExtra((previous) => ({ commits: [...(previous?.commits ?? []), ...page.commits], more: page.more })),
      props.report.error,
    ).finally(() => setLoading(false));
  };
  const run = (name: string, args: unknown) => client.intent<GitActionReply | null>(name, args, { key: name }).then((reply) => {
    if (reply?.message !== undefined) props.report.message(reply.message);
  }, props.report.error);
  const locked = repository.busy !== undefined || repository.conflict !== undefined;
  const canRewrite = !locked && repository.branch !== undefined;
  const dirty = repository.files.length > 0;
  const rewritesPushed = (shas: readonly string[]) => repository.remote.kind !== "none" && repository.remote.kind !== "publish"
    && shas.some((sha) => commits.find((commit) => commit.sha === sha)?.local === false);

  const amend = (commit: GitCommitItem) => {
    const message = repository.lastCommit?.message;
    if (message === undefined) return;
    rewrite.begin({ ...(commit.local ? {} : { force: t("Amend") }), run: () => props.onAmend(message) });
  };
  const undo = () => void client.intent<GitCommitMessage>(GIT_INTENTS.undoCommit, {}, { key: GIT_INTENTS.undoCommit }).then(props.onUndone, props.report.error);
  const reset = (commit: GitCommitItem) => void run(GIT_INTENTS.reset, { sha: commit.sha }).then(props.onReset);
  const startReorder = (shas: readonly string[]) => {
    const moving = inList(shas);
    if (moving.length === 0) return;
    setReorder({ shas: moving, at: indexOf(moving[0]!) });
    listbox.current?.focus();
  };
  const confirmReorder = () => {
    if (reorder === null) return;
    const { shas, at } = reorder;
    setReorder(null);
    const rows = shas.map(indexOf);
    if (rows.every((row, index) => index === 0 || row === rows[index - 1]! + 1) && at >= rows[0]! && at <= rows.at(-1)! + 1) return;
    const before = at === 0 ? undefined : commits[at - 1]!.sha;
    rewrite.begin({
      what: t("reorder commits"), ...(rewritesPushed([...shas, ...(before !== undefined ? [before] : [])]) ? { force: t("Reorder") } : {}),
      run: (changes) => void run(GIT_INTENTS.reorder, { shas, ...(before !== undefined ? { before } : {}), ...(changes !== undefined ? { changes } : {}) }),
    });
  };
  const cherryPick = (target: { branch: string; remote?: boolean; create?: boolean }) => {
    const shas = cherry ?? [];
    setCherry(null);
    rewrite.begin({ what: t("cherry-pick"), run: (changes) => void run(GIT_INTENTS.cherryPick, { shas, ...target, ...(changes !== undefined ? { changes } : {}) }) });
  };
  const squash = (message: GitCommitMessage) => {
    if (squashing === null) return;
    const { shas, onto } = squashing;
    setSquashing(null);
    const coAuthors = (message.coAuthors ?? []).map((person) => ({ name: person.name, email: person.email }));
    rewrite.begin({
      what: t("squash commits"), ...(rewritesPushed([...shas, onto]) ? { force: t("Squash") } : {}),
      run: (changes) => void run(GIT_INTENTS.squash, {
        shas, onto, summary: message.summary, description: message.description,
        ...(coAuthors.length > 0 ? { coAuthors } : {}), ...(changes !== undefined ? { changes } : {}),
      }),
    });
  };

  const single = (commit: GitCommitItem): MenuItem[] => [
    ...(commit.head ? [{ label: t("Amend commit…"), disabled: locked, onSelect: () => amend(commit) }] : []),
    ...(commit.head && commit.local ? [{ label: t("Undo commit…"), disabled: locked, onSelect: () => (dirty || commit.merge ? setUndoing(commit) : undo()) }] : []),
    { label: t("Reset to commit…"), disabled: !commit.resettable || locked, onSelect: () => (dirty ? setResetTo(commit) : reset(commit)) },
    { label: t("Checkout commit"), disabled: commit.head || locked, onSelect: () => setCheckingOut(commit) },
    { label: t("Reorder commit"), disabled: !canRewrite, onSelect: () => startReorder([commit.sha]) },
    { label: t("Revert changes in commit"), disabled: locked, onSelect: () => void run(GIT_INTENTS.revert, { sha: commit.sha }) },
    { label: t("Create branch from commit"), divider: true, onSelect: () => setBranchFrom(commit) },
    { label: t("Create tag…"), onSelect: () => setTagOn(commit) },
    ...commit.tags.map((tag, index) => ({ label: t("Delete tag {tag}", { tag }), divider: index === 0, disabled: !commit.unpushedTags.includes(tag), onSelect: () => setUntag(tag) })),
    { label: t("Cherry-pick commit…"), disabled: locked, onSelect: () => setCherry([commit.sha]) },
    { label: t("Copy SHA"), divider: true, onSelect: () => void navigator.clipboard.writeText(commit.sha) },
    { label: t("Copy tag"), disabled: commit.tags.length === 0, onSelect: () => void navigator.clipboard.writeText(commit.tags.join(" ")) },
    { label: t("View on GitHub"), disabled: commit.webURL === undefined, onSelect: () => void window.open(commit.webURL, "_blank", "noopener,noreferrer") },
  ];
  const multiple = (commit: GitCommitItem): MenuItem[] => {
    const shas = inList(props.selected);
    return [
      { label: t("Cherry-pick {shasCount, plural, one {# commit} other {# commits}}…", { shasCount: shas.length }), disabled: locked, onSelect: () => setCherry(shas) },
      { label: t("Squash {shasCount, plural, one {# commit} other {# commits}}…", { shasCount: shas.length }), disabled: !canRewrite, onSelect: () => setSquashing({ shas: shas.filter((sha) => sha !== commit.sha), onto: commit.sha }) },
      { label: t("Reorder {shasCount, plural, one {# commit} other {# commits}}…", { shasCount: shas.length }), disabled: !canRewrite, onSelect: () => startReorder(shas) },
    ];
  };
  const items = (commit: GitCommitItem) => (props.selected.length > 1 && props.selected.includes(commit.sha) ? multiple(commit) : single(commit));

  const pick = (commit: GitCommitItem, event: { metaKey: boolean; shiftKey: boolean }) => {
    setReveal(undefined);
    if (event.shiftKey && anchor.current !== undefined && indexOf(anchor.current) >= 0) {
      const from = indexOf(anchor.current);
      const to = indexOf(commit.sha);
      props.onSelect(commits.slice(Math.min(from, to), Math.max(from, to) + 1).map((one) => one.sha));
      return;
    }
    anchor.current = commit.sha;
    if (event.metaKey) {
      const next = props.selected.includes(commit.sha) ? props.selected.filter((sha) => sha !== commit.sha) : [...props.selected, commit.sha];
      if (next.length > 0) props.onSelect(inList(next));
      return;
    }
    props.onSelect([commit.sha]);
    props.onOpen();
  };

  const openMenu = (commit: GitCommitItem, at: ContextMenuAt) => {
    if (reorder !== null) return;
    if (!props.selected.includes(commit.sha)) {
      anchor.current = commit.sha;
      props.onSelect([commit.sha]);
    }
    setMenu({ at, commit });
  };

  const focus = anchor.current !== undefined && props.selected.includes(anchor.current) ? anchor.current : props.selected[0];
  const focusIndex = focus === undefined ? -1 : indexOf(focus);
  const onKeyDown = (event: React.KeyboardEvent) => {
    if (reorder !== null) {
      if (event.key === "Escape") setReorder(null);
      else if (event.key === "Enter") confirmReorder();
      else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
        const at = Math.max(0, Math.min(commits.length, reorder.at + (event.key === "ArrowUp" ? -1 : 1)));
        setReorder({ ...reorder, at });
        setReveal(Math.min(at, commits.length - 1));
      } else return;
      event.preventDefault();
      return;
    }
    if (isMenuKey(event) && focus !== undefined) {
      const commit = commits[focusIndex];
      const row = listbox.current?.querySelector('[aria-selected="true"]');
      if (commit !== undefined && row !== null && row !== undefined) {
        event.preventDefault();
        openMenu(commit, { button: row.getBoundingClientRect() });
      }
      return;
    }
    if (event.key === "Enter" && event.target === event.currentTarget && props.selected.length > 0) {
      event.preventDefault();
      props.onOpen();
      return;
    }
    const next = listStep(event, focusIndex, commits.length);
    if (next === undefined) return;
    event.preventDefault();
    setReveal(next);
    anchor.current = commits[next]!.sha;
    props.onSelect([commits[next]!.sha]);
  };

  if (first.error !== undefined) return <div className="git-pad"><InlineError message={first.error} onRetry={first.refetch} /></div>;
  if (first.data === undefined) return <div className="git-center"><Spinner /></div>;
  if (commits.length === 0) return <Empty title={t("No commits yet.")} hint={t("Commits show up here once you make the first one.")} />;
  type Row = { kind: "commit"; commit: GitCommitItem; index: number } | { kind: "more" };
  const rows: Row[] = [...commits.map((commit, index): Row => ({ kind: "commit", commit, index })), ...(more ? [{ kind: "more" } as Row] : [])];
  const chosen = reorder === null ? ""
    : reorder.shas.length === 1 ? t("the selected commit")
    : t("the {shasCount} selected commits", { shasCount: reorder.shas.length });
  return (
    <>
      {reorder !== null && (
        <Banner
          className="git-banner" container="section" status="info" role="status" title={t("Reorder commits")}
          description={reorder.at < commits.length
            ? t("Press Enter to move {chosen} above commit #{at}. Press Esc to cancel.", { chosen, at: reorder.at + 1 })
            : t("Press Enter to move {chosen} below commit #{at}. Press Esc to cancel.", { chosen, at: reorder.at })}
          endContent={<Button size="sm" variant="ghost" onClick={() => setReorder(null)}>{t({ message: "Cancel", context: "git" })}</Button>}
        />
      )}
      <div
        ref={listbox} className="git-files-wrap git-listbox" tabIndex={0} role="listbox" aria-label={t("Commits")} aria-multiselectable onKeyDown={onKeyDown}
        data-reordering={reorder !== null} style={{ "--git-stack-slots": slots } as React.CSSProperties}
      >
        <VirtualList
          className="git-commits" items={rows} overscan={12} estimateSize={() => 48}
          {...(reveal !== undefined ? { scrollToIndex: reveal } : {})} scrollAlign="auto"
          itemKey={(row) => (row.kind === "more" ? "more" : row.commit.sha)}
          render={(row) => row.kind === "more" ? (
            <div className="git-more"><Button size="sm" pending={loading} onClick={loadMore}>{t("Load more")}</Button></div>
          ) : (
            <Item
              as="div" role="option" aria-selected={props.selected.includes(row.commit.sha)} isSelected={props.selected.includes(row.commit.sha)}
              density="compact" {...withClass(rowReveal.getContainerProps({ hoverDelay: HOVER_INTENT_MS, ...(menu?.commit.sha === row.commit.sha ? { forceState: "active" as const } : {}) }), "git-commit-row")}
              data-moving={String(reorder?.shas.includes(row.commit.sha) === true)}
              {...(reorder === null ? {} : reorder.at === row.index ? { "data-insert": "before" } : reorder.at === commits.length && row.index === commits.length - 1 ? { "data-insert": "after" } : {})}
              {...(reorder === null ? {} : {
                onMouseMove: (event: React.MouseEvent<HTMLElement>) => {
                  const box = event.currentTarget.getBoundingClientRect();
                  const at = row.index + (event.clientY > box.top + box.height / 2 ? 1 : 0);
                  if (at !== reorder.at) setReorder({ ...reorder, at });
                },
              })}
              onClick={(event) => (reorder !== null ? confirmReorder() : pick(row.commit, event))}
              onContextMenu={(event) => {
                event.preventDefault();
                openMenu(row.commit, { x: event.clientX, y: event.clientY });
              }}
              startContent={<AvatarStack people={row.commit.people} />}
              label={row.commit.summary} labelLines={1}
              description={(
                <span className="git-commit-meta">
                  <span className="truncate">{row.commit.attribution}</span>
                  {row.commit.tags.map((tag) => <Badge key={tag} variant="neutral" icon={<Tag size={12} />} label={tag} />)}
                </span>
              )}
              endContent={(
                <span className="git-row-end">
                  <span {...withClass(rowReveal.getContentRevealProps({ isRevealInverted: true }), "git-row-rest")}>
                    {row.commit.unpushed && <span className="git-unpushed" title={t("Not pushed to the remote yet")}><ArrowUp size={12} /></span>}
                    <Timestamp value={row.commit.at} format="relative" type="supporting" color="secondary" className="git-commit-time" />
                  </span>
                  {reorder === null && (
                    <span {...withClass(rowReveal.getContentRevealProps(), "git-row-action")} onClick={(event) => event.stopPropagation()}>
                      <IconButton
                        label={t("Commit menu")} size="xs" tabIndex={-1} className="git-row-menu"
                        onClick={(event) => openMenu(row.commit, { button: event.currentTarget.getBoundingClientRect() })}
                      >
                        <MoreHorizontal size={14} />
                      </IconButton>
                    </span>
                  )}
                </span>
              )}
            />
          )}
        />
      </div>
      <ContextMenu
        at={menu?.at ?? null} items={menu === null ? [] : items(menu.commit)}
        onClose={() => setMenu(null)}
      />
      <NameDialog
        open={branchFrom !== null} title={t("Create branch from commit")} confirmLabel={t("Create branch")} initial=""
        hint={branchFrom === null ? "" : t("Creates it from {shortSha} {summary}.", { shortSha: branchFrom.shortSha, summary: branchFrom.summary })}
        onClose={() => setBranchFrom(null)}
        onSubmit={(name) => {
          if (branchFrom === null) return;
          const from = branchFrom.sha;
          setBranchFrom(null);
          void run(GIT_INTENTS.createBranch, { name, from });
        }}
      />
      <NameDialog
        open={tagOn !== null} title={t("Create tag")} confirmLabel={t("Create tag")} initial="" placeholder={t("Tag name (e.g. v1.2.0)")}
        hint={tagOn === null ? "" : t("Tags {shortSha} {summary}. It goes to the remote with your next push.", { shortSha: tagOn.shortSha, summary: tagOn.summary })}
        onClose={() => setTagOn(null)}
        onSubmit={(name) => {
          if (tagOn === null) return;
          const sha = tagOn.sha;
          setTagOn(null);
          void run(GIT_INTENTS.createTag, { name, sha });
        }}
      />
      <ConfirmDialog
        open={untag !== null} title={t("Delete tag")} confirmLabel={t("Delete")} danger onClose={() => setUntag(null)}
        message={t("Delete tag {untag}? It hasn't been pushed to the remote yet, so it won't go up with the next push either.", { untag: untag ?? "" })}
        onConfirm={() => { if (untag !== null) void run(GIT_INTENTS.deleteTag, { name: untag }); }}
      />
      <ConfirmDialog
        open={resetTo !== null} title={t("Reset to this commit")} confirmLabel={t({ message: "Continue", context: "git" })} danger onClose={() => setResetTo(null)}
        message={t("You have changes in progress. Resetting to an earlier commit can lose some of them. Continue anyway?")}
        onConfirm={() => { if (resetTo !== null) reset(resetTo); }}
      />
      <ConfirmDialog
        open={undoing !== null} title={t("Undo commit")} confirmLabel={t({ message: "Continue", context: "git" })} danger onClose={() => setUndoing(null)}
        message={undoing === null ? "" : (
          <>
            {undoing.merge
              ? (dirty ? t("You have changes in progress. Undoing a merge commit can lose some of them. Undoing a merge commit leaves the merged changes in the working tree, and committing them again makes an entirely new commit. Because the merge commit goes away, commits from the merged branch can disappear from this branch. Continue anyway?") : t("Undoing a merge commit leaves the merged changes in the working tree, and committing them again makes an entirely new commit. Because the merge commit goes away, commits from the merged branch can disappear from this branch. Continue anyway?"))
              : t("You have changes in progress. Undoing the commit can lose some of them. Continue anyway?")}
          </>
        )}
        onConfirm={undo}
      />
      <ConfirmDialog
        open={checkingOut !== null} title={t("Checkout commit?")} confirmLabel={t("Checkout")} danger onClose={() => setCheckingOut(null)}
        message={t("Checking out a commit creates a detached HEAD, and you will no longer be on any branch. Checkout this commit?")}
        onConfirm={() => { if (checkingOut !== null) void run(GIT_INTENTS.checkoutCommit, { sha: checkingOut.sha }); }}
      />
      <CherryPickDialog shas={cherry} repository={repository} onClose={() => setCherry(null)} onPick={cherryPick} />
      <SquashDialog target={squashing} onClose={() => setSquashing(null)} onSubmit={squash} />
      {rewrite.dialogs}
    </>
  );
}

export function HistoryDetail(props: { shas: readonly string[]; view: DiffView; onView: (view: DiffView) => void; onOpenSubmodule: (path: string) => void }) {
  if (props.shas.length > 1) return <CommitsDetail key={props.shas.join(",")} {...props} />;
  return <CommitDetail key={props.shas[0]} sha={props.shas[0]!} view={props.view} onView={props.onView} onOpenSubmodule={props.onOpenSubmodule} />;
}

function CommitDetail(props: { sha: string; view: DiffView; onView: (view: DiffView) => void; onOpenSubmodule: (path: string) => void }) {
  const detail = useQuery<GitCommitDetailValue>(GIT_INTENTS.commitDetail, { sha: props.sha });
  const [expanded, setExpanded] = useState(false);
  const [peopleOpen, setPeopleOpen] = useState(false);
  const value = detail.data;
  if (detail.error !== undefined) return <div className="git-pad"><InlineError message={detail.error} onRetry={detail.refetch} /></div>;
  if (value === undefined) return <div className="git-center"><Spinner /></div>;
  const longBody = value.body.split("\n").length > 6 || value.body.length > 480;
  const head = (
    <>
      <div className="git-inspector-title">
        <Heading level={3} className="git-detail-title selectable"><RichText tokens={value.summaryTokens} /></Heading>
        <span className="git-detail-sha">
          <Code color="secondary">{value.shortSha}</Code>
          <CopyButton text={value.sha} />
        </span>
      </div>
      {value.body !== "" && (
        <Text as="div" color="secondary" className="git-detail-body selectable" data-collapsed={String(longBody && !expanded)}>
          <RichText tokens={value.bodyTokens} />
        </Text>
      )}
      {value.body !== "" && longBody && (
        <Button size="sm" variant="link" onClick={() => setExpanded(!expanded)}>{expanded ? t("Show less") : t("Show more")}</Button>
      )}
      <MetadataList className="git-detail-meta">
        <MetadataListItem label={value.people.length > 1 ? t("People") : t("Author")}>
          {value.people.length > 1 ? (
            <button type="button" className="git-detail-author" aria-expanded={peopleOpen} onClick={() => setPeopleOpen(!peopleOpen)}>
              <AvatarStack people={value.people} size={20} /><span className="truncate">{value.attribution}</span>
              <ChevronDown size={12} className="git-detail-author-chevron" />
            </button>
          ) : (
            <span className="git-detail-author" title={value.people[0]?.email}>
              <AvatarStack people={value.people} size={20} /><span className="truncate">{value.attribution}</span>
            </span>
          )}
        </MetadataListItem>
        <MetadataListItem label={t({ message: "Date", context: "git" })}><Timestamp value={value.at} format="relative" type="body" color="primary" /></MetadataListItem>
        {value.parents.length > 1 && <MetadataListItem label={t("Merge")}>{value.parents.join(", ")}</MetadataListItem>}
        <MetadataListItem label={t("Changes")}>{value.changeLabel}</MetadataListItem>
        {value.tags.length > 0 && (
          <MetadataListItem label={t("Tags")}>
            <span className="git-detail-tags">{value.tags.map((tag) => <Badge key={tag} variant="neutral" icon={<Tag size={12} />} label={tag} />)}</span>
          </MetadataListItem>
        )}
        {value.webURL !== undefined && (
          <MetadataListItem label={t("Remote")}><Link href={value.webURL} target="_blank" rel="noreferrer" isExternalLink>{t("View on GitHub")}</Link></MetadataListItem>
        )}
      </MetadataList>
      {peopleOpen && value.people.length > 1 && (
        <EntryPane className="git-detail-people selectable">
          {value.people.map((person) => (
            <Item
              key={`${person.name}\0${person.email}`} density="compact" label={person.name} description={person.email} labelLines={1}
              startContent={<PersonAvatar name={person.name} {...(person.avatar !== undefined ? { src: person.avatar } : {})} size={20} />}
              endContent={<Text type="supporting" color="secondary">{person.role}</Text>}
            />
          ))}
        </EntryPane>
      )}
    </>
  );
  return <CommitFiles head={head} files={value.files} source={{ kind: "commit", sha: value.sha }} view={props.view} onView={props.onView} onOpenSubmodule={props.onOpenSubmodule} />;
}

function CommitsDetail(props: { shas: readonly string[]; view: DiffView; onView: (view: DiffView) => void; onOpenSubmodule: (path: string) => void }) {
  const range = useQuery<GitCommitRangeValue>(GIT_INTENTS.commitRange, { shas: props.shas });
  const value = range.data;
  if (range.error !== undefined) return <div className="git-pad"><InlineError message={range.error} onRetry={range.refetch} /></div>;
  if (value === undefined) return <div className="git-center"><Spinner /></div>;
  if (!value.contiguous) {
    return (
      <Empty
        title={t("You can't view a diff when the selected commits aren't consecutive.")}
        hint={t("Choose one commit or consecutive commits to see a diff. Right-click the selected commits to cherry-pick, squash or reorder them.")}
      />
    );
  }
  const head = (
    <>
      <Heading level={3} className="git-detail-title">{value.title}</Heading>
      <div className="git-detail-range selectable">
        {value.commits.map((commit) => (
          <div key={commit.sha} className="git-detail-range-row"><Code color="secondary">{commit.shortSha}</Code><span className="truncate">{commit.summary}</span></div>
        ))}
      </div>
      <MetadataList className="git-detail-meta"><MetadataListItem label={t("Changes")}>{value.changeLabel}</MetadataListItem></MetadataList>
    </>
  );
  return <CommitFiles head={head} files={value.files} source={{ kind: "range", from: value.from, to: value.to }} view={props.view} onView={props.onView} onOpenSubmodule={props.onOpenSubmodule} />;
}

function CommitFiles(props: {
  head: React.ReactNode; files: readonly GitCommitFile[]; source: GitDiffSource; view: DiffView; onView: (view: DiffView) => void; onOpenSubmodule: (path: string) => void;
}) {
  const [path, setPath] = useState<string | undefined>(undefined);
  const { files } = props;
  const selected = files.find((file) => file.path === path) ?? files[0];
  const keys = useListKeys(files.length, selected === undefined ? -1 : files.indexOf(selected), (index) => setPath(files[index]!.path));
  const { query, showLarge } = useGitDiff(selected === undefined ? null : {
    source: props.source, path: selected.path,
    ...(selected.oldPath !== undefined ? { oldPath: selected.oldPath } : {}), ...(props.view.hideWhitespace ? { hideWhitespace: true } : {}),
  });
  return (
    <Workbench
      label={t("Commit details")}
      editor={selected === undefined
        ? <Empty title={t("No changed files.")} />
        : (
          <DiffPane
            key={selected.path} path={selected.path} query={query} onShowLarge={showLarge} view={props.view} onView={props.onView} onOpenSubmodule={props.onOpenSubmodule}
            title={<><StatusMark status={selected.status} label={selected.statusLabel} /><FileName path={selected.path} {...(selected.oldPath !== undefined ? { oldPath: selected.oldPath } : {})} /></>}
          />
        )}
      inspector={(
        <>
          <div className="git-inspector-head">{props.head}</div>
          <div className="git-inspector-files">
            <div className="git-inspector-caption">
              <Text type="label">{t("Changed files")}</Text>
              <Text type="supporting" color="secondary" hasTabularNumbers>{files.length}</Text>
            </div>
            <div className="git-inspector-list git-listbox" role="listbox" aria-label={t("Changed files")} {...keys}>
              {files.map((file) => (
                <Item
                  key={file.path} as="div" role="option" aria-selected={file.path === selected?.path} isSelected={file.path === selected?.path} density="compact" className="git-file"
                  {...({ title: file.oldPath === undefined ? file.path : `${file.oldPath} → ${file.path}` } as object)} onClick={() => setPath(file.path)}
                  label={<FileName path={file.path} />} labelLines={1}
                  endContent={(
                    <span className="git-file-end">
                      <Text type="supporting" color="secondary" hasTabularNumbers className="git-file-note">{file.changeLabel}</Text>
                      <StatusMark status={file.status} label={file.statusLabel} />
                    </span>
                  )}
                />
              ))}
            </div>
          </div>
        </>
      )}
    />
  );
}
