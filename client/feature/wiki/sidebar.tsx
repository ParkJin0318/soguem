import { ListColumn } from "../../core/designsystem/list-detail.tsx";
import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent, type RefObject } from "react";
import { FileCode, FileText, Folder, FolderOpen, FolderX, ImageIcon, RefreshCw, Search, Waypoints } from "lucide-react";
import { EmptyState, Item, Skeleton, Text, TextInput, TreeList, type TreeListItemData } from "../../core/designsystem/ui/index.ts";
import { useAnimatedLayout, useListFocus } from "../../core/designsystem/ui/index.ts";
import type { WikiFileRef, WikiSearchHitValue, WikiStateValue, WikiTreeNode } from "../../../shared/protocol/wiki.ts";
import { IconButton, MarkedText, PageHeader } from "../../core/designsystem/index.ts";
import { useLiveSearch } from "../../core/data/hooks.ts";
import { t } from "../../../shared/i18n.ts";

const FILE_ICONS: Record<WikiFileRef["kind"], typeof FileText> = { image: ImageIcon, text: FileCode };

const FOLDER = "dir:";

export function WikiSidebar(props: {
  state: WikiStateValue | undefined;
  current: string | undefined;
  expanded: ReadonlySet<string>;
  onFolder: (relPath: string, open: boolean) => void;
  onOpen: (pageID: string) => void;
  onGraph: () => void;
  onRefresh: () => void;
}) {
  const [searchText, setSearchText] = useState("");
  const searching = [...searchText.trim()].length >= 2;
  const revision = props.state?.revision ?? 0;
  const hits = useLiveSearch<WikiSearchHitValue[]>("wiki.search", searchText, {}, { minLength: 2, deps: [revision] });

  const scrollRef = useRef<HTMLDivElement>(null);
  const treeRef = useRef<HTMLDivElement>(null);
  const animatedLayout = useAnimatedLayout({ containerRef: scrollRef });
  const { current, onOpen } = props;
  const tree = props.state?.tree ?? null;
  const { folderID, attach } = useTreeExpansion(props.expanded, props.onFolder, treeRef);

  const items = useMemo((): TreeListItemData[] => {
    if (tree === null) return [];
    const children = (node: WikiTreeNode): TreeListItemData[] => [
      ...node.folders.map((folder): TreeListItemData => {
        const open = props.expanded.has(folder.relPath);
        const FolderIcon = open ? FolderOpen : Folder;
        return {
          id: folderID(folder.relPath), label: <Text maxLines={1}>{folder.name}</Text>, startContent: <FolderIcon size={16} className="wiki-tree-icon" />,
          isExpanded: open, children: children(folder),
        };
      }),
      ...node.pages.map((page): TreeListItemData => ({
        id: page.id, label: <Text maxLines={1}>{page.title}</Text>, startContent: <FileText size={16} className="wiki-tree-icon" />,
        isSelected: page.id === current, onClick: () => onOpen(page.id),
      })),
      ...node.files.map((file): TreeListItemData => {
        const Icon = FILE_ICONS[file.kind];
        return {
          id: file.id, label: <Text maxLines={1}>{file.title}</Text>, startContent: <Icon size={16} className="wiki-tree-icon" />,
          isSelected: file.id === current, onClick: () => onOpen(file.id),
        };
      }),
    ];
    return children(tree);
  }, [tree, props.expanded, current, onOpen, folderID]);

  const treeReady = tree !== null;
  useEffect(() => {
    if (current === undefined || !treeReady || searching) return;
    const timer = setTimeout(() => {
      const container = scrollRef.current;
      const row = container?.querySelector<HTMLElement>(`[data-tree-id="${CSS.escape(current)}"]`);
      if (!container || !row) return;
      const box = container.getBoundingClientRect();
      const rect = row.getBoundingClientRect();
      if (rect.top >= box.top && rect.bottom <= box.bottom) return;
      row.scrollIntoView({ block: "center", behavior: "smooth" });
    }, 220);
    return () => clearTimeout(timer);
  }, [current, treeReady, searching]);

  const results = useListFocus({ itemSelector: "[role=\"option\"]", orientation: "vertical", hasHomeEnd: true, hasRovingTabIndex: true });
  const onResultKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const option = (event.target as Element).closest<HTMLElement>("[role=\"option\"][data-page-id]");
    if (event.key === "Enter" && option) {
      event.preventDefault();
      onOpen(option.dataset.pageId!);
      return;
    }
    if (backToSearch(event, option !== null && results.getItems()[0] === option)) return;
    results.handleKeyDown(event);
  };
  const onTreeKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const row = (event.target as Element).closest("[role=\"treeitem\"]");
    backToSearch(event, row !== null && row === treeRef.current?.querySelector("[role=\"treeitem\"]"));
  };
  const searchBox = useRef<HTMLDivElement>(null);
  const backToSearch = (event: KeyboardEvent, atTop: boolean): boolean => {
    if (event.key !== "ArrowUp" || !atTop) return false;
    const input = searchBox.current?.querySelector("input");
    if (!input) return false;
    event.preventDefault();
    input.focus();
    return true;
  };

  const onSearchKey = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "ArrowDown") {
      const moved = searching
        ? results.focusFirst()
        : (() => {
          const tree = treeRef.current;
          const row = tree?.querySelector<HTMLElement>("[role=\"treeitem\"][aria-selected=\"true\"]")
            ?? tree?.querySelector<HTMLElement>("[role=\"treeitem\"][tabindex=\"0\"]") ?? tree?.querySelector<HTMLElement>("[role=\"treeitem\"]");
          row?.focus();
          return row != null;
        })();
      if (moved) event.preventDefault();
    } else if (event.key === "Escape" && searchText !== "") {
      event.preventDefault();
      setSearchText("");
    }
  };

  const hitCount = hits.data?.length ?? 0;
  return (
    <ListColumn label={t("Wiki documents")}>
      <PageHeader title={t("Wiki")} divider={false}>
        <IconButton label={t("Show the document link graph.")} onClick={props.onGraph}><Waypoints size={16} /></IconButton>
        <IconButton label={t("Reload the document list.")} pending={props.state?.refreshing === true} onClick={props.onRefresh}><RefreshCw size={16} /></IconButton>
      </PageHeader>
      <div className="wiki-search" ref={searchBox}>
        <TextInput
          label={t("Search wiki documents")} isLabelHidden placeholder={t("Search by meaning (2+ characters)")} value={searchText} onChange={setSearchText} onKeyDown={onSearchKey}
          size="md" width="100%" startIcon={Search} hasClear isLoading={hits.pending} statusVariant="detached"
        />
      </div>
      <div className="wiki-nav" ref={scrollRef}>
        {searching ? (
          hits.data === undefined ? null : hitCount === 0 ? (
            hits.pending ? null : (
              <EmptyState
                isCompact title={t("No documents found.")}
                description={t("Try other words. The search also finds documents with a similar meaning.")}
              />
            )
          ) : (
            <div
              ref={results.listRef as RefObject<HTMLDivElement>} className="wiki-hits" role="listbox" aria-label={t("{hitCount, plural, one {# document} other {# documents}} found", { hitCount })}
              onKeyDown={onResultKey} onFocus={results.handleFocus}
            >
              <Text as="div" type="supporting" color="secondary" className="wiki-nav-caption">{t("{hitCount, plural, one {# document} other {# documents}} found", { hitCount })}</Text>
              {hits.data.map((hit) => (
                <Item
                  key={hit.id} as="div" density="compact" className="wiki-hit" role="option" tabIndex={-1} data-page-id={hit.id}
                  aria-selected={hit.id === current} isSelected={hit.id === current} onClick={() => onOpen(hit.id)}
                  align="first-line" startContent={<FileText size={16} className="wiki-tree-icon" />} label={hit.title} labelLines={1}
                  description={(
                    <span className="wiki-hit-body">
                      <span className="wiki-hit-snippet"><MarkedText parts={hit.snippet} /></span>
                      <span className="wiki-hit-path">{hit.id}</span>
                    </span>
                  )}
                />
              ))}
            </div>
          )
        ) : tree === null ? (
          props.state?.available === false ? (
            <EmptyState
              className="wiki-empty" icon={<FolderX size={24} />} title={t("Can't find the llm-wiki vault.")}
              description={t("Check the soguem repo path in Settings and the llm-wiki symbolic link.")}
            />
          ) : <TreeSkeleton />
        ) : (
          <TreeList ref={attach} items={items} density="compact" aria-label={t("Documents")} animatedLayout={animatedLayout} className="wiki-tree" onKeyDown={onTreeKey} />
        )}
      </div>
    </ListColumn>
  );
}

