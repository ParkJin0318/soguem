import { describe, expect, test } from "bun:test";
import { CommandCatalog, type CommandEntry } from "../session/command-catalog.ts";
import { newLiveSessionStatus } from "../session/conversation-model.ts";

function entries(agentCommands: { name: string; description?: string; hint?: string }[]): CommandEntry[] {
  return CommandCatalog.entries({
    ...newLiveSessionStatus(),
    commands: agentCommands.map((command) => ({ name: command.name, description: command.description ?? "", ...(command.hint !== undefined ? { hint: command.hint } : {}) })),
  });
}

const names = (draft: string, candidates: CommandEntry[]): string[] =>
  CommandCatalog.completions(draft, candidates).map((match) => (match.alias === undefined ? match.entry.name : `${match.entry.name} (${match.alias})`));

describe("명령 목록", () => {
  test("치지 않았으면 앱의 명령이 표의 차례로 먼저, 에이전트의 명령이 받은 차례로 뒤에 — 자르지 않는다", () => {
    const all = entries([{ name: "zeta" }, { name: "review" }, { name: "pack:skill" }]);
    const shown = names("/", all);
    expect(shown.slice(0, 4)).toEqual(["btw", "rewind", "fork", "mcp"]);
    expect(shown.slice(-3)).toEqual(["zeta", "review", "pack:skill"]);
    expect(shown.length).toBe(all.length);
    expect(shown.length).toBeGreaterThan(30);
  });

  test("앱이 대신하는 이름과 그 별칭, 앱에서 쓸 수 없는 명령은 에이전트의 줄로 서지 않는다", () => {
    const shown = names("/", entries([{ name: "model" }, { name: "cost" }, { name: "login" }, { name: "review" }]));
    expect(shown.filter((name) => name === "model")).toHaveLength(1);
    expect(shown).not.toContain("cost");
    expect(shown).not.toContain("login");
    expect(shown).toContain("review");
  });

  test("순위 — 이름 일치, 별칭 일치, 앞부분, 별칭 앞부분, 콜론 뒤 앞부분, 가운데, 설명, 흩어진 글자", () => {
    const all = entries([
      { name: "code-review" }, { name: "pack:computer-use" }, { name: "update-config" }, { name: "doctor-plus", description: "진단" },
      { name: "import", description: "copy files in" },
    ]);
    const shown = names("/co", all);
    expect(shown.slice(0, 5)).toEqual(["context", "config", "copy", "compact", "code-review"]);
    expect(shown.indexOf("resume (continue)")).toBeGreaterThan(shown.indexOf("code-review"));
    expect(shown.indexOf("pack:computer-use")).toBeGreaterThan(shown.indexOf("resume (continue)"));
    expect(shown.indexOf("update-config")).toBeGreaterThan(shown.indexOf("pack:computer-use"));
    expect(names("/cost", all)[0]).toBe("usage (cost)");
    expect(names("/settings", all)[0]).toBe("config (settings)");
    expect(names("/copy", all)).toEqual(["copy", "import"]);
    expect(names("/dctr", all)).toEqual(["doctor", "doctor-plus"]);
    expect(names("/요약", all)).toEqual(["compact"]);
    expect(names("/zzzz", all)).toEqual([]);
    expect(names("/model opus", all)).toEqual([]);
  });
});

describe("모르는 명령", () => {
  const all = entries([{ name: "review" }, { name: "pack:skill" }]);

  test("목록에도 앱의 표에도 없는 이름이면 알리고, 한두 글자 차이의 명령을 곁들인다", () => {
    expect(CommandCatalog.unknown("/reviw 이 파일", all)).toEqual({ name: "reviw", closest: "review" });
    expect(CommandCatalog.unknown("/frk", all)).toEqual({ name: "frk", closest: "fork" });
    expect(CommandCatalog.unknown("/nothing-like-it", all)).toEqual({ name: "nothing-like-it" });
  });

  test("있는 명령·별칭·경로·보통 글은 가리지 않는다", () => {
    expect(CommandCatalog.unknown("/review", all)).toBeUndefined();
    expect(CommandCatalog.unknown("/pack:skill 인자", all)).toBeUndefined();
    expect(CommandCatalog.unknown("/cost", all)).toBeUndefined();
    expect(CommandCatalog.unknown("/compact 한국어로", all)).toBeUndefined();
    expect(CommandCatalog.unknown("/tmp/a.txt 를 읽어 줘", all)).toBeUndefined();
    expect(CommandCatalog.unknown("안녕 /foo", all)).toBeUndefined();
  });

  test("에이전트의 명령을 아직 받지 못한 세션에서는 가리지 않는다 — 있는 명령을 없다고 하게 된다", () => {
    expect(CommandCatalog.unknown("/review", entries([]))).toBeUndefined();
    expect(CommandCatalog.unknown("/whatever", entries([]))).toBeUndefined();
  });
});
