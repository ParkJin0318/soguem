import { existsSync, realpathSync } from "node:fs";
import { join } from "node:path";
import { z } from "zod";
import { KnowledgeIndex, documentID, type DocumentInfo, type StoredChunk } from "../data/retrieval/knowledge-index.ts";
import { EmbeddingQueue, syncSource } from "../data/retrieval/indexer.ts";
import { search as searchIndex, snippet, type SearchHit } from "../data/retrieval/search.ts";
import { adoptLegacyModels } from "../data/llama/models.ts";
import { adoptLegacyDerived } from "../data/derived-index.ts";
import type { AppHost } from "../host/host.ts";
import type { BaseServices } from "../host/services.ts";
import type { KnowledgeSeam, KnowledgeSource, MeetingsSeam } from "../host/seams.ts";
import { SESSION_ENGINE, type SessionEngine } from "../session/engine.ts";
import { packDirectory } from "../session/packs.ts";
import type { KnowledgeGateContext } from "./gate.ts";
import { KNOWLEDGE_EXTENSION, KnowledgeExtension } from "./extension.ts";
import { LlamaModels, type KnowledgeModels } from "./models.ts";
import { KnowledgeNeighbors } from "./neighbors.ts";
import { LIBRARY_SOURCE, LibraryCollections, LibrarySource, checkCollectionName, libraryPrefix, type LibraryCollection } from "./library.ts";
import {
  APP_OPERATIONS, type AppKnowledgeDocument, type AppKnowledgeHit, type AppKnowledgeLinks, type AppKnowledgePair, type AppKnowledgeSearch, type AppKnowledgeSync,
  type AppLibraryCollection, type AppLibraryRemove,
  type KnowledgeLinksArgs, type KnowledgePairsArgs, type KnowledgeSyncArgs,
} from "../../../tools/src/app/protocol.ts";
import {
  KNOWLEDGE_SOURCES, KNOWLEDGE_TOPIC, type KnowledgeIndexStatus, type KnowledgeSearchArgs, type KnowledgeSearchValue, type KnowledgeStateValue,
} from "../../../shared/protocol/knowledge.ts";
import { queryTerms } from "../data/retrieval/marks.ts";
import { hitValue, searchValue } from "./presentation.ts";
import { describeError } from "../../../shared/strings.ts";
import { WtError } from "../../../shared/protocol/cli-errors.ts";
import type { CliCall } from "../../../shared/protocol/daemon.ts";
import { t } from "../../../shared/i18n.ts";

export const KNOWLEDGE_MODULE = "knowledge";
export const KNOWLEDGE_PACK = "soguem-knowledge";
const INITIAL_SYNC_DELAY_MS = 20_000;
const CHANGE_QUIET_MS = 5_000;
const PERIODIC_SYNC_MS = 15 * 60_000;
const BATTERY_CHECK_MS = 60_000;
export const DOCUMENT_PAGE_CHARS = 20_000;
const EXCERPT_CHARS = 320;
const SYNC_WAIT_MS = 120_000;
const SYNC_BATCH = 32;
const WITHIN_DOCUMENTS = 20_000;

export interface KnowledgeOptions {
  index?: KnowledgeIndex;
  models?: KnowledgeModels;
  onBattery?: () => boolean;
  initialSyncDelayMs?: number;
  changeQuietMs?: number;
  duty?: number;
  sleep?: (ms: number) => Promise<void>;
}

function batteryPower(): boolean {
  const out = Bun.spawnSync(["pmset", "-g", "ps"], { stdout: "pipe", stderr: "ignore" }).stdout.toString();
  return out.includes("'Battery Power'");
}

function openIndex(host: AppHost): KnowledgeIndex {
  const index = KnowledgeIndex.open(host.store.connection);
  if (host.dataDirectory === undefined) return index;
  try {
    const legacy = adoptLegacyDerived(index, host.dataDirectory);
    if (legacy.adopted > 0 || legacy.removed.length > 0) {
      console.error(`[knowledge] 예전 SQLite 색인을 거뒀습니다: 벡터 ${legacy.adopted}개를 넘겨받고 ${legacy.removed.join(", ")} 지움`);
    }
  } catch (error) {
    console.error(`[knowledge] 예전 SQLite 색인을 거두지 못했습니다: ${describeError(error)}`);
  }
  return index;
}

