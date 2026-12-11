import { ADDON_MODULES } from "../addons/shared.ts";
import { t } from "./i18n.ts";

export const BUILTIN_MODULE_IDS = [
  "sessions", "meetings", "wiki", "calendar", "learning", "plugins", "git", "usage", "genui", "devices", "desktop", "browser", "remote",
] as const;
export type BuiltinModuleID = (typeof BUILTIN_MODULE_IDS)[number];
export type ModuleID = BuiltinModuleID | (string & {});

export type SectionGroup = "tools" | "dev";

export const SECTION_GROUPS: readonly { id: SectionGroup; title: string }[] = [
  { id: "dev", get title() { return t("Development"); } },
  { id: "tools", get title() { return t("Tools"); } },
];

export interface ModuleSection {
  readonly id: string;
  readonly group: SectionGroup;
}

export interface ModuleSpec {
  readonly id: ModuleID;
  readonly title: string;
  readonly description: string;
  readonly requires: readonly ModuleID[];
  readonly sections: readonly ModuleSection[];
  readonly parent?: ModuleID;
}

type Text = () => string;

function builtin(spec: Omit<ModuleSpec, "title" | "description">, title: Text, description: Text): ModuleSpec {
  return {
    ...spec,
    get title() { return title(); },
    get description() { return description(); },
  };
}

const BUILTIN_CATALOG: readonly ModuleSpec[] = [
  builtin(
    { id: "sessions", requires: [], sections: [{ id: "session", group: "dev" }] },
    () => t("Sessions"),
    () => t("The Sessions tab. Open Claude Code sessions inside the app and take over other sessions on this Mac."),
  ),
  builtin(
    { id: "meetings", requires: [], sections: [{ id: "meetings", group: "tools" }] },
    () => t("Meetings"),
    () => t("Records calls, transcribes them and writes summary notes."),
  ),
  builtin(
    { id: "wiki", requires: [], sections: [{ id: "wiki", group: "tools" }] },
    () => t("Wiki"),
    () => t("Read and search vault documents and browse them as a link graph."),
  ),
  builtin(
    { id: "calendar", requires: [], sections: [{ id: "calendar", group: "tools" }] },
    () => t("Calendar"),
    () => t("Shows events from an ICS feed by week and reminds you when meetings start."),
  ),
  builtin(
    { id: "learning", requires: ["sessions"], sections: [{ id: "learning", group: "tools" }] },
    () => t("Learning"),
    () => t("Study with a tutor session: build a mastery path toward a goal, read documents beside the tutor, and review questions on a spaced schedule."),
  ),
  builtin(
    { id: "plugins", requires: [], sections: [{ id: "plugins", group: "dev" }] },
    () => t("Plugins"),
    () => t("Read the agent and skill docs from packs and your global setup (~/.claude)."),
  ),
  builtin(
    { id: "git", requires: [], sections: [{ id: "git", group: "dev" }] },
    () => "Git",
    () => t("Pick changes line by line to commit, and manage branches, history, fetch and push for local repositories. Modeled on GitHub Desktop's flow."),
  ),
  builtin(
    { id: "usage", requires: [], sections: [{ id: "usage", group: "dev" }] },
    () => t("Usage"),
    () => t("See your agents' plan limits and daily token counts from this Mac's history in one tab."),
  ),
  builtin(
    { id: "genui", requires: [], sections: [], parent: "sessions" },
    () => t("Generated UI"),
    () => t("Sessions draw answers in the conversation as UI pieces such as diagrams, charts, calculators and tables."),
  ),
  builtin(
    { id: "devices", requires: [], sections: [], parent: "sessions" },
    () => t("Device screens"),
    () => t("Show Android emulators, physical devices and iOS simulators next to a session to view and control them. Sessions can also take screenshots and tap to check the app."),
  ),
  builtin(
    { id: "desktop", requires: [], sections: [], parent: "sessions" },
    () => t("Desktop control"),
    () => t("Sessions read and click this Mac's app windows through accessibility info to check them. They only handle apps attached to the session and ask before each action in apps they didn't build."),
  ),
  builtin(
    { id: "browser", requires: [], sections: [], parent: "sessions" },
    () => t("Built-in browser"),
    () => t("Opens a browser next to the session so you and the session see and use the same tabs. Dev server previews open as tabs in this browser too, and actions on outside sites ask first."),
  ),
  builtin(
    { id: "remote", requires: ["sessions"], sections: [], parent: "sessions" },
    () => t("Phone remote"),
    () => t("Open, take over and approve this Mac's sessions from the PWA on iPhone and iPad. Only reachable inside your tailnet (tailscale serve)."),
  ),
];

export const MODULE_CATALOG: readonly ModuleSpec[] = [
  ...BUILTIN_CATALOG,
  ...ADDON_MODULES.filter((spec) => !(BUILTIN_MODULE_IDS as readonly string[]).includes(spec.id)),
];
export const MODULE_IDS: readonly ModuleID[] = MODULE_CATALOG.map((spec) => spec.id);

const byID = new Map(MODULE_CATALOG.map((spec) => [spec.id, spec]));

export function isModuleID(id: string): id is ModuleID {
  return byID.has(id);
}

export function moduleSpec(id: ModuleID): ModuleSpec {
  return byID.get(id)!;
}

export function resolveModules(selected: readonly string[]): ModuleID[] {
  const enabled = new Set<ModuleID>();
  const add = (id: ModuleID): void => {
    if (enabled.has(id)) return;
    enabled.add(id);
    for (const required of moduleSpec(id).requires) add(required);
  };
  for (const id of selected) {
    if (byID.has(id)) add(id);
  }
  return MODULE_IDS.filter((id) => enabled.has(id));
}
