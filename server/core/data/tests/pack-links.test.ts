import { afterEach, describe, expect, test } from "bun:test";
import { existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readlinkSync, realpathSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import {
  APP_ONLY_PACKS, SOGUEM_PACKS, LEGACY_PACK_LINK_PREFIX, packLinkStatus, skillsDirectory, skillsDirOff, syncPackLinks, type PackLinkInput,
} from "../pack-links.ts";

const roots: string[] = [];

afterEach(() => {
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

function world(packs: readonly string[] = ["soguem", "soguem-knowledge", "soguem-meeting", "soguem-calendar", "soguem-genui"]): { home: string; skills: string; repo: string; packsRoot: string } {
  const home = realpathSync(mkdtempSync(join(tmpdir(), "pack-links-")));
  roots.push(home);
  const repo = join(home, "src", "acme-soguem");
  const packsRoot = join(repo, "packs");
  for (const name of packs) addPack(packsRoot, name);
  expect(home.startsWith(realpathSync(homedir()))).toBe(false);
  return { home, skills: skillsDirectory(home), repo, packsRoot };
}

function addPack(packsRoot: string, name: string): void {
  mkdirSync(join(packsRoot, name, ".claude-plugin"), { recursive: true });
  writeFileSync(join(packsRoot, name, ".claude-plugin", "plugin.json"), JSON.stringify({ name }));
}

const input = (w: ReturnType<typeof world>, off: string[] = []): PackLinkInput => ({ skillsDir: w.skills, packsRoot: w.packsRoot, off });
const linkOf = (w: ReturnType<typeof world>, name: string) => join(w.skills, name);
const entries = (dir: string) => (existsSync(dir) ? readdirSync(dir).sort() : []);

describe("팩 링크 맞추기", () => {
  test("켠 팩마다 같은 이름의 `<팩>` → packs/<팩> 링크를 만든다 — 앱 세션에만 싣는 팩과 끈 팩은 빼고, 스킬 폴더가 없으면 만든다", () => {
    const w = world();
    const result = syncPackLinks(input(w, ["soguem-meeting"]));
    expect(entries(w.skills)).toEqual(["soguem", "soguem-calendar", "soguem-knowledge"]);
    for (const name of ["soguem-calendar", "soguem", "soguem-knowledge"]) {
      expect(lstatSync(linkOf(w, name)).isSymbolicLink()).toBe(true);
      expect(readlinkSync(linkOf(w, name))).toBe(join(w.packsRoot, name));
    }
    expect(result.created).toEqual(["soguem", "soguem-calendar", "soguem-knowledge"].map((name) => linkOf(w, name)));
    expect(result.removed).toEqual([]);
    expect(result.failed).toBeUndefined();
    expect(result.rows.map((row) => [row.name, row.state])).toEqual([
      ["soguem", "linked"], ["soguem-calendar", "linked"], ["soguem-genui", "appOnly"], ["soguem-knowledge", "linked"], ["soguem-meeting", "off"],
    ]);
    expect(syncPackLinks(input(w, ["soguem-meeting"]))).toMatchObject({ created: [], removed: [] });
  });

  test("끈 팩·없어진 팩·레포를 옮겨 대상이 없어진 우리 링크는 지우고, 다른 레포를 가리키던 우리 링크는 이 레포로 바꾼다", () => {
    const w = world();
    syncPackLinks(input(w));
    const old = join(w.home, "old-checkout", "packs");
    addPack(old, "soguem-knowledge");
    rmSync(linkOf(w, "soguem-knowledge"));
    symlinkSync(join(old, "soguem-knowledge"), linkOf(w, "soguem-knowledge"));
    symlinkSync(join(w.home, "gone", "packs", "soguem-confluence"), linkOf(w, "soguem-confluence"));
    rmSync(join(w.packsRoot, "soguem-calendar"), { recursive: true });

    const before = packLinkStatus(input(w, ["soguem-meeting"]));
    expect(before.rows.find((row) => row.name === "soguem-knowledge")).toMatchObject({ state: "missing", detail: expect.stringContaining(join(old, "soguem-knowledge")) });
    const gone = ["soguem-calendar", "soguem-confluence", "soguem-knowledge", "soguem-meeting"].map((name) => linkOf(w, name)).sort();
    expect(before.stale.sort()).toEqual(gone);
    expect(readlinkSync(linkOf(w, "soguem-knowledge"))).toBe(join(old, "soguem-knowledge"));

    const result = syncPackLinks(input(w, ["soguem-meeting"]));
    expect(result.removed!.sort()).toEqual(gone);
    expect(result.created).toEqual([linkOf(w, "soguem-knowledge")]);
    expect(result.stale).toEqual([]);
    expect(entries(w.skills)).toEqual(["soguem", "soguem-knowledge"]);
    expect(readlinkSync(linkOf(w, "soguem-knowledge"))).toBe(join(w.packsRoot, "soguem-knowledge"));
    expect(existsSync(join(old, "soguem-knowledge", ".claude-plugin", "plugin.json"))).toBe(true);
    expect(existsSync(join(w.packsRoot, "soguem-meeting", ".claude-plugin", "plugin.json"))).toBe(true);
  });

  test("진짜 폴더·다른 곳을 가리키는 링크·팩 이름 꼴이 아닌 링크는 건드리지 않는다 — 그 팩은 막힘으로 알린다", () => {
    const w = world();
    mkdirSync(join(w.skills, "soguem-knowledge"), { recursive: true });
    writeFileSync(join(w.skills, "soguem-knowledge", "SKILL.md"), "사람이 만든 스킬");
    symlinkSync(join(w.home, "elsewhere", "soguem-meeting"), linkOf(w, "soguem-meeting"));
    symlinkSync(join(w.packsRoot, "soguem-calendar"), join(w.skills, "calendar"));
    mkdirSync(join(w.skills, "soguem-notes"), { recursive: true });
    writeFileSync(join(w.skills, "soguem-notes", "SKILL.md"), "사람의 전역 스킬");
    symlinkSync(join(w.home, "other", "packs", "acme"), join(w.skills, "soguem-acme"));

    const result = syncPackLinks(input(w));
    expect(result.rows.filter((row) => row.state === "blocked").map((row) => [row.name, row.detail])).toEqual([
      ["soguem-knowledge", expect.stringContaining("같은 이름의 폴더")],
      ["soguem-meeting", expect.stringContaining(join(w.home, "elsewhere", "soguem-meeting"))],
    ]);
    expect(result.removed).toEqual([]);
    expect(lstatSync(linkOf(w, "soguem-knowledge")).isDirectory()).toBe(true);
    expect(readlinkSync(linkOf(w, "soguem-meeting"))).toBe(join(w.home, "elsewhere", "soguem-meeting"));
    expect(readlinkSync(join(w.skills, "calendar"))).toBe(join(w.packsRoot, "soguem-calendar"));
    expect(readlinkSync(join(w.skills, "soguem-acme"))).toBe(join(w.home, "other", "packs", "acme"));
    expect(existsSync(join(w.skills, "soguem-notes", "SKILL.md"))).toBe(true);
    expect(entries(w.skills)).toEqual([
      "calendar", "soguem", "soguem-acme", "soguem-calendar", "soguem-knowledge", "soguem-meeting", "soguem-notes",
    ]);
  });

  test("이름을 바꾸기 전의 링크(`soguem-pack-<옛 팩>` → packs/<옛 팩>)는 거두고 새 이름으로 다시 만든다", () => {
    const w = world();
    mkdirSync(w.skills, { recursive: true });
    for (const old of ["soguem", "knowledge", "calendar"]) symlinkSync(join(w.packsRoot, old), join(w.skills, `${LEGACY_PACK_LINK_PREFIX}${old}`));
    symlinkSync(join(w.home, "elsewhere", "work"), join(w.skills, `${LEGACY_PACK_LINK_PREFIX}work`));

    const result = syncPackLinks(input(w));
    expect(result.removed!.sort()).toEqual(["calendar", "soguem", "knowledge"].map((old) => join(w.skills, `${LEGACY_PACK_LINK_PREFIX}${old}`)).sort());
    expect(entries(w.skills)).toEqual(["soguem", "soguem-calendar", "soguem-knowledge", "soguem-meeting", "soguem-pack-work"]);
  });

  test("이 빌드가 모르는 팩은 링크하지 않는다 — 앱 세션의 플래그 층이 끄지 못한다", () => {
    const w = world(["soguem", "soguem-acme"]);
    const result = syncPackLinks(input(w));
    expect(result.rows.map((row) => [row.name, row.state])).toEqual([["soguem", "linked"], ["soguem-acme", "unknown"]]);
    expect(entries(w.skills)).toEqual(["soguem"]);
  });

  test("레포 자리를 모르거나 packs/ 가 없으면 만들지 않고 우리 링크를 거둔다", () => {
    const w = world();
    syncPackLinks(input(w));
    expect(syncPackLinks({ skillsDir: w.skills, packsRoot: join(w.home, "없는 레포", "packs"), off: [] }).removed).toHaveLength(4);
    expect(entries(w.skills)).toEqual([]);
    syncPackLinks(input(w));
    expect(syncPackLinks({ skillsDir: w.skills, packsRoot: undefined, off: [] })).toMatchObject({ packsRoot: "", rows: [], created: [] });
    expect(entries(w.skills)).toEqual([]);
  });

  test("앱 세션의 플래그 층은 이 빌드가 아는 팩 전부의 `@skills-dir` 사본을 끈다", () => {
    expect(skillsDirOff()).toEqual(Object.fromEntries(SOGUEM_PACKS.map((name) => [`${name}@skills-dir`, false])));
    for (const name of APP_ONLY_PACKS) expect(SOGUEM_PACKS as readonly string[]).toContain(name);
  });
});