export function install(host: AppHost, options: KnowledgeOptions = {}): KnowledgeModule {
  return new KnowledgeModule(host, options);
}

export class KnowledgeModule implements KnowledgeSeam {
  readonly name = KNOWLEDGE_MODULE;
  private readonly indexValue: KnowledgeIndex;
  private readonly models: KnowledgeModels;
  private readonly sources = new Map<KnowledgeSource["name"], KnowledgeSource>();
  private readonly queue: EmbeddingQueue;
  private readonly timers = new Map<string, ReturnType<typeof setTimeout>>();
  private periodic: ReturnType<typeof setInterval> | undefined;
  private initial: ReturnType<typeof setTimeout> | undefined;
  private syncing = new Map<string, Promise<void>>();
  private battery: { at: number; value: boolean } | undefined;
  private searching = 0;
  private wikiRoot: string | undefined;
  packDirectory: string | undefined;
  private closed = false;
  private readonly neighbors: KnowledgeNeighbors;
  private readonly library: LibrarySource;

  constructor(private readonly host: AppHost, private readonly options: KnowledgeOptions) {
    this.models = options.models ?? new LlamaModels();
    this.indexValue = options.index ?? openIndex(host);
    this.queue = new EmbeddingQueue({
      index: this.indexValue,
      embedder: () => this.models.embedder(),
      pauseReason: () => this.pauseReason(),
      yielding: () => this.searching > 0,
      ...(options.duty !== undefined ? { duty: options.duty } : {}),
      ...(options.sleep !== undefined ? { sleep: options.sleep } : {}),
      onChange: () => this.publish(),
      onError: (error) => console.error(`[knowledge] 임베딩 실패: ${describeError(error)}`),
    });
    this.neighbors = new KnowledgeNeighbors({ index: this.indexValue, embedder: () => this.models.embedder(), source: (name) => this.sources.get(name) });
    this.library = new LibrarySource(new LibraryCollections(host.store));
    if (this.library.collections.list().length > 0) this.sources.set(LIBRARY_SOURCE, this.library);
    const sources = z.array(z.enum(KNOWLEDGE_SOURCES)).optional();
    const searchArgs = z.object({
      query: z.string(), sources, k: z.number().int().positive().max(50).optional(), rerank: z.boolean().optional(), fresh: z.boolean().optional(),
      within: z.string().optional(),
    });
    const getArgs = z.object({ id: z.string(), offset: z.number().int().nonnegative().optional() });
    host.intent("knowledge.search", searchArgs, async (args): Promise<KnowledgeSearchValue> => {
      const found = await this.search(args);
      const terms = queryTerms(args.query);
      const hits = found.hits.map((hit) => hitValue(hit, this.sources.get(hit.source), terms));
      return searchValue(found, hits, args.sources?.length === 1, (name) => this.sources.get(name)?.section);
    });
    host.intent("knowledge.get", getArgs, ({ id, offset }) => this.document(id, offset) ?? null);
    host.cli(APP_OPERATIONS.knowledgeSearch, searchArgs, (args) => this.search(args));
    host.cli(APP_OPERATIONS.knowledgeGet, getArgs, ({ id, offset }) => {
      const doc = this.document(id, offset);
      if (doc === undefined) throw new WtError(`색인에 없는 문서입니다: ${id}`, { hint: "search 결과의 id 를 그대로 넘긴다." });
      return doc;
    });
    host.cli(APP_OPERATIONS.knowledgeStatus, z.object({}).passthrough(), () => this.status());
    const frame = { frameHeadings: z.array(z.string()).optional(), frameHeadTypes: z.array(z.string()).optional() };
    const linksArgs = z.object({ id: z.string().optional(), file: z.string().optional(), k: z.number().int().positive().max(30).optional(), ...frame });
    host.cli(APP_OPERATIONS.knowledgeLinks, linksArgs, (args) => this.links(args));
    const pairsArgs = z.object({
      min: z.number().min(0).max(1).optional(), source: z.enum(KNOWLEDGE_SOURCES).optional(),
      skipHeadings: z.array(z.string()).optional(), perDocument: z.boolean().optional(), limit: z.number().int().positive().max(20000).optional(), ...frame,
    });
    host.cli(APP_OPERATIONS.knowledgePairs, pairsArgs, (args) => this.pairs(args));
    host.cli(APP_OPERATIONS.knowledgeSync, z.object({ sources, wait: z.boolean().optional() }), (args) => this.syncNow(args));
    host.cli(APP_OPERATIONS.knowledgeLibraryAdd, z.object({ name: z.string(), root: z.string(), label: z.string().optional() }), (args) => this.addCollection(args));
    host.cli(APP_OPERATIONS.knowledgeLibraryRemove, z.object({ name: z.string() }), ({ name }) => this.removeCollection(name));
    host.cli(APP_OPERATIONS.knowledgeLibraryList, z.object({}).passthrough(), () => this.collections());
  }

