import {
  lazy, Suspense, useCallback, useEffect, useMemo, useRef, useState, type CSSProperties, type MouseEvent, type ReactNode, type RefObject,
} from "react";
import { ArrowLeftRight, Search, X } from "lucide-react";
import { AppShell } from "../core/designsystem/ui/index.ts";
import { ContextMenu, type ContextMenuOption } from "../core/designsystem/ui/index.ts";
import { Kbd } from "../core/designsystem/ui/index.ts";
import { SideNav, SideNavItem, SideNavSection } from "../core/designsystem/ui/index.ts";
import { Banner, IconButton, TooltipHost, useResize } from "../core/designsystem/index.ts";
import { forceScheme } from "../core/designsystem/theme/theme.ts";
import { MeetingOverlays } from "../feature/meetings/overlays.tsx";
import { SessionSidebar, SessionSidebarActions, SessionsProvider } from "../feature/sessions/index.tsx";
import type { AppStateValue } from "../../shared/protocol/app.ts";
import { MODULE_IDS } from "../../shared/catalog.ts";
import { SESSION_SECTION } from "../../shared/sidebar.ts";
import { useConnectionStatus, useCore, useTopic } from "../core/data/hooks.ts";
import { useLayout, type LayoutGroup } from "./layout.ts";
import { useSystemNotifications } from "./notifications.ts";
import { isSectionID, sectionInfo, type SectionID } from "../core/ui/sections.ts";
import { onNavigate } from "../core/ui/nav.ts";
import { PaneFocusContext } from "../core/ui/pane.ts";
import { sectionView } from "./views.tsx";
import { SessionPanelsContext } from "../core/session/panels.tsx";
import { useSessionTextSizeSync } from "../core/session/text-size.ts";
import { sessionPanels } from "./session-panels.ts";
import { InAppLinksContext } from "../core/session/links.ts";
import { sessionLinks } from "./session-links.ts";
import { OnboardingView } from "./onboarding/index.tsx";
import { onboardingFixtureRequested } from "./onboarding/fixture-route.ts";
import { KnowledgePalette } from "./knowledge-palette.tsx";
import { KNOWLEDGE_TOPIC, type KnowledgeStateValue } from "../../shared/protocol/knowledge.ts";
import {
  PANE_KEY_STEP_PX, PANE_MIN_PX, PANE_RATIO, clampRatio, closePane, cycleFocus, focusPane, focusedSection, isSplit, loadPanes,
  normalizePanes, openSection, savePanes, startPanes, swapPanes, type PaneLayout,
} from "./panes.ts";
import { useStoredFlag } from "../core/ui/device-storage.ts";
import { t } from "../../shared/i18n.ts";
import "./app.css";
import "./panes.css";

export function App() {
  const app = useTopic<AppStateValue>("app");
  const client = useCore();
  useEffect(() => {
    if (ONBOARDING_FIXTURE) void import("./onboarding/dev-fixture.ts").then((fixture) => fixture.install(client));
    if (SEARCH_FIXTURE !== undefined) void import("./knowledge-fixture.ts").then((fixture) => fixture.install(client, SEARCH_FIXTURE));
    if (DEVICES_FIXTURE) void import("../feature/devices/dev-fixture.ts").then((fixture) => fixture.install(client));
    if (DESKTOP_FIXTURE) void import("../feature/desktop/dev-fixture.ts").then((fixture) => fixture.install(client));
    if (BROWSER_FIXTURE) void import("../feature/browser/dev-fixture.ts").then((fixture) => fixture.install(client));
  }, [client]);
  if (app?.onboarding === true) return <><OnboardingView app={app} /><TooltipHost /></>;
  return <Shell />;
}

