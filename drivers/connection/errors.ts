import { t } from "../../shared/i18n.ts";

export type AgentErrorCode =
  | "auth-required"
  | "launch-failed"
  | "closed"
  | "timeout"
  | "unsupported"
  | "busy"
  | "not-found"
  | "rejected";

export class AgentError extends Error {
  constructor(readonly code: AgentErrorCode, message: string) {
    super(message);
    this.name = "AgentError";
  }
}

export class AgentAuthRequired extends AgentError {
  constructor(message = t("You need to sign in.")) {
    super("auth-required", message);
    this.name = "AgentAuthRequired";
  }
}

export class AgentUnsupported extends AgentError {
  constructor(message: string) {
    super("unsupported", message);
    this.name = "AgentUnsupported";
  }
}

export function agentErrorCode(error: unknown): AgentErrorCode | undefined {
  return error instanceof AgentError ? error.code : undefined;
}

export function connectionErrorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}