  private index(): KnowledgeIndex {
    return this.indexValue;
  }

  bootstrapped(): void {
    this.publish();
    this.initial = setTimeout(() => {
      this.initial = undefined;
      const adopting = this.options.models === undefined ? adoptLegacyModels().catch(() => []) : Promise.resolve([]);
      void adopting.then(() => this.syncAll()).then(() => this.indexValue.releaseGarbage());
    }, this.options.initialSyncDelayMs ?? INITIAL_SYNC_DELAY_MS);
    this.periodic = setInterval(() => { void this.syncAll(); }, PERIODIC_SYNC_MS);
    (this.periodic as { unref?: () => void }).unref?.();
  }

  assembled(services: BaseServices): void {
    const vault = services.wiki?.vaultRoot;
    this.wikiRoot = vault === undefined ? undefined : realOrSelf(existsSync(join(vault, "wiki")) ? join(vault, "wiki") : vault);
    this.packDirectory = packDirectory(services.packsRoot, KNOWLEDGE_PACK);
    this.host.module<SessionEngine>(SESSION_ENGINE)?.extend(new KnowledgeExtension(this));
    void this.queue.kick();
  }

  hasSources(): boolean {
    return this.sources.size > 0;
  }

  callCli(operation: string, args: unknown, call: CliCall): Promise<unknown> {
    return this.host.callCli(operation, args, call);
  }

  gateContext(): KnowledgeGateContext {
    return {
      roots: this.wikiRoot === undefined ? [] : [this.wikiRoot], hasWiki: this.sources.has("wiki"),
      hasMeeting: this.sources.has("meeting"),
    };
  }

  reload(): void {
    this.publish();
  }

  shutdown(): void {
    this.closed = true;
    this.queue.stop();
    if (this.initial !== undefined) clearTimeout(this.initial);
    if (this.periodic !== undefined) clearInterval(this.periodic);
    for (const timer of this.timers.values()) clearTimeout(timer);
    this.timers.clear();
    this.host.module<SessionEngine>(SESSION_ENGINE)?.unextend(KNOWLEDGE_EXTENSION);
    this.models.close();
    this.indexValue.close();
  }

  register(source: KnowledgeSource): void {
    this.sources.set(source.name, source);
    this.publish();
  }

  unregister(name: KnowledgeSource["name"]): void {
    this.sources.delete(name);
    this.publish();
  }

  changed(name: KnowledgeSource["name"]): void {
    if (this.closed) return;
    const pending = this.timers.get(name);
    if (pending !== undefined) clearTimeout(pending);
    const timer = setTimeout(() => {
      this.timers.delete(name);
      void this.syncSource(name);
    }, this.options.changeQuietMs ?? CHANGE_QUIET_MS);
    (timer as { unref?: () => void }).unref?.();
    this.timers.set(name, timer);
  }

  documents(name: KnowledgeSource["name"]): number {
    return this.index().stats().documents[name] ?? 0;
  }

  async syncAll(): Promise<void> {
    if (this.closed) return;
    for (const name of KNOWLEDGE_SOURCES) {
      if (this.sources.has(name)) await this.syncSource(name);
      else if (this.index().hashes(name).size > 0) await syncSource(this.index(), name, [], () => undefined);
    }
  }

