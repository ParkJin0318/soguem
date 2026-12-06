export const CLAUDE_MODELS = ["opus", "sonnet", "haiku", "fable"] as const;
export type ClaudeModel = (typeof CLAUDE_MODELS)[number];

export const DEFAULT_CLAUDE_MODEL: ClaudeModel = "opus";

export function claudeModelDisplayName(model: ClaudeModel): string {
  return { opus: "Opus", sonnet: "Sonnet", haiku: "Haiku", fable: "Fable" }[model];
}
