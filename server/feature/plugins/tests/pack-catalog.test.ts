import { describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, readFileSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { scanPacks, scanUserScope } from "../pack-catalog.ts";
import {
  frontmatterMaxTurns, frontmatterModel, frontmatterName, frontmatterPermissionMode, frontmatterSkills, frontmatterSummary,
  frontmatterTools, parseFrontmatter, splitFrontmatter, unknownFields,
} from "../../../../shared/frontmatter.ts";
import {
  findDocument, searchHits,
} from "../pack-models.ts";
import { newID } from "../../../../shared/time.ts";
import { repoRoot } from "../../../core/domain/tests/contract/fixtures.ts";
import { trimWhitespacesAndNewlines } from "../../../../shared/strings.ts";

function makePacks(files: Record<string, string>): string {
  const root = join(tmpdir(), `pack-test-${newID()}`);
  for (const [path, content] of Object.entries(files)) {
    const file = join(root, path);
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, content, "utf8");
  }
  return root;
}

const lines = (...parts: string[]) => parts.join("\n");

describe("PackFrontmatterTests", () => {
  test("foldedBlockScalar", () => {
    const fm = parseFrontmatter(lines(
      "name: foo",
      "description: >-",
      "  첫 줄 설명이고",
      "  둘째 줄로 이어진다",
    ));
    expect(frontmatterName(fm)).toBe("foo");
    expect(frontmatterSummary(fm)).toBe("첫 줄 설명이고 둘째 줄로 이어진다");
  });

  test("literalBlockScalarPreservesNewlines", () => {
    const fm = parseFrontmatter(lines(
      "notes: |",
      "  첫 줄",
      "  둘째 줄",
    ));
    expect(fm.fields[0]?.value).toEqual({ kind: "scalar", value: "첫 줄\n둘째 줄" });
  });

  test("blockSequence", () => {
    const fm = parseFrontmatter(lines(
      "tools:",
      "  - Grep",
      "  - Read",
      "  - mcp__soguem__register_artifact",
    ));
    expect(frontmatterTools(fm)).toEqual(["Grep", "Read", "mcp__soguem__register_artifact"]);
  });

  test("bareScalarPromotesToList", () => {
    const fm = parseFrontmatter("tools: Bash");
    expect(frontmatterTools(fm)).toEqual(["Bash"]);
  });

  test("inlineArray", () => {
    const fm = parseFrontmatter("skills: [data-layer, di, lint]");
    expect(frontmatterSkills(fm)).toEqual(["data-layer", "di", "lint"]);
  });

  test("typedScalars", () => {
    const fm = parseFrontmatter(lines(
      "model: haiku",
      "maxTurns: 50",
      "permissionMode: acceptEdits",
    ));
    expect(frontmatterModel(fm)).toBe("haiku");
    expect(frontmatterMaxTurns(fm)).toBe(50);
    expect(frontmatterPermissionMode(fm)).toBe("acceptEdits");
  });

  test("unknownFieldsKeepOrder", () => {
    const fm = parseFrontmatter(lines(
      "zeta: 1",
      "name: foo",
      "alpha: 2",
    ));
    expect(unknownFields(fm).map((field) => field.key)).toEqual(["zeta", "alpha"]);
  });

  test("splitSeparatesBody", () => {
    const { frontmatterText, body } = splitFrontmatter(lines(
      "---",
      "name: foo",
      "---",
      "",
      "# 제목",
      "",
      "본문 중 수평선:",
      "",
      "---",
      "",
      "끝",
    ));
    expect(frontmatterText).toBe("name: foo");
    expect(body.startsWith("---")).toBe(false);
    expect(body).toContain("# 제목");
    expect(body).toContain("\n---\n");
  });

  test("splitWithoutFrontmatter", () => {
    const text = "# 그냥 문서\n\n본문";
    const { frontmatterText, body } = splitFrontmatter(text);
    expect(frontmatterText).toBeNull();
    expect(body).toBe(text);
  });

  test("splitUnterminatedFenceFailsOpen", () => {
    const text = "---\nname: foo\n본문이 그냥 이어진다";
    const { frontmatterText, body } = splitFrontmatter(text);
    expect(frontmatterText).toBeNull();
    expect(body).toBe(text);
  });

  test("quotedScalarUnquotes", () => {
    const fm = parseFrontmatter("name: \"따옴표 값\"");
    expect(frontmatterName(fm)).toBe("따옴표 값");
  });
});

