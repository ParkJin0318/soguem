import { describe, expect, test } from "bun:test";
import type { PackDocumentSummary, PackSnapshot } from "../../feature/plugins/pack-models.ts";
import { SettingsSuggester, type SettingsSuggestSeams } from "../settings-suggest.ts";

function skill(name: string, summary?: string): PackDocumentSummary {
  return {
    id: name, packID: "", kind: "skill", name, ...(summary === undefined ? {} : { summary }),
    frontmatter: { fields: [] }, filePath: "", modifiedAt: "2026-01-01T00:00:00Z", companions: [],
  };
}

function pack(id: string, skills: PackDocumentSummary[], manifestName?: string): PackSnapshot {
  const manifest = manifestName === undefined ? undefined : { name: manifestName, description: undefined, version: undefined, author: undefined };
  return { id, scope: "pack", root: `/packs/${id}`, ...(manifest === undefined ? {} : { manifest }), agents: [], skills };
}

function make(overrides: Partial<SettingsSuggestSeams> = {}) {
  const suggester = new SettingsSuggester({
    home: "/home/me",
    which: () => null,
    isExecutable: () => false,
    scanPacks: () => [],
    scanUserScopes: () => [],
    packsRoot: "/app/packs",
    ...overrides,
  });
  return { suggester };
}

describe("스킬 후보", () => {
  test("전역 스킬은 맨 이름, 팩의 스킬은 플러그인 이름을 붙여 낸다", async () => {
    const seen: string[] = [];
    const { suggester } = make({
      scanUserScopes: (home) => {
        seen.push(home);
        return [
          { ...pack("~/.claude", [skill("review-rules", "PR 을\n등급으로  가른다"), skill("write-reply")]), scope: "user", title: "전역" },
          { ...pack("~/.agents", [skill("write-reply"), skill("agy-only")]), scope: "user", title: "전역 · Antigravity" },
        ];
      },
      scanPacks: (root) => {
        seen.push(root);
        return [pack("cli", [skill("atlassian", "Jira 를 읽는다")], "tools"), pack("extras", [skill("draw")])];
      },
    });
    const { skills } = await suggester.suggest({ modules: ["sessions"] });
    expect(seen).toEqual(["/home/me", "/app/packs"]);
    expect(skills).toEqual([
      { value: "review-rules", detail: "PR 을 등급으로 가른다", group: "전역" },
      { value: "write-reply", group: "전역" },
      { value: "agy-only", group: "전역 · Antigravity" },
      { value: "tools:atlassian", detail: "Jira 를 읽는다", group: "tools" },
      { value: "extras:draw", group: "extras" },
    ]);
  });

  test("세션도 위키도 켜지 않았으면 스킬을 읽지 않는다", async () => {
    let scans = 0;
    const { suggester } = make({ scanUserScopes: () => { scans += 1; return []; } });
    const value = await suggester.suggest({ modules: ["meetings", "calendar"] });
    expect(scans).toBe(0);
    expect(value.skills).toEqual([]);
  });

  test("스캔이 던져도 나머지 후보는 온다", async () => {
    const { suggester } = make({
      scanUserScopes: () => { throw new Error("읽을 수 없다"); },
      scanPacks: () => [pack("cli", [skill("atlassian")], "tools")],
    });
    const { skills } = await suggester.suggest({ modules: ["sessions"] });
    expect(skills.map((option) => option.value)).toEqual(["tools:atlassian"]);
  });
});

describe("이 머신에서 읽는 값", () => {
  test("claude 는 PATH 에서 찾은 것을 권하고 관례 자리의 것을 뒤에 둔다", async () => {
    const { suggester } = make({
      which: (name) => (name === "claude" ? "/tools/bin/claude" : null),
      isExecutable: (path) => path === "/tools/bin/claude" || path === "/home/me/.local/bin/claude",
    });
    const { claudeExecutable } = await suggester.suggest({ modules: ["sessions"] });
    expect(claudeExecutable).toEqual([{ value: "/tools/bin/claude", recommended: true }, { value: "/home/me/.local/bin/claude" }]);
  });
});
