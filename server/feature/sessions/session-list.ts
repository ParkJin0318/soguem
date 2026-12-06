import { basename } from "node:path";
import { ClaudeSessionSoguem } from "../../core/engine/terminal/claude-session-registry.ts";
import type { SessionListGroup, SessionListRow, SessionListState, SessionRowTarget } from "../../../shared/protocol/sessions.ts";
import {
  isDefaultSessionListView, type SessionListView, type SessionRowAction, type SessionRowIndicator,
} from "../../../shared/session/session-list.ts";
import { dateFormatter, t } from "../../../shared/i18n.ts";

const SESSION_LIST_STATES = ["needsInput", "review", "working", "done"] as const;
export type SessionListStateKind = (typeof SESSION_LIST_STATES)[number];

const stateTitles = (): Record<SessionListStateKind, string> => ({
  needsInput: t("Needs input"), review: t("Ready for review"), working: t("Working"), done: t("Done"),
});

export interface ListEntry {
  key: string;
  target: SessionRowTarget;
  sessionID?: string;
  title: string;
  folder?: string;
  branch?: string;
  worktree: boolean;
  state: SessionListStateKind;
  indicator: SessionRowIndicator;
  statusLabel: string;
  badge: number;
  liveID?: string;
  archived: boolean;
  pinnedAt?: number;
  createdAt: number;
  activeAt: number;
  actions: SessionRowAction[];
  directory?: string;
  parentKey?: string;
  agentLabel?: string;
}

const DAY_MS = 86_400_000;
const nameOrder = new Intl.Collator("ko", { numeric: true });

function startOfDay(epochMs: number): number {
  const day = new Date(epochMs);
  day.setHours(0, 0, 0, 0);
  return day.getTime();
}

function dateBucket(activeAt: number, now: number): { key: string; title: string; order: number } {
  const days = Math.round((startOfDay(now) - startOfDay(activeAt)) / DAY_MS);
  if (days <= 0) return { key: "date:today", title: t("Today"), order: 0 };
  if (days === 1) return { key: "date:yesterday", title: t("Yesterday"), order: 1 };
  if (days < 7) {
    const day = new Date(activeAt);
    return { key: `date:${days}`, title: dateFormatter({ weekday: "long" }).format(day), order: days };
  }
  return { key: "date:older", title: t("Earlier"), order: 7 };
}

function folderTitles(folders: Iterable<string>, home: string): Map<string, string> {
  const unique = [...new Set(folders)];
  const count = new Map<string, number>();
  for (const folder of unique) count.set(basename(folder), (count.get(basename(folder)) ?? 0) + 1);
  return new Map(unique.map((folder) => [
    folder, folder === home ? t("Home") : (count.get(basename(folder)) ?? 0) > 1 ? ClaudeSessionSoguem.directoryLabel(folder, home) : basename(folder),
  ]));
}

function compareEntries(view: SessionListView): (a: ListEntry, b: ListEntry) => number {
  switch (view.sortBy) {
    case "activity": return (a, b) => b.activeAt - a.activeAt || nameOrder.compare(a.title, b.title);
    case "created": return (a, b) => b.createdAt - a.createdAt || nameOrder.compare(a.title, b.title);
    case "name": return (a, b) => nameOrder.compare(a.title, b.title) || b.activeAt - a.activeAt;
  }
}

function passes(entry: ListEntry, view: SessionListView): boolean {
  switch (view.status) {
    case "active": return !entry.archived;
    case "archived": return entry.archived;
    case "all": return true;
  }
}

