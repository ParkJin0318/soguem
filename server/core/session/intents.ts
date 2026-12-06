import { z } from "zod";
import { AGENT_KINDS, LEGACY_AGENT_KIND, type ImageAttachment } from "../../../shared/session/agent-protocol.ts";
import type { NativeCommand } from "../../../shared/session/command-catalog.ts";
import type { Notice } from "../../../shared/session/conversation-model.ts";
import { reviewMessage } from "../../../shared/session/conversation-presentation.ts";
import { REWIND_SCOPES, type SessionHistoryEntry } from "../../../shared/session/history.ts";
import { SESSION_PANELS } from "../../../shared/session/session-panel.ts";
import { SESSION_CARDS } from "../../../shared/session/command-card.ts";
import type { ComposerCarry, SessionAnswer, SessionItemsSnapshot, SessionPermissionAnswer } from "../../../shared/protocol/sessions.ts";
import { isChangesScope } from "../../../shared/session/session-changes.ts";
import { COMMIT_PROMPT } from "../../../shared/session/git-actions.ts";
import type { AppHost } from "../host/host.ts";
import type { SessionEngine } from "./engine.ts";
import { t } from "../../../shared/i18n.ts";

const bytes = z.union([
  z.string().transform((text) => new Uint8Array(Buffer.from(text, "base64"))),
  z.array(z.number().int().min(0).max(255)).transform((list) => Uint8Array.from(list)),
  z.record(z.string(), z.number().int().min(0).max(255)).transform((record) => {
    const out = new Uint8Array(Object.keys(record).length);
    for (const [key, value] of Object.entries(record)) out[Number(key)] = value;
    return out;
  }),
]);
const image = z.object({ id: z.string(), mediaType: z.string(), data: bytes }) as unknown as z.ZodType<ImageAttachment>;
const snippet = z.object({ label: z.string().optional(), text: z.string() });

const permissionAnswer = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("allow") }),
  z.object({ kind: z.literal("deny"), feedback: z.string().optional() }),
  z.object({ kind: z.literal("option"), optionId: z.string() }),
]) satisfies z.ZodType<SessionPermissionAnswer>;

const answer = z.object({
  action: z.enum(["accept", "decline", "cancel"]),
  values: z.record(z.string(), z.union([z.string(), z.boolean()])).optional(),
}) satisfies z.ZodType<SessionAnswer>;

const notice = z.object({
  kind: z.enum(["interrupted", "compacted", "info", "error", "ended"]), text: z.string(),
}) satisfies z.ZodType<Notice>;

const historyEntry = z.object({
  sessionID: z.string().min(1), title: z.string().default(""), cwd: z.string().default(""),
  agent: z.enum(AGENT_KINDS).default(LEGACY_AGENT_KIND), updatedAt: z.string().optional(),
}) as unknown as z.ZodType<SessionHistoryEntry>;

const composerCarry = z.object({
  draft: z.string(),
  files: z.array(z.object({ path: z.string(), directory: z.boolean() })).optional(),
  snippets: z.array(z.object({ label: z.string().optional(), text: z.string() })).optional(),
  pastes: z.record(z.string(), z.string()).optional(),
}) as unknown as z.ZodType<ComposerCarry>;

const byID = z.object({ id: z.string() });
const byValue = z.object({ id: z.string(), value: z.string() });
const byMessage = z.object({ id: z.string(), messageID: z.string() });

