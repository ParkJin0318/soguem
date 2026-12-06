import { ArrowDown, ArrowDownToLine, ChevronRight, PanelLeftClose, Search, Settings as SettingsIcon, SquarePen, Terminal, X } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode, type TouchEvent } from "react";
import { useCore, useTopic } from "../../../core/data/hooks.ts";
import { useSessionIntent } from "../../../core/session/use-session.ts";
import {
  SESSIONS_ATTENTION_TOPIC, SESSIONS_LIST_TOPIC, SESSIONS_LIVE_TOPIC, SESSIONS_REGISTRY_TOPIC,
  type ExternalSessionRow, type LiveSessionsState, type RegistryState, type SessionAttentionState, type SessionListRow, type SessionListState,
} from "../../../../shared/protocol/sessions.ts";
import { agentLabel } from "../../../../shared/session/agent-protocol.ts";
import type { SessionSearchHit } from "../../../../shared/session/history.ts";
import { t } from "../../../../shared/i18n.ts";
import { navigate, relativeTime, routeHref, useConnection, useNow, type ConnectionState } from "../hooks.ts";
import { storageKey } from "../storage.ts";
import { AppMark } from "./AppMark.tsx";
import { Icon } from "./icons.tsx";
import { Sheet, useSheetClose } from "./Sheet.tsx";
import { toastError } from "./Toast.tsx";

const GROUP_PREVIEW = 6;
const COLLAPSED_KEY = storageKey("collapsedGroups");

const CONNECTION_TEXT: Record<ConnectionState, string> = {
  connecting: t("Connecting to the Mac"), connected: t("Connected to the Mac"),
  reconnecting: t("Reconnecting"), unreachable: t("Can't reach the Mac"),
};

function rowSessionID(row: SessionListRow): string | undefined {
  switch (row.target.kind) {
    case "live": return row.target.id;
    case "past": return row.target.hit.sessionID;
    case "registry": return undefined;
  }
}

function readCollapsed(): Set<string> {
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(COLLAPSED_KEY) ?? "[]");
    return new Set(Array.isArray(parsed) ? parsed.filter((value): value is string => typeof value === "string") : []);
  } catch {
    return new Set();
  }
}

function useCollapsedGroups(): [ReadonlySet<string>, (key: string) => void] {
  const [collapsed, setCollapsed] = useState(readCollapsed);
  const toggle = (key: string) => setCollapsed((current) => {
    const next = new Set(current);
    if (next.has(key)) next.delete(key);
    else next.add(key);
    try {
      localStorage.setItem(COLLAPSED_KEY, JSON.stringify([...next].slice(-200)));
    } catch {
    }
    return next;
  });
  return [collapsed, toggle];
}

interface ShownGroup {
  key: string;
  title: string;
  tone?: "warning";
  rows: SessionListRow[];
}

