import { textChunks } from "../../core/data/retrieval/chunk.ts";
import type { IndexDocument } from "../../core/data/retrieval/knowledge-index.ts";
import type { KnowledgeSource } from "../../core/host/seams.ts";
import type { SessionRecord, SessionRecordTranscript, SessionRecords } from "../../../drivers/index.ts";
import type { AgentKind } from "../../../shared/session/agent-protocol.ts";
import { lastPathComponent } from "../../../shared/strings.ts";
import { fromISO, toISO } from "../../../shared/time.ts";
import { localDayTime } from "../../../shared/time-text.ts";
import { t } from "../../../shared/i18n.ts";

export const RECENT_DAYS = 90;
const DOCUMENT_FORMAT = 1;
export const HUMAN_TURN_CHARS = 4_000;
export const REPLY_CHARS = 6_000;
export const DOCUMENT_CHARS = 300_000;

const TEMP_CWD = /^\/(?:private\/)?var\/folders\/.+?\/T\//;

export type SessionTranscript = SessionRecordTranscript;

function clip(text: string, limit: number): string {
  const letters = Array.from(text);
  return letters.length <= limit ? text : `${letters.slice(0, limit).join("")} …(+${letters.length - limit}자)`;
}

function when(at: string | undefined): string {
  if (at === undefined) return "";
  const parsed = Date.parse(at);
  return Number.isNaN(parsed) ? "" : localDayTime(new Date(parsed));
}

export interface SessionMeta {
  sessionID: string;
  title: string;
  cwd?: string;
  directoryLabel: string;
  modifiedAt: number;
  agent?: AgentKind;
}

export function sessionDocument(meta: SessionMeta, transcript: SessionTranscript, hash: string): IndexDocument {
  const title = meta.title;
  const span = [when(transcript.startedAt), when(transcript.endedAt)].filter((part) => part !== "");
  const head = [
    ...(meta.cwd !== undefined ? [`폴더 ${meta.cwd}`] : []),
    ...(span.length > 0 ? [[...new Set(span)].join(" ~ ")] : []),
    `사람 턴 ${transcript.turns.length}개`,
  ].join(" · ");
  const chunks: IndexDocument["chunks"] = textChunks(title, [{ text: `${title}\n${head}` }]).map((chunk) => ({ ...chunk, dense: true }));
  let humans = 0;
  let replies = 0;
  transcript.turns.forEach((turn, index) => {
    const anchor = `t${index + 1}`;
    const stamp = when(turn.at);
    const human = clip(turn.human, HUMAN_TURN_CHARS);
    if (humans + human.length <= DOCUMENT_CHARS * 2) {
      humans += human.length;
      for (const chunk of textChunks(title, [{ heading: `${stamp === "" ? `턴 ${index + 1}` : stamp} 사람`, text: human }])) chunks.push({ ...chunk, anchor, dense: true });
    }
    const reply = clip(turn.reply, REPLY_CHARS);
    if (reply !== "" && humans + replies + reply.length <= DOCUMENT_CHARS) {
      replies += reply.length;
      for (const chunk of textChunks(title, [{ heading: `${stamp === "" ? `턴 ${index + 1}` : stamp} 답`, text: reply }])) chunks.push({ ...chunk, anchor, dense: false });
    }
  });
  return {
    source: "session", ref: meta.sessionID, title, hash,
    info: {
      type: "session", updated: toISO(new Date(meta.modifiedAt)), location: `soguem knowledge get session:${meta.sessionID}`,
      ...(meta.cwd !== undefined ? { description: meta.cwd } : {}),
    },
    chunks: chunks.map((chunk, ord) => ({ ...chunk, ord })),
  };
}

export interface SessionRecordStore {
  agent: AgentKind;
  records: SessionRecords;
}

interface Entry {
  record: SessionRecord;
  store: SessionRecordStore;
  hash: string;
}

export interface SessionSourceOptions {
  stores: () => readonly SessionRecordStore[];
  now?: () => number;
}

export function sessionKnowledgeSource(options: SessionSourceOptions): KnowledgeSource {
  const now = options.now ?? Date.now;
  let files = new Map<string, Entry>();
  const empty = new Map<string, string>();
  const metas = new Map<string, { hash: string; meta: SessionMeta }>();

  const scan = (): Map<string, Entry> => {
    const since = now() - RECENT_DAYS * 24 * 60 * 60 * 1000;
    const found = new Map<string, Entry>();
    for (const store of options.stores()) {
      for (const record of store.records.list(since)) {
        found.set(record.ref, { record, store, hash: `${DOCUMENT_FORMAT}:${record.size}:${Math.round(record.modifiedAt)}` });
      }
    }
    return found;
  };

  const metaOf = (ref: string): SessionMeta | undefined => {
    const entry = files.get(ref);
    if (entry === undefined) return undefined;
    const cached = metas.get(ref);
    if (cached !== undefined && cached.hash === entry.hash) return cached.meta;
    const { record, store } = entry;
    const head = store.records.head(record);
    const cwd = record.cwd ?? head.cwd;
    const meta: SessionMeta = {
      sessionID: ref,
      title: cached?.meta.title ?? record.title ?? head.title ?? ref.slice(0, 8),
      directoryLabel: cwd === undefined ? record.directory : lastPathComponent(cwd),
      modifiedAt: record.modifiedAt,
      agent: store.agent,
      ...(cwd !== undefined ? { cwd } : {}),
    };
    metas.set(ref, { hash: entry.hash, meta });
    return meta;
  };

  return {
    name: "session",
    get label() {
      return t("Session");
    },
    section: "session",
    onRequest: true,
    entries() {
      files = scan();
      return [...files].filter(([ref, entry]) => empty.get(ref) !== entry.hash).map(([ref, entry]) => ({ ref, hash: entry.hash }));
    },
    async load(ref) {
      const entry = files.get(ref) ?? (files = scan()).get(ref);
      if (entry === undefined) return undefined;
      const { record, store } = entry;
      const transcript = await store.records.read(record).catch(() => undefined);
      if (transcript === undefined || transcript.turns.length === 0 || (transcript.cwd !== undefined && TEMP_CWD.test(transcript.cwd))) {
        empty.set(ref, entry.hash);
        return undefined;
      }
      empty.delete(ref);
      const meta: SessionMeta = {
        sessionID: ref, title: transcript.title ?? ref.slice(0, 8), modifiedAt: record.modifiedAt, agent: store.agent,
        directoryLabel: transcript.cwd === undefined ? record.directory : lastPathComponent(transcript.cwd),
        ...(transcript.cwd !== undefined ? { cwd: transcript.cwd } : {}),
      };
      metas.set(ref, { hash: entry.hash, meta });
      return sessionDocument(meta, transcript, entry.hash);
    },
    target(ref) {
      const meta = metaOf(ref);
      if (meta === undefined) return { section: "session" };
      return {
        section: "session",
        args: {
          pastSessionID: meta.sessionID, title: meta.title, directoryLabel: meta.directoryLabel, modifiedAt: String(Math.round(meta.modifiedAt)),
          ...(meta.cwd !== undefined ? { cwd: meta.cwd } : {}),
          ...(meta.agent !== undefined ? { agent: meta.agent } : {}),
        },
      };
    },
    describe(_ref, info) {
      const at = info.updated === undefined ? undefined : localDayTime(fromISO(info.updated));
      const folder = info.description === undefined ? undefined : lastPathComponent(info.description);
      const parts = [folder, at].filter((part): part is string => part !== undefined && part !== "");
      return parts.length === 0 ? undefined : parts.join(" · ");
    },
  };
}
