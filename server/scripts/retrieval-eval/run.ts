import { dropEvalIndex, evalIndex } from "./eval-database.ts";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";
import { KnowledgeIndex } from "../../core/data/retrieval/knowledge-index.ts";
import { EmbeddingQueue, syncSource } from "../../core/data/retrieval/indexer.ts";
import { search, type SearchModels } from "../../core/data/retrieval/search.ts";
import { WIKI_SOURCE, contentHash, wikiDocument } from "../../feature/wiki/knowledge-source.ts";
import { sessionKnowledgeSource } from "../../feature/sessions/knowledge-source.ts";
import { homedir } from "node:os";
import { serverAgents } from "../../core/engine/agents.ts";
import { LlamaServer } from "../../core/data/llama/llama-server.ts";
import { LlamaEmbedder, LlamaReranker } from "../../core/data/llama/embedding.ts";
import { EMBEDDING_MODEL, RERANK_MODEL, modelPath } from "../../core/data/llama/models.ts";
import { gpuNanoseconds, sampleUtilization } from "./gpu.ts";

const args = process.argv.slice(2);
const flag = (name: string): string | undefined => {
  const at = args.indexOf(name);
  return at >= 0 ? args[at + 1] : undefined;
};
const vaultFlag = flag("--vault");
if (vaultFlag === undefined) throw new Error("--vault <vault 폴더> 를 주십시오");
const vault: string = vaultFlag;
const duty = Number(flag("--duty") ?? "0.5");
const resultsDirectory = join(import.meta.dir, "results");
mkdirSync(resultsDirectory, { recursive: true });
if (args.includes("--fresh")) dropEvalIndex("wiki_index");

interface Query { id: string; query: string; relevant: Record<string, number> }
const queries = readFileSync(join(vault, "eval", "wiki-queries.jsonl"), "utf8").split("\n").filter((line) => line.trim() !== "")
  .map((line) => JSON.parse(line) as Query).filter((q) => Object.keys(q.relevant).length > 0);

const ndcg = (ranked: string[], rel: Record<string, number>, k = 10): number => {
  const dcg = ranked.slice(0, k).reduce((sum, doc, i) => sum + (rel[doc] ?? 0) / Math.log2(i + 2), 0);
  const ideal = Object.values(rel).sort((a, b) => b - a).slice(0, k).reduce((sum, r, i) => sum + r / Math.log2(i + 2), 0);
  return dcg / ideal;
};
const recall = (ranked: string[], rel: Record<string, number>, k: number): number => ranked.slice(0, k).filter((doc) => doc in rel).length / Object.keys(rel).length;
const mrr = (ranked: string[], rel: Record<string, number>, k = 10): number => {
  const at = ranked.slice(0, k).findIndex((doc) => doc in rel);
  return at < 0 ? 0 : 1 / (at + 1);
};
const answered = (ranked: string[], rel: Record<string, number>, k: number): number => {
  const best = Math.max(...Object.values(rel));
  return ranked.slice(0, k).some((doc) => rel[doc] === best) ? 1 : 0;
};
type Runs = Record<string, string[]>;
function summarize(runs: Runs): Record<string, number> {
  const mean = (f: (r: string[], g: Record<string, number>) => number): number =>
    Math.round(1000 * queries.reduce((sum, q) => sum + f(runs[q.id] ?? [], q.relevant), 0) / queries.length) / 10;
  return {
    "nDCG@10": mean((r, g) => ndcg(r, g)), "A@1": mean((r, g) => answered(r, g, 1)), "A@5": mean((r, g) => answered(r, g, 5)),
    "R@10": mean((r, g) => recall(r, g, 10)), "MRR@10": mean((r, g) => mrr(r, g)), n: queries.length,
  };
}
function bootstrap(a: Runs, b: Runs, n = 10000): { diff: number; ci95: [number, number] } {
  const d = queries.map((q) => (ndcg(b[q.id] ?? [], q.relevant) - ndcg(a[q.id] ?? [], q.relevant)) * 100);
  let seed = 1;
  const random = (): number => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed / 2147483648; };
  const means = Array.from({ length: n }, () => {
    let sum = 0;
    for (let i = 0; i < d.length; i += 1) sum += d[Math.floor(random() * d.length)]!;
    return sum / d.length;
  }).sort((x, y) => x - y);
  const round = (x: number): number => Math.round(x * 100) / 100;
  return { diff: round(d.reduce((x, y) => x + y, 0) / d.length), ci95: [round(means[Math.floor(n * 0.025)]!), round(means[Math.floor(n * 0.975)]!)] };
}
const sameTop1 = (a: Runs, b: Runs): number => Math.round(1000 * queries.filter((q) => a[q.id]?.[0] === b[q.id]?.[0]).length / queries.length) / 10;