function TreeSkeleton() {
  const rows = [[0, 40], [1, 64], [2, 78], [2, 56], [2, 70], [1, 48], [1, 58], [1, 44], [0, 36]] as const;
  return (
    <div className="wiki-tree-skeleton" role="status" aria-label={t("Loading the document list…")}>
      {rows.map(([depth, width], index) => (
        <div key={index} className="wiki-tree-skeleton-row" style={{ paddingInlineStart: `calc(var(--spacing-3) + ${depth} * var(--spacing-4))` }}>
          <Skeleton width={16} height={16} radius={1} index={index} />
          <Skeleton width={`${width}%`} height={12} index={index} />
        </div>
      ))}
    </div>
  );
}

function useTreeExpansion(expanded: ReadonlySet<string>, onFolder: (relPath: string, open: boolean) => void, treeRef: RefObject<HTMLDivElement | null>): {
  folderID: (relPath: string) => string; attach: (element: HTMLDivElement | null) => (() => void) | undefined;
} {
  const generations = useRef(new Map<string, number>());
  const touched = useRef(new Set<string>());
  const reported = useRef(new Set<string>());
  const paths = useRef(new Map<string, string>());
  const previous = useRef(expanded);
  const latest = useRef(expanded);
  latest.current = expanded;

  const generation = useMemo(() => {
    for (const relPath of expanded) {
      if (previous.current.has(relPath)) continue;
      if (reported.current.delete(relPath)) continue;
      if (touched.current.delete(relPath)) generations.current.set(relPath, (generations.current.get(relPath) ?? 0) + 1);
    }
    previous.current = expanded;
    return new Map(generations.current);
  }, [expanded]);

  const folderID = useCallback((relPath: string): string => {
    const count = generation.get(relPath) ?? 0;
    const id = count === 0 ? `${FOLDER}${relPath}` : `${FOLDER}${relPath}\u001f${count}`;
    paths.current.set(id, relPath);
    return id;
  }, [generation]);

  const onFolderRef = useRef(onFolder);
  onFolderRef.current = onFolder;
  const attach = useCallback((element: HTMLDivElement | null) => {
    treeRef.current = element;
    if (!element) return;
    const observer = new MutationObserver((records) => {
      for (const record of records) {
        const row = record.target as HTMLElement;
        const relPath = paths.current.get(row.dataset.treeId ?? "");
        if (relPath === undefined || row.getAttribute("role") !== "treeitem") continue;
        const open = row.getAttribute("aria-expanded") === "true";
        if (open === latest.current.has(relPath)) continue;
        touched.current.add(relPath);
        if (open) reported.current.add(relPath);
        onFolderRef.current(relPath, open);
      }
    });
    observer.observe(element, { subtree: true, attributes: true, attributeFilter: ["aria-expanded"] });
    return () => {
      observer.disconnect();
      treeRef.current = null;
    };
  }, [treeRef]);
  return { folderID, attach };
}
