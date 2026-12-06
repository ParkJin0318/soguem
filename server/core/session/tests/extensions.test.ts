import { describe, expect, test } from "bun:test";
import { createToolServer } from "../../../../drivers/index.ts";
import { mergeContributions, runGates, type SessionGate } from "../extensions.ts";

const server = (name: string) => createToolServer({ name, tools: [] });

describe("mergeContributions", () => {
  test("시스템 프롬프트는 꽂은 순서대로 모으고 빈 글은 버린다", () => {
    const merged = mergeContributions([{ systemPrompt: "첫째 도구 규칙" }, {}, { systemPrompt: "  둘째 도구 규칙\n" }, { systemPrompt: "  " }]);
    expect(merged.systemPrompt).toEqual(["첫째 도구 규칙", "둘째 도구 규칙"]);
  });

  test("묻지 않고 쓰는 도구는 합치고, 플러그인 폴더는 한 번씩 잇는다", () => {
    const when = () => true;
    const merged = mergeContributions([
      { autoAllow: ["mcp__turn__wrap_up", "mcp__turn__update_plan"], pluginDirs: ["/p/a"] },
      { autoAllow: ["mcp__turn__wrap_up"], pluginDirs: ["/p/a", "/p/b"], autoAllowWhen: when },
      {},
    ]);
    expect([...merged.autoAllow]).toEqual(["mcp__turn__wrap_up", "mcp__turn__update_plan"]);
    expect(merged.pluginDirs).toEqual(["/p/a", "/p/b"]);
    expect(merged.autoAllowWhen).toEqual([when]);
  });

  test("MCP 서버는 이름이 겹치거나 열쇠와 서버 이름이 다르면 던진다", () => {
    expect(mergeContributions([{ mcpServers: { turn: server("turn") } }, { mcpServers: { genui: server("genui") } }]).mcpServers.map((s) => s.name))
      .toEqual(["turn", "genui"]);
    expect(() => mergeContributions([{ mcpServers: { turn: server("turn") } }, { mcpServers: { turn: server("turn") } }])).toThrow("turn");
    expect(() => mergeContributions([{ mcpServers: { turn: server("genui") } }])).toThrow("맞지 않습니다");
  });

  test("세션 env 는 얹고 이름이 겹치면 던진다", () => {
    expect(mergeContributions([{ environment: { A: "1" } }, { environment: { B: "2" } }]).environment).toEqual({ A: "1", B: "2" });
    expect(() => mergeContributions([{ environment: { A: "1" } }, { environment: { A: "2" } }])).toThrow("A");
  });
});

describe("runGates", () => {
  const call = { toolName: "Bash", input: { command: "ls" } };
  const gate = (decide: SessionGate["decide"]): SessionGate => ({ decide });

  test("막는 것이 묻는 것을 이기고, 묻는 것은 먼저 물은 사유를 쓴다", () => {
    const ask1 = gate(() => ({ kind: "ask", reason: "하나" }));
    const ask2 = gate(() => ({ kind: "ask", reason: "둘" }));
    const deny = gate(() => ({ kind: "deny", reason: "막음" }));
    const pass = gate(() => undefined);
    expect(runGates([pass, ask1, ask2], call)).toEqual({ kind: "ask", reason: "하나" });
    expect(runGates([ask1, deny, ask2], call)).toEqual({ kind: "deny", reason: "막음" });
    expect(runGates([pass, pass], call)).toBeUndefined();
    expect(runGates([], call)).toBeUndefined();
  });

  test("관문이 던지면 묻는다 — 열린 채로 두지 않는다", () => {
    const broken = gate(() => {
      throw new Error("boom");
    });
    expect(runGates([broken], call)).toMatchObject({ kind: "ask" });
    expect(runGates([broken, gate(() => ({ kind: "deny", reason: "막음" }))], call)).toMatchObject({ kind: "deny" });
  });
});