export function Sidebar({ selectedId, current, onHide }: {
  selectedId?: string | undefined;
  current?: "new" | "settings" | undefined;
  onHide?: (() => void) | undefined;
}) {
  const client = useCore();
  const intent = useSessionIntent();
  const list = useTopic<SessionListState>(SESSIONS_LIST_TOPIC);
  const live = useTopic<LiveSessionsState>(SESSIONS_LIVE_TOPIC);
  const registry = useTopic<RegistryState>(SESSIONS_REGISTRY_TOPIC);
  const attention = useTopic<SessionAttentionState>(SESSIONS_ATTENTION_TOPIC);
  const connection = useConnection();
  const [query, setQuery] = useState("");
  const [searchOpen, setSearchOpen] = useState(false);
  const [showArchived, setShowArchived] = useState(false);
  const [more, setMore] = useState<Set<string>>(new Set());
  const [external, setExternal] = useState<ExternalSessionRow | undefined>(undefined);
  const [collapsed, toggleCollapsed] = useCollapsedGroups();
  const now = useNow();
  const search = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (searchOpen) search.current?.focus();
  }, [searchOpen]);

  useEffect(() => {
    if (connection !== "connected") return;
    void intent("sessions.registry.watch", { viewer: "phone", on: true }).catch(() => undefined);
    return () => void intent("sessions.registry.watch", { viewer: "phone", on: false }).catch(() => undefined);
  }, [intent, connection]);

  const unseen = useMemo(() => new Set(attention?.unseen ?? []), [attention]);
  const needle = query.trim().toLowerCase();
  const loaded = list !== undefined;

  const { groups, elsewhere, total } = useMemo(() => {
    const matches = (title: string, meta: string | undefined) => needle === "" || title.toLowerCase().includes(needle) || (meta ?? "").toLowerCase().includes(needle);
    const pinned = list?.pinned ?? [];
    const recent = list?.groups ?? [];
    const all = [...pinned, ...recent.flatMap((group) => group.rows)];
    const waiting = all.filter((row) => row.indicator === "needsInput" && matches(row.title, row.meta));
    const waitingKeys = new Set(waiting.map((row) => row.key));
    const rest = (rows: readonly SessionListRow[]) => rows.filter((row) => !waitingKeys.has(row.key) && matches(row.title, row.meta));
    const shown: ShownGroup[] = [
      ...(waiting.length > 0 ? [{ key: "waiting", title: t("Waiting for you"), tone: "warning" as const, rows: waiting }] : []),
      ...(pinned.length > 0 ? [{ key: "pinned", title: t("Pinned"), rows: rest(pinned) }] : []),
      ...recent.map((group) => ({ key: group.key, title: group.title === "" ? t("Recent") : group.title, rows: rest(group.rows) })),
    ].filter((group) => group.rows.length > 0);
    return {
      groups: shown,
      elsewhere: (registry?.rows ?? []).filter((row) => matches(row.displayName, row.directoryLabel)),
      total: all.length + (registry?.rows.length ?? 0),
    };
  }, [list, registry, needle]);

  const archived = useMemo(
    () => (live?.archived ?? []).filter((hit) => needle === "" || hit.title.toLowerCase().includes(needle) || hit.directoryLabel.toLowerCase().includes(needle)),
    [live, needle],
  );
  const openCount = live?.sessions.filter((session) => session.isRunning).length ?? 0;

  const pull = usePullToRefresh(() => new Promise<void>((resolve) => {
    client.dropConnection();
    const started = Date.now();
    const timer = setInterval(() => {
      if (client.status === "open" || Date.now() - started > 6_000) {
        clearInterval(timer);
        resolve();
      }
    }, 150);
  }));

  const searching = needle !== "";
  const nothingFound = loaded && total > 0 && searching && groups.length + elsewhere.length + (showArchived ? archived.length : 0) === 0;
  const closeSearch = () => {
    setQuery("");
    setSearchOpen(false);
  };
  const isCollapsed = (key: string) => !searching && collapsed.has(key);
  const moreRow = (key: string, hidden: number) => hidden > 0 ? (
    <button type="button" className="side-row more" onClick={() => setMore((current) => new Set(current).add(key))}>
      <span className="side-row-line"><span className="side-row-title">{t("Show {hidden} more", { hidden })}</span></span>
    </button>
  ) : null;
  const preview = <T,>(key: string, rows: readonly T[]): readonly T[] => (searching || more.has(key) ? rows : rows.slice(0, GROUP_PREVIEW));

  return (
    <div className="side">
      <div className="side-top">
        <div className="side-brand">
          <AppMark alert={groups.some((group) => group.key === "waiting")} />
          <span className="side-brand-name">soguem</span>
        </div>
        <nav className="side-nav" aria-label={t("Navigation")}>
          <a className={`side-item ${current === "new" ? "selected" : ""}`} href={routeHref({ name: "new" })} aria-current={current === "new" ? "page" : undefined}>
            <Icon icon={SquarePen} /><span className="side-item-label">{t("New session")}</span><kbd className="side-item-key">⌥N</kbd>
          </a>
          <a className={`side-item ${current === "settings" ? "selected" : ""}`} href={routeHref({ name: "settings" })} aria-current={current === "settings" ? "page" : undefined}>
            <Icon icon={SettingsIcon} /><span className="side-item-label">{t("Settings")}</span>
          </a>
        </nav>
      </div>

      <div className="side-scroll" {...pull.handlers}>
        <div className="pull" style={{ height: pull.distance }} aria-hidden="true">
          {pull.refreshing ? <span className="spinner" /> : <Icon icon={ArrowDown} className={pull.distance > 60 ? "armed" : ""} />}
        </div>
        <div className="side-head">
          <h2 className="side-head-title">{t("Sessions")}</h2>
          <button
            type="button" className="icon-btn xs" aria-label={searchOpen ? t("Close search") : t("Search sessions")} aria-expanded={searchOpen}
            onClick={() => (searchOpen ? closeSearch() : setSearchOpen(true))}
          ><Icon icon={searchOpen ? X : Search} /></button>
        </div>
        {searchOpen ? (
          <div className="side-search">
            <div className="search">
              <Icon icon={Search} />
              <input
                ref={search} type="search" placeholder={t("Title or subtitle")} value={query} enterKeyHint="search" aria-label={t("Search sessions")}
                onChange={(event) => setQuery(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key !== "Escape") return;
                  event.stopPropagation();
                  if (query !== "") setQuery("");
                  else closeSearch();
                }}
              />
              {query !== "" ? (
                <button type="button" className="icon-btn" aria-label={t("Clear search")} onClick={() => {
                  setQuery("");
                  search.current?.focus();
                }}><Icon icon={X} /></button>
              ) : null}
            </div>
          </div>
        ) : null}

        {!loaded ? <ListSkeleton /> : null}
        {loaded && total === 0 ? (
          <div className="side-empty">
            <p>
              {t("No sessions yet. Start a new session, or use soguem or Claude Code on the Mac, and they appear here.")}
            </p>
          </div>
        ) : null}
        {nothingFound ? (
          <div className="side-empty">
            <p>{t("No sessions match “{query}”. Search looks in titles and subtitles.", { query: query.trim() })}</p>
            <button type="button" className="btn btn-ghost small" onClick={() => setQuery("")}>{t("Clear search")}</button>
          </div>
        ) : null}

        {groups.map((group) => {
          const rows = preview(group.key, group.rows);
          const badge = group.rows.reduce((sum, row) => sum + row.badge, 0);
          const working = group.rows.some((row) => row.indicator === "working");
          return (
            <Group
              key={group.key} id={group.key} title={group.title} {...(group.tone !== undefined ? { tone: group.tone } : {})}
              collapsed={isCollapsed(group.key)} onToggle={() => toggleCollapsed(group.key)}
              summary={badge > 0 ? <span className="badge">{badge}</span> : working ? <span className="dot accent pulse" aria-label={t({ message: "Working", context: "pwa" })} /> : undefined}
            >
              {rows.map((row) => <SessionRow key={row.key} row={row} selected={rowSessionID(row) === selectedId} unseen={row.liveID !== undefined && unseen.has(row.liveID)} />)}
              {moreRow(group.key, group.rows.length - rows.length)}
            </Group>
          );
        })}

        {elsewhere.length > 0 ? (
          <Group id="elsewhere" title={t("Running elsewhere")} collapsed={isCollapsed("elsewhere")} onToggle={() => toggleCollapsed("elsewhere")}>
            {preview("elsewhere", elsewhere).map((row) => (
              <ExternalRow key={row.key} row={row} pending={registry?.pendingKey === row.key} now={now} onOpen={() => setExternal(row)} />
            ))}
            {moreRow("elsewhere", elsewhere.length - preview("elsewhere", elsewhere).length)}
          </Group>
        ) : null}

        {showArchived && archived.length > 0 ? (
          <Group id="archived" title={t({ message: "Archive", context: "pwa" })} collapsed={isCollapsed("archived")} onToggle={() => toggleCollapsed("archived")}>
            {preview("archived", archived).map((hit) => <ArchivedRow key={hit.sessionID} hit={hit} selected={hit.sessionID === selectedId} now={now} />)}
            {moreRow("archived", archived.length - preview("archived", archived).length)}
          </Group>
        ) : null}

        {(live?.archived?.length ?? 0) > 0 ? (
          <div className="side-foot-actions">
            <button type="button" className="btn btn-ghost small" onClick={() => setShowArchived(!showArchived)} aria-pressed={showArchived}>
              {showArchived
                ? t("Hide archived sessions")
                : t("Show {archivedCount, plural, one {# archived session} other {# archived sessions}}", { archivedCount: live?.archived?.length ?? 0 })}
            </button>
          </div>
        ) : null}
        {registry?.errorMessage !== undefined ? <p className="field-error" role="alert">{registry.errorMessage}</p> : null}
      </div>

      <div className="side-foot">
        {onHide !== undefined ? (
          <button type="button" className="icon-btn" onClick={onHide} aria-label={t("Hide sidebar")}><Icon icon={PanelLeftClose} /></button>
        ) : null}
        <p className="side-status">
          <span className={`dot ${connection === "connected" ? "success" : connection === "unreachable" ? "danger" : "warning pulse"}`} aria-hidden="true" />
          <span>{CONNECTION_TEXT[connection]}{loaded && openCount > 0 ? t(" · {openCount, plural, one {# open session} other {# open sessions}}", { openCount }) : ""}</span>
        </p>
      </div>

      {external !== undefined ? (
        <ExternalSheet
          row={registry?.rows.find((row) => row.key === external.key) ?? external} pending={registry?.pendingKey === external.key}
          onClose={() => setExternal(undefined)}
        />
      ) : null}
    </div>
  );
}

