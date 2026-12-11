import { memo, useCallback, useDeferredValue, useEffect, useId, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent } from "react";
import { ChevronRight } from "lucide-react";
import { Button, Chip, Empty, InlineError, SearchField, Toggle } from "../../core/designsystem/index.ts";
import { CheckboxInput, Skeleton, Text } from "../../core/designsystem/ui/index.ts";
import type { LearningWikiPage, LearningWikiValue } from "../../../shared/protocol/learning.ts";
import { t } from "../../../shared/i18n.ts";
import { riseStyle } from "./motion.tsx";

const RESULT_MAX = 300;
const RISE_ROWS = 12;
const RISE_SETTLE_MS = 900;
const FOLD_MS = 240;
const ALL_TYPES = "";
const NAV_STOPS = "label.lw-row input, .lw-folder-toggle";

export interface WikiSource {
  value: LearningWikiValue | undefined;
  error: string | undefined;
  refetch: () => void;
}

interface FolderNode {
  path: string;
  name: string;
  folders: FolderNode[];
  pages: LearningWikiPage[];
  ids: string[];
}

type Toggle = (ids: readonly string[], on: boolean) => void;

function buildTree(pages: readonly LearningWikiPage[]): FolderNode {
  const root: FolderNode = { path: "", name: "", folders: [], pages: [], ids: [] };
  const known = new Map<string, FolderNode>([["", root]]);
  for (const page of pages) {
    const parts = page.path.split("/").filter((part) => part !== "");
    let node = root;
    let at = "";
    for (const part of parts.slice(0, -1)) {
      at = at === "" ? part : `${at}/${part}`;
      let next = known.get(at);
      if (next === undefined) {
        next = { path: at, name: part, folders: [], pages: [], ids: [] };
        known.set(at, next);
        node.folders.push(next);
      }
      node = next;
    }
    node.pages.push(page);
  }
  const settle = (node: FolderNode): void => {
    node.folders.sort((a, b) => a.name.localeCompare(b.name));
    node.pages.sort((a, b) => a.title.localeCompare(b.title));
    for (const folder of node.folders) settle(folder);
    node.ids = [...node.folders.flatMap((folder) => folder.ids), ...node.pages.map((page) => page.id)];
  };
  settle(root);
  let top = root;
  while (top.folders.length === 1 && top.pages.length === 0) top = top.folders[0]!;
  return top;
}

function countChosen(node: FolderNode, selected: ReadonlySet<string>, out: Map<string, number>): number {
  let count = 0;
  for (const folder of node.folders) count += countChosen(folder, selected, out);
  for (const page of node.pages) if (selected.has(page.id)) count += 1;
  out.set(node.path, count);
  return count;
}

function useLinger(open: boolean, ms: number): boolean {
  const [kept, setKept] = useState(open);
  if (open && !kept) setKept(true);
  useEffect(() => {
    if (open) return undefined;
    const timer = window.setTimeout(() => setKept(false), ms);
    return () => window.clearTimeout(timer);
  }, [open, ms]);
  return open || kept;
}

function depthStyle(depth: number, rise: number | undefined): CSSProperties {
  return { "--lw-depth": depth, ...(rise === undefined ? {} : riseStyle(rise)) } as CSSProperties;
}

