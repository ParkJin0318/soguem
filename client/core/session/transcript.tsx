import { defaultRangeExtractor, useVirtualizer, type Range } from "@tanstack/react-virtual";
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { ChevronDown, ChevronUp, Sparkles, X } from "lucide-react";
import type { SessionHead } from "../../../shared/protocol/sessions.ts";
import type { ConversationItem } from "../../../shared/session/conversation-model.ts";
import { displayItems, turnProgress } from "../../../shared/session/conversation-presentation.ts";
import { useComposer } from "./composer-state.ts";
import type { AttachedSnippet } from "../../../shared/session/attachments.ts";
import { ToolCatalog } from "../../../shared/session/tool-catalog.ts";
import { t } from "../../../shared/i18n.ts";
import { rowID, TranscriptLayout, type TranscriptRow } from "../../../shared/session/transcript-layout.ts";
import { ChatLayout, ChatLayoutScrollButton, EmptyState, Text } from "../designsystem/ui/index.ts";
import { Button, IconButton, TextField } from "../designsystem/index.ts";
import { usePaneFocused } from "../ui/pane.ts";
import { SessionMascot } from "./mascot.tsx";
import { ImageSessionContext } from "./session-image.tsx";
import { followsBottom, recallScroll, rememberScroll, restoredTop } from "./transcript-scroll.ts";
import { conversationModel } from "./use-session.ts";
import { estimatedRowHeight, RowView, type Row } from "./transcript-rows.tsx";

const COLUMN_PADDING = 24;
const ENTER_WINDOW = 600;
const GLIDE = { fromViewport: 0.25, ms: 300 } as const;
const glideEase = (t: number): number => 1 - (1 - t) ** 3;

const SCROLL_BUTTON_AFTER = 160;

const reducedMotion = (): boolean => window.matchMedia("(prefers-reduced-motion: reduce)").matches;

const LIVE_FRAMES = 6;


function keyOf(row: Row): string {
  return row.kind === "working" ? "working" : rowID(row);
}

export interface TranscriptProps {
  head: SessionHead;
  items: readonly ConversationItem[];
  loaded: boolean;
  place?: string;
  onQuote?: (snippet: AttachedSnippet) => void;
  onRewind?: (item: ConversationItem) => void;
  onEdit?: (item: ConversationItem) => void;
  onFork?: (item: ConversationItem) => void;
  active: boolean;
  findable?: boolean;
  imageSessionID?: string;
  scrollKey?: string;
  dock?: ReactNode;
  ended?: boolean;
}

