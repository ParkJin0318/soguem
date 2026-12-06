import { readFileSync } from "node:fs";
import { chunkKey, documentID, type KnowledgeIndex, type StoredChunk } from "../data/retrieval/knowledge-index.ts";
import type { Embedder } from "../data/retrieval/embedder.ts";
import type { KnowledgeSource } from "../host/seams.ts";
import type { KnowledgeSourceName } from "../../../shared/protocol/knowledge.ts";
import type {
  AppKnowledgeLink, AppKnowledgeLinks, AppKnowledgeNear, AppKnowledgePair, AppKnowledgePairSide, KnowledgeFrame, KnowledgeLinksArgs, KnowledgePairsArgs,
} from "../../../tools/src/app/protocol.ts";
import { describeError } from "../../../shared/strings.ts";

const NEAR_DEFAULT = 5;
const NEAR_SCAN = 40;
const PAIRS_MIN = 0.8;
const PAIRS_LIMIT = 500;

export interface NeighborContext {
  readonly index: KnowledgeIndex;
  embedder(): Embedder | undefined;
  source(name: KnowledgeSourceName): KnowledgeSource | undefined;
}

export class KnowledgeNeighbors {
  constructor(private readonly context: NeighborContext) {}

  private frameFor(source: KnowledgeSourceName, args: KnowledgeFrame): KnowledgeFrame {
    if (args.frameHeadings !== undefined || args.frameHeadTypes !== undefined) return args;
    return this.context.source(source)?.graph?.frame?.() ?? {};
  }

  private framed(frame: KnowledgeFrame, chunk: { title: string; heading: string; type?: string }): boolean {
    if ((frame.frameHeadings ?? []).some((name) => chunk.heading === `${chunk.title} > ${name}`)) return true;
    return chunk.type !== undefined && (frame.frameHeadTypes ?? []).includes(chunk.type) && chunk.heading === chunk.title;
  }

  private resolveID(text: string): string | undefined {
    if (this.context.index.document(text) !== undefined) return text;
    const wiki = this.context.source("wiki");
    const ref = wiki?.resolve?.(text.replace(/^wiki:/, ""));
    return ref === undefined ? undefined : documentID("wiki", ref);
  }

  private async vectorsOf(chunks: readonly { id?: number; key?: string; heading: string; text: string }[]): Promise<(Float32Array | undefined)[]> {
    const index = this.context.index;
    const out: (Float32Array | undefined)[] = chunks.map((chunk) => (chunk.id === undefined ? undefined : index.vectorOf(chunk.id)));
    const missing = chunks.map((chunk, at) => ({ chunk, at })).filter(({ at }) => out[at] === undefined);
    const embedder = this.context.embedder();
    if (missing.length === 0 || embedder === undefined) return out;
    const vectors = await embedder.documents(missing.map(({ chunk }) => ({ heading: chunk.heading, text: chunk.text })));
    missing.forEach(({ at }, i) => { out[at] = vectors[i]; });
    const stored = missing.filter(({ chunk }) => chunk.key !== undefined).map(({ chunk, at }) => ({ key: chunk.key!, vector: out[at]! }));
    if (stored.length > 0) index.putVectors(stored);
    return out;
  }