describe("PackCatalogTests", () => {
  const fixture = () =>
    makePacks({
      "alpha/agents/builder.md": lines(
        "---",
        "name: alpha-builder",
        "description: >-",
        "  알파 빌더 에이전트",
        "tools:",
        "  - Read",
        "  - Edit",
        "model: sonnet",
        "---",
        "# 본문",
      ),
      "alpha/agents/nameless.md": "---\nmodel: haiku\n---\n# 이름 없는 에이전트",
      "alpha/skills/tool-a/SKILL.md": lines(
        "---",
        "name: tool-a",
        "description: 알파 스킬",
        "---",
        "# 스킬 본문",
      ),
      "alpha/skills/tool-a/script.py": "print()",
      "alpha/skills/tool-a/references/deep.md": "# 참고",
      "alpha/.claude-plugin/plugin.json": lines(
        "{\"name\": \"alpha\", \"description\": \"알파 팩\", \"version\": \"0.1.0\",",
        " \"author\": {\"name\": \"Jin\", \"email\": \"j@example.com\"}}",
      ),
      "core/agents/shared-reviewer.md": "---\nname: shared-reviewer\n---\n# 공용 리뷰어",
      "broken/.claude-plugin/plugin.json": "{잘못된 json",
      "broken/agents/x.md": "# frontmatter 없는 에이전트",
      "notes/README.md": "팩 아님 — agents/·skills/ 없음",
      "legacy/capabilities.yaml": "plan:\n  build: [shared-reviewer]\n",
      "legacy/config.yaml": "jira:\n  site: example.atlassian.net\n",
    });

  test("scanDiscoversPacksSorted", () => {
    const packs = scanPacks(fixture());
    expect(packs.map((pack) => pack.id)).toEqual(["alpha", "broken", "core"]);
  });

  test("scanMissingRootReturnsEmpty", () => {
    const missing = join(tmpdir(), `pack-test-missing-${newID()}`);
    expect(scanPacks(missing)).toEqual([]);
  });

  test("agentMetadata", () => {
    const packs = scanPacks(fixture());
    const alpha = packs.find((pack) => pack.id === "alpha");
    if (!alpha) throw new Error("alpha 팩 없음");
    expect(alpha.agents.map((agent) => agent.name)).toEqual(["alpha-builder", "nameless"]);
    const builder = alpha.agents[0];
    if (!builder) throw new Error("에이전트 없음");
    expect(builder.id).toBe("alpha/agents/builder.md");
    expect(builder.summary).toBe("알파 빌더 에이전트");
    expect(frontmatterTools(builder.frontmatter)).toEqual(["Read", "Edit"]);
    expect(frontmatterModel(builder.frontmatter)).toBe("sonnet");
  });

  test("skillCompanions", () => {
    const packs = scanPacks(fixture());
    const skill = findDocument("alpha/skills/tool-a/SKILL.md", packs);
    if (!skill) throw new Error("스킬 없음");
    expect(skill.kind).toBe("skill");
    expect(skill.companions.map((file) => file.relPath)).toEqual(["references/deep.md", "script.py"]);
  });

  test("manifestParsedAndBrokenTolerated", () => {
    const packs = scanPacks(fixture());
    const alpha = packs.find((pack) => pack.id === "alpha");
    if (!alpha) throw new Error("alpha 팩 없음");
    expect(alpha.manifest?.version).toBe("0.1.0");

    const broken = packs.find((pack) => pack.id === "broken");
    if (!broken) throw new Error("broken 팩 없음");
    expect(broken.manifest).toBeUndefined();
    expect(broken.agents.length).toBe(1);
    expect(broken.agents[0]?.name).toBe("x");
  });

  test("searchHitsMatchNameAndSummary", () => {
    const packs = scanPacks(fixture());
    expect(searchHits(packs, "builder").map((doc) => doc.name)).toEqual(["alpha-builder"]);
    expect(searchHits(packs, "알파 스킬").map((doc) => doc.name)).toEqual(["tool-a"]);
    expect(searchHits(packs, "없는검색어")).toEqual([]);
  });

  test("realPacksSmoke", () => {
    const root = join(repoRoot(), "server", "packs");
    if (!existsSync(root)) return;
    const packs = scanPacks(root);
    expect(packs.map((pack) => pack.id)).toEqual([
      "soguem", "soguem-calendar", "soguem-design", "soguem-genui", "soguem-knowledge", "soguem-meeting", "soguem-sessions",
    ]);

    const playbook = packs.find((pack) => pack.id === "soguem-genui")?.skills.find((skill) => skill.name === "master-playbook");
    if (!playbook) throw new Error("master-playbook 스킬 없음");
    expect((playbook.summary ?? "").length).toBeGreaterThan(0);
    for (const doc of packs.flatMap((pack) => [...pack.agents, ...pack.skills])) {
      const text = readFileSync(doc.filePath, "utf8");
      const { body } = splitFrontmatter(text);
      expect(trimWhitespacesAndNewlines(body).startsWith("---"), `${doc.id} 본문이 frontmatter 펜스로 시작`).toBe(false);
      expect(body.includes(`\nname: ${doc.name}\n`), `${doc.id} 본문에 frontmatter 잔재`).toBe(false);
    }
  });
});