  async syncSource(name: KnowledgeSource["name"]): Promise<void> {
    const running = this.syncing.get(name);
    if (running !== undefined) {
      await running;
      return this.syncSource(name);
    }
    const task = this.runSync(name).finally(() => { this.syncing.delete(name); });
    this.syncing.set(name, task);
    await task;
  }

  private async runSync(name: KnowledgeSource["name"]): Promise<void> {
    const source = this.sources.get(name);
    if (source === undefined || this.closed) return;
    try {
      const entries = await source.entries();
      const result = await syncSource(this.index(), name, entries, (ref) => source.load(ref));
      if (result.added + result.changed + result.removed > 0) this.publish();
    } catch (error) {
      console.error(`[knowledge] ${source.label} 색인 실패: ${describeError(error)}`);
      return;
    }
    void this.queue.kick();
  }

  private pauseReason(): string | undefined {
    const meetings = this.host.module<MeetingsSeam>("meetings");
    if (meetings?.isRecording() === true || meetings?.isProcessing() === true) {
      return t("Waiting while a meeting is being recorded or processed.");
    }
    const now = Date.now();
    if (this.battery === undefined || now - this.battery.at > BATTERY_CHECK_MS) {
      this.battery = { at: now, value: (this.options.onBattery ?? batteryPower)() };
    }
    return this.battery.value ? t("Running on battery. Continues when you plug in power.") : undefined;
  }

  async search(args: KnowledgeSearchArgs): Promise<AppKnowledgeSearch> {
    if (args.fresh === true) await this.syncNow({ ...(args.sources === undefined ? {} : { sources: args.sources }) });
    this.searching += 1;
    try {
      return await this.runSearch(args);
    } finally {
      this.searching -= 1;
    }
  }

  private async runSearch(args: KnowledgeSearchArgs): Promise<AppKnowledgeSearch> {
    const query = args.query.trim();
    if (query === "") return { hits: [], mode: "lexical", reranked: false };
    const index = this.index();
    let within: string[] | undefined;
    if (args.within !== undefined && args.within.trim() !== "") {
      within = await this.resolveWithin(args.within.trim());
      if (within === undefined) {
        return { hits: [], mode: "lexical", reranked: false, note: `「${args.within}」에 맞는 문서가 없습니다. 미팅은 meeting:<id 앞 8자>, 세션은 session:<id 앞 8자>, 위키는 vault 상대 경로로 준다.` };
      }
    }
    const sources = within !== undefined ? [index.document(within[0]!)!.source]
      : (args.sources ?? KNOWLEDGE_SOURCES.filter((name) => this.sources.has(name) && this.sources.get(name)!.onRequest !== true)) as string[];
    if (sources.length === 0) {
      return {
        hits: [], mode: "lexical", reranked: false,
        note: t("Nothing to search. Turn on the wiki, meetings or sessions module."),
      };
    }
    let embedder = this.models.embedder();
    const stats = index.stats();
    if (embedder !== undefined && index.useModel(embedder.modelID, embedder.dim)) void this.queue.kick();
    if (stats.embeddedChunks === 0) embedder = undefined;
    const reranker = args.rerank === false ? undefined : this.models.reranker();
    let hits: SearchHit[];
    try {
      hits = await searchIndex(index, { ...(embedder !== undefined ? { embedder } : {}), ...(reranker !== undefined ? { reranker } : {}) }, query, {
        k: args.k ?? 10, sources, ...(args.lexicalWeight !== undefined ? { weights: [args.lexicalWeight, 1] as const } : {}),
        ...(within !== undefined ? { within } : {}),
      });
    } catch (error) {
      console.error(`[knowledge] 검색 실패, BM25 로 다시: ${describeError(error)}`);
      hits = await searchIndex(index, {}, query, { k: args.k ?? 10, sources, ...(within !== undefined ? { within } : {}) });
      embedder = undefined;
    }
    const note = embedder === undefined
      ? (this.models.embedder() === undefined
        ? t("Matched words only because there is no embedding model.")
        : t("Matched words only because vectors are still being filled in."))
      : stats.embeddedChunks < stats.denseChunks
        ? t("Filling in vectors ({embeddedChunks}/{denseChunks}).", { embeddedChunks: stats.embeddedChunks, denseChunks: stats.denseChunks })
        : undefined;
    return {
      hits: hits.map((hit) => this.appHit(hit, query)),
      mode: embedder !== undefined ? "hybrid" : "lexical",
      reranked: reranker !== undefined && hits.length > 0,
      ...(note !== undefined ? { note } : {}),
    };
  }

