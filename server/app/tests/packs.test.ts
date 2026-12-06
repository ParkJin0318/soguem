import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { attachPack, ENGINE_PACKS, isPackOff, packCatalog, PackExtension, serverPacksRoot } from "../../core/session/packs.ts";
import { settingsPacks } from "../settings-packs.ts";
import type { SessionEngine } from "../../core/session/engine.ts";
import type { SessionExtension } from "../../core/session/extensions.ts";
import { CALENDAR_PACK } from "../../feature/calendar/module.ts";
import { GENUI_PACK } from "../../feature/genui/module.ts";
import { MEETING_PACK } from "../../feature/meetings/install.ts";
import { SESSIONS_PACK } from "../../feature/sessions/module.ts";
import { KNOWLEDGE_PACK } from "../../core/knowledge/module.ts";

const PACKS = join(import.meta.dir, "..", "..", "packs");

const OWNERS: Record<string, string> = {
  ...Object.fromEntries(ENGINE_PACKS.map((pack) => [pack, "세션 엔진"])),
  [GENUI_PACK]: "생성 UI 모듈",
  [CALENDAR_PACK]: "일정 모듈",
  [MEETING_PACK]: "미팅 모듈",
  [KNOWLEDGE_PACK]: "지식 검색 바탕",
  [SESSIONS_PACK]: "세션 탭 모듈",
};

function recorder(): { engine: SessionEngine; extensions: Map<string, SessionExtension> } {
  const extensions = new Map<string, SessionExtension>();
  const engine = {
    extend: (extension: SessionExtension) => void extensions.set(extension.name, extension),
    unextend: (name: string) => void extensions.delete(name),
  } as unknown as SessionEngine;
  return { engine, extensions };
}

describe("팩의 주인", () => {
  test("레포의 팩 폴더마다 싣는 주인이 정확히 하나다", () => {
    const folders = readdirSync(PACKS, { withFileTypes: true }).filter((entry) => entry.isDirectory()).map((entry) => entry.name).sort();
    expect(ENGINE_PACKS.length + 5).toBe(Object.keys(OWNERS).length);
    expect(Object.keys(OWNERS).sort()).toEqual(folders);
  });

  test("attachPack 은 팩 폴더가 있으면 모듈 이름으로 얹고, 없어지면 내린다", () => {
    const root = mkdtempSync(join(tmpdir(), "packs-"));
    mkdirSync(join(root, "calendar"));
    const { engine, extensions } = recorder();
    attachPack(engine, "calendar", root, "calendar");
    const extension = extensions.get("calendar");
    expect(extension).toBeInstanceOf(PackExtension);
    expect(extension!.contribute({})).toEqual({ pluginDirs: [join(root, "calendar")] });

    attachPack(engine, "calendar", join(root, "elsewhere"), "calendar");
    expect(extensions.has("calendar")).toBe(false);
  });

  test("attachPack 은 엔진이나 레포 경로가 없으면 아무것도 하지 않는다", () => {
    const { engine, extensions } = recorder();
    expect(() => attachPack(undefined, "meetings", "/repo/packs", "meeting")).not.toThrow();
    attachPack(engine, "meetings", undefined, "meeting");
    expect(extensions.size).toBe(0);
  });
});

describe("끈 팩", () => {
  test("레포 packs/ 바로 아래의 그 이름 폴더만 끈 것으로 본다 — 차례는 그대로다", () => {
    const root = "/repo/packs";
    expect(isPackOff("/repo/packs/soguem-meeting", root, ["soguem-meeting"])).toBe(true);
    expect(isPackOff("/repo/packs/./soguem-meeting", root, ["soguem-meeting"])).toBe(true);
    expect(isPackOff("/elsewhere/soguem-meeting", root, ["soguem-meeting"])).toBe(false);
    expect(isPackOff("/repo/packs/soguem-calendar", root, ["soguem-meeting"])).toBe(false);
    expect(isPackOff("/repo/packs/soguem-meeting", undefined, ["soguem-meeting"])).toBe(false);
  });
});