export function registerSessionIntents(host: AppHost, engine: SessionEngine): void {
  host.intent("sessions.viewing", z.object({ viewer: z.string(), sessionID: z.string().optional() }), ({ viewer, sessionID }) => {
    engine.attention.view(viewer, sessionID);
    return null;
  });
  host.intent("session.preview.start", z.object({ id: z.string(), name: z.string().optional() }), async ({ id, name }) => {
    const server = await engine.previews.start(id, name);
    if (server.status === "running" && server.url !== undefined) engine.previews.open(id, server.url);
    return server;
  });
  host.intent("session.preview.stop", z.object({ id: z.string(), name: z.string().optional() }), ({ id, name }) => {
    engine.previews.stop(id, name);
    return null;
  });
  host.intent("sessions.focus", z.object({ focused: z.boolean() }), ({ focused }) => {
    engine.attention.focus(focused);
    return null;
  });

  host.intent("sessions.close", z.object({ id: z.string(), discardWorktree: z.boolean().optional() }), ({ id, discardWorktree }) =>
    engine.close(id, discardWorktree === true));

  host.intent("session.submit", z.object({
    id: z.string(), text: z.string(), images: z.array(image), now: z.boolean().optional(),
    display: z.string().optional(), pastes: z.record(z.string(), z.string()).optional(),
    files: z.array(z.string()).optional(), snippets: z.array(snippet).optional(),
  }), ({ id, text, images, now, display, pastes, files, snippets }): NativeCommand | null =>
    engine.need(id).submit(text, images, {
      now: now === true, ...(display !== undefined ? { display } : {}), ...(pastes !== undefined ? { pastes } : {}),
      ...(files !== undefined ? { files } : {}), ...(snippets !== undefined ? { snippets } : {}),
    }) ?? null);
  host.intent("session.send", z.object({ id: z.string(), text: z.string(), images: z.array(image) }), ({ id, text, images }) => {
    engine.need(id).send(text, images);
    return null;
  });
  host.intent("session.addDirectory", z.object({ id: z.string(), path: z.string() }), ({ id, path }) => {
    engine.need(id).addDirectory(path);
    return null;
  });
  host.intent("session.mcpApproval", z.object({ id: z.string(), requestID: z.string(), choice: z.enum(["use", "useAll", "reject"]) }),
    ({ id, requestID, choice }) => {
      engine.need(id).resolveMcpApproval(requestID, choice);
      return null;
    });
  host.intent("session.interrupt", byID, ({ id }) => {
    engine.need(id).interrupt();
    return null;
  });
  host.intent("session.externalEditor", z.object({ id: z.string(), text: z.string() }), async ({ id, text }) => {
    await engine.need(id).editExternally(text);
    return null;
  });
  host.intent("session.respond", z.object({ id: z.string(), requestID: z.string(), answer: permissionAnswer }), (args) => {
    engine.need(args.id).respond(args.requestID, args.answer);
    return null;
  });
  host.intent("session.answer", z.object({ id: z.string(), requestID: z.string(), answer }), (args) => {
    engine.need(args.id).answer(args.requestID, args.answer);
    return null;
  });
  host.intent("session.setModel", z.object({ id: z.string(), value: z.string(), carry: composerCarry.optional() }), ({ id, value, carry }) => {
    engine.need(id).setModel(value, carry);
    return null;
  });
  host.intent("session.setOption", z.object({ id: z.string(), configID: z.string(), value: z.string() }), ({ id, configID, value }) => {
    engine.need(id).setOption(configID, value);
    return null;
  });
  host.intent("session.setEffort", byValue, ({ id, value }) => {
    engine.need(id).setEffort(value);
    return null;
  });
  host.intent("session.setPermissionMode", byValue, ({ id, value }) => {
    engine.need(id).setPermissionMode(value);
    return null;
  });
  host.intent("session.rename", z.object({ id: z.string(), title: z.string() }), ({ id, title }) => {
    engine.need(id).rename(title);
    return null;
  });
  host.intent("session.sendQueuedNow", byMessage, ({ id, messageID }) => {
    engine.need(id).controller.sendQueuedNow(messageID);
    return null;
  });
  host.intent("session.editQueued", byMessage, ({ id, messageID }) => engine.need(id).editQueued(messageID) ?? null);
  host.intent("session.dropQueued", byMessage, ({ id, messageID }) => {
    engine.need(id).controller.takeQueued(messageID);
    return null;
  });
  host.intent("session.addNotice", z.object({ id: z.string(), notice }), (args) => {
    engine.need(args.id).addNotice(args.notice);
    return null;
  });
  host.intent("session.history", byID, ({ id }) => engine.resumableHistory(id));
  host.intent("session.resume", z.object({ id: z.string(), entry: historyEntry }), ({ id, entry }) => {
    engine.need(id).requestResume(entry);
    return null;
  });
  host.intent("session.fork", z.object({ id: z.string(), beforeItemID: z.string().optional() }), ({ id, beforeItemID }) => {
    engine.need(id).fork(beforeItemID);
    return null;
  });
  host.intent("session.rewindPoints", byID, ({ id }) => engine.rewindPoints(id));
  host.intent("session.rewindPreview", z.object({ id: z.string(), itemID: z.string() }), ({ id, itemID }) => engine.rewindPreview(id, itemID));
  host.intent("session.rewind", z.object({ id: z.string(), itemID: z.string(), scope: z.enum(REWIND_SCOPES) }), async ({ id, itemID, scope }) => {
    await engine.rewind(id, itemID, scope);
    return null;
  });
  host.intent("session.card", z.object({ id: z.string(), card: z.enum(SESSION_CARDS) }), ({ id, card }) => {
    void engine.showCard(engine.need(id), card, `/${card}`);
    return null;
  });
  host.intent("session.planMeters", byID, ({ id }) => engine.planMeters(id));
  host.intent("session.panel", z.object({ id: z.string(), panel: z.enum(SESSION_PANELS), row: z.string().optional(), argument: z.string().optional() }),
    ({ id, panel, row, argument }) => engine.panel(id, panel, row, argument));
  host.intent("session.panelAction", z.object({ id: z.string(), panel: z.enum(SESSION_PANELS), rowID: z.string() }), ({ id, panel, rowID }) => engine.panelAction(id, panel, rowID));
  host.intent("session.stopBackground", z.object({ id: z.string(), taskID: z.string() }), ({ id, taskID }) => {
    engine.need(id).stopBackground(taskID);
    return null;
  });
  host.intent("session.backgroundOutput", z.object({ id: z.string(), taskID: z.string() }), async ({ id, taskID }) => {
    const output = await engine.need(id).backgroundOutput(taskID);
    return output.truncated ? output : { text: output.text };
  });
  host.intent("session.subagentTranscript", z.object({ id: z.string(), toolUseID: z.string() }), ({ id, toolUseID }) => engine.need(id).subagentItems(toolUseID));
  host.intent("session.files", z.object({ id: z.string(), query: z.string() }), ({ id, query }) => engine.fileCandidates(id, query));
  host.intent("session.aside", z.object({ id: z.string(), question: z.string() }), ({ id, question }) => {
    void engine.need(id).askAside(question);
    return null;
  });
  host.intent("session.aside.clear", byID, ({ id }) => {
    engine.need(id).clearAsides();
    return null;
  });
  host.intent("session.peers", z.object({ id: z.string(), query: z.string() }), ({ id, query }) => engine.peerCandidates(id, query));
  host.intent("session.peerSnippet", z.object({ id: z.string(), peerID: z.string() }), ({ id, peerID }) => engine.peerSnippet(id, peerID));
  host.intent("session.promptHistory", z.object({ id: z.string(), scope: z.enum(["project", "everywhere"]).optional() }),
    ({ id, scope }) => engine.need(id).promptHistory(scope ?? "project"));
  host.intent("session.items", byID, ({ id }): SessionItemsSnapshot => engine.need(id).itemsSnapshot());
  host.intent("session.changes.watch", z.object({ id: z.string(), viewer: z.string(), on: z.boolean() }), ({ id, viewer, on }) => {
    engine.changes.watch(id, viewer, on);
    return null;
  });
  host.intent("session.changes.scope", z.object({ id: z.string(), scope: z.string() }), ({ id, scope }) => {
    if (!isChangesScope(scope)) throw new Error(t("Unknown scope."));
    engine.changes.setScope(id, scope);
    return null;
  });
  host.intent("session.gitAction", z.object({ id: z.string(), action: z.enum(["commit"]) }), ({ id }) => {
    engine.need(id).sendAs(COMMIT_PROMPT, t("Please commit the changes."));
    return null;
  });
  const byPath = z.object({ id: z.string(), path: z.string() });
  host.intent("session.fileDiff", byPath, ({ id, path }) => engine.changes.fileDiff(id, path));
  host.intent("session.file", byPath, ({ id, path }) => engine.changes.file(id, path));
  host.intent("session.fileTree", byID, ({ id }) => engine.changes.fileTree(id));
  host.intent("session.file.save", z.object({
    id: z.string(), path: z.string(), content: z.string(), baseStamp: z.string().optional(), force: z.boolean().optional(),
  }), ({ id, path, content, baseStamp, force }) => engine.changes.saveFile(id, path, content, {
    ...(baseStamp !== undefined ? { baseStamp } : {}), ...(force !== undefined ? { force } : {}),
  }));
  host.intent("session.review.add", z.object({
    id: z.string(), path: z.string(), line: z.number().int().optional(), side: z.enum(["old", "new"]).optional(),
    lineText: z.string(), text: z.string(),
  }), ({ id, path, line, side, lineText, text }) => {
    engine.changes.addComment(id, { path, lineText, text, ...(line !== undefined ? { line } : {}), ...(side !== undefined ? { side } : {}) });
    return null;
  });
  host.intent("session.review.edit", z.object({ id: z.string(), commentID: z.string(), text: z.string() }), ({ id, commentID, text }) => {
    engine.changes.editComment(id, commentID, text);
    return null;
  });
  host.intent("session.review.remove", z.object({ id: z.string(), commentID: z.string() }), ({ id, commentID }) => {
    engine.changes.removeComment(id, commentID);
    return null;
  });
  host.intent("session.review.submit", byID, ({ id }) => {
    const session = engine.need(id);
    const comments = engine.changes.takeComments(id);
    if (comments.length > 0) session.send(reviewMessage(comments));
    return null;
  });
  host.intent("session.review.draft", byID, ({ id }) => {
    const session = engine.need(id);
    const comments = engine.changes.takeComments(id);
    if (comments.length > 0) session.injectComposer({ draft: `${reviewMessage(comments)}\n`, prepend: true });
    return null;
  });
  host.intent("session.image", z.object({ id: z.string(), imageID: z.string() }), ({ id, imageID }) => engine.need(id).image(imageID) ?? null);
}
