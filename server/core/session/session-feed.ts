import { CommandCatalog, type CommandEntry } from "../../../shared/session/command-catalog.ts";
import type { ImageAttachment } from "../../../shared/session/agent-protocol.ts";
import type { ConversationItem, ConversationModel, LiveSessionStatus, QueuedMessage } from "../../../shared/session/conversation-model.ts";
import type { ComposerInjection, SessionItemsPatch, WireImage, WireQueuedMessage } from "../../../shared/protocol/sessions.ts";
import { splitAttachments } from "../../../shared/session/attachments.ts";

export const INJECTION_REPLAY_MS = 3_000;

export function diffItems(
  previous: readonly ConversationItem[], next: readonly ConversationItem[],
): Omit<SessionItemsPatch, "seq"> | undefined {
  let sameOrder = next.length >= previous.length;
  if (sameOrder) {
    for (let index = 0; index < previous.length; index += 1) {
      if (previous[index] !== next[index] && previous[index]!.id !== next[index]!.id) {
        sameOrder = false;
        break;
      }
    }
  }
  if (sameOrder) {
    const upsert: ConversationItem[] = [];
    for (let index = 0; index < next.length; index += 1) {
      if (previous[index] !== next[index]) upsert.push(next[index]!);
    }
    return upsert.length === 0 ? undefined : { upsert };
  }
  const byID = new Map<string, ConversationItem>();
  for (const item of previous) byID.set(item.id, item);
  return { ids: next.map((item) => item.id), upsert: next.filter((item) => byID.get(item.id) !== item) };
}

function wireImage(image: ImageAttachment): WireImage {
  return { id: image.id, mediaType: image.mediaType, data: Buffer.from(image.data).toString("base64") };
}

export function wireQueued(message: QueuedMessage): WireQueuedMessage {
  const split = splitAttachments(message.text);
  return {
    id: message.id, text: split.text, images: message.images.map(wireImage),
    ...(split.files.length > 0 ? { files: split.files } : {}),
    ...(split.snippets.length > 0 ? { snippets: split.snippets } : {}),
  };
}

export class SessionFeed {
  private seqValue = 0;
  private lastItems: readonly ConversationItem[];
  private commandsMemo: { commands: LiveSessionStatus["commands"]; entries: CommandEntry[] } | undefined;
  private queuedMemo: { source: QueuedMessage[]; wire: WireQueuedMessage[] } | undefined;
  private viewed = false;
  private heldInjection: { injection: ComposerInjection; until: number } | undefined;

  constructor(items: readonly ConversationItem[]) {
    this.lastItems = items;
  }

  get seq(): number {
    return this.seqValue;
  }

  accept(_previous: ConversationModel, snapshot: ConversationModel): SessionItemsPatch | undefined {
    const patch = diffItems(this.lastItems, snapshot.items);
    this.lastItems = snapshot.items;
    if (patch === undefined) return undefined;
    this.seqValue += 1;
    return { seq: this.seqValue, ...patch };
  }

  queued(source: QueuedMessage[]): WireQueuedMessage[] {
    const memo = this.queuedMemo;
    if (memo !== undefined && memo.source.length === source.length && memo.source.every((message, index) => message === source[index])) {
      return memo.wire;
    }
    const wire = source.map(wireQueued);
    this.queuedMemo = { source: [...source], wire };
    return wire;
  }

  commands(status: LiveSessionStatus): CommandEntry[] {
    const memo = this.commandsMemo;
    if (memo !== undefined && memo.commands === status.commands) return memo.entries;
    const entries = CommandCatalog.entries(status);
    this.commandsMemo = { commands: status.commands, entries };
    return entries;
  }

  view(now: number): { seq: number; items: ConversationItem[]; held?: ComposerInjection } {
    this.viewed = true;
    const held = this.heldInjection;
    this.heldInjection = undefined;
    return {
      seq: this.seqValue, items: [...this.lastItems],
      ...(held !== undefined && now <= held.until ? { held: held.injection } : {}),
    };
  }

  hold(injection: ComposerInjection, now: number): boolean {
    if (injection.prepend !== true) {
      this.heldInjection = { injection, until: this.viewed ? now + INJECTION_REPLAY_MS : Number.POSITIVE_INFINITY };
    }
    return this.viewed;
  }
}
