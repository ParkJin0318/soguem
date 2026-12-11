import { MODULE_CATALOG, SECTION_GROUPS, type ModuleID } from "./catalog.ts";

export interface SidebarGroup {
  id: string;
  title: string;
  sections: string[];
}

export const SIDEBAR_TITLE_MAX = 24;

export const SESSION_SECTION = "session";

const DEFAULT_GROUPS: readonly SidebarGroup[] = [
  { id: "main", title: "", sections: ["calendar", "meetings", "wiki", "learning", "session", "git", "plugins", "usage"] },
];

const SECTION_HOME = new Map(
  MODULE_CATALOG.flatMap((spec) => spec.sections.map((section) => [section.id, { module: spec.id, group: section.group }] as const)),
);

export function defaultSidebar(): SidebarGroup[] {
  return normalizeSidebar(DEFAULT_GROUPS.map((group) => ({ ...group, sections: [...group.sections] })));
}

export function normalizeSidebar(saved: readonly SidebarGroup[] | undefined): SidebarGroup[] {
  if (saved === undefined || saved.length === 0) return defaultSidebar();
  const seenGroups = new Set<string>();
  const seenSections = new Set<string>();
  const groups: SidebarGroup[] = [];
  for (const group of saved) {
    if (group.id === "" || seenGroups.has(group.id)) continue;
    seenGroups.add(group.id);
    const sections = group.sections.filter((id) => {
      if (!SECTION_HOME.has(id) || seenSections.has(id)) return false;
      seenSections.add(id);
      return true;
    });
    groups.push({ id: group.id, title: group.title.slice(0, SIDEBAR_TITLE_MAX), sections });
  }
  if (groups.length === 0) return defaultSidebar();
  for (const [id, home] of SECTION_HOME) {
    if (seenSections.has(id)) continue;
    (groups.find((group) => group.id === home.group) ?? groups[groups.length - 1]!).sections.push(id);
  }
  return groups;
}

export function visibleSidebar(groups: readonly SidebarGroup[], enabled: readonly ModuleID[]): SidebarGroup[] {
  return groups
    .map((group) => ({ ...group, sections: group.sections.filter((id) => { const home = SECTION_HOME.get(id); return home !== undefined && enabled.includes(home.module); }) }))
    .filter((group) => group.sections.length > 0);
}

export function moveSection(groups: readonly SidebarGroup[], sectionID: string, groupID: string, before: string | null): SidebarGroup[] {
  if (before === sectionID || !groups.some((group) => group.id === groupID)) return [...groups];
  return groups.map((group) => {
    const sections = group.sections.filter((id) => id !== sectionID);
    if (group.id !== groupID) return { ...group, sections };
    const at = before === null ? -1 : sections.indexOf(before);
    sections.splice(at < 0 ? sections.length : at, 0, sectionID);
    return { ...group, sections };
  });
}

export function moveGroup(groups: readonly SidebarGroup[], groupID: string, before: string | null): SidebarGroup[] {
  const moving = groups.find((group) => group.id === groupID);
  if (moving === undefined || before === groupID) return [...groups];
  const rest = groups.filter((group) => group.id !== groupID);
  const at = before === null ? -1 : rest.findIndex((group) => group.id === before);
  rest.splice(at < 0 ? rest.length : at, 0, moving);
  return rest;
}

export function removeGroup(groups: readonly SidebarGroup[], groupID: string): SidebarGroup[] {
  const index = groups.findIndex((group) => group.id === groupID);
  if (index < 0 || groups.length < 2) return [...groups];
  const heir = groups[index === 0 ? 1 : index - 1]!;
  return groups
    .filter((group) => group.id !== groupID)
    .map((group) => (group.id === heir.id ? { ...group, sections: [...group.sections, ...groups[index]!.sections] } : group));
}

export interface FeatureNode {
  module: ModuleID;
  section?: string;
  children: ModuleID[];
}

export interface FeatureGroup {
  id: string;
  title: string;
  features: FeatureNode[];
}

export function featureTree(groups: readonly SidebarGroup[]): FeatureGroup[] {
  const children = (id: ModuleID): ModuleID[] => MODULE_CATALOG.filter((spec) => spec.parent === id && spec.sections.length === 0).map((spec) => spec.id);
  const tree: FeatureGroup[] = normalizeSidebar(groups).map((group) => ({
    id: group.id,
    title: group.title,
    features: group.sections.map((section) => {
      const module = SECTION_HOME.get(section)!.module;
      return { module, section, children: children(module) };
    }),
  }));
  const placed = new Set(tree.flatMap((group) => group.features.flatMap((feature) => [feature.module, ...feature.children])));
  tree[tree.length - 1]!.features.push(...MODULE_CATALOG.filter((spec) => !placed.has(spec.id)).map((spec) => ({ module: spec.id, children: [] })));
  return tree.filter((group) => group.features.length > 0);
}

export function categorySidebar(): SidebarGroup[] {
  const order = defaultSidebar().flatMap((group) => group.sections);
  return SECTION_GROUPS.map(({ id, title }) => ({ id, title, sections: order.filter((section) => SECTION_HOME.get(section)!.group === id) }));
}
