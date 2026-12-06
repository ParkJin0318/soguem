import { closeEvalDatabase, evalConnection, evalIndex, restoreEvalDump } from "./eval-database.ts";
import { Database } from "bun:sqlite";
import { EmbeddingQueue, syncSource } from "../../core/data/retrieval/indexer.ts";
import { LlamaServer } from "../../core/data/llama/llama-server.ts";
import { LlamaEmbedder } from "../../core/data/llama/embedding.ts";
import { EMBEDDING_MODEL, modelPath } from "../../core/data/llama/models.ts";
import { meetingSchema } from "../../feature/meetings/meeting.ts";
import { meetingDocument } from "../../feature/meetings/knowledge-source.ts";

const args = process.argv.slice(2);
const flag = (name: string): string | undefined => {
  const at = args.indexOf(name);
  return at >= 0 ? args[at + 1] : undefined;
};
const dbPath = flag("--db");
if (dbPath === undefined) throw new Error("--db <soguem.dump 나 soguem.sqlite3 사본> 을 주십시오");

const rows: (kind: string) => unknown[] = dbPath.endsWith(".dump")
  ? (() => {
    restoreEvalDump(dbPath);
    return (kind: string) => evalConnection().query<{ doc: string }>("SELECT doc FROM public.entities WHERE kind = $1", [kind]).map((row) => JSON.parse(row.doc));
  })()
  : (() => {
    const db = new Database(dbPath, { readonly: true });
    return (kind: string) => (db.query("SELECT json FROM entities WHERE kind = ?1").all(kind) as { json: string }[]).map((row) => JSON.parse(row.json));
  })();
const meetings = rows("meeting").flatMap((raw) => {
  const parsed = meetingSchema.safeParse(raw);
  return parsed.success ? [parsed.data] : [];
}).sort((a, b) => (b.startedAt ?? b.scheduledAt).localeCompare(a.startedAt ?? a.scheduledAt));
const indexable = meetings.filter((meeting) => meeting.summary.trim() !== "" || meeting.transcript.trim() !== "");
console.log(`미팅 ${meetings.length}건(색인 ${indexable.length}건)`);

const embedServer = new LlamaServer({ name: "eval-m-embed", model: EMBEDDING_MODEL, modelPath: () => modelPath(EMBEDDING_MODEL)! });
const embedder = new LlamaEmbedder(embedServer);
const index = evalIndex("meetings_index");
const byID = new Map(indexable.map((meeting) => [meeting.id, meeting]));
await syncSource(index, "meeting", indexable.map((meeting) => ({ ref: meeting.id, hash: meetingDocument(meeting).hash })), (ref) => meetingDocument(byID.get(ref)!));
const pending = index.pendingEmbeddings(1_000_000).length;
const started = performance.now();
await new EmbeddingQueue({ index, embedder: () => embedder, duty: 1 }).kick();
console.log(`임베딩 ${pending}조각 ${Math.round((performance.now() - started) / 100) / 10}초`, index.stats());

embedServer.close();
index.close();
closeEvalDatabase();
