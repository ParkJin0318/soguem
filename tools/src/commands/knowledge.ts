import { resolve } from "node:path";
import type { CommandDef, Ctx, NamespaceDef } from "../core/command.ts";
import { UsageError } from "../core/errors.ts";
import { memoryIO } from "../core/io.ts";
import { emit } from "../core/output.ts";
import { callScope, withCallScope } from "../app/call-scope.ts";
import { callApp, type AppTransport } from "../app/client.ts";
import { callTool, serveStdio, toolDefinitions, type StdioToolServer } from "../app/mcp.ts";
import {
  APP_OPERATIONS, SERVER_SESSION_ENV, type AppKnowledgeDocument, type AppKnowledgeLinks, type AppKnowledgePair, type AppKnowledgeSearch, type AppKnowledgeSync,
} from "../app/protocol.ts";
import { KNOWLEDGE_SOURCES, type KnowledgeIndexStatus, type KnowledgeSourceName } from "../../../shared/protocol/knowledge.ts";
import {
  FRAME_HEADINGS_DESCRIPTION, FRAME_TYPES_DESCRIPTION, GET_DESCRIPTION, LINKS_DESCRIPTION, QUERY_DESCRIPTION, SEARCH_DESCRIPTION, WITHIN_DESCRIPTION, documentReply,
  knowledgeInstructions, linksText, searchText,
} from "../app/knowledge-text.ts";

export const KNOWLEDGE_MCP_NAME = "knowledge";
export const KNOWLEDGE_TOOL_NAMES = { search: "search", get: "get", links: "links" } as const;

const LONG_TIMEOUT_MS = 5 * 60_000;

function sources(ctx: Ctx): KnowledgeSourceName[] | undefined {
  const list = ctx.flags.list("source");
  if (list === undefined || list.length === 0) return undefined;
  return list as KnowledgeSourceName[];
}

const search: CommandDef = {
  name: "search",
  summary: "위키·미팅·지난 세션에서 주제로 문서를 찾는다(뜻으로 찾고 재순위까지)",
  usage: "soguem knowledge search <질의> [--source wiki,meeting,session] [--within meeting:<id>|session:<id>] [-n 10] [--no-rerank] [--fresh]",
  details: `${QUERY_DESCRIPTION}. 결과의 id 로 \`soguem knowledge get <id>\` 를 부르면 전문을 읽는다. `
    + "임베딩 모델이 없으면(설정의 준비 상태에서 설치한다) 낱말로만 찾는다.",
  flags: [
    { name: "source", type: "list", choices: KNOWLEDGE_SOURCES, description: "찾을 소스(쉼표로) — 지난 세션(session)은 줄 때만 찾는다" },
    { name: "no-rerank", type: "boolean", description: "재순위를 건너뛴다(0.4초 → 0.1초)" },
    { name: "fresh", type: "boolean", description: "찾기 전에 색인을 지금 맞춘다 — 방금 쓴 위키 쪽까지" },
    { name: "within", type: "string", description: WITHIN_DESCRIPTION },
  ],
  examples: [
    "soguem knowledge search 재순위 모델", "soguem knowledge search 로그인 기기 정책 --source meeting,wiki",
    "soguem knowledge search 환불 기준 --within meeting:A1B2C3D4",
    "soguem knowledge search 계기가 된 스레드 --source session",
    "soguem knowledge search 결정 --format json", "soguem knowledge search 겹침 --fresh",
  ],
  tool: {
    name: KNOWLEDGE_TOOL_NAMES.search,
    description: SEARCH_DESCRIPTION,
    args: [
      { name: "query", description: QUERY_DESCRIPTION, required: true },
      { name: "sources", flag: "source", description: "찾을 소스 — 없으면 wiki·meeting. 지난 세션은 session 을 줄 때만 찾는다" },
      { name: "within", flag: "within", description: WITHIN_DESCRIPTION },
      { name: "k", flag: "limit", description: "결과 수(기본 10)", schema: { type: "integer", minimum: 1, maximum: 30 } },
    ],
  },
  async run(ctx) {
    const query = ctx.positional.join(" ").trim();
    const within = ctx.flags.str("within");
    if (query === "") throw new UsageError("찾을 주제를 주세요.", "soguem knowledge search 재순위 모델");
    const k = ctx.out.limit;
    const chosen = sources(ctx);
    const result = await callApp<AppKnowledgeSearch>(APP_OPERATIONS.knowledgeSearch, {
      query, ...(chosen !== undefined ? { sources: chosen } : {}), ...(k !== undefined ? { k } : {}),
      ...(ctx.flags.bool("rerank", true) ? {} : { rerank: false }),
      ...(ctx.flags.bool("fresh") ? { fresh: true } : {}),
      ...(within !== undefined && within.trim() !== "" ? { within: within.trim() } : {}),
    });
    emit({ label: "knowledge-search", data: result, summary: (d) => `${within === undefined ? "문서" : "조각"} ${d.hits.length}건`, compact: (d) => searchText(query, d) }, ctx.out);
  },
};