function Group({ id, title, tone, collapsed, onToggle, summary, children }: {
  id: string; title: string; tone?: "warning"; collapsed: boolean; onToggle: () => void; summary?: ReactNode; children: ReactNode;
}) {
  const headId = `group-${id}`;
  return (
    <section className="side-group" aria-labelledby={headId}>
      <div className="side-group-head">
        <button type="button" className={`side-group-toggle ${tone ?? ""}`} aria-expanded={!collapsed} onClick={onToggle}>
          <Icon icon={ChevronRight} className="side-group-chevron" />
          <span className="side-group-title" id={headId}>{title}</span>
        </button>
        {collapsed && summary !== undefined ? <span className="side-group-summary">{summary}</span> : null}
      </div>
      <div className="side-group-rows" hidden={collapsed}>{children}</div>
    </section>
  );
}

function RowIndicator({ row }: { row: SessionListRow }) {
  switch (row.indicator) {
    case "needsInput": return <span className="badge">{Math.max(1, row.badge)}</span>;
    case "working": return <span className="dot accent pulse" />;
    case "failed": return <span className="dot danger" />;
    case "ended": return null;
    case "none": return row.target.kind === "live" ? <span className="dot open" /> : null;
  }
}

function SessionRow({ row, selected, unseen }: { row: SessionListRow; selected: boolean; unseen: boolean }) {
  const id = rowSessionID(row);
  const strong = row.indicator === "needsInput" || unseen;
  const label = `${row.title}, ${row.statusLabel}${row.meta !== undefined ? `, ${row.meta}` : ""}${row.archived === true ? t(", archived") : ""}${unseen ? t(", unread reply") : ""}`;
  return (
    <a
      href={id === undefined ? undefined : routeHref({ name: "session", sessionId: id })}
      className={`side-row ${selected ? "selected" : ""} ${row.archived === true || row.target.kind === "past" ? "dim" : ""}`}
      aria-current={selected ? "page" : undefined} aria-label={label}
    >
      <span className="side-row-line" aria-hidden="true">
        <span className={`side-row-title ${strong ? "strong" : ""}`}>{row.title}</span>
        {row.meta !== undefined ? <span className="side-row-meta"><span className="side-row-meta-text">{row.meta}</span></span> : null}
      </span>
      <span className="side-row-end" aria-hidden="true"><RowIndicator row={row} /></span>
    </a>
  );
}