describe("scanUserScope", () => {
  const home = () => makePacks({
    ".claude/agents/reviewer.md": "---\nname: reviewer\n---\n# 전역 에이전트",
    ".claude/skills/note/SKILL.md": "---\nname: note\ndescription: 전역 스킬\n---\n# 본문",
    ".claude/skills/note/template.md": "틀",
    ".claude/skills/synced/bucket/docx/SKILL.md": "---\nname: docx\n---\n# 내려온 스킬",
    ".claude/skills/.trash/old/SKILL.md": "---\nname: old\n---\n# 버린 스킬",
    ".claude/settings.json": "{}",
  });

  test("agents/·skills/ 를 ~/.claude 머리의 id 로 싣는다", () => {
    const root = home();
    const user = scanUserScope(root);
    if (!user) throw new Error("전역 묶음 없음");
    expect(user).toMatchObject({ id: "~/.claude", scope: "user", root: join(root, ".claude") });
    expect(user.manifest).toBeUndefined();
    expect(user.agents.map((agent) => agent.id)).toEqual(["~/.claude/agents/reviewer.md"]);
    expect(user.skills.map((skill) => skill.id)).toEqual(["~/.claude/skills/note/SKILL.md"]);
    expect(user.skills[0]?.companions.map((file) => file.relPath)).toEqual(["template.md"]);
  });

  test("다른 레포로 가는 링크인 스킬 폴더를 따라간다", () => {
    const root = home();
    const elsewhere = makePacks({ "linked/SKILL.md": "---\nname: linked\n---\n# 링크된 스킬" });
    symlinkSync(join(elsewhere, "linked"), join(root, ".claude/skills/linked"));
    const linked = scanUserScope(root)?.skills.find((skill) => skill.name === "linked");
    expect(linked?.id).toBe("~/.claude/skills/linked/SKILL.md");
    expect(readFileSync(linked!.filePath, "utf8")).toContain("링크된 스킬");
  });

  test("agents/·skills/ 가 둘 다 없으면 null", () => {
    expect(scanUserScope(makePacks({ ".claude/settings.json": "{}" }))).toBeNull();
    expect(scanUserScope(join(tmpdir(), `pack-test-missing-${newID()}`))).toBeNull();
  });

  test("팩과 한 목록에 있어도 문서 id 가 겹치지 않는다", () => {
    const packs = scanPacks(makePacks({ "~/agents/reviewer.md": "# 팩 에이전트" }));
    const user = scanUserScope(home());
    if (!user) throw new Error("전역 묶음 없음");
    const all = [...packs, user];
    expect(packs.map((pack) => pack.scope)).toEqual(["pack"]);
    expect(findDocument("~/agents/reviewer.md", all)?.packID).toBe("~");
    expect(findDocument("~/.claude/agents/reviewer.md", all)?.packID).toBe("~/.claude");
  });
});

describe("PackFrontmatter", () => {
  test("빈 줄은 뒤에 들여쓴 줄이 이어질 때만 블록의 일부다", () => {
    const fm = parseFrontmatter(lines(
      "notes: |",
      "    깊은 줄",
      "",
      "  얕은 줄",
      "",
      "name: foo",
    ));
    expect(fm.fields[0]?.value).toEqual({ kind: "scalar", value: "  깊은 줄\n\n얕은 줄" });
    expect(frontmatterName(fm)).toBe("foo");
  });

  test("시퀀스가 아닌 들여쓴 연속은 폴드, 콜론 없는 최상위 줄·주석은 건너뛴다", () => {
    const fm = parseFrontmatter(lines(
      "# 주석",
      "콜론 없는 줄",
      "description:",
      "  첫 줄",
      "  둘째 줄",
      "tools:",
      "  -",
      "  - \"Read\"",
      "url: https://example.com",
    ));
    expect(fm.fields.map((field) => field.key)).toEqual(["description", "tools", "url"]);
    expect(frontmatterSummary(fm)).toBe("첫 줄 둘째 줄");
    expect(frontmatterTools(fm)).toEqual(["", "Read"]);
    expect(fm.fields[2]?.value).toEqual({ kind: "scalar", value: "https://example.com" });
  });

  test("maxTurns 는 정수 꼴일 때만 숫자다", () => {
    expect(frontmatterMaxTurns(parseFrontmatter("maxTurns: 12abc"))).toBeNull();
    expect(frontmatterMaxTurns(parseFrontmatter("maxTurns: [1]"))).toBeNull();
    expect(frontmatterTools(parseFrontmatter("tools:"))).toEqual([]);
  });
});
