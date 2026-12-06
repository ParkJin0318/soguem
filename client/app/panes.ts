import type { SectionID } from "../core/ui/sections.ts";
import { readStored, writeStored } from "../core/ui/device-storage.ts";

export interface PaneLayout {
  sections: SectionID[];
  focus: number;
  ratio: number;
}

export const PANE_MIN_PX = 320;
export const PANE_RATIO = { min: 0.15, max: 0.85, initial: 0.5 } as const;
export const PANE_KEY_STEP_PX = { small: 8, large: 32 } as const;

const STORAGE_KEY = "soguem.panes";

export function singlePane(section: SectionID): PaneLayout {
  return { sections: [section], focus: 0, ratio: PANE_RATIO.initial };
}

export function isSplit(layout: PaneLayout): boolean {
  return layout.sections.length > 1;
}

export function focusedSection(layout: PaneLayout): SectionID {
  return layout.sections[layout.focus] ?? layout.sections[0]!;
}

export function openSection(layout: PaneLayout, section: SectionID, beside: boolean): PaneLayout {
  const at = layout.sections.indexOf(section);
  if (at >= 0) return at === layout.focus ? layout : { ...layout, focus: at };
  if (!beside) {
    const sections = [...layout.sections];
    sections[layout.focus] = section;
    return { ...layout, sections };
  }
  if (!isSplit(layout)) return { ...layout, sections: [layout.sections[0]!, section], focus: 1 };
  const other = layout.focus === 0 ? 1 : 0;
  const sections = [...layout.sections];
  sections[other] = section;
  return { ...layout, sections, focus: other };
}

export function closePane(layout: PaneLayout, index: number): PaneLayout {
  if (!isSplit(layout) || index < 0 || index >= layout.sections.length) return layout;
  return { ...layout, sections: layout.sections.filter((_, at) => at !== index), focus: 0 };
}

export function focusPane(layout: PaneLayout, index: number): PaneLayout {
  if (index === layout.focus || index < 0 || index >= layout.sections.length) return layout;
  return { ...layout, focus: index };
}

export function swapPanes(layout: PaneLayout): PaneLayout {
  if (!isSplit(layout)) return layout;
  return { sections: [...layout.sections].reverse(), focus: layout.sections.length - 1 - layout.focus, ratio: 1 - layout.ratio };
}

export function cycleFocus(layout: PaneLayout, step: 1 | -1): PaneLayout {
  const count = layout.sections.length;
  if (count < 2) return layout;
  return { ...layout, focus: (layout.focus + step + count) % count };
}

export function normalizePanes(layout: PaneLayout, shows: (section: SectionID) => boolean, home: SectionID): PaneLayout {
  const sections = layout.sections.filter((section, index) => shows(section) && layout.sections.indexOf(section) === index);
  if (sections.length === layout.sections.length) return layout;
  if (sections.length === 0) return { ...singlePane(home), ratio: layout.ratio };
  const focused = layout.sections[layout.focus];
  const focus = focused === undefined ? 0 : Math.max(0, sections.indexOf(focused));
  return { ...layout, sections, focus };
}

export function ratioBounds(width: number): { min: number; max: number } | undefined {
  if (width < PANE_MIN_PX * 2) return undefined;
  return { min: Math.max(PANE_RATIO.min, PANE_MIN_PX / width), max: Math.min(PANE_RATIO.max, 1 - PANE_MIN_PX / width) };
}

export function clampRatio(ratio: number, width: number): number {
  const bounds = ratioBounds(width);
  if (bounds === undefined) return PANE_RATIO.initial;
  return Math.min(bounds.max, Math.max(bounds.min, Number.isFinite(ratio) ? ratio : PANE_RATIO.initial));
}

export function startPanes(saved: Pick<PaneLayout, "sections" | "ratio"> | undefined, hashed: SectionID | undefined, first: SectionID): PaneLayout {
  const start = hashed ?? first;
  if (saved === undefined) return singlePane(start);
  if (!saved.sections.includes(start)) return { ...singlePane(start), ratio: saved.ratio };
  return openSection({ sections: saved.sections, focus: 0, ratio: saved.ratio }, start, false);
}

export function loadPanes(isSection: (id: string) => id is SectionID): Pick<PaneLayout, "sections" | "ratio"> | undefined {
  const value = readStored(STORAGE_KEY) as { sections?: unknown; ratio?: unknown } | null | undefined;
  if (value === undefined || value === null) return undefined;
  const sections = Array.isArray(value.sections) ? value.sections.filter((id): id is SectionID => typeof id === "string" && isSection(id)).slice(0, 2) : [];
  if (sections.length === 0) return undefined;
  const ratio = typeof value.ratio === "number" && Number.isFinite(value.ratio) ? value.ratio : PANE_RATIO.initial;
  return { sections, ratio };
}

export function savePanes(layout: PaneLayout): void {
  writeStored(STORAGE_KEY, { sections: layout.sections, ratio: layout.ratio });
}
