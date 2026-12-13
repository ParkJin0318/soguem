import { useRef, useState, type MouseEvent, type ReactNode } from "react";
import { ChevronRight, CornerDownRight, Ellipsis, GitBranch, ListFilter, Plus } from "lucide-react";
import { Item, Text } from "../../core/designsystem/ui/index.ts";
import { cn } from "../../core/designsystem/cn.ts";
import type { SessionListGroup, SessionListRow, SessionListState } from "../../../shared/protocol/sessions.ts";
import { SESSION_LIST_MENU, type SessionListView } from "../../../shared/session/session-list.ts";
import { t } from "../../../shared/i18n.ts";
import {
  Badge, ContextMenu, IconButton, Menu, Spinner, StatusDot, type ContextMenuAt, type MenuItem,
} from "../../core/designsystem/index.ts";
import { useStoredSet } from "../../core/ui/device-storage.ts";

const COLLAPSED_KEY = "soguem.sessionGroupsCollapsed";

export function useCollapsedGroups(): { collapsed: ReadonlySet<string>; toggle: (key: string) => void; setAll: (keys: readonly string[], on: boolean) => void } {
  const { values, toggle, setAll } = useStoredSet(COLLAPSED_KEY);
  return { collapsed: values, toggle, setAll };
}

export function SessionListFilter(props: { list: SessionListState; onChange: (view: Partial<SessionListView>) => void; onReset: () => void }) {
  const { view } = props.list;
  const items: MenuItem[] = [
    ...SESSION_LIST_MENU.flatMap((group) => group.options.map((option, index): MenuItem => ({
      label: option.label, checked: view[group.key] === option.value,
      onSelect: () => props.onChange({ [group.key]: option.value }),
      ...(index === 0 ? { section: group.title } : {}),
    }))),
    ...(props.list.filtered ? [{ label: t({ message: "Reset to default", context: "sessions" }), onSelect: props.onReset, divider: true }] : []),
  ];
  return (
    <Menu
      align="right" items={items}
      trigger={(toggle) => (
        <IconButton size="xs" label={props.list.filtered ? t("Filter (on)") : t("Filter")} aria-pressed={props.list.filtered} onClick={toggle}>
          <ListFilter size={12} />
        </IconButton>
      )}
    />
  );
}

function useListMenu(items: readonly MenuItem[]) {
  const [at, setAt] = useState<ContextMenuAt | null>(null);
  const fromButton = at !== null && "button" in at;
  const openOnPress = useRef(false);
  return {
    open: fromButton,
    menu: <ContextMenu at={at} items={items} onClose={() => setAt(null)} />,
    onContextMenu: (event: MouseEvent) => {
      if (items.length === 0) return;
      event.preventDefault();
      setAt({ x: event.clientX, y: event.clientY });
    },
    onPress: () => { openOnPress.current = fromButton; },
    onToggle: (event: MouseEvent<HTMLButtonElement>) => {
      const closed = openOnPress.current;
      openOnPress.current = false;
      if (closed) return;
      const button = event.currentTarget.getBoundingClientRect();
      setAt((current) => (current !== null && "button" in current ? null : { button }));
    },
  };
}

export function SessionGroupHeader(props: {
  title: ReactNode; collapsed: boolean; onToggle: () => void; menu: MenuItem[]; onNew?: () => void; newLabel?: string;
  summary?: { badge: number; working: boolean };
}) {
  const menu = useListMenu(props.menu);
  return (
    <div className="ss-group-head" onContextMenu={menu.onContextMenu}>
      <button type="button" className="ss-group-toggle" aria-expanded={!props.collapsed} onClick={props.onToggle}>
        <ChevronRight size={12} className="ss-group-chevron" />
        <Text type="supporting" color="tertiary" maxLines={1}>{props.title}</Text>
      </button>
      {props.collapsed && props.summary !== undefined && (
        <span className="ss-group-summary">
          {props.summary.working && <StatusDot role="accent" pulse label={t("Working")} />}
          <Badge count={props.summary.badge} />
        </span>
      )}
      <span className="spacer" />
      <span className="ss-group-actions">
        {props.onNew !== undefined && (
          <IconButton size="xs" label={props.newLabel ?? t("New session")} onClick={props.onNew}><Plus size={12} /></IconButton>
        )}
        {props.menu.length > 0 && (
          <IconButton size="xs" label={t("Group menu")} data-open={menu.open} onMouseDown={menu.onPress} onClick={menu.onToggle}><Ellipsis size={12} /></IconButton>
        )}
      </span>
      {menu.menu}
    </div>
  );
}

