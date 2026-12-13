import { evalConnection, evalIndex, evalIndexExists } from "./eval-database.ts";
import { chmodSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { KnowledgeIndex } from "../../core/data/retrieval/knowledge-index.ts";
import { AppHost, type HostServer } from "../../core/host/host.ts";
import { LocalStore } from "../../core/data/local-store.ts";
import type { BaseServices } from "../../core/host/services.ts";
import { KnowledgeModule } from "../../core/knowledge/module.ts";
import { LlamaModels } from "../../core/knowledge/models.ts";
import { knowledgeMcpServer, KNOWLEDGE_SEARCH_TOOL } from "../../core/knowledge/tools.ts";
import { knowledgeDenial, knowledgeGate } from "../../core/knowledge/gate.ts";
import { documentReply, knowledgeInstructions, searchText } from "../../../tools/src/app/knowledge-text.ts";
import { AgentSession, GateHooks, McpHttpEndpoints, MCP_PATH, SessionClaims, wireSession, type AgentSessionSpec } from "@parkjin/agent-drivers";
import { cliGateCommand, headlessRunner, serverAgents } from "../../core/engine/agents.ts";
import { optionOf, SESSION_MODE } from "../../../shared/session/agent-protocol.ts";
import { jget, jnum, jstr, type JSONValue } from "../../../shared/session/json-value.ts";
import { newIntegrationSettings } from "../../../shared/models/integration-settings.ts";
import type { KnowledgeSourceName } from "../../../shared/protocol/knowledge.ts";

const args = process.argv.slice(2);
const flag = (name: string): string | undefined => {
  const at = args.indexOf(name);
  return at >= 0 ? args[at + 1] : undefined;
};
const RUNS = Number(flag("--runs") ?? "2");
const MODEL = flag("--model") ?? "opus";
const vault = flag("--vault");
if (vault === undefined) throw new Error("--vault <vault 폴더> 를 주십시오");
const wikiRoot = join(vault, "wiki");
const results = join(import.meta.dir, "results");

interface Scenario { id: string; prompt: string; expected: string; source: KnowledgeSourceName }
const SCENARIOS = JSON.parse(readFileSync(flag("--scenarios-file") ?? join(import.meta.dir, "results", "session-scenarios.json"), "utf8")) as Scenario[];
const CELLS = ["mcp-gate", "mcp", "cli-gate", "cli"] as const;
type Cell = (typeof CELLS)[number];
const chosenScenarios = (flag("--scenarios")?.split(",") ?? ["wiki", "meeting", "explore"]);
const chosenCells = (flag("--cells")?.split(",") ?? ["mcp-gate", "mcp", "cli-gate", "cli"]) as Cell[];

if (!evalIndexExists("combined_index")) {
  const combined = evalIndex("combined_index");
  const model = evalIndex("wiki_index").model();
  if (model !== undefined) combined.useModel(model.slice(0, model.lastIndexOf("#")), Number(model.slice(model.lastIndexOf("#") + 1)));
  const db = evalConnection();
  db.transaction(() => {
    for (const from of ["wiki_index", "meetings_index"]) {
      db.execute(`INSERT INTO combined_index.docs SELECT * FROM ${from}.docs ON CONFLICT (id) DO NOTHING`);
      db.execute(`INSERT INTO combined_index.chunks(doc, source, ord, anchor, heading, text, dense, key, body, embedding)
        SELECT doc, source, ord, anchor, heading, text, dense, key, body, embedding FROM ${from}.chunks ORDER BY id`);
      db.execute(`INSERT INTO combined_index.vectors SELECT * FROM ${from}.vectors ON CONFLICT (key) DO NOTHING`);
    }
  });
}

class Server implements HostServer {
  publish(): void {}
  emit(): void {}
  registerIntent(): void {}
}
const host = new AppHost({
  server: new Server(), store: LocalStore.temporary(),
  assemble: () => ({ packsRoot: "", sources: [], meetingNotices: [] } as unknown as BaseServices), defaultSettings: () => newIntegrationSettings(),
});
const knowledge = new KnowledgeModule(host, { index: evalIndex("combined_index"), models: new LlamaModels(), initialSyncDelayMs: 1e9 });
for (const [name, label] of [["wiki", "위키"], ["meeting", "미팅"]] as const) knowledge.register({ name, label, entries: () => [], load: () => undefined });

const http = Bun.serve({
  hostname: "127.0.0.1", port: 0,
  async fetch(request) {
    if (new URL(request.url).pathname.startsWith(MCP_PATH)) return McpHttpEndpoints.shared.handle(request);
    const body = await request.json() as { op: string; query?: string; sources?: KnowledgeSourceName[]; k?: number; id?: string; offset?: number; key?: string; payload?: unknown };
    if (body.op === "gate") return new Response(JSON.stringify(GateHooks.shared.answer(body.key ?? "", "claude", body.payload)));
    if (body.op === "search") {
      const result = await knowledge.search({ query: body.query ?? "", ...(body.sources !== undefined ? { sources: body.sources } : {}), ...(body.k !== undefined ? { k: body.k } : {}) });
      return new Response(searchText(body.query ?? "", result));
    }
    const doc = knowledge.document(body.id ?? "", body.offset);
    return new Response(doc === undefined ? `색인에 없는 문서입니다: ${body.id}` : documentReply(doc), { status: doc === undefined ? 404 : 200 });
  },
});
McpHttpEndpoints.shared.configure(() => `http://127.0.0.1:${http.port}`);
const shimDirectory = mkdtempSync(join(tmpdir(), "knowledge-eval-bin-"));
writeFileSync(join(shimDirectory, "soguem"), `#!/bin/bash\nexec bun ${join(import.meta.dir, "fake-knowledge.ts")} "$@"\n`);
chmodSync(join(shimDirectory, "soguem"), 0o755);

const VAULT_NOTE = `vault 위키: ${wikiRoot} — 지식 문서를 참고로 읽을 수 있다.`;
const CLI_NOTE = [
  knowledgeInstructions(knowledge.status()).replaceAll("search 를", "`soguem knowledge search <주제>` 를").replaceAll("get 을", "`soguem knowledge get <id>` 를"),
  "명령: `soguem knowledge search <주제> [--source wiki,meeting] [-n 10]` · `soguem knowledge get <id> [--offset n]`",
].join("\n");

interface ToolCall { id?: string; name: string; input: Record<string, unknown>; parent: string | null }
interface Run { scenario: string; cell: Cell; run: number; calls: ToolCall[]; denials: number; costUSD: number; turns: number; answer: string; correct?: boolean; error?: string }

function kind(call: ToolCall, cwd: string): "search" | "wikiGrep" | "wikiRead" | undefined {
  if (call.name === KNOWLEDGE_SEARCH_TOOL || call.name === "mcp__knowledge__get") return "search";
  if (call.name === "Bash" && typeof call.input.command === "string" && /soguem\s+knowledge\s+(search|get)/.test(call.input.command)) return "search";
  if (call.name === "Read" && typeof call.input.file_path === "string" && call.input.file_path.startsWith(wikiRoot)) return "wikiRead";
  return knowledgeDenial(call.name, call.input, cwd, false, { roots: [wikiRoot], hasWiki: true }) !== undefined ? "wikiGrep" : undefined;
}

async function runOne(scenario: Scenario, cell: Cell, run: number): Promise<Run> {
  const cwd = mkdtempSync(join(tmpdir(), "knowledge-eval-cwd-"));
  Bun.spawnSync(["git", "init", "-q"], { cwd });
  writeFileSync(join(cwd, "README.md"), "# sample-app\n\n빌드: `make build-release`\n테스트: `make test`\n");
  const mcp = cell.startsWith("mcp");
  const gate = cell.includes("gate");
  let denials = 0;
  const key = `eval-${scenario.id}-${cell}-${run}-${Date.now()}`;
  const gateOf = knowledgeGate(() => ({ roots: [wikiRoot], hasWiki: true, via: mcp ? "mcp" : "cli" }));
  const env: Record<string, string> = {
    ...Object.fromEntries(Object.entries(process.env).filter((entry): entry is [string, string] => entry[1] !== undefined)),
    PATH: `${shimDirectory}:${process.env.PATH}`, KNOWLEDGE_EVAL_URL: `http://127.0.0.1:${http.port}`, NO_PROXY: "127.0.0.1", no_proxy: "127.0.0.1",
    SOGUEM_SESSION_GATE: key,
  };
  const wiring = wireSession({
    key, servers: mcp ? [knowledgeMcpServer(knowledge)] : [],
    gate: {
      judge: (call) => {
        if (!gate) return undefined;
        const decision = gateOf.decide(call);
        if (decision?.kind === "deny") denials += 1;
        return decision;
      },
    },
  });
  const spec: AgentSessionSpec = {
    agent: "claude", cwd, env, executable: Bun.which("claude") ?? "claude", packs: [],
    additionalDirectories: [wikiRoot],
    systemPromptAppend: mcp ? VAULT_NOTE : `${VAULT_NOTE}\n\n${CLI_NOTE}`,
    ...wiring.spec,
    gateCommand: cliGateCommand(join(shimDirectory, "soguem")),
    isolated: true,
  };
  const calls: ToolCall[] = [];
  const out: Run = { scenario: scenario.id, cell, run, calls, denials: 0, costUSD: 0, turns: 0, answer: "" };
  const seen = new Set<string>();
  let answer = "";
  const session = new AgentSession({
    id: key, agent: serverAgents().get("claude"), spec,
    policy: {
      permission: (request) => {
        const option = optionOf(request.options, "allow");
        return option === undefined ? { kind: "cancelled" } : { kind: "selected", optionId: option.optionId };
      },
      elicitation: () => ({ action: "decline" }),
    },
    claims: new SessionClaims(() => false),
  });
  session.listen((event) => {
    if (event.kind !== "update") return;
    const update = event.update;
    if (update.kind === "agentText" && update.parentToolUseID === undefined) answer += update.text;
    if (update.kind === "toolCall") {
      const { toolCallId: id, name, rawInput: input } = update.update;
      const existing = calls.find((call) => call.id === id);
      if (existing !== undefined && typeof input === "object" && input !== null && !Array.isArray(input)) existing.input = input as Record<string, unknown>;
      if (existing === undefined && name !== undefined && !seen.has(id)) {
        seen.add(id);
        calls.push({ id, name, input: (typeof input === "object" && input !== null && !Array.isArray(input) ? input : {}) as Record<string, unknown>, parent: null });
      }
    }
    if (update.kind === "usage" && update.cost !== undefined) out.costUSD = update.cost.amount;
  });
  try {
    session.start();
    await session.opened();
    await session.setConfig("mode", SESSION_MODE.bypass).catch(() => undefined);
    await session.setConfig("model", MODEL).catch(() => undefined);
    const result = await session.prompt({ text: scenario.prompt, images: [], files: [] });
    out.turns = calls.length + 1;
    out.answer = result.stopReason === "end_turn" ? answer : `(${result.stopReason})`;
    await session.close();
  } catch (error) {
    out.error = error instanceof Error ? error.message : String(error);
  } finally {
    session.terminateNow();
    wiring.release();
  }
  out.denials = denials;
  rmSync(cwd, { recursive: true, force: true });
  return out;
}

async function judge(scenario: Scenario, answer: string): Promise<boolean> {
  const prompt = [
    "질문에 대한 답이 기대 답의 핵심 사실(수치·이름)을 맞게 담았는지 판정한다. 더 자세하거나 표현이 달라도 핵심이 맞으면 YES, 빠지거나 틀리면 NO.",
    `질문: ${scenario.prompt}`, `기대 답: ${scenario.expected}`, `답: ${answer}`, "YES 나 NO 한 낱말로만 답한다.",
  ].join("\n\n");
  const result = await headlessRunner().run({
    runID: `judge-${Date.now()}`, executable: "claude", timeout: 120,
    plan: { prompt, model: "sonnet", builtinTools: [], pluginDirs: [], addDirs: [] },
  });
  const text = result.text;
  return /^[^A-Za-z]*YES\b/i.test(text.trim());
}

const rejudge = flag("--rejudge");
if (rejudge !== undefined) {
  const saved = JSON.parse(await Bun.file(rejudge).text()) as { runs: Run[] };
  for (const run of saved.runs) {
    const scenario = SCENARIOS.find((s) => s.id === run.scenario)!;
    run.correct = run.error === undefined && run.answer !== "" ? await judge(scenario, run.answer) : false;
  }
  const by = new Map<string, { n: number; ok: number }>();
  for (const run of saved.runs) {
    const key = `${run.scenario}/${run.cell}`;
    const entry = by.get(key) ?? { n: 0, ok: 0 };
    entry.n += 1;
    entry.ok += run.correct === true ? 1 : 0;
    by.set(key, entry);
  }
  console.table(Object.fromEntries([...by].map(([key, value]) => [key, `${value.ok}/${value.n}`])));
  await Bun.write(rejudge.replace(/\.json$/, "-rejudged.json"), `${JSON.stringify(saved, null, 2)}\n`);
  process.exit(0);
}

const runs: Run[] = [];
const jobs = SCENARIOS.filter((s) => chosenScenarios.includes(s.id)).flatMap((scenario) =>
  chosenCells.flatMap((cell) => Array.from({ length: RUNS }, (_, run) => ({ scenario, cell, run }))));
const CONCURRENCY = Number(flag("--concurrency") ?? "3");
let next = 0;
await Promise.all(Array.from({ length: CONCURRENCY }, async () => {
  while (next < jobs.length) {
    const job = jobs[next++]!;
    const result = await runOne(job.scenario, job.cell, job.run);
    result.correct = result.error === undefined && result.answer !== "" ? await judge(job.scenario, result.answer) : false;
    runs.push(result);
    console.log(`${job.scenario.id}/${job.cell}#${job.run}: 도구 ${result.calls.length} · 거절 ${result.denials} · ${result.correct ? "맞음" : "틀림"} · $${result.costUSD.toFixed(2)}${result.error ? ` · ${result.error}` : ""}`);
  }
}));

const table: Record<string, Record<string, string | number>> = {};
for (const scenario of SCENARIOS.filter((s) => chosenScenarios.includes(s.id))) {
  for (const cell of chosenCells) {
    const mine = runs.filter((r) => r.scenario === scenario.id && r.cell === cell);
    const first = (r: Run, parent: "main" | "sub") => r.calls.filter((c) => (parent === "main" ? c.parent === null : c.parent !== null))
      .map((c) => kind(c, "/")).find((value) => value !== undefined);
    const count = (r: Run, wanted: string) => r.calls.filter((c) => kind(c, "/") === wanted).length;
    table[`${scenario.id}/${cell}`] = {
      n: mine.length,
      "첫 맥락=search": `${mine.filter((r) => first(r, scenario.id === "explore" ? "sub" : "main") === "search").length}/${mine.length}`,
      "search 호출": Math.round(10 * mine.reduce((s, r) => s + count(r, "search"), 0) / Math.max(1, mine.length)) / 10,
      "위키 grep": Math.round(10 * mine.reduce((s, r) => s + count(r, "wikiGrep"), 0) / Math.max(1, mine.length)) / 10,
      "위키 Read": Math.round(10 * mine.reduce((s, r) => s + count(r, "wikiRead"), 0) / Math.max(1, mine.length)) / 10,
      거절: Math.round(10 * mine.reduce((s, r) => s + r.denials, 0) / Math.max(1, mine.length)) / 10,
      맞음: `${mine.filter((r) => r.correct).length}/${mine.length}`,
      턴: Math.round(10 * mine.reduce((s, r) => s + r.turns, 0) / Math.max(1, mine.length)) / 10,
      비용: Math.round(100 * mine.reduce((s, r) => s + r.costUSD, 0) / Math.max(1, mine.length)) / 100,
    };
  }
}
console.table(table);
const label = flag("--label") ?? "sessions";
writeFileSync(join(results, `${label}.json`), `${JSON.stringify({ when: new Date().toISOString(), model: MODEL, runsPerCell: RUNS, table, runs }, null, 2)}\n`);
console.log(`비용 합계 $${runs.reduce((s, r) => s + r.costUSD, 0).toFixed(2)} · ${join(results, `${label}.json`)}`);
http.stop();
knowledge.shutdown();
rmSync(shimDirectory, { recursive: true, force: true });
process.exit(0);
