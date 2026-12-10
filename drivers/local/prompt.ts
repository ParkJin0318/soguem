import { readFileSync } from "node:fs";
import { join } from "node:path";
import { promptAsset, renderPrompt } from "../prompt/prompt-asset.ts";
import type { AgentSessionSpec } from "../agents/agent.ts";
import environmentText from "./prompts/local-environment.md" with { type: "text" };
import systemText from "./prompts/local-system.md" with { type: "text" };

const SYSTEM = promptAsset("local-system", systemText);
const ENVIRONMENT = promptAsset("local-environment", environmentText);
const INSTRUCTION_LIMIT = 6_000;
export const INSTRUCTION_FILES = ["AGENTS.md", "CLAUDE.md"] as const;

function instructions(cwd: string): string | undefined {
  for (const name of INSTRUCTION_FILES) {
    let text: string;
    try {
      text = readFileSync(join(cwd, name), "utf8").trim();
    } catch {
      continue;
    }
    if (text === "") continue;
    const clipped = text.length > INSTRUCTION_LIMIT ? `${text.slice(0, INSTRUCTION_LIMIT)}\n… (이하 생략)` : text;
    return `## 프로젝트 지시(${name})\n\n${clipped}`;
  }
  return undefined;
}

export function localSystemPrompt(spec: Pick<AgentSessionSpec, "systemPromptAppend">): string {
  const append = spec.systemPromptAppend?.trim();
  return renderPrompt(SYSTEM, { extra: append === undefined || append === "" ? "" : `\n${append}` });
}

export function localEnvironment(
  spec: Pick<AgentSessionSpec, "cwd" | "bare" | "isolated" | "additionalDirectories">, now: Date = new Date(),
): string {
  const folders = spec.additionalDirectories.length > 0 ? `- 함께 쓸 수 있는 폴더: ${spec.additionalDirectories.join(", ")}` : undefined;
  const project = spec.bare === true || spec.isolated === true ? undefined : instructions(spec.cwd);
  return renderPrompt(ENVIRONMENT, {
    cwd: spec.cwd,
    date: now.toLocaleDateString("sv-SE"),
    platform: process.platform,
    extra: `${folders === undefined ? "" : `\n${folders}`}${project === undefined ? "" : `\n\n${project}`}`,
  }).trim();
}