export function WikiPicker(props: {
  source: WikiSource;
  selected: ReadonlySet<string>;
  onChange: (next: ReadonlySet<string>) => void;
  active: boolean;
  chain: boolean;
  onChain: (on: boolean) => void;
}) {
  const { source, selected } = props;
  const [query, setQuery] = useState("");
  const [type, setType] = useState(ALL_TYPES);
  const [open, setOpen] = useState<ReadonlySet<string>>(() => new Set());
  const searchBox = useRef<HTMLDivElement>(null);
  const wanted = useDeferredValue(query.trim().toLocaleLowerCase());
  const pages = source.value?.pages;

  useEffect(() => {
    if (!props.active) return undefined;
    const frame = requestAnimationFrame(() => searchBox.current?.querySelector("input")?.focus({ preventScroll: true }));
    return () => cancelAnimationFrame(frame);
  }, [props.active]);

  const types = useMemo(() => {
    const counts = new Map<string, number>();
    for (const page of pages ?? []) if (page.type !== undefined && page.type !== "") counts.set(page.type, (counts.get(page.type) ?? 0) + 1);
    return [...counts].sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  }, [pages]);
  const typed = types.some(([name]) => name === type) ? type : ALL_TYPES;

  const hay = useMemo(
    () => new Map((pages ?? []).map((page) => [page.id, `${page.title}\n${page.path}\n${page.description ?? ""}`.toLocaleLowerCase()])),
    [pages],
  );
  const scoped = useMemo(() => (typed === ALL_TYPES ? pages ?? [] : (pages ?? []).filter((page) => page.type === typed)), [pages, typed]);
  const found = useMemo(() => {
    if (wanted === "") return undefined;
    const words = wanted.split(/\s+/);
    return scoped.filter((page) => {
      const text = hay.get(page.id) ?? "";
      return words.every((word) => text.includes(word));
    });
  }, [scoped, hay, wanted]);
  const tree = useMemo(() => buildTree(scoped), [scoped]);
  const counts = useMemo(() => {
    const out = new Map<string, number>();
    countChosen(tree, selected, out);
    return out;
  }, [tree, selected]);

  const live = useRef({ selected, onChange: props.onChange });
  live.current = { selected, onChange: props.onChange };
  const toggle = useCallback<Toggle>((ids, on) => {
    const next = new Set(live.current.selected);
    for (const id of ids) {
      if (on) next.add(id);
      else next.delete(id);
    }
    live.current.onChange(next);
  }, []);
  const setFolder = useCallback((path: string, on: boolean) => {
    setOpen((before) => {
      if (before.has(path) === on) return before;
      const next = new Set(before);
      if (on) next.add(path);
      else next.delete(path);
      return next;
    });
  }, []);

  const onListKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
    if (event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) return;
    const target = event.target;
    if (!(target instanceof HTMLElement) || !target.matches(NAV_STOPS)) return;
    const stops = [...event.currentTarget.querySelectorAll<HTMLElement>(NAV_STOPS)].filter((stop) => stop.closest("[inert]") === null);
    const next = stops[stops.indexOf(target) + (event.key === "ArrowDown" ? 1 : -1)];
    if (next === undefined) return;
    event.preventDefault();
    next.focus();
  };

  const visible = found ?? scoped;
  const usable = source.value !== undefined && source.value.available && source.value.pages.length > 0;
  const [fresh, setFresh] = useState(true);
  useEffect(() => {
    if (!usable) return undefined;
    const timer = window.setTimeout(() => setFresh(false), RISE_SETTLE_MS);
    return () => window.clearTimeout(timer);
  }, [usable]);

  return (
    <section className="lw" aria-label={t("Wiki pages")}>
      <div className="lw-head">
        <div ref={searchBox} className="lw-search">
          <SearchField value={query} onChange={setQuery} placeholder={t("Search titles, paths and descriptions")} disabled={!usable} />
        </div>
        {types.length > 0 && (
          <div className="lw-types" role="group" aria-label={t("Page type")}>
            <Button size="sm" aria-pressed={typed === ALL_TYPES} onClick={() => setType(ALL_TYPES)}>{t("All {n}", { n: pages?.length ?? 0 })}</Button>
            {types.map(([name, count]) => (
              <Button key={name} size="sm" aria-pressed={typed === name} onClick={() => setType(name)}>{`${name} ${count}`}</Button>
            ))}
          </div>
        )}
        <div className="lw-bar">
          <Text type="supporting" color="secondary" className="ln-num" role="status">
            {t("{n} selected", { n: selected.size })}
          </Text>
          <span className="lw-bar-space" />
          <Toggle checked={props.chain} onChange={props.onChain} disabled={!usable} label={t("Also pick linked pages and originals")} />
          <Button variant="ghost" size="sm" disabled={!usable || visible.length === 0} onClick={() => toggle(visible.map((page) => page.id), true)}>{t("Select all shown")}</Button>
          <Button variant="ghost" size="sm" disabled={selected.size === 0} onClick={() => props.onChange(new Set())}>{t("Deselect all")}</Button>
        </div>
      </div>
      <div className="lw-list" onKeyDown={onListKey}>
        {source.value === undefined ? (
          source.error !== undefined ? <InlineError message={source.error} onRetry={source.refetch} /> : (
            <div className="lw-wait" role="status" aria-label={t("Loading.")}>
              {Array.from({ length: 8 }, (_, at) => <Skeleton key={at} height={28} index={at} />)}
            </div>
          )
        ) : !usable ? (
          <Empty title={t("There are no wiki pages to learn from.")} hint={t("Turn on the wiki module and connect a vault, then read the list again.")}>
            <Button onClick={source.refetch}>{t("Reload")}</Button>
          </Empty>
        ) : found !== undefined ? (
          found.length === 0 ? <Text as="p" type="supporting" color="secondary" className="lw-none">{t("Nothing matches.")}</Text> : (
            <div key="results" className="lw-rows ln-swap">
              {found.slice(0, RESULT_MAX).map((page) => (
                <PageRow key={page.id} page={page} depth={0} flat checked={selected.has(page.id)} onToggle={toggle} />
              ))}
              {found.length > RESULT_MAX && (
                <Text as="p" type="supporting" color="tertiary" className="lw-none">
                  {t("Showing the first {n} matches. Type more to narrow them down.", { n: RESULT_MAX })}
                </Text>
              )}
            </div>
          )
        ) : (
          <div key="tree" className="lw-rows ln-swap">
            <Level node={tree} depth={0} top={fresh} open={open} counts={counts} selected={selected} onFolder={setFolder} onToggle={toggle} />
          </div>
        )}
      </div>
    </section>
  );
}

