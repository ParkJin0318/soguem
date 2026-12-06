import { useEffect, useMemo } from "react";
import type { AppStateValue, ModuleID } from "../../shared/protocol/app.ts";
import { useTopic } from "../core/data/hooks.ts";
import { defaultSidebar } from "../../shared/sidebar.ts";
import { isSectionID, type SectionID } from "../core/ui/sections.ts";
import { readStored, writeStored } from "../core/ui/device-storage.ts";

const STORAGE_KEY = "soguem.layout";

interface StoredLayout {
  sections: string[];
  modules: ModuleID[];
  sidebar?: AppStateValue["sidebar"];
}

export interface LayoutGroup {
  id: string;
  title: string;
  sections: SectionID[];
}

export interface Layout {
  groups: LayoutGroup[];
  shows(id: SectionID): boolean;
  enabled(id: ModuleID): boolean;
  home: SectionID;
}

function build(stored: StoredLayout | undefined): Layout {
  const sections = stored === undefined ? undefined : new Set(stored.sections);
  const modules = stored === undefined ? undefined : new Set<ModuleID>(stored.modules);
  const shows = (id: SectionID): boolean => {
    if (id === "settings") return true;
    return sections?.has(id) ?? true;
  };
  const groups = (stored?.sidebar ?? defaultSidebar())
    .map((group) => ({ id: group.id, title: group.title, sections: group.sections.filter(isSectionID).filter(shows) }))
    .filter((group) => group.sections.length > 0);
  const first = groups[0]?.sections[0];
  return {
    groups,
    shows,
    enabled: (id) => modules?.has(id) ?? true,
    home: shows("session") ? "session" : first ?? "settings",
  };
}

export function useLayout(): Layout {
  const app = useTopic<AppStateValue>("app");
  const stored = useMemo<StoredLayout | undefined>(() => (app === undefined ? readStored(STORAGE_KEY) as StoredLayout | undefined : {
    sections: app.sections.map((section) => section.id),
    sidebar: app.sidebar,
    modules: app.modules.filter((module) => module.enabled).map((module) => module.id),
  }), [app]);
  useEffect(() => {
    if (app === undefined || stored === undefined) return;
    writeStored(STORAGE_KEY, stored);
  }, [app, stored]);
  return useMemo(() => build(stored), [stored]);
}