  private async resolveWithin(text: string): Promise<string[] | undefined> {
    if (text.startsWith(`${LIBRARY_SOURCE}:`)) {
      await this.flushPending([LIBRARY_SOURCE]);
      const index = this.index();
      if (index.document(text) !== undefined) return [text];
      const docs = index.documentsUnder(text.endsWith("/") ? text : `${text}/`, WITHIN_DOCUMENTS);
      return docs.length > 0 ? docs : undefined;
    }
    const id = await this.resolveWithinDocument(text);
    return id === undefined ? undefined : [id];
  }

  private async flushPending(names: readonly KnowledgeSource["name"][]): Promise<void> {
    for (const name of names) {
      if (!this.timers.has(name)) continue;
      clearTimeout(this.timers.get(name));
      this.timers.delete(name);
      await this.syncSource(name);
    }
  }

  private async resolveWithinDocument(text: string): Promise<string | undefined> {
    const colon = text.indexOf(":");
    const named = colon < 0 ? undefined : text.slice(0, colon);
    const names = (named !== undefined && this.sources.has(named as KnowledgeSource["name"]) ? [named] : [...this.sources.keys()]) as KnowledgeSource["name"][];
    const key = named !== undefined && names.length === 1 ? text.slice(colon + 1) : text;
    await this.flushPending(names);
    const index = this.index();
    if (index.document(text) !== undefined) return text;
    for (const name of names) {
      const id = documentID(name, key);
      if (index.document(id) !== undefined) return id;
      const ref = this.sources.get(name)?.resolve?.(key);
      if (ref !== undefined && index.document(documentID(name, ref)) !== undefined) return documentID(name, ref);
      const prefixed = index.documentsWithPrefix(id, 2);
      if (prefixed.length === 1) return prefixed[0];
    }
    return undefined;
  }

  private appHit(hit: SearchHit, query: string): AppKnowledgeHit {
    const info: DocumentInfo = hit.chunk.info;
    const located = hit.anchor === undefined ? undefined : this.sources.get(hit.source as KnowledgeSource["name"])?.locate?.(hit.ref, hit.anchor);
    const location = located ?? info.location;
    return {
      rank: hit.rank, id: hit.docID, source: hit.source as AppKnowledgeHit["source"], sourceLabel: this.label(hit.source), title: hit.title,
      heading: hit.heading, ...(hit.anchor !== undefined ? { anchor: hit.anchor } : {}), snippet: hit.snippet,
      excerpt: snippet(hit.text, query, EXCERPT_CHARS), text: hit.text,
      ...(location !== undefined ? { location } : {}), ...(info.type !== undefined ? { type: info.type } : {}),
      ...(info.updated !== undefined ? { updated: info.updated } : {}), ...(info.description !== undefined ? { description: info.description } : {}),
    };
  }

  private label(source: string): string {
    return this.sources.get(source as KnowledgeSource["name"])?.label ?? source;
  }

  document(id: string, offset = 0): AppKnowledgeDocument | undefined {
    const index = this.index();
    const doc = index.document(id);
    if (doc === undefined) return undefined;
    const text = documentText(index.documentChunks(id));
    const letters = Array.from(text);
    const start = Math.min(offset, letters.length);
    const end = Math.min(letters.length, start + DOCUMENT_PAGE_CHARS);
    return {
      id, source: doc.source as AppKnowledgeDocument["source"], title: doc.title,
      ...(doc.info.location !== undefined ? { location: doc.info.location } : {}),
      text: letters.slice(start, end).join(""), offset: start, ...(end < letters.length ? { next: end } : {}), total: letters.length,
    };
  }