const get: CommandDef = {
  name: "get",
  summary: "검색 결과의 id 로 문서 전문을 읽는다",
  usage: "soguem knowledge get <id> [--offset 0]",
  details: "절마다 `## ` 머리가 붙는다. 2만 자가 넘으면 끝에 이어 읽을 --offset 을 알린다.",
  flags: [{ name: "offset", type: "number", description: "글자 위치 — 앞 답이 알린 값" }],
  examples: ["soguem knowledge get wiki:wiki/concepts/rag.html", "soguem knowledge get meeting:1A2B3C4D-… --offset 20000"],
  tool: {
    name: KNOWLEDGE_TOOL_NAMES.get,
    description: GET_DESCRIPTION,
    args: [
      { name: "id", description: "search 결과의 id(`<소스>:<열쇠>`)", required: true },
      { name: "offset", flag: "offset", description: "앞 답의 next", schema: { type: "integer", minimum: 0 } },
    ],
  },
  async run(ctx) {
    const id = ctx.positional[0];
    if (id === undefined || id === "") throw new UsageError("문서 id 를 주세요(search 결과의 id).", "soguem knowledge get wiki:wiki/concepts/rag.html");
    const offset = ctx.flags.num("offset");
    const doc = await callApp<AppKnowledgeDocument>(APP_OPERATIONS.knowledgeGet, { id, ...(offset !== undefined ? { offset } : {}) });
    emit({ label: "knowledge-get", data: doc, whole: true, compact: documentReply }, ctx.out);
  },
};

const status: CommandDef = {
  name: "status",
  summary: "색인의 지금 — 소스별 문서 수, 벡터를 채운 정도, 모델",
  usage: "soguem knowledge status",
  examples: ["soguem knowledge status", "soguem knowledge status --format json"],
  async run(ctx) {
    const value = await callApp<KnowledgeIndexStatus>(APP_OPERATIONS.knowledgeStatus, {});
    emit({
      label: "knowledge-status", data: value,
      compact: (d) => [
        `소스: ${d.sources.length === 0 ? "없음" : d.sources.map((source) => `${source.label} ${source.documents}건`).join(", ")}`,
        `조각 ${d.chunks}개 · 의미 색인 ${d.denseChunks}개 가운데 벡터 ${d.embeddedChunks}개`,
        `모델: 임베딩 ${d.embedding ? "있음" : "없음"} · 재순위 ${d.rerank ? "있음" : "없음"}`,
        `색인: ${d.indexing.running ? (d.indexing.paused ?? "벡터를 채우는 중") : "쉬는 중"}`,
      ].join("\n"),
    }, ctx.out);
  },
};

function frameArgs(ctx: Ctx): { frameHeadings?: string[]; frameHeadTypes?: string[] } {
  const headings = ctx.flags.list("frame-heading");
  const types = ctx.flags.list("frame-head-type");
  return {
    ...(headings !== undefined && headings.length > 0 ? { frameHeadings: headings } : {}),
    ...(types !== undefined && types.length > 0 ? { frameHeadTypes: types } : {}),
  };
}

