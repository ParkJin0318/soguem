export type PreToolUseDecision = "ask" | "allow" | "deny";

export interface PreToolUseHookOutput {
  hookSpecificOutput: {
    hookEventName: "PreToolUse";
    permissionDecision: PreToolUseDecision;
    permissionDecisionReason: string;
  };
}

export function preToolUseOutput(decision: PreToolUseDecision, reason: string): PreToolUseHookOutput {
  return {
    hookSpecificOutput: { hookEventName: "PreToolUse", permissionDecision: decision, permissionDecisionReason: reason },
  };
}

export function hookField(input: unknown, ...path: string[]): string | undefined {
  let value: unknown = input;
  for (const key of path) value = typeof value === "object" && value !== null ? (value as Record<string, unknown>)[key] : undefined;
  return typeof value === "string" ? value : undefined;
}