interface LevelProps {
  node: FolderNode;
  depth: number;
  top?: boolean;
  open: ReadonlySet<string>;
  counts: ReadonlyMap<string, number>;
  selected: ReadonlySet<string>;
  onFolder: (path: string, on: boolean) => void;
  onToggle: Toggle;
}

function Level(props: LevelProps) {
  const { node, depth, top = false } = props;
  const riseAt = (at: number): number | undefined => (top && at < RISE_ROWS ? at : undefined);
  return (
    <>
      {node.folders.map((folder, at) => (
        <FolderBranch
          key={folder.path} folder={folder} depth={depth} rise={riseAt(at)} open={props.open} counts={props.counts} selected={props.selected}
          onFolder={props.onFolder} onToggle={props.onToggle}
        />
      ))}
      {node.pages.map((page, at) => (
        <PageRow
          key={page.id} page={page} depth={depth} rise={riseAt(node.folders.length + at)} checked={props.selected.has(page.id)} onToggle={props.onToggle}
        />
      ))}
    </>
  );
}

function FolderBranch(props: Omit<LevelProps, "node" | "top"> & { folder: FolderNode; rise: number | undefined }) {
  const { folder, depth, rise } = props;
  const foldID = useId();
  const open = props.open.has(folder.path);
  const kept = useLinger(open, FOLD_MS);
  const chosen = props.counts.get(folder.path) ?? 0;
  const total = folder.ids.length;
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.altKey || event.metaKey || event.ctrlKey || event.shiftKey) return;
    if (event.key === "ArrowRight" && !open) props.onFolder(folder.path, true);
    else if (event.key === "ArrowLeft" && open) props.onFolder(folder.path, false);
    else return;
    event.preventDefault();
  };
  return (
    <div className="lw-node">
      <div className={rise === undefined ? "lw-row" : "lw-row ln-rise"} data-folder="" style={depthStyle(depth, rise)} onKeyDown={onKeyDown}>
        <CheckboxInput
          isLabelHidden label={t("Select every page in {name}", { name: folder.name })}
          value={chosen === 0 ? false : chosen === total ? true : "indeterminate"} onChange={(on) => props.onToggle(folder.ids, on)}
        />
        <button type="button" className="lw-folder-toggle" aria-expanded={open} aria-controls={foldID} onClick={() => props.onFolder(folder.path, !open)}>
          <ChevronRight size={12} aria-hidden className="lw-chevron" />
          <span className="lw-title" title={folder.path}>{folder.name}</span>
          <span className="lw-count ln-num">{`${chosen}/${total}`}</span>
        </button>
      </div>
      <div id={foldID} className="ui-fold" data-open={open || undefined} inert={!open}>
        <div>
          <div className="lw-children">
            {kept && (
              <Level
                node={folder} depth={depth + 1} open={props.open} counts={props.counts} selected={props.selected}
                onFolder={props.onFolder} onToggle={props.onToggle}
              />
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

const PageRow = memo(function PageRow(props: {
  page: LearningWikiPage;
  depth: number;
  checked: boolean;
  flat?: boolean;
  rise?: number | undefined;
  onToggle: Toggle;
}) {
  const { page, rise } = props;
  return (
    <label className={rise === undefined ? "lw-row" : "lw-row ln-rise"} data-flat={props.flat === true ? "" : undefined} style={depthStyle(props.depth, rise)}>
      <CheckboxInput isLabelHidden label={page.title} value={props.checked} onChange={(on) => props.onToggle([page.id], on)} />
      <span className="lw-main">
        <span className="lw-title" title={page.description === undefined || page.description === "" ? page.title : page.description}>{page.title}</span>
        {props.flat === true && <span className="lw-path" title={page.path}>{page.path}</span>}
      </span>
      {page.type !== undefined && page.type !== "" && <Chip>{page.type}</Chip>}
      {page.updated !== undefined && page.updated !== "" && <span className="lw-updated ln-num">{page.updated.slice(0, 10)}</span>}
    </label>
  );
});
