import type { ConversationItem } from "./conversation-model.ts";
import { ToolPresentation } from "./tool-presentation.ts";
import { trimWhitespacesAndNewlines } from "../strings.ts";
import { localDayStamp } from "../time-text.ts";
import { toISO } from "../time.ts";
import { t } from "../i18n.ts";

export interface ConversationExportInput {
  title: string;
  cwd?: string;
  exportedAt: number;
  items: readonly ConversationItem[];
}

export function conversationMarkdown(input: ConversationExportInput): string {
  const lines: string[] = [`# ${input.title}`, ""];
  if (input.cwd !== undefined) lines.push(t("- Folder: {cwd}", { cwd: input.cwd }));
  const exportedAt = toISO(new Date(input.exportedAt));
  lines.push(t("- Exported at: {exportedAt}", { exportedAt }), "");
  let speaker: "user" | "assistant" | undefined;
  for (const item of input.items) {
    if (item.parentToolUseID !== undefined) continue;
    const content = item.content;
    switch (content.kind) {
      case "user": {
        const text = trimWhitespacesAndNewlines(content.text);
        if (text === "") break;
        lines.push(t("## User"), "", text, "");
        speaker = "user";
        break;
      }
      case "assistant": {
        const text = trimWhitespacesAndNewlines(content.text);
        if (text === "") break;
        if (speaker !== "assistant") lines.push("## Claude", "");
        lines.push(text, "");
        speaker = "assistant";
        break;
      }
      case "tool": {
        if (speaker !== "assistant") lines.push("## Claude", "");
        const tool = ToolPresentation.oneLine(ToolPresentation.title(content.call.name), content.call.input, content.call.facts);
        lines.push(t("> Tool · {tool}", { tool }), "");
        speaker = "assistant";
        break;
      }
      case "notice":
        if (content.notice.kind === "turnStats" || content.notice.kind === "info") break;
        lines.push(`*${content.notice.text}*`, "");
        break;
      case "thinking":
      case "card":
        break;
    }
  }
  return `${lines.join("\n").trimEnd()}\n`;
}

export function exportFileName(title: string, exportedAt: number): string {
  const day = localDayStamp(new Date(exportedAt));
  const slug = title.trim().replace(/[\\/:*?"<>|\s]+/g, "-").replace(/-+/g, "-").replace(/^-|-$/g, "").slice(0, 60);
  return `${day}-${slug === "" ? "conversation" : slug}.md`;
}

export function lastReplyText(items: readonly ConversationItem[], back = 1): string | undefined {
  let parts: string[] = [];
  let seen = 0;
  for (let index = items.length - 1; index >= 0; index -= 1) {
    const item = items[index]!;
    if (item.content.kind === "user") {
      if (parts.length > 0) {
        seen += 1;
        if (seen === back) break;
        parts = [];
      }
      continue;
    }
    if (item.content.kind !== "assistant" || item.parentToolUseID !== undefined) continue;
    const text = trimWhitespacesAndNewlines(item.content.text);
    if (text !== "") parts.unshift(text);
  }
  if (parts.length > 0 && seen < back) seen += 1;
  return parts.length === 0 || seen !== back ? undefined : parts.join("\n\n");
}