const wikiRoot = join(vault, "wiki");
function wikiFiles(): string[] {
  const out: string[] = [];
  for (const folder of readdirSync(wikiRoot, { withFileTypes: true })) {
    if (!folder.isDirectory() || folder.name.startsWith(".")) continue;
    for (const file of readdirSync(join(wikiRoot, folder.name))) if (file.endsWith(".html")) out.push(join(wikiRoot, folder.name, file));
  }
  return out.sort();
}

const embedServer = new LlamaServer({ name: "eval-embed", model: EMBEDDING_MODEL, modelPath: () => modelPath(EMBEDDING_MODEL)! });
const rerankServer = new LlamaServer({ name: "eval-rerank", model: RERANK_MODEL, modelPath: () => modelPath(RERANK_MODEL)! });
const embedder = new LlamaEmbedder(embedServer);
const reranker = new LlamaReranker(rerankServer);
const models: SearchModels = { embedder, reranker };

const index = evalIndex("wiki_index");
const files = wikiFiles();
const texts = new Map(files.map((path) => [relative(vault, path), readFileSync(path, "utf8")]));
const synced = await syncSource(index, WIKI_SOURCE, [...texts].map(([ref, text]) => ({ ref, hash: contentHash(text) })),
  (ref) => wikiDocument(ref, texts.get(ref)!, join(vault, ref)));
const pendingBefore = index.pendingEmbeddings(1_000_000);
const chars = pendingBefore.reduce((sum, item) => sum + Array.from(item.text).length + Array.from(item.heading).length, 0);
console.log(`쪽 ${files.length}개 · 동기화 ${JSON.stringify(synced)} · 임베딩할 조각 ${pendingBefore.length}개(${chars}자)`);

let fullSpeed: Record<string, number> | undefined;
if (pendingBefore.length > 0) {
  await embedServer.post("/tokenize", { content: "", add_special: true });
  const pid = embedServer.pid!;
  const gpuStart = gpuNanoseconds([pid]);
  const util = sampleUtilization();
  const started = performance.now();
  const tokensBefore = embedder.tokens;
  await new EmbeddingQueue({ index, embedder: () => embedder, duty: 1, onError: (error) => console.error(error) }).kick();
  const seconds = (performance.now() - started) / 1000;
  const usage = util.stop();
  const tokens = embedder.tokens - tokensBefore;
  fullSpeed = {
    chunks: pendingBefore.length, chars, tokens, seconds: Math.round(seconds * 10) / 10,
    tokensPerSecond: Math.round(tokens / seconds), gpuSeconds: Math.round((gpuNanoseconds([pid]) - gpuStart) / 1e8) / 10,
    deviceUtilMean: usage.mean, deviceUtilP90: usage.p90,
  };
  console.log("꽉 채운 임베딩", fullSpeed);
}
const stats = index.stats();
console.log("색인", stats);

const throttleOnly = args.includes("--throttle-only");

