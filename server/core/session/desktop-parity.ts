import type { AgentDefinition, AgentRoots } from "../../../drivers/index.ts";
import { settingsValue } from "./settings-files.ts";

export type ThinkingDisplay = "summarized" | "omitted";

export function acceptsPeerMessages(definition: AgentDefinition, roots: AgentRoots): boolean {
  let value: unknown;
  for (const file of definition.places.settingsFiles(roots)) {
    const found = settingsValue(file.path, "crossSessionInbound");
    if (found !== undefined) value = found;
  }
  return value !== "refuse";
}

export function thinkingDisplay(definition: AgentDefinition, roots: AgentRoots): ThinkingDisplay {
  let shows: boolean | undefined;
  for (const file of definition.places.settingsFiles(roots)) {
    const value = settingsValue(file.path, "showThinkingSummaries");
    if (typeof value === "boolean") shows = value;
  }
  return shows === false ? "omitted" : "summarized";
}
