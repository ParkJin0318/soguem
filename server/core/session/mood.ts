import type { SessionMood } from "../../../shared/protocol/sessions.ts";
import { runningBackgroundCount } from "../../../shared/session/background-work.ts";
import type { ConversationModel } from "../../../shared/session/conversation-model.ts";
import type { LiveSessionPhase } from "../../../shared/session/conversation-presentation.ts";
import type { SessionRowIndicator } from "../../../shared/session/session-list.ts";
import { t } from "../../../shared/i18n.ts";

export function sessionIndicator(session: {
  startError?: string | undefined;
  phase: LiveSessionPhase;
  model: Pick<ConversationModel, "pending" | "items" | "background">;
}): SessionRowIndicator {
  if (session.startError !== undefined) return "failed";
  if (session.phase.kind === "exited") return "ended";
  if (session.phase.kind === "awaitingDecision" || session.model.pending.length > 0) return "needsInput";
  if (session.phase.kind === "working" || runningBackgroundCount(session.model) > 0) return "working";
  return "none";
}

export function sessionMood(sessions: readonly { id: string; indicator: SessionRowIndicator }[], unseen: ReadonlySet<string>): SessionMood {
  const count = (indicator: SessionRowIndicator): number => sessions.filter((session) => session.indicator === indicator).length;
  const needs = count("needsInput");
  if (needs > 0) return { kind: "needs", label: t("{needs} waiting on you", { needs }) };
  const failed = count("failed");
  if (failed > 0) {
    return { kind: "failed", label: failed > 1 ? t("{failed} failed to start", { failed }) : t("A session failed to start") };
  }
  const working = count("working");
  if (working > 0) return { kind: "working", label: working > 1 ? t("{working} in progress", { working }) : t("Working") };
  if (sessions.some((session) => session.indicator === "none" && unseen.has(session.id))) return { kind: "done", label: t("Just finished") };
  return { kind: "resting", label: t({ message: "Idle", context: "mood" }) };
}