export function Transcript(props: TranscriptProps) {
  const { head, items, active } = props;
  const [, composerSnapshot] = useComposer(props.imageSessionID ?? "");
  const [toggledTools, setToggledTools] = useState<ReadonlySet<string>>(new Set());
  const [expandedGroups, setExpandedGroups] = useState<ReadonlySet<string>>(new Set());

  const working = head.phase.kind === "working";
  const progress = useMemo(() => (working ? turnProgress(items, head.status.turnStartedAt) : undefined), [working, items, head.status.turnStartedAt]);
  const rows = useMemo<Row[]>(() => {
    const shown = displayItems(conversationModel(head, items));
    const laid: Row[] = TranscriptLayout.rows(shown, expandedGroups, working);
    if (working) laid.push({ kind: "working" });
    return laid;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [items, expandedGroups, working]);

  const toggleTool = useCallback((id: string) => setToggledTools((set) => flipped(set, id)), []);
  const toggleGroup = useCallback((id: string) => setExpandedGroups((set) => flipped(set, id)), []);

  const [find, setFind] = useState<{ query: string; humanOnly: boolean; cursor: number } | null>(null);
  const hits = useMemo(
    () => (find === null ? [] : TranscriptLayout.findRows(rows.filter((row): row is TranscriptRow => row.kind !== "working"), find.query, find.humanOnly)),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [rows, find?.query, find?.humanOnly],
  );
  const hitRow = find === null || hits.length === 0 ? undefined : hits[Math.min(find.cursor, hits.length - 1)];
  const findable = props.findable === true;
  const paneFocused = usePaneFocused();
  useEffect(() => {
    if (!active || !findable || !paneFocused) return;
    const onKey = (event: KeyboardEvent): void => {
      if (event.key.toLowerCase() !== "f" || !event.metaKey || event.shiftKey || event.altKey || event.ctrlKey) return;
      event.preventDefault();
      setFind((current) => current ?? { query: "", humanOnly: false, cursor: 0 });
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [active, findable, paneFocused]);

  const { scrollKey } = props;
  const [opening] = useState(() => {
    const left = scrollKey === undefined ? undefined : recallScroll(scrollKey);
    if (left === undefined) return { pinned: true, top: 0, measured: [] };
    const top = left.pinned ? 0 : restoredTop(left, rows.length, (index) => keyOf(rows[index]!), (index) => estimatedRowHeight(rows[index]!), COLUMN_PADDING);
    return { pinned: left.pinned, top, measured: left.measured };
  });
  const scroller = useRef<HTMLDivElement>(null);
  const dockBox = useRef<HTMLDivElement>(null);
  const pinned = useRef(opening.pinned);
  const docked = props.dock !== undefined;
  const [away, setAway] = useState(!opening.pinned);
  const [unread, setUnread] = useState(false);
  const gliding = useRef<number | null>(null);
  useEffect(() => () => { if (gliding.current !== null) cancelAnimationFrame(gliding.current); }, []);
  const glide = useCallback((element: HTMLElement) => {
    if (reducedMotion()) {
      element.scrollTop = element.scrollHeight;
      return;
    }
    const from = element.scrollTop;
    const start = performance.now();
    const step = (time: number): void => {
      if (!pinned.current) {
        gliding.current = null;
        return;
      }
      const progress = Math.min(1, (time - start) / GLIDE.ms);
      const bottom = element.scrollHeight - element.clientHeight;
      element.scrollTop = from + (bottom - from) * glideEase(progress);
      gliding.current = progress < 1 ? requestAnimationFrame(step) : null;
    };
    if (gliding.current !== null) cancelAnimationFrame(gliding.current);
    gliding.current = requestAnimationFrame(step);
  }, []);
  const toBottom = useCallback(() => {
    const element = scroller.current;
    if (!element) return;
    pinned.current = true;
    setAway(false);
    setUnread(false);
    glide(element);
  }, [glide]);
  const liveFrames = useMemo(() => {
    const indexes: number[] = [];
    for (let index = rows.length - 1; index >= 0 && indexes.length < LIVE_FRAMES; index -= 1) {
      const row = rows[index]!;
      if (row.kind === "item" && row.item.content.kind === "tool" && ToolCatalog.display(row.item.content.call).body === "generatedUI") {
        indexes.push(index);
      }
    }
    return indexes;
  }, [rows]);
  const rangeExtractor = useCallback((range: Range): number[] => {
    const base = defaultRangeExtractor(range);
    if (liveFrames.length === 0) return base;
    return [...new Set([...base, ...liveFrames])].sort((a, b) => a - b);
  }, [liveFrames]);
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scroller.current,
    estimateSize: (index) => estimatedRowHeight(rows[index]!),
    getItemKey: (index) => keyOf(rows[index]!),
    overscan: 6,
    scrollMargin: COLUMN_PADDING,
    rangeExtractor,
    initialOffset: opening.top,
    initialMeasurementsCache: opening.measured,
  });
  const total = virtualizer.getTotalSize();

  useEffect(() => {
    const element = scroller.current;
    if (!element) return;
    let top = element.scrollTop;
    const onScroll = () => {
      if (gliding.current !== null) {
        top = element.scrollTop;
        return;
      }
      pinned.current = followsBottom(pinned.current, top, { top: element.scrollTop, height: element.scrollHeight, viewport: element.clientHeight });
      top = element.scrollTop;
      const far = element.scrollHeight - element.scrollTop - element.clientHeight > SCROLL_BUTTON_AFTER;
      setAway(!pinned.current && far);
      if (pinned.current) setUnread(false);
    };
    element.addEventListener("scroll", onScroll, { passive: true });
    const stopGlide = (event: Event) => {
      if (gliding.current === null) return;
      if (event instanceof WheelEvent && event.deltaY >= 0) return;
      if (event.target instanceof Element && event.target.closest("[data-chat-scroll-button]") !== null) return;
      cancelAnimationFrame(gliding.current);
      gliding.current = null;
      if (event instanceof WheelEvent) pinned.current = false;
    };
    element.addEventListener("wheel", stopGlide, { passive: true });
    element.addEventListener("pointerdown", stopGlide);
    const viewport = new ResizeObserver(() => {
      if (!pinned.current || gliding.current !== null) return;
      element.scrollTop = element.scrollHeight;
    });
    viewport.observe(element);
    const dock = dockBox.current;
    let dockHeight = dock?.offsetHeight ?? 0;
    const dockWatch = new ResizeObserver(() => {
      const height = dock?.offsetHeight ?? 0;
      const delta = height - dockHeight;
      dockHeight = height;
      if (delta === 0 || !pinned.current || gliding.current !== null) return;
      element.scrollTop = element.scrollHeight;
    });
    if (dock) dockWatch.observe(dock);
    return () => {
      element.removeEventListener("scroll", onScroll);
      element.removeEventListener("wheel", stopGlide);
      element.removeEventListener("pointerdown", stopGlide);
      viewport.disconnect();
      dockWatch.disconnect();
    };
  }, []);

  useLayoutEffect(() => {
    if (scrollKey === undefined) return;
    return () => {
      const element = scroller.current;
      if (!element) return;
      const top = element.scrollTop;
      const first = virtualizer.getVirtualItemForOffset(top);
      rememberScroll(scrollKey, {
        pinned: pinned.current, top, measured: virtualizer.takeSnapshot(),
        ...(first === undefined ? {} : { anchor: { key: String(first.key), offset: top - first.start } }),
      });
    };
  }, [scrollKey, virtualizer]);

  const settledOn = useRef<{ active: boolean; loaded: boolean; count: number } | null>(null);
  useLayoutEffect(() => {
    const element = scroller.current;
    const last = settledOn.current;
    const arrived = last !== null && last.active === active && last.loaded === props.loaded && rows.length > last.count;
    settledOn.current = { active, loaded: props.loaded, count: rows.length };
    if (!pinned.current && arrived) setUnread(true);
    if (!pinned.current || !element || gliding.current !== null) return;
    const gap = element.scrollHeight - element.clientHeight - element.scrollTop;
    if (!arrived || !active || gap <= element.clientHeight * GLIDE.fromViewport || reducedMotion()) {
      element.scrollTop = element.scrollHeight;
      return;
    }
    glide(element);
  }, [total, rows.length, active, props.loaded, glide]);

  useEffect(() => {
    if (hitRow === undefined) return;
    pinned.current = false;
    virtualizer.scrollToIndex(hitRow, { align: "center" });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [hitRow, find?.cursor]);

  const firstSeen = useRef<Map<string, number> | null>(null);
  if (props.loaded && firstSeen.current === null) {
    firstSeen.current = new Map(rows.map((row) => [keyOf(row), 0]));
  }
  const now = Date.now();
  const entering = (key: string): boolean => {
    const seen = firstSeen.current;
    if (seen === null) return false;
    let at = seen.get(key);
    if (at === undefined) seen.set(key, (at = now));
    return now - at < ENTER_WINDOW;
  };
  const enterMotion = (index: number, key: string): "user" | "reply" | undefined => {
    if (!entering(key)) return undefined;
    const row = rows[index]!;
    if (row.kind === "item" && row.item.content.kind === "user") return "user";
    const before = rows[index - 1];
    return working && row.kind !== "working" && before?.kind === "item" && before.item.content.kind === "user" ? "reply" : undefined;
  };

  const empty = rows.length === 0 && props.loaded;
  const findBar = find !== null && (
    <FindBar
      find={find} count={hits.length}
      onChange={(next) => setFind(next)} onClose={() => setFind(null)}
    />
  );
  const list = (
    <div className="readable" style={{ paddingTop: COLUMN_PADDING, paddingBottom: docked ? 0 : COLUMN_PADDING }} hidden={rows.length === 0}>
      <div style={{ height: total, position: "relative", width: "100%" }}>
        {virtualizer.getVirtualItems().map((virtual) => {
          const row = rows[virtual.index]!;
          const key = keyOf(row);
          return (
            <div
              key={virtual.key}
              data-index={virtual.index}
              ref={virtualizer.measureElement}
              className="ss-row" data-enter={enterMotion(virtual.index, key)}
              data-hit={virtual.index === hitRow ? true : undefined}
              style={{ transform: `translateY(${virtual.start - COLUMN_PADDING}px)` }}
            >
              <RowView
                row={row} startedAt={head.status.turnStartedAt} active={active} turnActive={working}
                {...(row.kind === "working" ? { progress } : {})}
                expandAll={props.imageSessionID !== undefined && composerSnapshot.expandAll}
                toggledTools={toggledTools} expandedGroups={expandedGroups}
                onToggleTool={toggleTool} onToggleGroup={toggleGroup}
                onQuote={props.onQuote} onRewind={props.onRewind} onFork={props.onFork} onEdit={props.onEdit} cwd={head.status.cwd}
              />
            </div>
          );
        })}
      </div>
    </div>
  );
  const scrollButton = <ChatLayoutScrollButton isVisible={away} {...(unread ? { label: t("New messages") } : {})} onClick={toBottom} />;

  if (props.dock !== undefined) {
    return (
      <ImageSessionContext.Provider value={props.imageSessionID}>
        <ChatLayout
          ref={scroller} density="compact" className="scroll ss-transcript" data-landing={empty ? "" : undefined}
          scrollButton={scrollButton}
          emptyState={<Landing place={props.place} ended={props.ended === true} active={props.active} />}
          composer={<div ref={dockBox} className="ss-dock-column">{props.dock}</div>}
        >
          {empty ? null : <>{findBar}{list}</>}
        </ChatLayout>
      </ImageSessionContext.Provider>
    );
  }
  return (
    <ImageSessionContext.Provider value={props.imageSessionID}>
    <div ref={scroller} className="scroll ss-transcript">
      {findBar}
      {empty && (
        <EmptyState
          className="ss-empty-hint" icon={<Sparkles size={24} />} title={t("How can I help?")}
          {...(props.place !== undefined ? { description: props.place } : {})}
        />
      )}
      {list}
      <div className="ss-scroll-float">{scrollButton}</div>
    </div>
    </ImageSessionContext.Provider>
  );
}

function Landing(props: { place?: string | undefined; ended: boolean; active: boolean }) {
  return (
    <div className="ss-landing">
      <SessionMascot active={props.active} />
      <div className="ss-landing-where">
        <Text type="large" as="h2" maxLines={1}>{props.place ?? t("New session")}</Text>
      </div>
      <Text type="display-2" as="h1">{props.ended ? t("No conversation.") : t("How can I help?")}</Text>
    </div>
  );
}

function flipped(set: ReadonlySet<string>, id: string): ReadonlySet<string> {
  const next = new Set(set);
  if (!next.delete(id)) next.add(id);
  return next;
}
function FindBar(props: {
  find: { query: string; humanOnly: boolean; cursor: number };
  count: number;
  onChange: (next: { query: string; humanOnly: boolean; cursor: number }) => void;
  onClose: () => void;
}) {
  const { find, count } = props;
  const step = (by: number): void => {
    if (count === 0) return;
    props.onChange({ ...find, cursor: (Math.min(find.cursor, count - 1) + by + count) % count });
  };
  const position = count === 0 ? "0" : `${Math.min(find.cursor, count - 1) + 1} / ${count}`;
  return (
    <div className="ss-find-anchor">
      <div className="ss-find" role="search">
        <div className="ss-find-field">
          <TextField
            size="sm" autoFocus value={find.query} placeholder={t("Find in conversation")}
            onChange={(query) => props.onChange({ ...find, query, cursor: 0 })}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing) return;
              if (event.key === "Enter") { event.preventDefault(); step(event.shiftKey ? -1 : 1); }
              if (event.key === "Escape") { event.preventDefault(); props.onClose(); }
            }}
          />
        </div>
        <Text type="supporting" color="secondary" hasTabularNumbers className="ss-find-count">{position}</Text>
        <Button variant="ghost" size="sm" aria-pressed={find.humanOnly} onClick={() => props.onChange({ ...find, humanOnly: !find.humanOnly, cursor: 0 })}>{t("My messages only")}</Button>
        <IconButton label={t("Previous")} disabled={count === 0} onClick={() => step(-1)}><ChevronUp size={16} /></IconButton>
        <IconButton label={t("Next")} disabled={count === 0} onClick={() => step(1)}><ChevronDown size={16} /></IconButton>
        <IconButton label={t("Close")} onClick={props.onClose}><X size={16} /></IconButton>
      </div>
    </div>
  );
}
