import { useEffect, type ReactNode } from "react";
import {
  Archive, ArchiveRestore, ArrowDownToLine, Ellipsis, FolderGit2, FolderOpen, GitFork, MailWarning, Pencil, Pin, PinOff, Plus, Search, SquarePen, X,
} from "lucide-react";
import { Kbd, SideNavItem, Text } from "../../core/designsystem/ui/index.ts";
import {
  SESSIONS_ATTENTION_TOPIC, SESSIONS_LIST_TOPIC, type SessionAttentionState, type SessionListGroup, type SessionListRow, type SessionListState,
} from "../../../shared/protocol/sessions.ts";
import type { SessionRowAction } from "../../../shared/session/session-list.ts";
import { t } from "../../../shared/i18n.ts";
import { IconButton, InlineError, Menu, RiseScope, useFresh, type MenuItem } from "../../core/designsystem/index.ts";
import { useTopic } from "../../core/data/hooks.ts";
import { useSessionIntent } from "../../core/session/use-session.ts";
import { selects, targetSelection } from "./session-actions.ts";
import { SessionGroupView, SessionListFilter, SessionRowView, useCollapsedGroups } from "./session-list.tsx";
import { useSessions } from "./sessions-context.tsx";
import "./sessions-tab.css";

const ROW_ACTIONS: Record<SessionRowAction, { label: string; icon: ReactNode; divider?: boolean; danger?: boolean }> = {
  handoff: { label: t("Bring into app"), icon: <ArrowDownToLine size={13} /> },
  rename: { label: t("Rename"), icon: <Pencil size={13} /> },
  pin: { label: t("Pin"), icon: <Pin size={13} /> },
  unpin: { label: t("Unpin"), icon: <PinOff size={13} /> },
  markUnread: { label: t("Mark as unread"), icon: <MailWarning size={13} /> },
  fork: { label: t({ message: "Fork into a new session", context: "sessions" }), icon: <GitFork size={13} /> },
  reveal: { label: t("Show in Finder"), icon: <FolderOpen size={13} />, divider: true },
  archive: { label: t("Archive"), icon: <Archive size={13} />, divider: true },
  unarchive: { label: t("Unarchive"), icon: <ArchiveRestore size={13} />, divider: true },
  close: { label: t("Close"), icon: <X size={13} /> },
};

export function SessionSidebarActions(props: { current: boolean }) {
  const { actions } = useSessions();
  const selection = props.current ? actions.selection : undefined;
  return <SideNavItem label={t("New session")} icon={SquarePen} isSelected={selection === null} onClick={() => actions.show(null)} endContent={<Kbd keys="⌘N" />} />;
}

