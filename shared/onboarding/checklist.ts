import { MODULE_CATALOG, type ModuleID } from "../catalog.ts";
import type { IntegrationSettings } from "../models/integration-settings.ts";
import type { OnboardingField } from "./catalog.ts";
import type { SettingsCheckItem } from "../protocol/app.ts";
import type { OnboardingChatItem, OnboardingChecklistRow, OnboardingStep, OnboardingStepID } from "../protocol/onboarding.ts";
import { t } from "../i18n.ts";

function moduleTitle(id: ModuleID): string {
  return MODULE_CATALOG.find((spec) => spec.id === id)?.title ?? id;
}

export interface ChecklistPlace {
  exists(path: string): boolean;
  vault(settings: IntegrationSettings): string;
}

function users(modules: readonly ModuleID[], candidates: readonly ModuleID[]): string {
  return candidates.filter((id) => modules.includes(id)).map(moduleTitle).join("·");
}

const AGENT_FIELDS: readonly { field: "claudeExecutable" | "agyExecutable"; label: string }[] = [
  { field: "claudeExecutable", get label() { return t("claude path"); } },
  { field: "agyExecutable", get label() { return t("agy path"); } },
];

function absolute(path: string): boolean {
  return path.startsWith("/") || path.startsWith("~");
}

export function draftChecklist(settings: IntegrationSettings, place: ChecklistPlace): OnboardingChecklistRow[] {
  const { exists } = place;
  const { modules } = settings;
  const on = (...ids: ModuleID[]) => ids.some((id) => modules.includes(id));
  const rows: OnboardingChecklistRow[] = [];
  const row = (field: OnboardingField, label: string, uses: string, value: string | undefined, state: OnboardingChecklistRow["state"], note?: string) => {
    rows.push({ field, label, uses, state, ...(value === undefined || value === "" ? {} : { value }), ...(note === undefined ? {} : { note }) });
  };

  if (on("sessions", "meetings")) {
    const uses = users(modules, ["sessions", "meetings"]);
    const written = AGENT_FIELDS.map((entry) => ({ ...entry, value: settings[entry.field].trim() }));
    const any = written.some((entry) => absolute(entry.value));
    written.forEach((entry, index) => {
      if (absolute(entry.value)) row(entry.field, entry.label, uses, entry.value, "filled");
      else if (any) return;
      else if (index > 0) row(entry.field, entry.label, uses, entry.value, "optional", t("You can fill in just this field instead of {field}", { field: written[0]!.label }));
      else row(entry.field, entry.label, uses, entry.value, "empty", entry.value === "" ? undefined : t("With only a name, the app may not find it"));
    });
  }
  if (on("sessions")) {
    const repo = settings.soguemRepoPath.trim();
    const missing = repo !== "" && !exists(repo);
    const label = t("soguem repo");
    if (repo === "" || missing) {
      row("soguemRepoPath", label, users(modules, ["sessions"]), repo, "optional", missing
        ? t("This folder doesn't exist")
        : t("If empty, the new session menu lists folders under ~/Documents/GitHub (or your home folder if that doesn't exist)"));
    } else row("soguemRepoPath", label, users(modules, ["sessions"]), repo, "filled");
  }
  if (on("wiki")) {
    const written = settings.vaultPath.trim();
    const folder = place.vault(settings);
    const present = exists(folder);
    const label = t("vault folder");
    if (written === "") row("vaultPath", label, users(modules, ["wiki"]), folder, present ? "fallback" : "empty", present ? undefined : t("There's no folder at the default location"));
    else row("vaultPath", label, users(modules, ["wiki"]), written, present ? "filled" : "empty", present ? undefined : t("This folder doesn't exist"));
  }
  if (on("calendar")) {
    const empty = settings.calendarICSURL.trim() === "";
    row("calendarICSURL", t("Calendar ICS URL"), users(modules, ["calendar"]), empty ? undefined : t("Entered"), empty ? "empty" : "filled");
  }
  return rows;
}

export function checklistCount(rows: readonly OnboardingChecklistRow[]): { filled: number; fields: number } {
  const counted = rows.filter((row) => row.state === "filled" || row.state === "empty");
  return { filled: counted.filter((row) => row.state === "filled").length, fields: counted.length };
}

export function missingReadiness(readiness: readonly SettingsCheckItem[]): SettingsCheckItem[] {
  return readiness.filter((item) => !item.ok && item.field === undefined);
}

export function remainingLines(
  rows: readonly OnboardingChecklistRow[], readiness: readonly SettingsCheckItem[],
): string[] {
  const lines: string[] = [];
  for (const row of rows) {
    if (row.state === "filled") continue;
    const component = row.field === "calendarICSURL" ? "SecretField" : "PathField";
    const state = row.state === "optional" ? (row.value === undefined ? "비어 있음 — 비워도 됩니다" : `${row.value} — ${row.note ?? "비워도 됩니다"}`)
      : row.state === "fallback" ? `비워 두면 ${row.value} 를 씁니다`
      : row.value === undefined ? "비어 있음" : `${row.value} — ${row.note ?? "다시 적어야 합니다"}`;
    lines.push(`칸 ${row.field}(${row.label} · 쓰는 기능 ${row.uses} · ${component}): ${state}`);
  }
  const missing = missingReadiness(readiness);
  if (missing.length > 0) lines.push(`준비물(ReadinessList): ${missing.length}개 빠짐 — ${missing.map((item) => item.label).join(", ")}`);
  return lines;
}

const STEPS: readonly { id: OnboardingStepID; title: string }[] = [
  { id: "work", get title() { return t("Your work"); } },
  { id: "modules", get title() { return t("Features"); } },
  { id: "values", get title() { return t("Connections"); } },
  { id: "ready", get title() { return t("Setup"); } },
  { id: "start", get title() { return t("Start"); } },
];

const VALUE_COMPONENTS = new Set(["PathField", "SecretField", "ThemePicker"]);

function surfaceSteps(item: Extract<OnboardingChatItem, { kind: "surface" }>, previous: OnboardingStepID | undefined): OnboardingStepID[] {
  const names = new Set(Object.values(item.surface.components).map((component) => component.component));
  const steps: OnboardingStepID[] = [];
  if (names.has("ModulePicker")) steps.push("modules");
  if ([...names].some((name) => VALUE_COMPONENTS.has(name))) steps.push("values");
  if (names.has("ReadinessList")) steps.push("ready");
  if (names.has("StartCard")) steps.push("start");
  return steps.length > 0 ? steps : [previous ?? "work"];
}

export function chatSteps(items: readonly OnboardingChatItem[]): OnboardingStep[] {
  const visited = new Set<OnboardingStepID>();
  let current: OnboardingStepID | undefined;
  for (const item of items) {
    if (item.kind !== "surface") continue;
    const steps = surfaceSteps(item, current);
    for (const step of steps) visited.add(step);
    current = steps.at(-1);
  }
  const now = current ?? "work";
  const at = STEPS.findIndex((step) => step.id === now);
  return STEPS.map((step, index) => ({
    ...step,
    state: step.id === now ? "current" : index > at ? "todo" : visited.has(step.id) ? "done" : "skipped",
  }));
}
