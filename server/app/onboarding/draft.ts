import { MODULE_CATALOG, resolveModules, type ModuleID } from "../../../shared/catalog.ts";
import {
  THEME_MODES, integrationSettingsSchema, type IntegrationSettings, type ThemeSettings,
} from "../../../shared/models/integration-settings.ts";
import { moduleIDs, type OnboardingCommit } from "../../../shared/onboarding/catalog.ts";
import { SUGGESTED_MODULES } from "../../../shared/onboarding/defaults.ts";
import type { OnboardingDraftValue } from "../../../shared/protocol/onboarding.ts";
import type { JSONValue } from "../../../shared/session/json-value.ts";
import type { SettingsOption, SettingsSuggestValue } from "../../../shared/protocol/app.ts";
import { draftChecklist, type DirectoryCheck } from "./checklist.ts";
import { t } from "../../../shared/i18n.ts";

export interface DraftSuggestions {
  suggest(args: { modules: ModuleID[] }): Promise<SettingsSuggestValue>;
}

const PREFILL_KEYS = ["claudeExecutable", "agyExecutable"] as const;
type PrefillKey = (typeof PREFILL_KEYS)[number];
const DEFAULT_NAMES: Record<PrefillKey, string> = { claudeExecutable: "claude", agyExecutable: "agy" };

function recommended(options: readonly SettingsOption[]): string | undefined {
  return options.find((option) => option.recommended)?.value;
}

const moduleTitle = (id: ModuleID): string | undefined => MODULE_CATALOG.find((spec) => spec.id === id)?.title;

const fieldLabels = (): Record<OnboardingCommit["field"], string> => ({
  modules: t({ message: "Features to turn on", context: "draft" }), theme: t("Appearance"),
  claudeExecutable: t("claude path"), agyExecutable: t("agy path"), vaultPath: t("vault folder"),
  soguemRepoPath: t("soguem repo"), calendarICSURL: t("Calendar ICS URL"),
});

export class OnboardingDraft {
  private value: IntegrationSettings;
  private readonly prefilled = new Set<PrefillKey>();
  private prefilling: Promise<void> | undefined;
  private prefillAgain = false;

  constructor(
    detected: IntegrationSettings,
    private readonly suggestions: DraftSuggestions,
    private readonly publish: (value: OnboardingDraftValue) => void,
    private readonly exists?: DirectoryCheck,
  ) {
    this.value = { ...detected, modules: resolveModules(SUGGESTED_MODULES) };
  }

  get draft(): IntegrationSettings {
    return this.value;
  }

  get topic(): OnboardingDraftValue {
    return { draft: this.value, checklist: draftChecklist(this.value, this.exists) };
  }

  start(): Promise<void> {
    this.emit();
    return this.prefill();
  }

  patch(patch: Partial<Omit<IntegrationSettings, "id">>): void {
    const before = this.value;
    this.replace({ ...before, ...patch });
    if (before.modules.join(",") !== this.value.modules.join(",")) void this.prefill();
  }

  async commit(commits: readonly OnboardingCommit[]): Promise<string[]> {
    const patch: Partial<IntegrationSettings> = {};
    const lines: string[] = [];
    for (const commit of commits) {
      const label = fieldLabels()[commit.field];
      switch (commit.field) {
        case "modules": {
          const modules = resolveModules(moduleIDs(commit.value));
          patch.modules = modules;
          lines.push(`${label}: ${modules.map((id) => moduleTitle(id) ?? id).join(", ") || t("None")}`);
          break;
        }
        case "theme": {
          const theme = this.theme(commit.value);
          if (theme === undefined) break;
          patch.theme = theme;
          lines.push(`${label}: ${theme.mode}`);
          break;
        }
        default: {
          if (typeof commit.value !== "string") break;
          patch[commit.field] = commit.value.trim();
          const empty = t("Cleared");
          lines.push(commit.secret
            ? `${label}: ${commit.value.trim() === "" ? empty : t("Entered (value hidden)")}`
            : `${label}: ${commit.value.trim() || empty}`);
        }
      }
    }
    if (Object.keys(patch).length > 0) this.patch(patch);
    return lines;
  }

  private theme(value: JSONValue): ThemeSettings | undefined {
    if (value === null || typeof value !== "object" || Array.isArray(value)) return undefined;
    const mode = (THEME_MODES as readonly unknown[]).includes(value.mode) ? value.mode as ThemeSettings["mode"] : this.value.theme.mode;
    return { mode };
  }

  private replace(next: IntegrationSettings): void {
    this.value = integrationSettingsSchema.parse({ ...next, modules: resolveModules(next.modules) });
    this.emit();
  }

  private emit(): void {
    this.publish(this.topic);
  }

  private prefill(): Promise<void> {
    if (this.prefilling !== undefined) {
      this.prefillAgain = true;
      return this.prefilling;
    }
    const run = (async () => {
      do {
        this.prefillAgain = false;
        await this.prefillOnce().catch(() => undefined);
      } while (this.prefillAgain);
    })().finally(() => {
      this.prefilling = undefined;
    });
    this.prefilling = run;
    return run;
  }

  private async prefillOnce(): Promise<void> {
    if (PREFILL_KEYS.every((key) => this.prefilled.has(key))) return;
    const { modules } = this.value;
    const local = await this.suggestions.suggest({ modules });
    const candidates: Record<PrefillKey, string | undefined> = {
      claudeExecutable: recommended(local.claudeExecutable),
      agyExecutable: recommended(local.agyExecutable),
    };
    const patch: Partial<IntegrationSettings> = {};
    for (const key of PREFILL_KEYS) {
      const value = candidates[key];
      if (value === undefined || this.prefilled.has(key)) continue;
      this.prefilled.add(key);
      const current = this.value[key].trim();
      if (current === "" || current === DEFAULT_NAMES[key]) patch[key] = value;
    }
    if (Object.keys(patch).length > 0) this.replace({ ...this.value, ...patch });
  }
}