const links: CommandDef = {
  name: "links",
  summary: "위키 쪽 하나의 나가는·들어오는 링크(rel 포함)와 링크 없이 가까운 쪽",
  usage: "soguem knowledge links <id|경로|slug> [-n 5] [--frame-heading …] [--frame-head-type source] | --file <위키 파일>",
  details: "쪽을 쓰거나 고친 뒤 빠진 링크와 같은 내용을 다 풀어 쓴 다른 쪽을 본다. 가까운 쪽은 조각 코사인으로 세고 이미 이어진 쪽은 뺀다. "
    + "--file 은 색인 밖의 파일(worktree 에서 방금 쓴 쪽)을 그 자리에서 잘라 임베딩한다 — 들어오는 링크는 없다.",
  flags: [
    { name: "file", type: "string", description: "색인 밖의 위키 파일(마크다운·HTML)" },
    { name: "frame-heading", type: "list", description: "틀 절 이름(쉼표로) — 둘 다 틀 자리인 조각끼리는 견주지 않는다. 없으면 vault.json 의 것" },
    { name: "frame-head-type", type: "list", description: "머리 문단이 틀 자리인 쪽 갈래(쉼표로, 예: source)" },
  ],
  examples: ["soguem knowledge links concepts/rag.html", "soguem knowledge links wiki:wiki/concepts/rag.html -n 10", "soguem knowledge links --file ./wiki/concepts/new.html --format json"],
  tool: {
    name: KNOWLEDGE_TOOL_NAMES.links,
    description: LINKS_DESCRIPTION,
    args: [
      { name: "id", description: "search 결과의 id·vault 상대 경로(`wiki/concepts/x.html`)·slug" },
      { name: "file", flag: "file", description: "색인 밖의 위키 파일 절대 경로 — worktree 에서 방금 쓴 쪽" },
      { name: "k", flag: "limit", description: "가까운 쪽 수(기본 5)", schema: { type: "integer", minimum: 1, maximum: 30 } },
      { name: "frameHeadings", flag: "frame-heading", description: FRAME_HEADINGS_DESCRIPTION },
      { name: "frameHeadTypes", flag: "frame-head-type", description: FRAME_TYPES_DESCRIPTION },
    ],
  },
  async run(ctx) {
    const id = ctx.positional[0];
    const file = ctx.flags.str("file");
    if ((id === undefined || id === "") && file === undefined) throw new UsageError("쪽(id·경로·slug)이나 --file 을 주세요.", "soguem knowledge links concepts/rag.html");
    const k = ctx.out.limit;
    const value = await callApp<AppKnowledgeLinks>(APP_OPERATIONS.knowledgeLinks, {
      ...(id !== undefined && id !== "" ? { id } : {}), ...(file !== undefined ? { file: resolve(callScope()?.cwd ?? process.cwd(), file) } : {}), ...(k !== undefined ? { k } : {}),
      ...frameArgs(ctx),
    });
    emit({ label: "knowledge-links", data: value, whole: true, compact: linksText }, ctx.out);
  },
};

const pairs: CommandDef = {
  name: "pairs",
  summary: "다른 문서의 조각끼리 뜻이 가까운 쌍 — 위키 점검의 겹치는 쪽·가까운 쪽 후보",
  usage: "soguem knowledge pairs [--min 0.8] [--source wiki] [--frame-heading 한계,이어진 쪽] [--frame-head-type source] [--skip-heading …] [-n 500]",
  details: "조각 코사인이 --min 이상인 쌍을 큰 순으로 낸다. 같은 문서 안의 쌍은 없다. --skip-heading 은 「문서 > 절」 의 마지막 이름이 그것인 조각을 견주지 않는다(틀이 같은 말을 쓰게 하는 절).",
  flags: [
    { name: "min", type: "number", description: "코사인 문턱 0~1", default: "0.8" },
    { name: "source", type: "string", choices: KNOWLEDGE_SOURCES, description: "소스", default: "wiki" },
    { name: "skip-heading", type: "list", description: "견주지 않을 절 이름(쉼표로) — 그 조각이 든 쌍은 전부 빠진다" },
    { name: "frame-heading", type: "list", description: "틀 절 이름(쉼표로) — 둘 다 틀 자리인 쌍만 뺀다. 없으면 vault.json 의 것" },
    { name: "frame-head-type", type: "list", description: "머리 문단이 틀 자리인 쪽 갈래(쉼표로, 예: source)" },
    { name: "per-document", type: "boolean", description: "문서 쌍마다 가장 가까운 조각 쌍 하나만 — 상한이 문서 쌍에 걸린다" },
  ],
  examples: ["soguem knowledge pairs --min 0.94 --format json", "soguem knowledge pairs --skip-heading 한계,근거의 한계,이어진 쪽", "soguem knowledge pairs --per-document -n 20000"],
  async run(ctx) {
    const min = ctx.flags.num("min");
    const source = ctx.flags.str("source") as KnowledgeSourceName | undefined;
    const skip = ctx.flags.list("skip-heading");
    const limit = ctx.out.limit;
    const value = await callApp<AppKnowledgePair[]>(APP_OPERATIONS.knowledgePairs, {
      ...(min !== undefined ? { min } : {}), ...(source !== undefined ? { source } : {}),
      ...(skip !== undefined && skip.length > 0 ? { skipHeadings: skip } : {}), ...(limit !== undefined ? { limit } : {}),
      ...(ctx.flags.bool("per-document") ? { perDocument: true } : {}),
      ...frameArgs(ctx),
    }, undefined, LONG_TIMEOUT_MS);
    emit({
      label: "knowledge-pairs", data: value, summary: (d) => `쌍 ${d.length}개`,
      compact: (d) => (d.length === 0 ? "문턱을 넘는 쌍이 없습니다." : d.map((pair) => `${pair.score.toFixed(3)}  ${pair.a.title} 「${pair.a.heading}」 ↔ ${pair.b.title} 「${pair.b.heading}」`).join("\n")),
    }, ctx.out);
  },
};

