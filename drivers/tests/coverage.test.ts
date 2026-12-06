import { describe, expect, test } from "bun:test";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { AGY_COVERAGE, agyToken } from "../coverage/agy.ts";
import { agyHookEvents, censusDiff, claudeWireCensus, helpFlags, protoServiceMethods } from "../coverage/census.ts";
import { CLAUDE_COVERAGE, claudeToken } from "../coverage/claude.ts";
import { checkCoverage, coverageCounts, coverageOf, each, excluded, wired, type CoverageGroup, type CoverageProblem } from "../coverage/ledger.ts";

const COVERAGE = join(import.meta.dir, "..", "coverage");
const snapshot = (name: string): Record<string, unknown> => JSON.parse(readFileSync(join(COVERAGE, `${name}-wire.json`), "utf8")) as Record<string, unknown>;
const items = (snap: Record<string, unknown>, group: string): string[] => (Array.isArray(snap[group]) ? snap[group] as string[] : []);
const AGY_RPC_SNAPSHOT = join(COVERAGE, "agy-rpc.local.json");
const AGY_RPC_LEDGER = join(COVERAGE, "agy-rpc.local.ts");

async function agyTables(): Promise<{ snap: Record<string, unknown>; table: typeof AGY_COVERAGE }> {
  const snap = snapshot("agy");
  if (!existsSync(AGY_RPC_SNAPSHOT)) return { snap: { ...snap, rpc: Object.keys(AGY_COVERAGE.rpc.rows) }, table: AGY_COVERAGE };
  const local = existsSync(AGY_RPC_LEDGER) ? ((await import(AGY_RPC_LEDGER)) as { AGY_RPC_LOCAL: CoverageGroup }).AGY_RPC_LOCAL : { rows: {} };
  const rpc: CoverageGroup = {
    rows: { ...AGY_COVERAGE.rpc.rows, ...local.rows },
    rules: [...(AGY_COVERAGE.rpc.rules ?? []), ...(local.rules ?? [])],
  };
  const rpcSnapshot = JSON.parse(readFileSync(AGY_RPC_SNAPSHOT, "utf8")) as Record<string, unknown>;
  return { snap: { ...snap, rpc: items(rpcSnapshot, "rpc") }, table: { ...AGY_COVERAGE, rpc } };
}

const agy = await agyTables();

function report(problems: CoverageProblem[]): string {
  return problems.map((problem) => `${problem.group} · ${problem.item}: ${problem.problem}`).join("\n");
}

describe("기준표", () => {
  test("Claude 의 선의 모든 항목에 줄이 있고 자리가 맞다", () => {
    const snap = snapshot("claude");
    const problems = (Object.keys(CLAUDE_COVERAGE) as (keyof typeof CLAUDE_COVERAGE)[])
      .flatMap((group) => checkCoverage(group, items(snap, group), CLAUDE_COVERAGE[group], (item) => claudeToken(group, item)));
    expect(report(problems)).toBe("");
  });

  test("agy 의 선의 모든 항목에 줄이 있고 자리가 맞다", () => {
    const problems = (Object.keys(agy.table) as (keyof typeof AGY_COVERAGE)[])
      .flatMap((group) => checkCoverage(group, items(agy.snap, group), agy.table[group], (item) => agyToken(group, item)));
    expect(report(problems)).toBe("");
  });

  test("붙이기로 하고 붙이지 않은 줄이 없다", () => {
    const left: string[] = [];
    for (const [name, snap, table] of [["claude", snapshot("claude"), CLAUDE_COVERAGE], ["agy", agy.snap, agy.table]] as const) {
      for (const [group, coverage] of Object.entries(table) as [string, CoverageGroup][]) {
        const pending = coverageCounts(items(snap, group), coverage).pending;
        if (pending > 0) left.push(`${name}.${group}: ${pending}`);
      }
    }
    expect(left).toEqual([]);
  });
});

describe("기준표의 대조", () => {
  const group: CoverageGroup = {
    rows: { ...each(["alpha"], wired("coverage/ledger.ts", undefined, "CoverageRow")), beta: excluded("쓰지 않는다") },
    rules: [{ pattern: /Get\w+/, row: excluded("묶어 뺀다") }],
  };

  test("줄 없는 항목과 조사표에 없는 줄을 짚는다", () => {
    const problems = checkCoverage("g", ["alpha", "gamma", "GetThing"], group);
    expect(problems.map((problem) => `${problem.item}: ${problem.problem}`)).toEqual([
      "gamma: 기준표에 줄이 없습니다",
      "beta: 조사표에 없는 항목입니다(없어졌으면 줄을 지우고, 실측으로 안 것이면 observed 로 적습니다)",
    ]);
  });

  test("자리에 이름이 없는 wired 와 까닭 없는 제외를 짚는다", () => {
    const bad: CoverageGroup = { rows: { alpha: wired("coverage/ledger.ts"), beta: { status: "excluded" }, gamma: wired("coverage/없는-파일.ts") } };
    expect(checkCoverage("g", ["alpha", "beta", "gamma"], bad).map((problem) => problem.problem)).toEqual([
      "coverage/ledger.ts 에 「alpha」 이 없습니다", "까닭이 없습니다", "자리의 파일이 없습니다: coverage/없는-파일.ts",
    ]);
  });

  test("줄과 규칙에 함께 걸리면 짚는다", () => {
    const twice: CoverageGroup = { rows: { GetThing: excluded("줄") }, rules: [{ pattern: /Get\w+/, row: excluded("규칙") }] };
    expect(coverageOf(twice, "GetThing").ambiguous).toBe(true);
    expect(checkCoverage("g", ["GetThing"], twice)[0]?.problem).toBe("줄이나 규칙 둘 이상에 걸립니다");
  });
});

