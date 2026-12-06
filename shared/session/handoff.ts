import { trimWhitespacesAndNewlines } from "../strings.ts";
import type { AgentKind } from "./agent-protocol.ts";
import type { ConversationItem } from "./conversation-model.ts";
import { ToolPresentation } from "./tool-presentation.ts";
import { t } from "../i18n.ts";

const OPEN = "<previous-conversation>";
const CLOSE = "</previous-conversation>";

const HEAD = [
  "This session continues an earlier conversation that could not be carried over natively.",
  "The transcript below is that conversation, oldest first. Treat it as context you already have: do not reply to it or summarize it.",
].join(" ");

const OMITTED = "[… earlier turns omitted …]";

export const HANDOFF_LIMIT = 120_000;

export interface ConversationHandoff {
  prompt: string;
  turns: number;
  omitted: number;
}

export interface EarlierSession {
  sessionID: string;
  agent: AgentKind;
  cwd: string;
}

function turnBlocks(items: readonly ConversationItem[]): string[] {
  const turns: string[] = [];
  let lines: string[] = [];
  let speaker: "user" | "assistant" | undefined;
  const flush = (): void => {
    if (lines.length > 0) turns.push(lines.join("\n").trimEnd());
    lines = [];
    speaker = undefined;
  };
  for (const item of items) {
    if (item.parentToolUseID !== undefined) continue;
    const content = item.content;
    switch (content.kind) {
      case "user": {
        const text = trimWhitespacesAndNewlines(content.text);
        const attached = (item.files ?? []).map((file) => `@${file.path}`).join(" ");
        const body = [attached, text].filter((part) => part !== "").join("\n");
        if (body === "" && item.imageCount === 0) break;
        flush();
        lines.push("## User", "", body === "" ? "[image]" : body, "");
        speaker = "user";
        break;
      }
      case "assistant": {
        const text = trimWhitespacesAndNewlines(content.text);
        if (text === "") break;
        if (speaker !== "assistant") lines.push("## Assistant", "");
        lines.push(text, "");
        speaker = "assistant";
        break;
      }
      case "tool":
        if (speaker !== "assistant") lines.push("## Assistant", "");
        lines.push(`> tool · ${ToolPresentation.oneLine(ToolPresentation.title(content.call.name), content.call.input, content.call.facts)}`, "");
        speaker = "assistant";
        break;
      case "thinking":
      case "notice":
      case "card":
        break;
    }
  }
  flush();
  return turns;
}

export function conversationHandoff(items: readonly ConversationItem[], limit: number = HANDOFF_LIMIT): ConversationHandoff | undefined {
  const turns = turnBlocks(items).filter((turn) => turn.startsWith("## User"));
  if (turns.length === 0) return undefined;
  const kept: string[] = [];
  let size = 0;
  for (let index = turns.length - 1; index >= 0; index -= 1) {
    const turn = turns[index]!;
    if (kept.length > 0 && size + turn.length > limit) break;
    kept.unshift(kept.length === 0 && turn.length > limit ? `${turn.slice(0, limit)}\n[… truncated …]` : turn);
    size += turn.length;
  }
  const omitted = turns.length - kept.length;
  const body = [...(omitted > 0 ? [OMITTED] : []), ...kept].join("\n\n");
  return { prompt: `${OPEN}\n${HEAD}\n\n${body}\n${CLOSE}`, turns: kept.length, omitted };
}

function droppedNote(omitted: number): string {
  if (omitted <= 0) return "";
  return t(" Left out {omitted, plural, one {# older turn} other {# older turns}} because {omitted, plural, one {it was} other {they were}} too long.", { omitted });
}

export function handoffNotice(handoff: ConversationHandoff): string {
  const dropped = droppedNote(handoff.omitted);
  return t("Carried over {turns, plural, one {# earlier turn} other {# earlier turns}} as context. {turns, plural, one {It's} other {They're}} sent with your next message.{dropped}", { turns: handoff.turns, dropped });
}

export function switchNotice(label: string, handoff: ConversationHandoff | undefined): string {
  if (handoff === undefined) return t("Continuing with {label}.", { label });
  const dropped = droppedNote(handoff.omitted);
  return t("Continuing with {label}. {turns, plural, one {# earlier turn} other {# earlier turns}} will be sent as context with your next message.{dropped}", { label, turns: handoff.turns, dropped });
}

export function isHandoff(text: string): boolean {
  return text.startsWith(OPEN);
}

export function stripHandoff(text: string): string {
  if (!text.startsWith(OPEN)) return text;
  const end = text.indexOf(CLOSE);
  if (end === -1) return text;
  return text.slice(end + CLOSE.length).replace(/^\s+/, "");
}