  async links(args: KnowledgeLinksArgs): Promise<AppKnowledgeLinks> {
    const index = this.context.index;
    const k = args.k ?? NEAR_DEFAULT;
    let selfID: string | undefined;
    let title = "";
    let chunks: { id?: number; key?: string; heading: string; text: string }[];
    let outgoing: AppKnowledgeLink[] = [];
    let incoming: AppKnowledgeLink[] = [];
    let selfType: string | undefined;
    const titleOf = (id: string) => index.document(id)?.title ?? id.replace(/^[a-z]+:/, "");
    if (args.file !== undefined) {
      let text: string;
      try {
        text = readFileSync(args.file, "utf8");
      } catch (error) {
        throw new Error(`파일을 읽지 못했습니다: ${args.file} (${describeError(error)})`);
      }
      const doc = this.context.source("wiki")?.graph?.parse(args.file, text);
      if (doc === undefined) throw new Error(`위키 문서(마크다운·HTML)가 아닙니다: ${args.file}`);
      title = doc.title;
      chunks = doc.chunks.filter((chunk) => chunk.dense).map((chunk) => ({ heading: chunk.heading, text: chunk.text }));
      selfType = doc.info.type;
      const known = this.resolveID(args.id ?? "");
      if (known !== undefined) selfID = known;
    } else {
      const id = args.id === undefined ? undefined : this.resolveID(args.id);
      if (id === undefined) throw new Error(`색인에 없는 문서입니다: ${args.id ?? "(없음)"} — wiki:<경로>·vault 상대 경로·slug 나 --file 을 주십시오`);
      selfID = id;
      title = titleOf(id);
      selfType = index.document(id)?.info.type;
      chunks = index.documentChunks(id).filter((chunk) => chunk.dense).map((chunk) => ({ id: chunk.id, key: chunkKey(chunk.heading, chunk.text), heading: chunk.heading, text: chunk.text }));
      const [source, ...rest] = id.split(":");
      const linked = this.context.source(source as KnowledgeSourceName)?.graph?.links(rest.join(":"));
      if (linked !== undefined) {
        outgoing = linked.outgoing.map((link) => ({
          id: documentID(source!, link.ref), title: titleOf(documentID(source!, link.ref)),
          ...(link.rel === undefined ? {} : { rel: link.rel }), ...(link.missing === true ? { missing: true } : {}),
        }));
        incoming = linked.incoming.map((link) => ({ id: documentID(source!, link.ref), title: titleOf(documentID(source!, link.ref)), ...(link.rel === undefined ? {} : { rel: link.rel }) }));
      }
    }
    const linkedIDs = new Set([...outgoing, ...incoming].map((link) => link.id));
    if (selfID !== undefined) linkedIDs.add(selfID);
    if (this.context.embedder() === undefined && chunks.every((chunk) => chunk.id === undefined || index.vectorOf(chunk.id) === undefined)) {
      return { ...(selfID === undefined ? {} : { id: selfID }), title, outgoing, incoming, near: [], note: "임베딩 모델이 없어 가까운 쪽을 셀 수 없습니다." };
    }
    const vectors = await this.vectorsOf(chunks);
    const best = new Map<string, AppKnowledgeNear>();
    const candidates = new Map<number, StoredChunk>();
    const frame = this.frameFor("wiki", args);
    chunks.forEach((chunk, at) => {
      const vector = vectors[at];
      if (vector === undefined) return;
      const mineFramed = this.framed(frame, { title, heading: chunk.heading, ...(selfType === undefined ? {} : { type: selfType }) });
      for (const hit of index.denseScored(vector, NEAR_SCAN, ["wiki"])) {
        const found = candidates.get(hit.id) ?? index.chunks([hit.id]).get(hit.id);
        if (found === undefined) continue;
        candidates.set(hit.id, found);
        if (linkedIDs.has(found.docID)) continue;
        if (mineFramed && this.framed(frame, { title: found.title, heading: found.heading, ...(found.info.type === undefined ? {} : { type: found.info.type }) })) continue;
        const previous = best.get(found.docID);
        if (previous !== undefined && previous.score >= hit.score) continue;
        best.set(found.docID, {
          id: found.docID, title: found.title, score: Math.round(hit.score * 1000) / 1000, heading: chunk.heading, otherHeading: found.heading,
          ...(found.info.location === undefined ? {} : { location: found.info.location }),
        });
      }
    });
    const near = [...best.values()].sort((a, b) => b.score - a.score).slice(0, k);
    const stats = index.stats();
    const waiting = stats.denseChunks - stats.embeddedChunks;
    const note = vectors.some((vector) => vector === undefined) ? "벡터를 아직 채우는 중인 절이 있어 그 절은 견주지 않았습니다."
      : waiting > 0 ? `다른 쪽의 벡터를 아직 채우는 중이라(${waiting}개) 가까운 쪽이 빠질 수 있습니다. 바로 채우려면 soguem knowledge sync --wait 를 부릅니다.`
      : undefined;
    return { ...(selfID === undefined ? {} : { id: selfID }), title, outgoing, incoming, near, ...(note === undefined ? {} : { note }) };
  }

  async pairs(args: KnowledgePairsArgs): Promise<AppKnowledgePair[]> {
    const index = this.context.index;
    const min = args.min ?? PAIRS_MIN;
    const source = args.source ?? "wiki";
    const skip = new Set(args.skipHeadings ?? []);
    const info = new Map<number, StoredChunk>();
    const accept = (id: number): boolean => {
      const chunk = info.get(id) ?? index.chunks([id]).get(id);
      if (chunk === undefined || chunk.source !== source) return false;
      info.set(id, chunk);
      const last = chunk.heading.split(" > ").at(-1)?.trim() ?? "";
      return !skip.has(last);
    };
    const side = (chunk: StoredChunk): AppKnowledgePairSide => ({
      id: chunk.docID, title: chunk.title, heading: chunk.heading, ...(chunk.info.type === undefined ? {} : { type: chunk.info.type }),
    });
    const frame = this.frameFor(source, args);
    const framed = (id: number): boolean => {
      const chunk = info.get(id);
      return chunk !== undefined && this.framed(frame, { title: chunk.title, heading: chunk.heading, ...(chunk.info.type === undefined ? {} : { type: chunk.info.type }) });
    };
    const bothFramed = (frame.frameHeadings?.length ?? 0) + (frame.frameHeadTypes?.length ?? 0) === 0 ? undefined : (a: number, b: number) => framed(a) && framed(b);
    const limit = args.limit ?? PAIRS_LIMIT;
    let found = await index.densePairs(min, accept, args.perDocument === true ? Number.MAX_SAFE_INTEGER : limit, bothFramed);
    if (args.perDocument === true) {
      const seen = new Set<string>();
      found = found.filter((pair) => {
        const docs = [info.get(pair.a)!.docID, info.get(pair.b)!.docID].sort().join("\n");
        if (seen.has(docs)) return false;
        seen.add(docs);
        return true;
      }).slice(0, limit);
    }
    return found.map((pair) => ({
      score: Math.round(pair.score * 1000) / 1000, a: side(info.get(pair.a)!), b: side(info.get(pair.b)!),
    }));
  }
}
