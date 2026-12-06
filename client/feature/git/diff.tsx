import { memo, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { AlertTriangle, Check, ExternalLink, FileQuestion, FolderGit2, GitCommitHorizontal, Info, Minus, Plus } from "lucide-react";
import { Banner, Code, EmptyState, Heading, List, ListItem, Text, Toolbar } from "../../core/designsystem/ui/index.ts";
import { GIT_INTENTS, type GitDiffArgs, type GitDiffLine, type GitDiffValue, type GitSubmoduleDiff } from "../../../shared/protocol/git.ts";
import { Button, ConfirmDialog, ContextMenu, CopyButton, Empty, InlineError, Spinner, Tabs, Toggle, VirtualList, type ContextMenuAt } from "../../core/designsystem/index.ts";
import { useQuery, type QueryState } from "../../core/data/hooks.ts";
import { splitRows } from "../../core/session/diff-layout.ts";
import { highlighted } from "../../core/session/code.tsx";
import { languageForPath } from "../../core/session/local.ts";
import { ImageDiff, type ImageMode } from "./image-diff.tsx";
import { IncludeBox } from "./parts.tsx";
import { EntryPane } from "./workbench.tsx";
import { t } from "../../../shared/i18n.ts";

export type DiffLayout = "unified" | "split";

const LAYOUTS = [{ value: "unified", label: t("Unified") }, { value: "split", label: t("Split") }] as const;

export interface DiffView {
  layout: DiffLayout;
  hideWhitespace: boolean;
  imageMode: ImageMode;
}

export const DEFAULT_VIEW: DiffView = { layout: "unified", hideWhitespace: false, imageMode: "twoUp" };

export function useGitDiff(args: Omit<GitDiffArgs, "force"> | null, deps: readonly unknown[] = []): { query: QueryState<GitDiffValue>; showLarge: () => void } {
  const target = args === null ? null : `${JSON.stringify(args.source)}\0${args.path}`;
  const [forced, setForced] = useState<string | null>(null);
  const force = forced !== null && forced === target;
  const query = useQuery<GitDiffValue>(GIT_INTENTS.diff, args === null ? null : { ...args, ...(force ? { force: true } : {}) }, deps);
  return { query, showLarge: useCallback(() => setForced(target), [target]) };
}

export interface DiffActions {
  onOpenFile?: () => void;
  onOpenSubmodule?: (path: string) => void;
}

export function DiffPane(props: DiffActions & {
  title: ReactNode;
  path: string;
  query: QueryState<GitDiffValue>;
  onShowLarge: () => void;
  view: DiffView;
  onView: (view: DiffView) => void;
  actions?: ReactNode;
  onInclude?: (lines: number[], include: boolean, version: string) => void;
  onDiscard?: (lines: number[], version: string) => void;
}) {
  const { query, view } = props;
  const diff = query.data;
  const kind = diff?.kind;
  const options = kind === "image" && diff?.image?.before !== undefined && diff.image.after !== undefined ? (
    <Tabs id="git-image-mode" variant="segmented" options={IMAGE_MODES} value={view.imageMode} onChange={(imageMode) => props.onView({ ...view, imageMode })} />
  ) : kind === undefined || kind === "text" || kind === "large" || kind === "notice" ? (
    <>
      <Toggle checked={view.hideWhitespace} onChange={(hideWhitespace) => props.onView({ ...view, hideWhitespace })} label={t("Hide whitespace changes")} />
      <Tabs id="git-diff-layout" variant="segmented" options={LAYOUTS} value={view.layout} onChange={(layout) => props.onView({ ...view, layout })} />
    </>
  ) : null;
  return (
    <EntryPane className="git-diff">
      <Toolbar
        className="git-diff-head" label={t("Diff tools")} size="sm" gap={2} dividers={["bottom"]}
        startContent={<div className="git-diff-path truncate">{props.title}</div>}
        {...(props.actions !== undefined || options !== null ? {
          endContent: <>{props.actions}{options !== null && <div className="git-diff-options">{options}</div>}</>,
        } : {})}
      />
      {query.error !== undefined ? (
        <div className="git-pad"><InlineError message={query.error} onRetry={query.refetch} /></div>
      ) : diff === undefined ? (
        <div className="git-center"><Spinner /></div>
      ) : (
        <DiffBody diff={diff} path={props.path} view={view} onShowLarge={props.onShowLarge} onInclude={props.onInclude} onDiscard={props.onDiscard}
          {...(props.onOpenFile !== undefined ? { onOpenFile: props.onOpenFile } : {})}
          {...(props.onOpenSubmodule !== undefined ? { onOpenSubmodule: props.onOpenSubmodule } : {})} />
      )}
    </EntryPane>
  );
}

const IMAGE_MODES = [
  { value: "twoUp", label: t("2-up") }, { value: "swipe", label: t("Swipe") },
  { value: "onion", label: t("Onion skin") }, { value: "difference", label: t("Difference") },
] as const;

function DiffBody(props: DiffActions & {
  diff: GitDiffValue; path: string; view: DiffView; onShowLarge: () => void;
  onInclude?: ((lines: number[], include: boolean, version: string) => void) | undefined;
  onDiscard?: ((lines: number[], version: string) => void) | undefined;
}) {
  const { diff } = props;
  switch (diff.kind) {
    case "image":
      return diff.image === undefined ? <Empty title={t("Couldn't load the image.")} /> : <ImageDiff image={diff.image} mode={props.view.imageMode} />;
    case "binary":
      return <BinaryPanel diff={diff} {...(props.onOpenFile !== undefined ? { onOpenFile: props.onOpenFile } : {})} />;
    case "submodule":
      return diff.submodule === undefined ? <Empty title={t("Couldn't read the submodule.")} />
        : <SubmodulePanel submodule={diff.submodule} {...(props.onOpenSubmodule !== undefined ? { onOpenSubmodule: props.onOpenSubmodule } : {})} />;
    case "large":
      return (
        <div className="git-panel">
          <EmptyState isCompact icon={<FileQuestion size={24} />} title={diff.message ?? ""} actions={<Button onClick={props.onShowLarge}>{t("Show anyway")}</Button>} />
        </div>
      );
    case "notice":
      return <div className="git-panel"><EmptyState isCompact icon={<Info size={24} />} title={diff.message ?? ""} /></div>;
    case "text":
      return (
        <>
          {(diff.warnings ?? []).map((warning) => <Banner key={warning} className="git-banner" container="section" status="warning" title={warning} />)}
          {diff.truncated === true && <Banner className="git-banner" container="section" status="info"
              title={t("This diff is too large, so only the beginning is shown. Line selection is off.")}
            />}
          {props.view.hideWhitespace && props.onInclude !== undefined && (
            <Banner className="git-banner" container="section" status="info"
              title={t("You can't select lines while whitespace changes are hidden.")}
            />
          )}
          <Lines diff={diff} path={props.path} layout={props.view.layout} {...(diff.selectable ? { onInclude: props.onInclude, onDiscard: props.onDiscard } : {})} />
        </>
      );
  }
}

function BinaryPanel(props: { diff: GitDiffValue; onOpenFile?: () => void }) {
  const binary = props.diff.binary;
  const sizes = [
    binary?.beforeLabel !== undefined ? t("Before {beforeLabel}", { beforeLabel: binary.beforeLabel }) : "",
    binary?.afterLabel !== undefined ? t("After {afterLabel}", { afterLabel: binary.afterLabel }) : "",
  ].filter((part) => part !== "").join(" → ");
  return (
    <div className="git-panel">
      <EmptyState
        isCompact icon={<FileQuestion size={24} />} title={props.diff.message ?? ""} {...(sizes !== "" ? { description: sizes } : {})}
        {...(binary?.openable === true && props.onOpenFile !== undefined ? { actions: <Button onClick={props.onOpenFile}><ExternalLink size={14} />{t("Open in default app")}</Button> } : {})}
      />
    </div>
  );
}

const SUBMODULE_ICONS: Record<GitSubmoduleDiff["lines"][number]["tone"], ReactNode> = {
  info: <Info size={16} />, modified: <GitCommitHorizontal size={16} />, added: <Plus size={16} />, removed: <Minus size={16} />, changes: <AlertTriangle size={16} />,
};

function SubmodulePanel(props: { submodule: GitSubmoduleDiff; onOpenSubmodule?: (path: string) => void }) {
  const { submodule } = props;
  return (
    <div className="git-panel" data-align="start">
      <Heading level={3}>{t("Submodule changes")}</Heading>
      <div className="git-submodule">
        {submodule.lines.map((line) => (
          <div key={line.text} className="git-submodule-line" data-tone={line.tone}>
            <span className="git-submodule-icon">{SUBMODULE_ICONS[line.tone]}</span>
            <span className="git-submodule-text">
              {line.text}
              {line.shas !== undefined && line.shas.length > 0 && (
                <span className="git-submodule-shas">
                  {line.shas.map((sha, index) => (
                    <span key={sha} className="git-submodule-sha">
                      {index > 0 && <Text type="supporting" color="secondary">→</Text>}
                      <Code {...({ title: sha } as object)}>{sha.slice(0, 7)}</Code>
                      <CopyButton text={sha} />
                    </span>
                  ))}
                </span>
              )}
            </span>
          </div>
        ))}
        {submodule.lines.length === 0 && <Text color="secondary">{t("The submodule still points to the same commit.")}</Text>}
      </div>
      {submodule.openPath !== undefined && props.onOpenSubmodule !== undefined && (
        <List className="git-suggests" hasDividers>
          <ListItem
            startContent={<span className="git-suggest-icon"><FolderGit2 size={16} /></span>} label={t("Open submodule as a repository")}
            description={t("Adds it to the list so you can view and commit changes inside the submodule.")}
            endContent={<Button size="sm" onClick={() => props.onOpenSubmodule?.(submodule.openPath!)}>{t("Open repository")}</Button>}
          />
        </List>
      )}
    </div>
  );
}

type HunkState = "all" | "partial" | "none";

interface Drag {
  include: boolean;
  from: number;
  to: number;
}

function Lines(props: {
  diff: GitDiffValue; path: string; layout: DiffLayout;
  onInclude?: ((lines: number[], include: boolean, version: string) => void) | undefined;
  onDiscard?: ((lines: number[], version: string) => void) | undefined;
}) {
  const { diff } = props;
  const anchor = useRef<number | undefined>(undefined);
  const [menu, setMenu] = useState<{ at: ContextMenuAt; line: GitDiffLine } | null>(null);
  const [discarding, setDiscarding] = useState<{ lines: number[]; title: string } | null>(null);
  const [hoverHunk, setHoverHunk] = useState<number | undefined>(undefined);
  const [drag, setDrag] = useState<Drag | null>(null);
  const language = useMemo(() => languageForPath(props.path), [props.path]);
  const changed = useMemo(() => diff.lines.filter((line) => line.included !== undefined), [diff.lines]);
  const order = useMemo(() => new Map(changed.map((line, index) => [line.id, index])), [changed]);
  const hunkStates = useMemo(() => {
    const states = new Map<number, HunkState>();
    for (const line of changed) {
      if (line.hunk === undefined) continue;
      const previous = states.get(line.hunk);
      const state: HunkState = line.included === true ? "all" : "none";
      states.set(line.hunk, previous === undefined || previous === state ? state : "partial");
    }
    return states;
  }, [changed]);
  const rows = useMemo(() => (props.layout === "split" ? splitRows(diff.lines) : []), [diff.lines, props.layout]);
  const selectable = props.onInclude !== undefined;
  const onInclude = props.onInclude;

  const dragRef = useRef(drag);
  dragRef.current = drag;
  useEffect(() => {
    if (drag === null) return;
    const finish = () => {
      const current = dragRef.current;
      setDrag(null);
      if (current === null || onInclude === undefined) return;
      const ids = changed.slice(Math.min(current.from, current.to), Math.max(current.from, current.to) + 1).map((line) => line.id);
      anchor.current = changed[current.to]?.id;
      if (ids.length > 0) onInclude(ids, current.include, diff.version);
    };
    document.addEventListener("mouseup", finish);
    return () => document.removeEventListener("mouseup", finish);
  }, [drag !== null, changed, diff.version, onInclude]); // eslint-disable-line react-hooks/exhaustive-deps

  const press = (line: GitDiffLine, shift: boolean) => {
    const index = order.get(line.id);
    if (onInclude === undefined || index === undefined) return;
    const include = line.included !== true;
    const from = shift && anchor.current !== undefined ? order.get(anchor.current) : undefined;
    setDrag({ include, from: from ?? index, to: index });
  };
  const enter = (line: GitDiffLine) => {
    const index = order.get(line.id);
    if (index !== undefined) setDrag((current) => (current === null ? null : { ...current, to: index }));
  };
  const pending = (line: GitDiffLine): boolean | undefined => {
    const index = order.get(line.id);
    if (drag === null || index === undefined) return undefined;
    return index >= Math.min(drag.from, drag.to) && index <= Math.max(drag.from, drag.to) ? drag.include : undefined;
  };
  const hunkLines = (hunk: number | undefined) => changed.filter((line) => line.hunk === hunk);
  const toggleHunk = (hunk: number | undefined) => {
    const lines = hunkLines(hunk);
    if (onInclude === undefined || lines.length === 0) return;
    onInclude(lines.map((line) => line.id), !lines.every((line) => line.included === true), diff.version);
  };
  const openMenu = (event: React.MouseEvent, line: GitDiffLine) => {
    if (props.onDiscard === undefined || line.included === undefined) return;
    event.preventDefault();
    setMenu({ at: { x: event.clientX, y: event.clientY }, line });
  };

  const handle = (hunk: number | undefined, kind: GitDiffLine["kind"]) => {
    if (!selectable) return null;
    const state = hunk === undefined ? undefined : hunkStates.get(hunk);
    if (state === undefined || kind === "context") return <span className="git-handle" data-state="idle" />;
    return (
      <span
        className="git-handle" data-state={state} role="button" aria-label={state === "all" ? t("Exclude hunk") : t("Include hunk")}
        onMouseEnter={() => setHoverHunk(hunk)} onMouseLeave={() => setHoverHunk(undefined)}
        onMouseDown={(event) => event.preventDefault()} onClick={() => toggleHunk(hunk)}
      />
    );
  };
  const row = (line: GitDiffLine, side?: "old" | "new") => (
    <LineRow
      line={line} side={side} language={language} selectable={selectable} pending={pending(line)} hunkHover={line.hunk !== undefined && line.hunk === hoverHunk}
      onPress={press} onEnter={enter} onContextMenu={openMenu}
    />
  );
  const gap = (line: GitDiffLine) => {
    const state = line.hunk === undefined ? undefined : hunkStates.get(line.hunk);
    return (
      <div className="git-line" data-kind="gap" data-hunk-hover={line.hunk !== undefined && line.hunk === hoverHunk}>
        <span className="git-gutter" data-gap="true">
          {selectable && state !== undefined && (
            <span className="git-hunk-check" onMouseEnter={() => setHoverHunk(line.hunk)} onMouseLeave={() => setHoverHunk(undefined)}>
              <IncludeBox state={state} label={state === "all" ? t("Exclude hunk") : t("Include hunk")} onChange={() => toggleHunk(line.hunk)} />
            </span>
          )}
        </span>
        <span className="git-text">{line.text}</span>
      </div>
    );
  };

  return (
    <div className="git-code" data-layout={props.layout}>
      {props.layout === "split" ? (
        <VirtualList
          className="git-diff-lines selectable" items={rows} overscan={24} itemKey={(item) => item.key} estimateSize={() => 18}
          render={(item) => {
            if (item.gap !== undefined) return gap(item.gap as GitDiffLine);
            const left = item.left as GitDiffLine | undefined;
            const right = item.right as GitDiffLine | undefined;
            const hunk = left?.hunk ?? right?.hunk;
            const kind = left?.kind === "context" ? "context" : "added";
            return (
              <div className="git-split-row">
                {left === undefined ? <div className="git-line" data-kind="empty" /> : row(left, "old")}
                {handle(hunk, kind)}
                {right === undefined ? <div className="git-line" data-kind="empty" /> : row(right, "new")}
              </div>
            );
          }}
        />
      ) : (
        <VirtualList
          className="git-diff-lines selectable" items={diff.lines} overscan={24} itemKey={(line) => String(line.id)} estimateSize={() => 18}
          render={(line) => (line.kind === "gap" ? gap(line) : (
            <div className="git-unified-row">
              {row(line)}
              {handle(line.hunk, line.kind)}
            </div>
          ))}
        />
      )}
      <ContextMenu
        at={menu?.at ?? null} onClose={() => setMenu(null)}
        items={menu === null ? [] : [
          { label: t("Discard line…"), danger: true, onSelect: () => setDiscarding({ lines: [menu.line.id], title: t("Discard this line") }) },
          {
            label: t("Discard hunk…"), danger: true,
            onSelect: () => setDiscarding({ lines: hunkLines(menu.line.hunk).map((line) => line.id), title: t("Discard this hunk") }),
          },
          { label: t("Copy line"), divider: true, onSelect: () => void navigator.clipboard.writeText(menu.line.text) },
        ]}
      />
      <ConfirmDialog
        open={discarding !== null} title={discarding?.title ?? ""} confirmLabel={t("Discard")} danger
        message={t("This reverts the change in the working tree. It doesn't go to the Trash, and you can't undo it.")}
        onClose={() => setDiscarding(null)}
        onConfirm={() => { if (discarding !== null) props.onDiscard?.(discarding.lines, diff.version); }}
      />
    </div>
  );
}

const LineRow = memo(function LineRow(props: {
  line: GitDiffLine; side?: "old" | "new" | undefined; language: string; selectable: boolean;
  pending: boolean | undefined;
  hunkHover: boolean;
  onPress: (line: GitDiffLine, shift: boolean) => void;
  onEnter: (line: GitDiffLine) => void;
  onContextMenu: (event: React.MouseEvent, line: GitDiffLine) => void;
}) {
  const { line } = props;
  const pickable = props.selectable && line.included !== undefined;
  const included = props.pending ?? line.included;
  const body = useMemo(() => (line.text === "" ? " " : highlighted(line.text, props.language)), [line.text, props.language]);
  return (
    <div
      className="git-line" data-kind={line.kind} data-hunk-hover={props.hunkHover && line.kind !== "context"}
      {...(pickable ? { "data-included": included === true, ...(props.pending !== undefined ? { "data-pending": "true" } : {}) } : {})}
      onContextMenu={(event) => props.onContextMenu(event, line)}
    >
      <span
        className="git-gutter" data-selectable={pickable}
        onMouseDown={(event) => {
          if (!pickable || event.button !== 0) return;
          event.preventDefault();
          props.onPress(line, event.shiftKey);
        }}
        onMouseEnter={() => { if (pickable) props.onEnter(line); }}
      >
        {props.side !== "new" && <span className="git-num">{line.oldNumber ?? ""}</span>}
        {props.side !== "old" && <span className="git-num">{line.newNumber ?? ""}</span>}
        {props.selectable && <span className="git-tick">{pickable && included === true && <Check size={12} strokeWidth={3} />}</span>}
      </span>
      <span className="git-mark">{line.kind === "added" ? "+" : line.kind === "removed" ? "−" : " "}</span>
      <span className="git-text">{body}</span>
    </div>
  );
});