const sync: CommandDef = {
  name: "sync",
  summary: "색인을 지금 맞춘다 — 방금 쓴 위키 쪽을 바로 찾게",
  usage: "soguem knowledge sync [--source wiki] [--wait]",
  details: "서버는 vault 가 30초 조용해진 뒤에 저절로 맞춘다. 낱말 색인은 바로 들고 벡터는 뒤에서 채운다 — --wait 면 벡터까지(상한 2분) 기다린다.",
  writesApp: true,
  flags: [
    { name: "source", type: "list", choices: KNOWLEDGE_SOURCES, description: "맞출 소스(쉼표로)" },
    { name: "wait", type: "boolean", description: "벡터를 다 채울 때까지 기다린다" },
  ],
  examples: ["soguem knowledge sync", "soguem knowledge sync --source wiki --wait"],
  async run(ctx) {
    const chosen = sources(ctx);
    const value = await callApp<AppKnowledgeSync>(APP_OPERATIONS.knowledgeSync, {
      ...(chosen !== undefined ? { sources: chosen } : {}), ...(ctx.flags.bool("wait") ? { wait: true } : {}),
    }, undefined, ctx.flags.bool("wait") ? LONG_TIMEOUT_MS : undefined);
    emit({
      label: "knowledge-sync", data: value,
      compact: (d) => `맞췄습니다: ${d.synced.join(", ") || "없음"}${d.pendingEmbeddings > 0 ? ` · 벡터를 기다리는 조각 ${d.pendingEmbeddings}개` : ""}`,
    }, ctx.out);
  },
};

export interface KnowledgeMcpEnvironment {
  appSession: boolean;
  transport?: AppTransport;
}

export function knowledgeStdioServer(environment: KnowledgeMcpEnvironment): StdioToolServer {
  const scope = environment.transport === undefined ? {} : { transport: environment.transport };
  return {
    name: KNOWLEDGE_MCP_NAME,
    alwaysLoad: true,
    tools: () => (environment.appSession ? [] : toolDefinitions(knowledgeNamespace)),
    async instructions() {
      if (environment.appSession) return "soguem 서버가 띄운 세션이다. 지식 검색은 서버가 싣는 같은 이름의 도구(mcp__knowledge__search)를 쓴다.";
      const value = await withCallScope(
        { io: memoryIO(), quiet: true, cwd: process.cwd(), ...scope },
        () => callApp<KnowledgeIndexStatus>(APP_OPERATIONS.knowledgeStatus, {}),
      ).catch(() => undefined);
      return knowledgeInstructions(value) + (value === undefined ? "\nsoguem 서버에 닿지 않으면 도구가 까닭과 길을 알린다." : "");
    },
    call: (name, args) => callTool(knowledgeNamespace, name, args, scope),
  };
}

const mcp: CommandDef = {
  name: "mcp",
  summary: "터미널의 Claude Code 세션이 붙는 지식 검색 MCP 서버(stdio)",
  usage: "soguem knowledge mcp",
  details: `어느 폴더에서 연 세션도 쓰게 사용자 범위로 한 번 등록한다: \`claude mcp add --scope user ${KNOWLEDGE_MCP_NAME} -- soguem knowledge mcp\`(agy 는 \`agy mcp add ${KNOWLEDGE_MCP_NAME} -- soguem knowledge mcp\`). `
    + "앱이 깔린 맥은 soguem 서버가 없을 때 한 번 등록해 둔다(server/app/terminal-mcp.ts). "
    + "도구는 search·get·links 이고 같은 이름의 커맨드를 그대로 돌린다(인자는 그 커맨드의 플래그다). soguem 서버에 묻고, 앱을 꺼도 서버는 남고, 내려가 있으면 깨운다. "
    + "서버가 띄운 세션에서는 도구를 내지 않는다 — 서버가 같은 이름의 도구를 프로세스 안에 싣는다.",
  examples: [`claude mcp add --scope user ${KNOWLEDGE_MCP_NAME} -- soguem knowledge mcp`],
  async run(ctx) {
    await serveStdio(knowledgeStdioServer({ appSession: (process.env[SERVER_SESSION_ENV] ?? "") !== "" }), ctx.io);
  },
};

export const knowledgeNamespace: NamespaceDef = {
  name: "knowledge",
  summary: "soguem 서버의 지식 검색 — 위키·미팅·지난 세션을 뜻으로 찾고, 위키의 링크·겹침을 본다. 터미널 세션용 MCP 서버도 낸다",
  commands: [search, get, status, links, pairs, sync, mcp],
};