function ArchivedRow({ hit, selected, now }: { hit: SessionSearchHit; selected: boolean; now: number }) {
  const meta = [hit.directoryLabel, relativeTime(hit.modifiedAt, now)].filter((part) => part !== "").join(" · ");
  return (
    <a
      href={routeHref({ name: "session", sessionId: hit.sessionID })} className={`side-row dim ${selected ? "selected" : ""}`}
      aria-current={selected ? "page" : undefined} aria-label={t("{title}, archived, {meta}", { title: hit.title, meta })}
    >
      <span className="side-row-line" aria-hidden="true">
        <span className="side-row-title">{hit.title}</span>
        <span className="side-row-meta"><span className="side-row-meta-text">{meta}</span></span>
      </span>
    </a>
  );
}

function ExternalRow({ row, pending, now, onOpen }: { row: ExternalSessionRow; pending: boolean; now: number; onOpen: () => void }) {
  const meta = [row.directoryLabel, row.startedAt !== undefined ? relativeTime(row.startedAt, now) : ""].filter((part) => part !== "").join(" · ");
  const state = row.status === "busy" ? t("running") : t("idle");
  return (
    <button type="button" className="side-row" onClick={onOpen} aria-label={`${row.displayName}, ${agentLabel(row.agent)} ${state}, ${meta}`}>
      <span className="side-row-line" aria-hidden="true">
        <span className="side-row-title">{row.displayName}</span>
        <span className="side-row-meta"><span className="side-row-meta-text">{meta}</span></span>
      </span>
      <span className="side-row-end" aria-hidden="true">
        {pending ? <span className="spinner" /> : <span className={`dot ${row.status === "busy" ? "accent pulse" : "open"}`} />}
      </span>
    </button>
  );
}

