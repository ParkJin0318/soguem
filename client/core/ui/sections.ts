import {
  BookOpen, Calendar, ChartColumn, GitBranch, GraduationCap, Mic, Puzzle, Settings, SquareTerminal, type LucideIcon,
} from "lucide-react";
import { t } from "../../../shared/i18n.ts";

export type BuiltinSectionID =
  | "meetings" | "calendar" | "plugins" | "session"
  | "wiki" | "learning" | "git" | "usage" | "settings";
export type SectionID = BuiltinSectionID | (string & {});

export interface SectionInfo {
  id: SectionID;
  title: string;
  icon: LucideIcon;
}

const info = (id: SectionID, title: string, icon: LucideIcon): SectionInfo => ({ id, title, icon });

export const SECTIONS: Record<BuiltinSectionID, SectionInfo> = {
  meetings: info("meetings", t("Meetings"), Mic),
  calendar: info("calendar", t("Calendar"), Calendar),
  plugins: info("plugins", t("Plugins"), Puzzle),
  session: info("session", t("Sessions"), SquareTerminal),
  wiki: info("wiki", "Wiki", BookOpen),
  learning: info("learning", t("Learning"), GraduationCap),
  git: info("git", "Git", GitBranch),
  usage: info("usage", t("Usage"), ChartColumn),
  settings: info("settings", t("Settings"), Settings),
};

const added = new Map<string, SectionInfo>();

export function registerSections(sections: readonly SectionInfo[]): void {
  for (const section of sections) if (!(section.id in SECTIONS)) added.set(section.id, section);
}

export function isSectionID(id: string): id is SectionID {
  return id in SECTIONS || added.has(id);
}

export function sectionInfo(id: SectionID): SectionInfo {
  return (SECTIONS as Record<string, SectionInfo>)[id] ?? added.get(id)!;
}

export function allSections(): SectionInfo[] {
  return [...Object.values(SECTIONS), ...added.values()];
}