export function SessionSidebar(props: {
  current: boolean;
}) {
  const { actions, openSearch, setListShown } = useSessions();
  const intent = useSessionIntent();
  useEffect(() => {
    setListShown(true);
    return () => setListShown(false);
  }, [setListShown]);
  const list = useTopic<SessionListState>(SESSIONS_LIST_TOPIC);
  const attention = useTopic<SessionAttentionState>(SESSIONS_ATTENTION_TOPIC);
  const { collapsed, toggle: toggleCollapsed, setAll: setCollapsedAll } = useCollapsedGroups();
  const { fail, start, worktree } = actions;
  const selection = props.current ? actions.selection : null;

  const shell = window.soguemShell;
  const rowMenu = (row: SessionListRow): MenuItem[] => row.actions
    .filter((action) => action !== "reveal" || (shell !== undefined && row.directory !== undefined))
    .map((action, index): MenuItem => {
      const shape = ROW_ACTIONS[action];
      return {
        label: <>{shape.icon}{shape.label}</>, onSelect: () => actions.runRowAction(row, action),
        ...(shape.divider === true && index > 0 ? { divider: true } : {}),
        ...(shape.danger === true ? { danger: true } : {}),
      };
    });

  const groups = list?.groups ?? [];
  const pinned = list?.pinned ?? [];
  const elsewhere = list?.elsewhere ?? [];
  const unseen = new Set(attention?.unseen ?? []);
  const groupKeys = groups.map((group) => group.key);
  const empty = pinned.length === 0 && elsewhere.length === 0 && groups.every((group) => group.rows.length === 0);
  const liveIDs = [...pinned, ...groups.flatMap((group) => group.rows), ...elsewhere].flatMap((row) => (row.liveID === undefined ? [] : [row.liveID]));
  const fresh = useFresh(liveIDs, list === undefined ? "" : JSON.stringify(list.view));

  const groupMenu = (group: SessionListGroup): MenuItem[] => [
    ...(group.directory !== undefined ? [{ label: <><Plus size={13} />{t("New session")}</>, onSelect: () => start(group.directory!, worktree) }] : []),
    { label: t("Collapse all"), onSelect: () => setCollapsedAll(groupKeys, true), divider: true },
    { label: t("Expand all"), onSelect: () => setCollapsedAll(groupKeys, false) },
    ...(group.archivable > 0 ? [{
      label: <><Archive size={13} />{t("Archive all ({archivable})", { archivable: group.archivable })}</>, divider: true,
      onSelect: () => actions.archiveGroup(group),
    }] : []),
  ];

  const renderRow = (row: SessionListRow) => (
    <SessionRowView
      key={row.key}
      title={row.title} {...(row.meta !== undefined ? { meta: row.meta } : {})} {...(row.worktree === true ? { worktree: true } : {})}
      indicator={row.indicator} statusLabel={row.statusLabel} badge={row.badge}
      emphasized={row.indicator === "needsInput" || (row.liveID !== undefined && unseen.has(row.liveID) && !selects(selection, row.target))}
      dim={row.archived === true} {...(row.parentKey !== undefined ? { nested: true } : {})} selected={selects(selection, row.target)} menu={rowMenu(row)}
      fresh={row.liveID !== undefined && fresh.has(row.liveID)}
      onSelect={() => actions.show(targetSelection(row.target))}
      {...(actions.renamingKey === row.key && row.target.kind === "live" ? {
        renaming: { onCancel: () => actions.finishRename(row), onCommit: (title: string) => actions.finishRename(row, title) },
      } : {})}
    />
  );

  const manageItems: MenuItem[] = [
    { label: <><FolderGit2 size={13} />{t("Manage worktrees")}</>, onSelect: () => actions.show({ kind: "worktrees" }) },
  ];

  return (
    <div className="ss-side">
      <div className="ss-side-head">
        <Text type="supporting" color="secondary" className="ss-side-title">{t("Sessions")}</Text>
        <span className="ss-side-tools">
          <IconButton size="xs" label={t("Search past sessions (⌘K)")} onClick={openSearch}><Search size={12} /></IconButton>
          {list !== undefined && (
            <SessionListFilter
              list={list}
              onChange={(view) => void intent("sessions.list.view", { view }).catch(fail)}
              onReset={() => void intent("sessions.list.view", { reset: true }).catch(fail)}
            />
          )}
          <Menu
            align="right" items={manageItems}
            trigger={(toggle) => <IconButton size="xs" label={t("Manage sessions")} onClick={toggle}><Ellipsis size={12} /></IconButton>}
          />
        </span>
      </div>
      {actions.error !== null && (
        <div className="ss-side-error"><InlineError message={actions.error} onDismiss={actions.clearError} /></div>
      )}
      <div className="ss-session-list" role="listbox" aria-label={t("Sessions")}>
        <RiseScope>
        {pinned.length > 0 && (
          <SessionGroupView
            group={{ key: "pinned", title: t({ message: "Pinned", context: "sessions" }), rows: pinned, archivable: 0 }} headless={false}
            collapsed={collapsed.has("pinned")} onToggle={() => toggleCollapsed("pinned")} menu={[]} renderRow={renderRow}
          />
        )}
        {list === undefined ? null : empty ? (
          <Text as="p" type="supporting" color="tertiary" className="ss-side-empty">
            {list.view.status === "archived"
              ? t("No archived sessions.")
              : t("No sessions. Start a new session.")}
          </Text>
        ) : (
          groups.map((group) => (
            <SessionGroupView
              key={group.key} group={group} headless={list?.view.groupBy === "none"}
              collapsed={collapsed.has(group.key)} onToggle={() => toggleCollapsed(group.key)} menu={groupMenu(group)}
              {...(group.directory !== undefined ? { onNew: () => start(group.directory!, worktree) } : {})}
              renderRow={renderRow}
            />
          ))
        )}
        {elsewhere.length > 0 && (
          <SessionGroupView
            group={{ key: "elsewhere", title: t("Running elsewhere"), rows: elsewhere, archivable: 0 }} headless={false}
            collapsed={collapsed.has("elsewhere")} onToggle={() => toggleCollapsed("elsewhere")} menu={[]} renderRow={renderRow}
          />
        )}
        </RiseScope>
      </div>
    </div>
  );
}
