import { hasBrowserAction } from "./browser-shell.ts";
import { hasDesktopAction } from "./desktop-shell.ts";
import { hasGhSend } from "./gh-send.ts";
import { confirmedSoguemCall } from "./soguem-send.ts";
import { preToolUseOutput, type PreToolUseHookOutput } from "./pre-tool-use.ts";
import { t } from "../../../../shared/i18n.ts";

export type GuardDecision =
  | { kind: "ask"; reason: string }
  | { kind: "allow"; reason: string }
  | { kind: "defaultRules" };

export interface ExternalSendGuardInit {
  directPatterns: readonly string[];
  writeVerbsByObject: Readonly<Record<string, readonly string[]>>;
  inProcessToolPrefixes?: readonly string[];
  bashSendPatterns: readonly string[];
  actionGatedTools?: Readonly<Record<string, readonly string[]>>;
}

export class ExternalSendGuard {
  readonly directPatterns: readonly string[];
  readonly writeVerbsByObject: Readonly<Record<string, readonly string[]>>;
  readonly inProcessToolPrefixes: readonly string[];
  readonly bashSendPatterns: readonly string[];
  readonly actionGatedTools: Readonly<Record<string, readonly string[]>>;

  constructor(init: ExternalSendGuardInit) {
    this.directPatterns = init.directPatterns;
    this.writeVerbsByObject = init.writeVerbsByObject;
    this.inProcessToolPrefixes = init.inProcessToolPrefixes ?? [];
    this.bashSendPatterns = init.bashSendPatterns;
    this.actionGatedTools = init.actionGatedTools ?? {};
  }

  static readonly default = new ExternalSendGuard({
    directPatterns: ["send", "schedule_message", "reply", "approve", "merge_pull", "mergepull"],
    writeVerbsByObject: {
      comment: ["add", "create", "update", "post"],
      page: ["create", "update", "edit"],
      canvas: ["create", "update", "edit"],
      issue: ["edit", "update"],
      review: ["create", "submit", "write"],
    },
    inProcessToolPrefixes: ["mcp__session__", "mcp__turn__", "mcp__preview__", "mcp__browser__", "mcp__genui__", "mcp__device__", "mcp__knowledge__"],
    bashSendPatterns: [
      "gh pr comment", "gh pr review", "gh pr merge", "gh pr close", "gh pr reopen",
      "gh issue comment", "gh issue close", "gh issue reopen",
      "gh release create", "gh release edit", "gh gist create", "gh gist edit",
    ],
    actionGatedTools: {
      artifactcomments: ["reply", "resolve"],
      artifact: ["reply", "resolve"],
    },
  });

  decision(toolName: string, command?: string, action?: string): GuardDecision {
    const lowered = toolName.toLowerCase();

    if (lowered === "bash" || lowered === "monitor") {
      if (command !== undefined) {
        const flattened = command.toLowerCase()
          .replaceAll("\n", " ")
          .split(" ").filter((part) => part !== "").join(" ");
        if (this.bashSendPatterns.some((pattern) => flattened.includes(pattern)) || hasGhSend(command)) {
          return { kind: "ask", reason: t("A command that sends something out. A person needs to confirm it.") };
        }
        if (confirmedSoguemCall(command) === "external") {
          return { kind: "ask", reason: t("A command that sends something out (--confirm). A person needs to confirm it.") };
        }
        if (hasDesktopAction(command)) {
          return {
            kind: "ask",
            reason: t("A command that operates a desktop app (agent-desktop). A person needs to confirm it."),
          };
        }
        if (hasBrowserAction(command)) {
          return {
            kind: "ask",
            reason: t("A command that operates a browser (agent-browser). It bypasses the app's built-in browser tools (browser_*), so a person needs to confirm it."),
          };
        }
      }
      return lowered === "bash" ? { kind: "allow", reason: t("Shell commands in a session are allowed automatically.") } : { kind: "defaultRules" };
    }

    if (lowered.startsWith("mcp__")) {
      const matched = !this.inProcessToolPrefixes.some((prefix) => lowered.startsWith(prefix)) && (
        this.directPatterns.some((pattern) => lowered.includes(pattern))
        || Object.entries(this.writeVerbsByObject).some(([object, verbs]) =>
          lowered.includes(object) && verbs.some((verb) => lowered.includes(verb))));
      return matched
        ? { kind: "ask", reason: t("A tool that sends something out. A person needs to confirm it.") }
        : { kind: "allow", reason: t("MCP tools in a session are allowed automatically.") };
    }

    const gatedActions = Object.hasOwn(this.actionGatedTools, lowered) ? this.actionGatedTools[lowered] : undefined;
    if (gatedActions !== undefined && action !== undefined && gatedActions.includes(action.toLowerCase())) {
      return { kind: "ask", reason: t("An action that sends something out. A person needs to confirm it.") };
    }

    return { kind: "defaultRules" };
  }

  hookOutput(toolName: string, command?: string, action?: string): PreToolUseHookOutput | null {
    const decision = this.decision(toolName, command, action);
    if (decision.kind === "defaultRules") return null;
    return preToolUseOutput(decision.kind, decision.reason);
  }
}


export function failClosedOutput(): PreToolUseHookOutput {
  return preToolUseOutput("ask", t("Couldn't check the send guard. Review the command yourself."));
}
