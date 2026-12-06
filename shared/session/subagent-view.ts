import { isSubagentCall } from "./background-work.ts";
import { itemDuration, newConversationItem, type ConversationItem } from "./conversation-model.ts";
import { ToolCatalog } from "./tool-catalog.ts";
import { DurationFormat } from "./transcript-layout.ts";
import { t } from "../i18n.ts";

export interface SubagentView {
  title: string;
  subtitle?: string;
  items: ConversationItem[];
  needsFetch: boolean;
}

export function subagentView(
  items: readonly ConversationItem[],
  toolUseID: string,
  options: { running: boolean; fetched?: readonly ConversationItem[] },
): SubagentView | undefined {
  const card = items.find((item) => item.id === toolUseID);
  if (card === undefined || card.content.kind !== "tool") return undefined;
  const call = card.content.call;
  const innerInModel = items.filter((item) => item.parentToolUseID === toolUseID);
  if (!isSubagentCall(call) && innerInModel.length === 0) return undefined;

  const launch = call.subagent;
  const title = launch?.task ?? ToolCatalog.display(call).target ?? call.title ?? t("Subagent");
  const subtitle = [launch?.type, launch?.model].filter((part): part is string => part !== undefined && part !== "").join(" · ");

  const prompt = launch?.prompt;
  const inner = innerInModel.length > 0 ? innerInModel : (options.fetched ?? []);
  const out: ConversationItem[] = [];
  if (prompt !== undefined && prompt.trim() !== "") {
    out.push(newConversationItem({
      id: `${toolUseID}:prompt`,
      content: { kind: "user", text: prompt.trim() },
      ...(card.startedAt !== undefined ? { startedAt: card.startedAt } : {}),
    }));
  }
  for (const child of inner) {
    const { parentToolUseID: _parent, ...rest } = child;
    out.push(rest);
  }
  if (!options.running) {
    const result = call.result?.trim() ?? "";
    const lastAssistant = [...inner].reverse().find((item) => item.content.kind === "assistant");
    const lastText = lastAssistant?.content.kind === "assistant" ? lastAssistant.content.text.trim() : "";
    if (result !== "" && result !== lastText) {
      out.push(newConversationItem({
        id: `${toolUseID}:report`,
        content: { kind: "assistant", text: result, isStreaming: false },
        ...(card.finishedAt !== undefined ? { startedAt: card.finishedAt, finishedAt: card.finishedAt } : {}),
      }));
    }
    const tools = inner.filter((item) => item.content.kind === "tool").length;
    const duration = itemDuration(card);
    const stats = [
      ...(tools > 0 ? [t("{tools, plural, one {# tool use} other {# tool uses}}", { tools })] : []),
      ...(duration !== undefined ? [DurationFormat.short(duration)] : []),
    ].join(" · ");
    if (stats !== "") {
      out.push(newConversationItem({ id: `${toolUseID}:stats`, content: { kind: "notice", notice: { kind: "turnStats", text: stats } } }));
    }
  }
  return {
    title: title.split("\n")[0]!.slice(0, 120),
    ...(subtitle !== "" ? { subtitle } : {}),
    items: out,
    needsFetch: innerInModel.length === 0 && options.fetched === undefined,
  };
}
