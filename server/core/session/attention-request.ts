import type { SessionHead } from "../../../shared/protocol/sessions.ts";
import { lastReplyText } from "../../../shared/session/conversation-export.ts";
import type { ConversationItem } from "../../../shared/session/conversation-model.ts";
import type { LiveSessionPhase } from "../../../shared/session/conversation-presentation.ts";
import type { PendingInteraction } from "../../../shared/session/pending-interaction.ts";
import { WRAP_UP_FULL_NAME, wrapUpContent } from "../../../shared/session/turn-box.ts";
import { firstLineCodePoints } from "../../../shared/strings.ts";
import type { AttentionRequest } from "./attention.ts";
import type { LiveSession } from "./live-session.ts";
import { t } from "../../../shared/i18n.ts";

export function attentionRequest(session: LiveSession, head: SessionHead, previous: LiveSessionPhase["kind"]): AttentionRequest | undefined {
  const base = { sessionID: session.id, sessionTitle: head.title };
  if (head.phase.kind === "awaitingDecision") {
    const pending = head.pending[0];
    if (pending === undefined) return undefined;
    const kind = pending.kind === "elicitation" ? "question" : "permission";
    return { ...base, kind, detail: () => pendingDetail(pending) };
  }
  if (head.phase.kind !== "ready" || previous !== "working" || head.queued.length > 0) return undefined;
  return {
    ...base, kind: "idle",
    detail: () => {
      const recap = lastWrapUpRecap(session.model.items);
      if (recap !== undefined) return firstLineCodePoints(recap, 120);
      const reply = lastReplyText(session.model.items);
      return reply === undefined ? t("Finished responding") : firstLineCodePoints(reply, 120);
    },
    summary: () => undefined,
    stillWaiting: () => session.phase.kind === "ready",
  };
}

function lastWrapUpRecap(items: readonly ConversationItem[]): string | undefined {
  for (let index = items.length - 1; index >= 0; index -= 1) {
    const item = items[index]!;
    if (item.content.kind === "user") return undefined;
    if (item.content.kind === "tool" && item.content.call.name === WRAP_UP_FULL_NAME) {
      return wrapUpContent(item.content.call.input)?.recap;
    }
  }
  return undefined;
}

function pendingDetail(pending: PendingInteraction): string {
  switch (pending.kind) {
    case "permission":
      return pending.request.kind === "switch_mode"
        ? t("Approve the plan")
        : t("Allow {title}", { title: pending.request.title ?? pending.request.toolName });
    case "elicitation":
      return t({ message: "Waiting for your answer", context: "attention-request" });
    case "mcpApproval":
      return t("Confirm using the project MCP server {server}", { server: pending.server });
  }
}