export interface SessionRowViewProps {
  title: string;
  meta?: string;
  worktree?: boolean;
  indicator: SessionListRow["indicator"];
  statusLabel: string;
  badge: number;
  emphasized: boolean;
  dim: boolean;
  nested?: boolean;
  selected: boolean;
  pending?: boolean;
  fresh?: boolean;
  menu: MenuItem[];
  onSelect: () => void;
  renaming?: { onCommit: (title: string) => void; onCancel: () => void };
}

export function SessionRowView(props: SessionRowViewProps) {
  const menu = useListMenu(props.menu);
  const hasMeta = props.meta !== undefined || props.worktree === true;
  const meta = props.meta ?? "worktree";
  return (
    <>
      <Item
        as="div" role="option" tabIndex={-1} density="compact"
        className={cn("ss-session-row rounded-xl", props.dim && "ss-row-dim", props.nested === true && "ss-row-nested", props.fresh === true && "ui-flash")} isSelected={props.selected}
        title={hasMeta ? `${props.title} · ${meta}` : props.title}
        {...(props.renaming === undefined ? { onClick: props.onSelect } : {})} onContextMenu={menu.onContextMenu}
        label={props.renaming !== undefined
          ? <RenameField initial={props.title} {...props.renaming} />
          : (
            <span className="ss-session-line">
              {props.nested === true && <CornerDownRight size={12} className="ss-row-nested-mark" aria-label={t("Delegated task")} />}
              <span className={cn("ss-session-name", props.emphasized && "ss-session-strong")}>{props.title}</span>
              {hasMeta && (
                <span className="ss-session-meta">
                  <span className="ss-session-meta-text">
                    {props.worktree === true && <GitBranch size={12} />}
                    <span className="truncate">{meta}</span>
                  </span>
                </span>
              )}
            </span>
          )}
        endContent={(
          <span className="ss-row-end">
            <span className="ss-row-status" title={props.statusLabel}>
              {props.pending === true ? <Spinner size={11} /> : <RowIndicator indicator={props.indicator} badge={props.badge} emphasized={props.emphasized} label={props.statusLabel} />}
            </span>
            {props.menu.length > 0 && props.pending !== true && (
              <span className="ss-row-more" onClick={(event) => event.stopPropagation()}>
                <IconButton size="xs" label={t("Session menu")} data-open={menu.open} onMouseDown={menu.onPress} onClick={menu.onToggle}><Ellipsis size={12} /></IconButton>
              </span>
            )}
          </span>
        )}
      />
      {menu.menu}
    </>
  );
}

function RowIndicator(props: { indicator: SessionListRow["indicator"]; badge: number; emphasized: boolean; label: string }) {
  switch (props.indicator) {
    case "needsInput": return props.badge > 0 ? <Badge count={props.badge} /> : <StatusDot role="brand" label={props.label} />;
    case "working": return <StatusDot role="accent" pulse label={props.label} />;
    case "failed": return <StatusDot role="red" label={props.label} />;
    case "ended": return <StatusDot label={props.label} />;
    case "none": return props.emphasized ? <StatusDot role="accent" label={t("Unread reply")} /> : null;
  }
}

function RenameField(props: { initial: string; onCommit: (title: string) => void; onCancel: () => void }) {
  const [draft, setDraft] = useState(props.initial);
  return (
    <input
      className="ss-title-input ss-row-rename" autoFocus value={draft} spellCheck={false} placeholder={t("Session title")}
      onClick={(event) => event.stopPropagation()}
      onChange={(event) => setDraft(event.target.value)}
      onBlur={props.onCancel}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing) return;
        if (event.key === "Escape") props.onCancel();
        if (event.key === "Enter") props.onCommit(draft.trim());
      }}
    />
  );
}

export function SessionGroupRows(props: { open: boolean; children: ReactNode }) {
  return (
    <div className="ss-group-rows" hidden={!props.open}>{props.children}</div>
  );
}

export function SessionGroupView(props: {
  group: SessionListGroup; headless: boolean; collapsed: boolean; onToggle: () => void;
  menu: MenuItem[]; onNew?: () => void; renderRow: (row: SessionListRow) => ReactNode;
}) {
  const { group } = props;
  const summary = { badge: group.rows.reduce((sum, row) => sum + row.badge, 0), working: group.rows.some((row) => row.indicator === "working") };
  return (
    <div className="ss-group">
      {!props.headless && (
        <SessionGroupHeader
          title={group.title} collapsed={props.collapsed} onToggle={props.onToggle} menu={props.menu} summary={summary}
          {...(props.onNew !== undefined ? { onNew: props.onNew, newLabel: t("New session in {title}", { title: group.title }) } : {})}
        />
      )}
      <SessionGroupRows open={props.headless || !props.collapsed}>{group.rows.map((row) => props.renderRow(row))}</SessionGroupRows>
    </div>
  );
}