function Shell() {
  const [stored, setPanes] = useState<PaneLayout>(initialPanes);
  const layout = useLayout();
  const panes = normalizePanes(stored, layout.shows, layout.home);
  const current = focusedSection(panes);
  const [visited, setVisited] = useState<Set<SectionID>>(() => new Set(panes.sections));
  const received = useTopic<AppStateValue>("app")?.modules;
  const modules = useMemo(() => received ?? MODULE_IDS.map((id) => ({ id, enabled: layout.enabled(id) })), [received, layout]);
  const panels = useMemo(() => sessionPanels(modules), [modules]);
  const links = useMemo(() => sessionLinks(modules), [modules]);
  const status = useConnectionStatus();
  useSystemNotifications();
  useSessionTextSizeSync();
  const [navCollapsed, toggleNav, setNavCollapsed] = useStoredFlag("soguem.navCollapsed");
  const knowledge = useTopic<KnowledgeStateValue>(KNOWLEDGE_TOPIC);
  const [searching, setSearching] = useState(SEARCH_FIXTURE !== undefined);
  const canSearch = knowledge?.available === true;
  const detail = useRef<HTMLDivElement>(null);
  const width = useWidth(detail);
  const split = isSplit(panes) && width >= PANE_MIN_PX * 2;
  const shown = split ? panes.sections : [current];

  const update = useCallback((change: (layout: PaneLayout) => PaneLayout) => {
    setPanes((previous) => change(normalizePanes(previous, layout.shows, layout.home)));
  }, [layout]);

  useEffect(() => savePanes(stored), [stored]);

  useEffect(() => onNavigate(({ section, beside }) => update((previous) => openSection(previous, section, beside))), [update]);

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.code === "Backslash" && event.metaKey && !event.shiftKey && !event.altKey && !event.ctrlKey) {
        event.preventDefault();
        toggleNav();
        return;
      }
      if (event.code === "KeyB" && event.metaKey && !event.shiftKey && !event.altKey && !event.ctrlKey && !event.defaultPrevented) {
        event.preventDefault();
        toggleNav();
        return;
      }
      if (event.code === "KeyS" && event.metaKey && !event.shiftKey && !event.altKey && !event.ctrlKey && !event.defaultPrevented && canSearch) {
        event.preventDefault();
        setSearching((value) => !value);
        return;
      }
      if (event.code === "Comma" && event.metaKey && !event.shiftKey && !event.altKey && !event.ctrlKey) {
        event.preventDefault();
        update((previous) => openSection(previous, "settings", false));
        return;
      }
      if (event.code === "KeyW" && event.metaKey && event.ctrlKey && !event.altKey && !event.shiftKey) {
        event.preventDefault();
        update((previous) => closePane(previous, previous.focus));
        return;
      }
      if ((event.code === "BracketRight" || event.code === "BracketLeft") && event.ctrlKey && !event.metaKey && !event.altKey) {
        event.preventDefault();
        update((previous) => cycleFocus(previous, event.code === "BracketRight" ? 1 : -1));
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [toggleNav, update, canSearch]);

  useEffect(() => {
    const onHash = () => {
      const id = sectionFromHash();
      if (id !== undefined) update((previous) => openSection(previous, id, false));
    };
    window.addEventListener("hashchange", onHash);
    return () => window.removeEventListener("hashchange", onHash);
  }, [update]);

  const sections = panes.sections.join(",");
  useEffect(() => {
    setVisited((previous) => (panes.sections.every((id) => previous.has(id)) ? previous : new Set([...previous, ...panes.sections])));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sections]);

  useEffect(() => {
    if (sectionFromHash() !== current) location.hash = `#/${current}`;
  }, [current]);

  const open = (id: SectionID, beside: boolean) => update((previous) => openSection(previous, id, beside));

  const menuItems = (id: SectionID): ContextMenuOption[] => {
    const at = panes.sections.indexOf(id);
    return [
      ...(at < 0 ? [{ label: t("Open beside (⌥-click)"), onClick: () => open(id, true) }] : []),
      ...(at >= 0 && isSplit(panes)
        ? [
          { label: t("Swap panes"), onClick: () => update(swapPanes) },
          { label: t("Remove from split (⌘⌃W)"), onClick: () => update((previous) => closePane(previous, previous.sections.indexOf(id))) },
        ]
        : []),
    ];
  };

  const row = (id: SectionID) => {
    const { title, icon } = sectionInfo(id);
    const at = panes.sections.indexOf(id);
    const placed = at < 0 ? undefined : at === panes.focus ? "focused" : split ? "open" : undefined;
    const items = menuItems(id);
    const item = (
      <SideNavItem
        key={id} label={title} icon={icon} isSelected={placed !== undefined} className={placed === "open" ? "nav-item-open" : undefined}
        onClick={(event: MouseEvent) => open(id, event.altKey)}
      />
    );
    return items.length === 0 ? item : <ContextMenu key={id} items={items} size="sm" label={t("{title} tab", { title })}>{item}</ContextMenu>;
  };

  const ratio = `${clampRatio(panes.ratio, Number.POSITIVE_INFINITY) * 100}%`;
  const sessionsOn = layout.shows("session");
  const sessionShown = shown.includes("session");
  const groupRows = (groups: LayoutGroup[], tail?: ReactNode) => groups.map((group, index): ReactNode => {
    const rows = <>{group.sections.map(row)}{index === groups.length - 1 && tail}</>;
    return group.title !== ""
      ? <SideNavSection key={group.id} title={group.title}>{rows}</SideNavSection>
      : <div key={group.id} className="nav-group" data-first={index === 0 ? "" : undefined}>{rows}</div>;
  });
  const tabGroups = layout.groups
    .map((group) => ({ ...group, sections: group.sections.filter((id) => id !== SESSION_SECTION) }))
    .filter((group) => group.sections.length > 0);
  const topGroups: LayoutGroup[] = tabGroups.length === 0 ? [{ id: "tabs", title: "", sections: [] }] : tabGroups;
  const header = (
    <div className="nav-head">
      <div className="nav-titlebar" />
    </div>
  );
  const top = sessionsOn || canSearch ? (
    <div className="nav-top">
      <SideNavSection title={t("Start")} isHeaderHidden>
        {sessionsOn && <SessionSidebarActions current={sessionShown} />}
        {canSearch && <SideNavItem label={t("Search")} icon={Search} onClick={() => setSearching(true)} endContent={<Kbd keys="⌘S" />} />}
      </SideNavSection>
      {sessionsOn && groupRows(topGroups, row("settings"))}
    </div>
  ) : undefined;
  const nav = (
    <SideNav
      className="nav" data-collapsed={navCollapsed ? "" : undefined} header={header} topContent={top}
      collapsible={{ isCollapsed: navCollapsed, onCollapsedChange: setNavCollapsed, hasButton: true, buttonLabel: navCollapsed ? t("Expand sidebar (⌘\\)") : t("Collapse sidebar (⌘\\)") }}
      resizable={{ autoSaveId: "soguem.sidebar", defaultWidth: 288, minWidth: 240, maxWidth: 420 }}
    >
      {sessionsOn ? (
        !navCollapsed && <SessionSidebar current={sessionShown} />
      ) : (
        <>
          {row("settings")}
          {groupRows(layout.groups)}
        </>
      )}
    </SideNav>
  );
  const shell = (
    <AppShell className="app" variant="elevated" mobileNav={false} sideNav={nav}>
      <KnowledgePalette open={searching && canSearch} onClose={() => setSearching(false)} state={knowledge} />
      <SessionPanelsContext.Provider value={panels}>
        <InAppLinksContext.Provider value={links}>
        <div className="detail" ref={detail} data-split={split ? "" : undefined} style={{ "--pane-ratio": ratio } as CSSProperties}>
          {KIT_FIXTURE && <div className="section" style={{ zIndex: 5, background: "var(--color-app)" }}><Suspense><KitGallery /></Suspense></div>}
          {[...visited].filter(layout.shows).map((id) => {
            const at = shown.indexOf(id);
            const visible = at >= 0;
            const focused = visible && (!split || at === panes.focus);
            const take = split && visible && !focused ? () => update((previous) => focusPane(previous, previous.sections.indexOf(id))) : undefined;
            const share = !split ? 1 : at === 0 ? clampRatio(panes.ratio, width) : 1 - clampRatio(panes.ratio, width);
            return (
              <div
                key={id} className="section" hidden={!visible} inert={!visible}
                data-pane={split && visible ? at : undefined} data-pane-focus={split && visible ? String(focused) : undefined}
                data-narrow={split && visible && width * share < NARROW_PANE_PX ? "" : undefined}
                onPointerDownCapture={take} onFocusCapture={take}
              >
                <PaneFocusContext.Provider value={focused}>{sectionView(id, visible)}</PaneFocusContext.Provider>
              </div>
            );
          })}
          {split && panes.sections.map((id, index) => (
            <PaneBar
              key={id} id={id} index={index} focused={index === panes.focus}
              onFocus={() => update((previous) => focusPane(previous, index))}
              onClose={() => update((previous) => closePane(previous, index))}
              onSwap={() => update(swapPanes)}
            />
          ))}
          {split && <PaneDivider detail={detail} ratio={panes.ratio} onRatio={(value) => update((previous) => ({ ...previous, ratio: value }))} />}
          {!window.soguemShell && <MeetingOverlays />}
          {status === "down" && <Banner role="yellow">{t("Reconnecting to the core")}</Banner>}
        </div>
        </InAppLinksContext.Provider>
      </SessionPanelsContext.Provider>
      <TooltipHost />
    </AppShell>
  );
  return sessionsOn ? <SessionsProvider listVisible={!navCollapsed || sessionShown}>{shell}</SessionsProvider> : shell;
}