describe("설정의 팩 쪽", () => {
  const temps: string[] = [];
  afterEach(() => {
    for (const path of temps.splice(0)) rmSync(path, { recursive: true, force: true });
  });
  const temp = (prefix: string): string => {
    const path = mkdtempSync(join(tmpdir(), prefix));
    temps.push(path);
    return path;
  };

  function repo(): string {
    const root = temp("settings-packs-");
    const pack = (name: string, manifest: Record<string, unknown> | string) => {
      mkdirSync(join(root, "server", "packs", name, ".claude-plugin"), { recursive: true });
      writeFileSync(join(root, "server", "packs", name, ".claude-plugin", "plugin.json"), typeof manifest === "string" ? manifest : JSON.stringify(manifest));
    };
    pack("zeta", { name: "zeta", displayName: "zeta (마지막 팩)", description: "acme 의 끝 팩입니다." });
    pack("alpha", { name: "alpha", description: "표시 이름이 없는 팩" });
    pack("broken", "{ 깨진 json");
    pack("soguem-genui", { name: "soguem-genui", description: "화면 조각 지침." });
    mkdirSync(join(root, "server", "packs", "not-a-pack"));
    mkdirSync(join(root, "server", "packs", ".hidden", ".claude-plugin"), { recursive: true });
    writeFileSync(join(root, "server", "packs", "README.md"), "# 팩");
    return root;
  }

  test("plugin.json 이 있는 폴더를 이름 순으로 — 표시 이름이 없으면 폴더 이름, 깨진 머리는 이름만", () => {
    const root = repo();
    expect(packCatalog(join(root, "server", "packs"))).toEqual([
      { name: "alpha", title: "alpha", description: "표시 이름이 없는 팩" },
      { name: "broken", title: "broken", description: "" },
      { name: "soguem-genui", title: "soguem-genui", description: "화면 조각 지침." },
      { name: "zeta", title: "zeta (마지막 팩)", description: "acme 의 끝 팩입니다." },
    ]);
    expect(packCatalog(join(root, "없는 자리"))).toEqual([]);
  });

  test("세션이 싣는 팩 자리를 읽고, 그 자리가 없거나 팩이 없으면 까닭을 낸다", () => {
    const root = repo();
    const value = settingsPacks(join(root, "server", "packs"));
    expect(value.root).toBe(join(root, "server", "packs"));
    expect(value.problem).toBeUndefined();
    expect(value.packs.map((pack) => pack.name)).toEqual(["alpha", "broken", "soguem-genui", "zeta"]);
    expect(value.note).toContain("새로 뜨는 세션부터");
    expect(value.packs.find((pack) => pack.name === "soguem-genui")?.description).toBe("화면 조각 지침. 앱이 띄운 세션에만 싣고 터미널에는 링크하지 않습니다 — 도구가 앱 프로세스 안에만 있습니다.");

    expect(settingsPacks(join(root, "없는 자리"))).toMatchObject({ packs: [], problem: expect.stringContaining("새 빌드로 업데이트해 주십시오") });
    const empty = temp("settings-packs-empty-");
    expect(settingsPacks(empty)).toMatchObject({ packs: [], problem: expect.stringContaining("팩(.claude-plugin/plugin.json 이 든 폴더)이 없습니다") });
  });

  test("팩 자리는 도는 서버와 같은 빌드의 것 하나다 — 묶인 서버는 current/packs, 레포의 소스로 도는 서버는 그 체크아웃의 server/packs", () => {
    expect(serverPacksRoot("/data/server/current/main.js")).toBe("/data/server/current/packs");
    expect(serverPacksRoot("/data/server/0123456789ab/main.js")).toBe("/data/server/current/packs");
    expect(serverPacksRoot("/repo/server/app/main.ts")).toBe(PACKS);
    expect(serverPacksRoot(undefined)).toBe(PACKS);
  });
});
