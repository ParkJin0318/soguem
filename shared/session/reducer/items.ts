import { newConversationItem, type ConversationItem, type ConversationModel, type Notice, type ToolCall } from "../conversation-model.ts";

export function append(item: ConversationItem, model: ConversationModel): void {
  model.indexByID.set(item.id, model.items.length);
  model.items.push(item);
}

export function reindex(model: ConversationModel): void {
  model.indexByID = new Map(model.items.map((item, index) => [item.id, index]));
}

export function updateTool(id: string, model: ConversationModel, change: (call: ToolCall) => ToolCall): void {
  const index = model.indexByID.get(id);
  const item = index === undefined ? undefined : model.items[index];
  if (index === undefined || item === undefined || item.content.kind !== "tool") return;
  model.items[index] = { ...item, content: { kind: "tool", call: change(item.content.call) } };
}

export function appendNotice(prefix: string, notice: Notice, model: ConversationModel): void {
  append(newConversationItem({
    id: `${prefix}-${model.revision}-${model.items.length}`, content: { kind: "notice", notice },
  }), model);
}

export function finishStreaming(model: ConversationModel): void {
  for (let index = 0; index < model.items.length; index += 1) {
    const item = model.items[index]!;
    const content = item.content;
    if ((content.kind === "assistant" || content.kind === "thinking") && content.isStreaming) {
      model.items[index] = { ...item, content: { ...content, isStreaming: false } };
    } else if (content.kind === "tool" && content.call.state === "composing") {
      model.items[index] = { ...item, content: { kind: "tool", call: { ...content.call, state: "failed" } } };
    }
  }
  model.streamingItemID = undefined;
  model.streamingMessageID = undefined;
  model.streamingParentID = undefined;
}

export function lastItemIsErrorNotice(model: ConversationModel): boolean {
  const content = model.items.at(-1)?.content;
  return content !== undefined && content.kind === "notice" && content.notice.kind === "error";
}

export function lastNoticeIsInterrupt(model: ConversationModel): boolean {
  for (let index = model.items.length - 1; index >= 0; index -= 1) {
    const content = model.items[index]!.content;
    if (content.kind === "notice") return content.notice.kind === "interrupted";
    if (content.kind === "user") return false;
  }
  return false;
}