function PaneBar(props: { id: SectionID; index: number; focused: boolean; onFocus: () => void; onClose: () => void; onSwap: () => void }) {
  const { title, icon: Icon } = sectionInfo(props.id);
  return (
    <div className="pane-bar" data-pane={props.index} data-focused={props.focused} onPointerDown={props.onFocus}>
      <Icon className="pane-bar-icon" size={16} aria-hidden="true" />
      <span className="pane-bar-title">{title}</span>
      <span className="pane-bar-actions">
        <IconButton size="xs" label={t("Swap panes")} onClick={props.onSwap}><ArrowLeftRight size={14} /></IconButton>
        <IconButton size="xs" label={t("Remove from split (⌘⌃W)")} onClick={props.onClose}><X size={14} /></IconButton>
      </span>
    </div>
  );
}

function PaneDivider(props: { detail: RefObject<HTMLElement | null>; ratio: number; onRatio: (ratio: number) => void }) {
  const { detail, ratio, onRatio } = props;
  const drag = useRef<{ pointer: number; ratio: number } | null>(null);
  const width = () => detail.current?.getBoundingClientRect().width ?? 0;
  const place = (value: number) => detail.current?.style.setProperty("--pane-ratio", `${value * 100}%`);
  const commit = (value: number) => onRatio(clampRatio(value, width()));
  const shown = clampRatio(ratio, width());
  return (
    <div
      className="pane-divider" role="separator" aria-orientation="vertical" tabIndex={0}
      aria-label={t("Pane divider. Drag or use the arrow keys to resize. Double-click to split evenly.")} aria-valuemin={PANE_RATIO.min * 100} aria-valuemax={PANE_RATIO.max * 100}
      aria-valuenow={Math.round(shown * 100)}
      onPointerDown={(event) => {
        event.preventDefault();
        event.currentTarget.setPointerCapture(event.pointerId);
        drag.current = { pointer: event.pointerId, ratio: shown };
      }}
      onPointerMove={(event) => {
        const box = detail.current?.getBoundingClientRect();
        if (drag.current?.pointer !== event.pointerId || box === undefined || box.width === 0) return;
        drag.current.ratio = clampRatio((event.clientX - box.left) / box.width, box.width);
        place(drag.current.ratio);
      }}
      onPointerUp={(event) => {
        if (drag.current?.pointer !== event.pointerId) return;
        const value = drag.current.ratio;
        drag.current = null;
        commit(value);
      }}
      onDoubleClick={() => commit(PANE_RATIO.initial)}
      onKeyDown={(event) => {
        const total = width();
        if (total === 0) return;
        const step = (event.shiftKey ? PANE_KEY_STEP_PX.large : PANE_KEY_STEP_PX.small) / total;
        const next = event.key === "ArrowLeft" ? shown - step : event.key === "ArrowRight" ? shown + step
          : event.key === "Home" ? 0 : event.key === "End" ? 1 : undefined;
        if (next === undefined) return;
        event.preventDefault();
        commit(next);
      }}
    />
  );
}