function ExternalSheet({ row, pending, onClose }: { row: ExternalSessionRow; pending: boolean; onClose: () => void }) {
  const intent = useSessionIntent();
  const [confirm, setConfirm] = useState<"handoff" | "close" | undefined>(undefined);
  const handoff = () => {
    intent("sessions.registry.handoff", { key: row.key }, `sessions.registry.handoff:${row.key}`).then(
      ({ id }) => navigate({ name: "session", sessionId: id }),
      (error: unknown) => toastError(error, t("Couldn't take over the session. Make sure the Mac is awake and tap again.")),
    );
  };
  const stop = () => {
    void intent("sessions.registry.close", { key: row.key }, `sessions.registry.close:${row.key}`)
      .catch((error: unknown) => toastError(error, t("Couldn't end the session. Tap again.")));
  };
  const title = confirm === "handoff" ? t("Take over in the app?")
    : confirm === "close" ? t("End the original session?") : row.displayName;
  return (
    <Sheet title={title} onClose={onClose}>
      {confirm === undefined ? (
        <>
          <div className="menu-summary">
            <p className="menu-title">{t("{agent} session running elsewhere", { agent: agentLabel(row.agent) })}</p>
            <p className="menu-path"><bdi>{row.cwd === "" ? row.directoryLabel : row.cwd}</bdi></p>
          </div>
          <p className="sheet-note">
            {row.pid !== undefined
              ? t("It's running outside the app, for example in a terminal. Taking it over ends the original process and continues the conversation in this app.")
              : t("It's active outside the app. Taking it over continues the conversation in this app.")}
          </p>
          <ExternalActions
            row={row} pending={pending}
            onHandoff={() => (row.handoffConfirmation !== undefined ? setConfirm("handoff") : handoff())}
            onStop={() => (row.closeConfirmation !== undefined ? setConfirm("close") : stop())}
          />
        </>
      ) : (
        <ExternalConfirm
          text={(confirm === "handoff" ? row.handoffConfirmation : row.closeConfirmation) ?? ""} label={confirm === "handoff" ? t("Take over") : t("End")}
          danger={confirm === "close"} onConfirm={confirm === "handoff" ? handoff : stop} onCancel={() => setConfirm(undefined)}
        />
      )}
    </Sheet>
  );
}