describe("선의 조사", () => {
  const DECLARATIONS = `
/** 주석의 { 와 ; 는 세지 않는다 */
declare type SDKControlRequestInner = SDKControlInterruptRequest | SDKControlMcpToggleRequest;
declare type SDKControlInterruptRequest = {
    subtype: 'interrupt';
};
declare type SDKControlMcpToggleRequest = {
    subtype: 'mcp_toggle';
    serverName: string;
};
export declare type SDKMessage = SDKAssistantMessage | SDKResultMessage | SDKStatusMessage;
export declare type SDKAssistantMessage = {
    type: 'assistant';
    message: { content: { type: 'text' }[] };
};
export declare type SDKResultMessage = SDKResultSuccess | SDKResultError;
export declare type SDKResultSuccess = { type: 'result'; subtype: 'success'; };
export declare type SDKResultError = { type: 'result'; subtype: 'error_max_turns' | 'error_during_execution'; };
export declare type SDKStatusMessage = { type: 'system'; subtype: 'status'; };
export declare const HOOK_EVENTS: readonly ['PreToolUse', 'Stop'];
export declare type Options = {
    cwd?: string;
    /** 설명 */
    hooks?: Partial<Record<string, { a: string; }[]>>;
    stderr?: (data: string) => void;
};
export declare function query(_params: { prompt: string; }): void;
export declare async function listSessions(): Promise<void>;
`;

  test("SDK 의 타입 선언에서 제어 요청·메시지·훅·옵션·함수를 뽑는다", () => {
    expect(claudeWireCensus(DECLARATIONS)).toEqual({
      requests: ["interrupt", "mcp_toggle"],
      messages: ["assistant", "result/error_during_execution", "result/error_max_turns", "result/success", "system/status"],
      hooks: ["PreToolUse", "Stop"],
      options: ["cwd", "hooks", "stderr"],
      functions: ["listSessions", "query"],
    });
  });

  test("도움말의 줄 머리에 선 플래그만 뽑는다", () => {
    const help = [
      "  --add-dir <directories...>            More directories",
      "  -c, --continue                        Continue (see --resume)",
      "  --allowedTools, --allowed-tools <tools...>",
      "                                        --debug='!hooks'",
      "Available subcommands:",
    ].join("\n");
    expect(helpFlags(help)).toEqual(["--add-dir", "--allowed-tools", "--allowedTools", "--continue"]);
  });

  function field(number: number, body: Uint8Array | string): Uint8Array {
    const bytes = typeof body === "string" ? new TextEncoder().encode(body) : body;
    return Uint8Array.from([(number << 3) | 2, bytes.length, ...bytes]);
  }
  const join2 = (...parts: Uint8Array[]): Uint8Array => Uint8Array.from(parts.flatMap((part) => [...part]));

  test("실행 파일에 박힌 서술자에서 서비스의 메서드를 읽는다", () => {
    const method = (name: string, streaming: boolean): Uint8Array =>
      field(2, join2(field(1, name), field(2, ".pkg.In"), field(3, ".pkg.Out"), ...(streaming ? [Uint8Array.from([6 << 3, 1])] : [])));
    const descriptor = join2(
      field(1, "third_party/x/language_server_pb/language_server.proto"), field(2, "pkg"),
      field(4, field(1, "In")),
      field(6, join2(field(1, "OtherService"), method("Ping", false))),
      field(6, join2(field(1, "LanguageServerService"), method("StartCascade", false), method("StreamAgentStateUpdates", true))),
    );
    const other = join2(field(1, "other.proto"), field(3, "third_party/x/language_server_pb/language_server.proto"));
    const binary = join2(Uint8Array.from([0, 1, 2, 3]), other, Uint8Array.from([9, 9]), descriptor, Uint8Array.from([0, 0]));
    expect(protoServiceMethods(binary, "language_server_pb/language_server.proto", "LanguageServerService")).toEqual([
      { name: "StartCascade", streaming: false }, { name: "StreamAgentStateUpdates", streaming: true },
    ]);
    expect(protoServiceMethods(binary, "language_server_pb/language_server.proto", "없는 서비스")).toEqual([]);
  });

  test("훅 인자의 이름에서 훅 이벤트를 읽는다 — 모르는 이름은 그대로 낸다", () => {
    const binary = new TextEncoder().encode("\x00pre_tool_hook_args\x00stop_hook_args\x01brand_new_hook_args\x00Bad_hook_args");
    expect(agyHookEvents(binary)).toEqual(["brand_new_hook_args", "PreToolUse", "Stop"]);
  });

  test("달라진 항목을 낸다", () => {
    expect(censusDiff(["a", "b"], ["b", "c"])).toEqual({ added: ["c"], removed: ["a"] });
  });
});
