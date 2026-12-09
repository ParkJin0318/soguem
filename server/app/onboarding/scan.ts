import { MODULE_IDS } from "../../../shared/catalog.ts";
import type { IntegrationSettings } from "../../../shared/models/integration-settings.ts";
import type { SettingsCheckItem, SettingsOption } from "../../../shared/protocol/app.ts";
import type { OnboardingChecklistRow } from "../../../shared/protocol/onboarding.ts";
import type { DraftSuggestions } from "./draft.ts";
import { checklistCount } from "./checklist.ts";

export interface OnboardingScan {
  claude: string | null;
  agy: string | null;
  soguemRepo: string;
  machine: { label: string; ok: boolean; detail: string }[];
}

export interface ScanSeams {
  suggestions: DraftSuggestions;
  check(settings: IntegrationSettings): SettingsCheckItem[];
}

const DETAIL_LIMIT = 120;

function recommended(options: readonly SettingsOption[]): string | undefined {
  return options.find((option) => option.recommended)?.value ?? options[0]?.value;
}

export async function scanMachine(draft: IntegrationSettings, seams: ScanSeams): Promise<OnboardingScan> {
  const all = { ...draft, modules: [...MODULE_IDS] };
  const local = await seams.suggestions.suggest({ modules: all.modules });
  const machine = seams.check(all).map((item) => ({
    label: item.label, ok: item.ok, detail: item.detail.length > DETAIL_LIMIT ? `${item.detail.slice(0, DETAIL_LIMIT)}…` : item.detail,
  }));
  return {
    claude: recommended(local.claudeExecutable) ?? null,
    agy: recommended(local.agyExecutable) ?? null,
    soguemRepo: draft.soguemRepoPath,
    machine,
  };
}

export function draftSummary(
  draft: IntegrationSettings, readiness: readonly SettingsCheckItem[], checklist: readonly OnboardingChecklistRow[],
): Record<string, unknown> {
  const { filled, fields } = checklistCount(checklist);
  return {
    locale: draft.locale,
    modules: draft.modules,
    claudeExecutable: draft.claudeExecutable,
    agyExecutable: draft.agyExecutable,
    soguemRepoPath: draft.soguemRepoPath,
    vaultPath: draft.vaultPath,
    calendarICSURL: draft.calendarICSURL.trim() === "" ? "(비어 있음)" : "(적혀 있음)",
    theme: draft.theme,
    filled: `${filled}/${fields}`,
    missing: readiness.filter((item) => !item.ok).map((item) => `${item.label}: ${item.detail}`),
  };
}