  async syncNow(args: KnowledgeSyncArgs): Promise<AppKnowledgeSync> {
    const names = (args.sources ?? KNOWLEDGE_SOURCES).filter((name) => this.sources.has(name)) as KnowledgeSource["name"][];
    for (const name of names) await this.syncSource(name);
    const embedder = this.models.embedder();
    if (args.wait === true && embedder !== undefined) {
      const deadline = Date.now() + SYNC_WAIT_MS;
      const index = this.index();
      while (Date.now() < deadline) {
        const pending = index.pendingEmbeddings(SYNC_BATCH);
        if (pending.length === 0) break;
        const vectors = await embedder.documents(pending.map((row) => ({ heading: row.heading, text: row.text })));
        index.putVectors(pending.map((row, at) => ({ key: row.key, vector: vectors[at]! })));
      }
      this.publish();
    }
    const stats = this.index().stats();
    return { synced: names, pendingEmbeddings: Math.max(0, stats.denseChunks - stats.embeddedChunks) };
  }

  addCollection(args: { name: string; root: string; label?: string | undefined }): AppLibraryCollection {
    const collection = this.library.collections.add(args.name, args.root, args.label);
    if (!this.sources.has(LIBRARY_SOURCE)) this.register(this.library);
    this.changed(LIBRARY_SOURCE);
    return this.collectionValue(collection);
  }

  async removeCollection(name: string): Promise<AppLibraryRemove> {
    const removed = this.library.collections.remove(checkCollectionName(name));
    if (removed && this.sources.has(LIBRARY_SOURCE)) {
      await this.syncSource(LIBRARY_SOURCE);
      if (this.library.collections.list().length === 0) this.unregister(LIBRARY_SOURCE);
    }
    return { removed };
  }

  collections(): AppLibraryCollection[] {
    return this.library.collections.list().map((collection) => this.collectionValue(collection));
  }

  private collectionValue(collection: LibraryCollection): AppLibraryCollection {
    return {
      name: collection.id, root: collection.root, ...(collection.label !== undefined ? { label: collection.label } : {}),
      documents: this.index().documentsUnder(libraryPrefix(collection.id), WITHIN_DOCUMENTS).length,
    };
  }

  links(args: KnowledgeLinksArgs): Promise<AppKnowledgeLinks> {
    return this.neighbors.links(args);
  }

  pairs(args: KnowledgePairsArgs): Promise<AppKnowledgePair[]> {
    return this.neighbors.pairs(args);
  }

  status(): KnowledgeIndexStatus {
    const stats = this.index().stats();
    const progress = this.queue.progress();
    return {
      sources: KNOWLEDGE_SOURCES.filter((name) => this.sources.has(name)).map((name) => ({
        name, label: this.sources.get(name)!.label, documents: stats.documents[name] ?? 0,
      })),
      chunks: stats.chunks, denseChunks: stats.denseChunks, embeddedChunks: stats.embeddedChunks,
      embedding: this.models.embedder() !== undefined, rerank: this.models.reranker() !== undefined,
      indexing: { running: progress.running, ...(progress.paused !== undefined ? { paused: progress.paused } : {}) },
    };
  }

  private publish(): void {
    if (this.closed) return;
    const status = this.status();
    const value: KnowledgeStateValue = {
      available: this.sources.size > 0,
      status: {
        ...status,
        sources: status.sources.map((source) => {
          const section = this.sources.get(source.name)?.section;
          return { ...source, ...(section !== undefined ? { section } : {}), ...(this.sources.get(source.name)?.onRequest === true ? { onRequest: true as const } : {}) };
        }),
      },
    };
    this.host.publish(KNOWLEDGE_TOPIC, value);
  }
}

function realOrSelf(path: string): string {
  try {
    return realpathSync(path);
  } catch {
    return path;
  }
}

export function documentText(chunks: readonly StoredChunk[]): string {
  const parts: string[] = [];
  let heading: string | undefined;
  for (const chunk of chunks) {
    if (chunk.heading !== heading) {
      heading = chunk.heading;
      parts.push(`## ${chunk.heading}`);
    }
    parts.push(chunk.text);
  }
  return parts.join("\n\n");
}
