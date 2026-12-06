import { createHash } from "node:crypto";
import { markdownChunks, textChunks } from "../../core/data/retrieval/chunk.ts";
import type { IndexDocument } from "../../core/data/retrieval/knowledge-index.ts";
import type { KnowledgeSource } from "../../core/host/seams.ts";
import type { Meeting } from "./meeting.ts";
import { fromISO } from "../../../shared/time.ts";
import { localDayTime } from "../../../shared/time-text.ts";
import { t } from "../../../shared/i18n.ts";

const TRANSCRIPT_ANCHOR = "transcript";

const DOCUMENT_FORMAT = 2;

function hash(meeting: Meeting): string {
  return createHash("sha256").update(`${DOCUMENT_FORMAT}\n${meeting.title}\n${meeting.summary}\n${meeting.transcript}`).digest("hex");
}

function indexable(meeting: Meeting): boolean {
  return meeting.summary.trim() !== "" || meeting.transcript.trim() !== "";
}

export function meetingDocument(meeting: Meeting): IndexDocument {
  const summary = markdownChunks(meeting.summary, meeting.title).chunks.map((chunk) => ({ ...chunk, heading: chunk.heading, dense: true }));
  const transcript = textChunks(meeting.title, [{ heading: "전사", text: meeting.transcript }]).map((chunk) => ({ ...chunk, anchor: TRANSCRIPT_ANCHOR, dense: false }));
  const chunks = [...summary, ...transcript].map((chunk, ord) => ({ ...chunk, ord }));
  const at = meeting.startedAt ?? meeting.scheduledAt;
  return {
    source: "meeting", ref: meeting.id, title: meeting.title, hash: hash(meeting),
    info: { type: "meeting", updated: at, location: `soguem meeting show ${meeting.id}` },
    chunks,
  };
}

export function meetingKnowledgeSource(meetings: () => Promise<readonly Meeting[] | undefined>): KnowledgeSource {
  return {
    name: "meeting",
    get label() {
      return t("Meeting");
    },
    section: "meetings",
    async entries() {
      return ((await meetings()) ?? []).filter(indexable).map((meeting) => ({ ref: meeting.id, hash: hash(meeting) }));
    },
    async load(ref) {
      const meeting = ((await meetings()) ?? []).find((candidate) => candidate.id === ref);
      return meeting === undefined || !indexable(meeting) ? undefined : meetingDocument(meeting);
    },
    target: (ref) => ({ section: "meetings", args: { meetingID: ref } }),
    locate: (ref, anchor) => (anchor === TRANSCRIPT_ANCHOR ? `soguem meeting show ${ref.slice(0, 8)} --part transcript` : undefined),
    describe: (_ref, info) => (info.updated === undefined ? undefined : localDayTime(fromISO(info.updated))),
  };
}
