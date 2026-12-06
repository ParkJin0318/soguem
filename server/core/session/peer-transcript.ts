import type { AttachedSnippet } from "../../../shared/session/attachments.ts";
import type { LiveSession } from "./live-session.ts";
import { t } from "../../../shared/i18n.ts";

const TRANSCRIPT_LINE_LIMIT = 1200;

const MENTION_TAIL = 8;

export function peerState(session: LiveSession): string {
  switch (session.phase.kind) {
    case "working": return "working";
    case "awaitingDecision": return "waiting on the user";
    default: return "idle";
  }
}

export function peerTranscript(session: LiveSession, last: number): string {
  const lines = session.model.items.flatMap((item): string[] => {
    if (item.parentToolUseID !== undefined) return [];
    if (item.content.kind === "user" && item.content.text.trim() !== "") return [`User: ${item.content.text.trim()}`];
    if (item.content.kind === "assistant" && item.content.text.trim() !== "") return [`Assistant: ${item.content.text.trim()}`];
    return [];
  }).slice(-last);
  if (lines.length === 0) return "(no messages yet)";
  return lines
    .map((line) => ([...line].length > TRANSCRIPT_LINE_LIMIT ? `${[...line].slice(0, TRANSCRIPT_LINE_LIMIT - 1).join("")}…` : line))
    .join("\n\n");
}

export function peerMentionSnippet(session: LiveSession): AttachedSnippet {
  return {
    label: t("Session · {title}", { title: session.title() }),
    text: [
      `Another session in this app: "${session.title()}" (session_id: ${session.id}, folder: ${session.launchTarget.directory}, ${peerState(session)}).`,
      "Its recent messages:",
      peerTranscript(session, MENTION_TAIL),
      "To read more of it, call the session tool read_session with that session_id.",
    ].join("\n\n"),
  };
}
