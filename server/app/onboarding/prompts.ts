import { MODULE_CATALOG } from "../../../shared/catalog.ts";
import { catalogReference, type A2UICatalog } from "../../../shared/genui/a2ui/catalog.ts";
import type { A2UIAction } from "../../../shared/genui/a2ui/messages.ts";
import { promptAsset, renderPrompt } from "../../../drivers/index.ts";
import actionText from "./prompts/onboarding-action.md" with { type: "text" };
import contractText from "./prompts/onboarding-contract.md" with { type: "text" };
import kickoffText from "./prompts/onboarding-kickoff.md" with { type: "text" };

const CONTRACT = promptAsset("onboarding-contract", contractText);
const KICKOFF = promptAsset("onboarding-kickoff", kickoffText);
const ACTION = promptAsset("onboarding-action", actionText);

function moduleLines(): string {
  return MODULE_CATALOG.map((spec) => {
    const requires = spec.requires.length === 0 ? "" : ` (함께 켜짐: ${spec.requires.join(", ")})`;
    const parent = spec.parent === undefined ? "" : ` (${spec.parent} 의 하위 기능)`;
    return `- ${spec.id} ${spec.title}: ${spec.description}${requires}${parent}`;
  }).join("\n");
}

export function onboardingSystemPrompt(catalog: A2UICatalog): string {
  return renderPrompt(CONTRACT, { catalogId: catalog.id, catalog: catalogReference(catalog), modules: moduleLines() });
}

function remainingText(lines: readonly string[]): string {
  return lines.length === 0 ? "- 없음" : lines.map((line) => `- ${line}`).join("\n");
}

export function onboardingKickoff(scan: unknown, draft: unknown, remaining: readonly string[]): string {
  return renderPrompt(KICKOFF, { scan: JSON.stringify(scan, null, 1), draft: JSON.stringify(draft), remaining: remainingText(remaining) });
}

export function onboardingActionTurn(label: string, action: A2UIAction, changes: readonly string[], draft: unknown, remaining: readonly string[]): string {
  return renderPrompt(ACTION, {
    label,
    action: JSON.stringify({ action }),
    changes: changes.length === 0 ? "- 없음" : changes.map((line) => `- ${line}`).join("\n"),
    draft: JSON.stringify(draft),
    remaining: remainingText(remaining),
  });
}