export function buildSessionList(input: {
  entries: readonly ListEntry[];
  view: SessionListView;
  home: string;
  now: number;
}): SessionListState {
  const { view, home, now } = input;
  const visible = input.entries.filter((entry) => passes(entry, view));
  const titles = folderTitles(visible.flatMap((entry) => (entry.folder !== undefined ? [entry.folder] : [])), home);
  const folderTitle = (entry: ListEntry): string | undefined => (entry.folder === undefined ? undefined : titles.get(entry.folder));

  const byKey = new Map(visible.map((entry) => [entry.key, entry]));
  const nests = (entry: ListEntry): boolean => {
    if (entry.parentKey === undefined || entry.pinnedAt !== undefined) return false;
    const parent = byKey.get(entry.parentKey);
    return parent !== undefined && parent.key !== entry.key && parent.parentKey === undefined;
  };
  const children = new Map<string, ListEntry[]>();
  for (const entry of visible) {
    if (!nests(entry)) continue;
    children.set(entry.parentKey!, [...(children.get(entry.parentKey!) ?? []), entry]);
  }
  for (const siblings of children.values()) siblings.sort((a, b) => a.createdAt - b.createdAt || nameOrder.compare(a.title, b.title));

  const row = (entry: ListEntry, withFolder: boolean, parentKey?: string): SessionListRow => {
    const meta = [
      ...(parentKey !== undefined && entry.agentLabel !== undefined ? [entry.agentLabel] : []),
      ...(entry.branch !== undefined ? [entry.branch] : entry.worktree ? ["worktree"] : []),
      ...(withFolder && folderTitle(entry) !== undefined ? [folderTitle(entry)!] : []),
    ].join(" · ");
    return {
      key: entry.key, target: entry.target, title: entry.title,
      ...(entry.sessionID !== undefined ? { sessionID: entry.sessionID } : {}),
      ...(meta !== "" ? { meta } : {}),
      ...(entry.branch !== undefined ? { branch: entry.branch } : {}),
      ...(entry.worktree ? { worktree: true } : {}),
      indicator: entry.indicator, statusLabel: entry.statusLabel, badge: entry.badge,
      ...(entry.liveID !== undefined ? { liveID: entry.liveID } : {}),
      ...(entry.archived ? { archived: true } : {}),
      actions: entry.actions,
      ...(entry.directory !== undefined ? { directory: entry.directory } : {}),
      ...(parentKey !== undefined ? { parentKey } : {}),
    };
  };
  const rows = (entry: ListEntry, withFolder: boolean): SessionListRow[] =>
    [row(entry, withFolder), ...(children.get(entry.key) ?? []).map((child) => row(child, withFolder, entry.key))];

  const pinned = visible.filter((entry) => entry.pinnedAt !== undefined).sort((a, b) => a.pinnedAt! - b.pinnedAt!);
  const recent = visible.filter((entry) => entry.pinnedAt === undefined && !nests(entry)).sort(compareEntries(view));

  interface Bucket { key: string; title: string; order: number; directory?: string; entries: ListEntry[] }
  const buckets = new Map<string, Bucket>();
  const into = (bucket: Omit<Bucket, "entries">, entry: ListEntry): void => {
    const known = buckets.get(bucket.key) ?? { ...bucket, entries: [] };
    known.entries.push(entry);
    buckets.set(bucket.key, known);
  };
  recent.forEach((entry, index) => {
    switch (view.groupBy) {
      case "folder":
        if (entry.folder === undefined) into({ key: "folder:", title: t("No folder"), order: Number.MAX_SAFE_INTEGER }, entry);
        else into({ key: `folder:${entry.folder}`, title: titles.get(entry.folder)!, order: buckets.get(`folder:${entry.folder}`)?.order ?? index, directory: entry.folder }, entry);
        return;
      case "date":
        into(dateBucket(entry.activeAt, now), entry);
        return;
      case "state":
        into({ key: `state:${entry.state}`, title: stateTitles()[entry.state], order: SESSION_LIST_STATES.indexOf(entry.state) }, entry);
        return;
      case "none":
        into({ key: "all", title: "", order: 0 }, entry);
        return;
    }
  });

  const byName = view.groupBy === "folder" && view.sortBy === "name";
  const groups: SessionListGroup[] = [...buckets.values()]
    .sort((a, b) => (byName && a.directory !== undefined && b.directory !== undefined ? nameOrder.compare(a.title, b.title) : a.order - b.order))
    .map((bucket) => ({
      key: bucket.key, title: bucket.title,
      ...(bucket.directory !== undefined ? { directory: bucket.directory } : {}),
      rows: bucket.entries.flatMap((entry) => rows(entry, view.groupBy !== "folder")),
      archivable: bucket.entries.flatMap((entry) => [entry, ...(children.get(entry.key) ?? [])]).filter((entry) => entry.actions.includes("archive")).length,
    }));

  return {
    view,
    filtered: !isDefaultSessionListView(view),
    pinned: pinned.flatMap((entry) => rows(entry, true)),
    groups,
  };
}