function ExternalActions({ row, pending, onHandoff, onStop }: { row: ExternalSessionRow; pending: boolean; onHandoff: () => void; onStop: () => void }) {
  const close = useSheetClose();
  return (
    <div className="group">
      {row.canHandoff ? (
        <button type="button" className="group-row" aria-disabled={pending || undefined} onClick={() => {
          if (pending) return;
          onHandoff();
          if (row.handoffConfirmation === undefined) close();
        }}>
          <span className="row-tile">{pending ? <span className="spinner" /> : <Icon icon={ArrowDownToLine} />}</span>
          <span className="row-text"><span className="row-title">{t("Take over in the app")}</span><span className="row-sub">{t("Continue the conversation on this device")}</span></span>
        </button>
      ) : null}
      {row.canClose ? (
        <button type="button" className="group-row" aria-disabled={pending || undefined} onClick={() => {
          if (pending) return;
          onStop();
          if (row.closeConfirmation === undefined) close();
        }}>
          <span className="row-tile"><Icon icon={Terminal} /></span>
          <span className="row-text"><span className="row-title">{t("End original session")}</span><span className="row-sub">{t("Ends that process")}</span></span>
        </button>
      ) : null}
      {!row.canHandoff && !row.canClose ? <p className="sheet-note">{t("This session can't be taken over or ended.")}</p> : null}
    </div>
  );
}

function ExternalConfirm({ text, label, danger, onConfirm, onCancel }: { text: string; label: string; danger: boolean; onConfirm: () => void; onCancel: () => void }) {
  const close = useSheetClose();
  return (
    <>
      <div className="sheet-prose"><p>{text}</p></div>
      <div className="sheet-actions inline">
        <button type="button" className="btn btn-secondary" onClick={onCancel} data-autofocus="">{t("Cancel")}</button>
        <button type="button" className={`btn ${danger ? "btn-danger" : "btn-primary"}`} onClick={() => {
          onConfirm();
          close();
        }}>{label}</button>
      </div>
    </>
  );
}

function ListSkeleton() {
  return (
    <div className="side-group" role="status">
      <span className="sr-only">{t("Loading sessions from the Mac…")}</span>
      <div className="skeleton-head" aria-hidden="true" />
      {[0.72, 0.56, 0.64, 0.48].map((width) => (
        <div key={width} className="side-row skeleton" aria-hidden="true">
          <span className="skeleton-line" style={{ width: `${width * 100}%` }} />
        </div>
      ))}
    </div>
  );
}

function usePullToRefresh(refresh: () => Promise<void>) {
  const start = useRef<number | undefined>(undefined);
  const [distance, setDistance] = useState(0);
  const [refreshing, setRefreshing] = useState(false);
  const handlers = {
    onTouchStart(event: TouchEvent<HTMLDivElement>) {
      start.current = event.currentTarget.scrollTop <= 0 ? event.touches[0]?.clientY : undefined;
    },
    onTouchMove(event: TouchEvent<HTMLDivElement>) {
      if (start.current === undefined || refreshing) return;
      const delta = (event.touches[0]?.clientY ?? 0) - start.current;
      setDistance(delta > 0 ? Math.min(90, delta * 0.5) : 0);
    },
    onTouchEnd() {
      const pulled = distance > 60;
      start.current = undefined;
      if (!pulled) {
        setDistance(0);
        return;
      }
      setRefreshing(true);
      setDistance(48);
      refresh().finally(() => {
        setRefreshing(false);
        setDistance(0);
      });
    },
  };
  return { handlers, distance, refreshing };
}
