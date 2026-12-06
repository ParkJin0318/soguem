import { existsSync, statSync } from "node:fs";
import type { IntegrationSettings } from "../../../shared/models/integration-settings.ts";
import { draftChecklist as checklistOf, type ChecklistPlace } from "../../../shared/onboarding/checklist.ts";
import type { OnboardingChecklistRow } from "../../../shared/protocol/onboarding.ts";
import { expandTilde } from "../../core/data/home-path.ts";
import { vaultDirectory } from "../assembly.ts";

export { chatSteps, checklistCount, remainingLines } from "../../../shared/onboarding/checklist.ts";

export type DirectoryCheck = (path: string) => boolean;

const isDirectory: DirectoryCheck = (path) => {
  try {
    return existsSync(path) && statSync(path).isDirectory();
  } catch {
    return false;
  }
};

export function draftChecklist(settings: IntegrationSettings, exists: DirectoryCheck = isDirectory): OnboardingChecklistRow[] {
  const place: ChecklistPlace = { exists: (path) => exists(expandTilde(path)), vault: vaultDirectory };
  return checklistOf(settings, place);
}