const configs: Record<string, { weights: [number, number]; rerank: boolean }> = {
  bm25: { weights: [1, 0], rerank: false }, dense: { weights: [0, 1], rerank: false },
  hybrid: { weights: [0.5, 1], rerank: false }, rerank: { weights: [0.5, 1], rerank: true },
};
const ours: Record<string, Runs> = {};
const latency: Record<string, { mean: number; p90: number }> = {};
const toKB = (ref: string): string => ref.replace(/^wiki\//, "");
for (const [name, config] of Object.entries(throttleOnly ? {} : configs)) {
  const runs: Runs = {};
  const times: number[] = [];
  for (const q of queries) {
    const started = performance.now();
    const hits = await search(index, models, q.query, { k: 10, weights: config.weights, rerank: config.rerank });
    times.push(performance.now() - started);
    runs[q.id] = hits.map((hit) => toKB(hit.ref));
  }
  times.sort((a, b) => a - b);
  latency[name] = { mean: Math.round(times.reduce((a, b) => a + b, 0) / times.length), p90: Math.round(times[Math.floor(times.length * 0.9)]!) };
  ours[name] = runs;
}
const table = Object.fromEntries(Object.entries(ours).map(([name, runs]) => [name, { ...summarize(runs), msMean: latency[name]!.mean, msP90: latency[name]!.p90 }]));
console.table(table);

let withSessions: Record<string, unknown> | undefined;
if (!throttleOnly && args.includes("--with-sessions")) {
  const given = flag("--with-sessions");
  const projects = given !== undefined && !given.startsWith("--") ? given : undefined;
  const claude = serverAgents().get("claude");
  const records = claude.history?.records?.({ home: homedir(), ...(projects !== undefined ? { root: projects } : {}) });
  const sessions = sessionKnowledgeSource({ stores: () => (records === undefined ? [] : [{ agent: claude.kind, records }]) });
  const loadStarted = performance.now();
  const sessionSync = await syncSource(index, "session", await sessions.entries(), (ref) => sessions.load(ref));
  const loadSeconds = Math.round((performance.now() - loadStarted) / 100) / 10;
  const embedStarted = performance.now();
  await new EmbeddingQueue({ index, embedder: () => embedder, duty: 1, onError: (error) => console.error(error) }).kick();
  const embedSeconds = Math.round((performance.now() - embedStarted) / 100) / 10;
  console.log("세션을 섞은 색인", { sessionSync, loadSeconds, embedSeconds, ...index.stats() });
  const passes: Record<string, { sources?: string[] }> = { mixed: {}, wikiOnly: { sources: [WIKI_SOURCE] } };
  const report: Record<string, unknown> = { projects, sessionSync, loadSeconds, embedSeconds };
  for (const [pass, filter] of Object.entries(passes)) {
    const passRuns: Record<string, Runs> = {};
    const intruded: Record<string, { top1: number; top10: number }> = {};
    for (const [name, config] of Object.entries(configs)) {
      const runs: Runs = {};
      let top1 = 0;
      let top10 = 0;
      for (const q of queries) {
        const hits = await search(index, models, q.query, { k: 10, weights: config.weights, rerank: config.rerank, ...filter });
        runs[q.id] = hits.map((hit) => (hit.source === WIKI_SOURCE ? toKB(hit.ref) : `${hit.source}:${hit.ref}`));
        if (hits[0] !== undefined && hits[0].source !== WIKI_SOURCE) top1 += 1;
        if (hits.some((hit) => hit.source !== WIKI_SOURCE)) top10 += 1;
      }
      passRuns[name] = runs;
      intruded[name] = { top1, top10 };
    }
    report[pass] = {
      table: Object.fromEntries(Object.entries(passRuns).map(([name, runs]) => [name, summarize(runs)])),
      "− wiki index (nDCG@10, 95%)": Object.fromEntries(Object.keys(configs).map((name) => [name, bootstrap(ours[name]!, passRuns[name]!)])),
      sameTop1: Object.fromEntries(Object.keys(configs).map((name) => [name, sameTop1(ours[name]!, passRuns[name]!)])),
      "queries with a session hit (top1, top10)": intruded,
    };
    const value = report[pass] as Record<string, unknown>;
    console.log(`— ${pass === "mixed" ? "소스를 거르지 않고" : "위키만 골라(기본 검색)"}`);
    console.table(value.table as Record<string, unknown>);
    console.log("− 위키 색인", value["− wiki index (nDCG@10, 95%)"], "1위가 같은 비율", value.sameTop1, "세션 문서가 든 질문", intruded);
  }
  withSessions = report;
  await syncSource(index, "session", [], () => undefined);
  index.releaseGarbage();
}

async function measureThrottle(): Promise<{ throttle: Record<string, number>; quietThrottle: Record<string, number>; idle: { mean: number; p90: number; samples: number } }> {
  const throttleIndex = KnowledgeIndex.temporary();
  const sample = files.slice(0, 80);
  await syncSource(throttleIndex, WIKI_SOURCE, sample.map((path) => ({ ref: relative(vault, path), hash: contentHash(texts.get(relative(vault, path))!) })),
    (ref) => wikiDocument(ref, texts.get(ref)!, join(vault, ref)));
  const throttleChunks = throttleIndex.pendingEmbeddings(1_000_000).length;
  const throttledUtil = sampleUtilization();
  const throttleStarted = performance.now();
  const searchTimes: number[] = [];
  let throttling = true;
  let searchingNow = 0;
  const prober = (async () => {
    let i = 0;
    while (throttling) {
      const started = performance.now();
      searchingNow += 1;
      await search(index, models, queries[i % queries.length]!.query, { k: 10 });
      searchingNow -= 1;
      searchTimes.push(performance.now() - started);
      i += 1;
      await Bun.sleep(1500);
    }
  })();
  await new EmbeddingQueue({ index: throttleIndex, embedder: () => embedder, duty, yielding: () => searchingNow > 0 }).kick();
  throttling = false;
  await prober;
  const throttleSeconds = (performance.now() - throttleStarted) / 1000;
  const throttledUsage = throttledUtil.stop();
  searchTimes.sort((a, b) => a - b);
  const throttle = {
    duty, chunks: throttleChunks, seconds: Math.round(throttleSeconds * 10) / 10, deviceUtilMean: throttledUsage.mean, deviceUtilP90: throttledUsage.p90,
    searches: searchTimes.length, searchMsMean: Math.round(searchTimes.reduce((a, b) => a + b, 0) / Math.max(1, searchTimes.length)),
    searchMsP90: Math.round(searchTimes[Math.floor(searchTimes.length * 0.9)] ?? 0),
  };
  console.log("조절한 임베딩", throttle);
  const quietIndex = KnowledgeIndex.temporary();
  const quietSample = files.slice(80, 160);
  await syncSource(quietIndex, WIKI_SOURCE, quietSample.map((path) => ({ ref: relative(vault, path), hash: contentHash(texts.get(relative(vault, path))!) })),
    (ref) => wikiDocument(ref, texts.get(ref)!, join(vault, ref)));
  const quietChunks = quietIndex.pendingEmbeddings(1_000_000).length;
  const quietUtil = sampleUtilization();
  const quietStarted = performance.now();
  const quietGPU = gpuNanoseconds([embedServer.pid!]);
  await new EmbeddingQueue({ index: quietIndex, embedder: () => embedder, duty }).kick();
  const quietUsage = quietUtil.stop();
  const quietSeconds = (performance.now() - quietStarted) / 1000;
  const quietGPUSeconds = (gpuNanoseconds([embedServer.pid!]) - quietGPU) / 1e9;
  const quietThrottle = {
    duty, chunks: quietChunks, seconds: Math.round(quietSeconds * 10) / 10, deviceUtilMean: quietUsage.mean, deviceUtilP90: quietUsage.p90,
    serverGPUSeconds: Math.round(quietGPUSeconds * 10) / 10, serverGPUShare: Math.round((1000 * quietGPUSeconds) / quietSeconds) / 10,
  };
  console.log("검색 없이 조절한 임베딩", quietThrottle);
  const idleUtil = sampleUtilization();
  await Bun.sleep(5000);
  const idle = idleUtil.stop();
  console.log("쉬는 동안 장치 사용률", idle);
  return { throttle, quietThrottle, idle };
}
const throttled = args.includes("--skip-throttle") ? undefined : await measureThrottle();

let baseline: Record<string, unknown> | undefined;
const frozen = flag("--kb-baseline") ?? join(resultsDirectory, "kb-baseline.json");
if (!throttleOnly && !args.includes("--skip-kb") && existsSync(frozen)) {
  const kb = JSON.parse(readFileSync(frozen, "utf8")) as { pages: number; seconds_per_query: Record<string, number>; runs: Record<string, Runs> };
  baseline = {
    source: frozen, pages: kb.pages, secondsPerQuery: kb.seconds_per_query,
    table: Object.fromEntries(Object.entries(kb.runs).map(([name, runs]) => [name, summarize(runs)])),
    "ours − kb (nDCG@10, 95%)": Object.fromEntries(Object.keys(configs).map((name) => [name, bootstrap(kb.runs[name]!, ours[name]!)])),
    sameTop1: Object.fromEntries(Object.keys(configs).map((name) => [name, sameTop1(kb.runs[name]!, ours[name]!)])),
  };
  console.table(baseline.table as Record<string, unknown>);
  console.log("ours − kb(고정본)", baseline["ours − kb (nDCG@10, 95%)"], "1위가 같은 비율", baseline.sameTop1);
}

if (!throttleOnly) writeFileSync(join(resultsDirectory, "phase0-runs.json"), `${JSON.stringify(ours)}\n`);
const result = {
  when: new Date().toISOString(), vault, pages: files.length, queries: queries.length, models: { embed: EMBEDDING_MODEL.id, rerank: RERANK_MODEL.id },
  index: stats, fullSpeed, table, ...(throttled !== undefined ? { throttle: throttled.throttle, quietThrottle: throttled.quietThrottle, idleDeviceUtil: throttled.idle } : {}),
  baseline, withSessions,
};
writeFileSync(join(resultsDirectory, throttleOnly ? "phase0-throttle.json" : "phase0.json"), `${JSON.stringify(result, null, 2)}\n`);
embedServer.close();
rerankServer.close();
index.close();
console.log(`결과: ${join(resultsDirectory, "phase0.json")}`);
