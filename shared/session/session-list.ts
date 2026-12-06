import { t } from "../i18n.ts";

export const SESSION_GROUPINGS = ["folder", "date", "state", "none"] as const;
export type SessionGrouping = (typeof SESSION_GROUPINGS)[number];

export const SESSION_SORTS = ["activity", "created", "name"] as const;
export type SessionSort = (typeof SESSION_SORTS)[number];

export const SESSION_STATUS_FILTERS = ["active", "archived", "all"] as const;
export type SessionStatusFilter = (typeof SESSION_STATUS_FILTERS)[number];

export interface SessionListView {
  groupBy: SessionGrouping;
  sortBy: SessionSort;
  status: SessionStatusFilter;
}

export const DEFAULT_SESSION_LIST_VIEW: SessionListView = { groupBy: "folder", sortBy: "activity", status: "active" };

export const SESSION_LIST_MENU = [
  {
    key: "status", get title() { return t("Status"); },
    options: [
      { value: "active", get label() { return t("Active"); } },
      { value: "archived", get label() { return t("Archived"); } },
      { value: "all", get label() { return t("All"); } },
    ],
  },
  {
    key: "groupBy", get title() { return t("Group by"); },
    options: [
      { value: "folder", get label() { return t("Folder"); } },
      { value: "date", get label() { return t("Date"); } },
      { value: "state", get label() { return t("Status"); } },
      { value: "none", get label() { return t("None"); } },
    ],
  },
  {
    key: "sortBy", get title() { return t("Sort by"); },
    options: [
      { value: "activity", get label() { return t("Recent activity"); } },
      { value: "created", get label() { return t("Date created"); } },
      { value: "name", get label() { return t("Name"); } },
    ],
  },
] as const satisfies readonly { key: keyof SessionListView; title: string; options: readonly { value: string; label: string }[] }[];

export function isDefaultSessionListView(view: SessionListView): boolean {
  return view.groupBy === DEFAULT_SESSION_LIST_VIEW.groupBy
    && view.sortBy === DEFAULT_SESSION_LIST_VIEW.sortBy
    && view.status === DEFAULT_SESSION_LIST_VIEW.status;
}

export const SESSION_ROW_ACTIONS = ["handoff", "rename", "pin", "unpin", "markUnread", "fork", "reveal", "archive", "unarchive", "close"] as const;
export type SessionRowAction = (typeof SESSION_ROW_ACTIONS)[number];

export const SESSION_ROW_INDICATORS = ["needsInput", "working", "failed", "ended", "none"] as const;
export type SessionRowIndicator = (typeof SESSION_ROW_INDICATORS)[number];