const NARROW_PANE_PX = 880;

function useWidth(target: RefObject<HTMLElement | null>): number {
  const [width, setWidth] = useState(Number.POSITIVE_INFINITY);
  useResize(target, (element) => setWidth(Math.floor(element.getBoundingClientRect().width / 32) * 32));
  return width;
}

function initialPanes(): PaneLayout {
  return startPanes(loadPanes(isSectionID), sectionFromHash(), "session");
}

const KitGallery = lazy(() => import("../core/designsystem/gallery.tsx").then((module) => ({ default: module.KitGallery })));

const KIT_FIXTURE = kitFixtureRequested();
const ONBOARDING_FIXTURE = onboardingFixtureRequested();
const SEARCH_FIXTURE = location.hash.startsWith("#/search/fixture") ? location.hash : undefined;
const DEVICES_FIXTURE = location.hash.startsWith("#/session/fixture/devices");
const DESKTOP_FIXTURE = location.hash.startsWith("#/session/fixture/desktop");
const BROWSER_FIXTURE = location.hash.startsWith("#/session/fixture/browser");

function kitFixtureRequested(): boolean {
  return fixtureRequested("#/kit/fixture");
}

function fixtureRequested(prefix: string): boolean {
  if (!location.hash.startsWith(prefix)) return false;
  const scheme = location.hash.split("/")[3];
  forceScheme(scheme);
  return true;
}

function sectionFromHash(): SectionID | undefined {
  const id = location.hash.replace(/^#\/?/, "").split("/")[0] ?? "";
  return isSectionID(id) ? id : undefined;
}
