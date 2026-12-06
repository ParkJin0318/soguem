import { afterEach, describe, expect, test } from "bun:test";
import type { CoreServices } from "../assembly.ts";
import { AppHost, type HostServer } from "../../core/host/host.ts";
import { MODULE_CATALOG, MODULE_IDS, resolveModules, type ModuleID } from "../../../shared/catalog.ts";
import { installModules } from "../modules.ts";
import { install as installGateway } from "../../core/gateway/module.ts";
import type { AppStateValue, SettingsSetupStateValue } from "../../../shared/protocol/app.ts";
import { AUTO_SETUP_IDS, checkSettings, missingModelSetups, type SettingsCheckSeams } from "../settings-check.ts";
import type { IntentHandler } from "../../../shared/protocol/daemon.ts";
import {
  INTEGRATION_SETTINGS_ID, integrationSettingsSchema, newIntegrationSettings, type IntegrationSettings,
} from "../../../shared/models/integration-settings.ts";
import { LocalStore } from "../../core/data/local-store.ts";

class FakeServer implements HostServer {
  published: { topic: string; value: unknown }[] = [];
  intents = new Map<string, IntentHandler>();

  publish(topic: string, value: unknown): void {
    this.published.push({ topic, value: structuredClone(value) });
  }

  emit(): void {}

  registerIntent(name: string, handler: IntentHandler): void {
    if (this.intents.has(name)) throw new Error(`dup ${name}`);
    this.intents.set(name, handler);
  }

  last<T>(topic: string): T | undefined {
    return this.published.findLast((entry) => entry.topic === topic)?.value as T | undefined;
  }
}

const hosts: AppHost[] = [];
afterEach(async () => {
  for (const host of hosts.splice(0)) await host.shutdown();
});

function make(saved?: Partial<IntegrationSettings>) {
  const server = new FakeServer();
  const store = LocalStore.temporary();
  if (saved !== undefined) store.upsert("setting", { ...newIntegrationSettings(saved), id: INTEGRATION_SETTINGS_ID });
  const restarts: number[] = [];
  const assembled: string[][] = [];
  const host = new AppHost({
    server, store, home: "/nonexistent-home",
    assemble: (input) => {
      assembled.push([...(input.modules ?? [])]);
      return { sources: [], meetingNotices: [], packsRoot: "/packs" } as unknown as CoreServices;
    },
    defaultSettings: () => newIntegrationSettings({ soguemRepoPath: "/default" }),
    restart: () => { restarts.push(1); },
  });
  hosts.push(host);
  return { server, store, host, restarts, assembled };
}

describe("모듈 명세", () => {
  test("명세 순서로 돌려준다", () => {
    expect(resolveModules(["git"])).toEqual(["git"]);
    expect(resolveModules(["wiki", "sessions", "meetings"])).toEqual(["sessions", "meetings", "wiki"]);
  });

  test("모르는 id 는 버린다", () => {
    expect(resolveModules(["wiki", "없는-모듈"])).toEqual(["wiki"]);
    expect(resolveModules(["wiki", "builds"])).toEqual(["wiki"]);
    expect(resolveModules(["sessions", "work", "pr", "git"])).toEqual(["sessions", "git"]);
    expect(resolveModules([])).toEqual([]);
  });

  test("탭 id 는 모듈 사이에 겹치지 않는다", () => {
    const ids = MODULE_CATALOG.flatMap((spec) => spec.sections.map((section) => section.id));
    expect(new Set(ids).size).toBe(ids.length);
  });
});

describe("저장된 설정의 modules", () => {
  test("키가 없는 옛 행은 전부 켜진 것으로 읽는다", () => {
    const parsed = integrationSettingsSchema.parse({ soguemRepoPath: "/repo" });
    expect(parsed.modules).toEqual([...MODULE_IDS]);
    expect(parsed.theme).toEqual({ mode: "system" });
  });

  test("걷어낸 모듈의 저장된 id 는 버리고 읽는다", () => {
    expect(integrationSettingsSchema.parse({ modules: ["work", "pr", "git"] }).modules).toEqual(["git"]);
  });

  test("모르는 테마 값은 기본값으로 떨어진다", () => {
    expect(integrationSettingsSchema.parse({ theme: { mode: "sepia", accent: "violet" } }).theme)
      .toEqual({ mode: "system" });
  });
});

describe("켠 모듈만 꽂는다", () => {
  test("세션·미팅·위키만 켜면 다른 모듈의 의도가 없다", async () => {
    const { server, host, assembled } = make({ modules: ["sessions", "meetings", "wiki"] });
    installModules(host);
    expect(host.onboarding).toBe(false);
    const names = [...server.intents.keys()];
    expect(names).toContain("sessions.open");
    expect(names).toContain("wiki.page");
    expect(names.some((name) => name.startsWith("meetings."))).toBe(true);
    for (const prefix of ["plugins.", "overview.calendar.", "git."]) {
      expect(names.filter((name) => name.startsWith(prefix))).toEqual([]);
    }
    await host.bootstrap();
    expect(assembled[0]).toEqual(expect.arrayContaining(["sessions", "meetings", "wiki"]));
    expect(assembled[0]).not.toContain("calendar");
    const app = server.last<AppStateValue>("app")!;
    expect(app.onboarding).toBe(false);
    expect(app.sections).toEqual([
      { id: "session", group: "dev" }, { id: "meetings", group: "tools" }, { id: "wiki", group: "tools" },
    ]);
    expect(app.sidebar).toEqual([
      { id: "main", title: "", sections: ["meetings", "wiki", "session"] },
    ]);
    expect(app.modules.filter((module) => module.enabled).map((module) => module.id)).toEqual(["sessions", "meetings", "wiki"]);
  });

  test("세션을 켜면 엔진이 오고, 엔진에 기대는 모듈을 같이 켜도 엔진은 하나다", () => {
    const alone = make({ modules: ["sessions"] });
    installModules(alone.host);
    expect(alone.host.module("sessionEngine")).toBeDefined();
    const both = make({ modules: ["sessions", "genui", "devices", "desktop", "browser"] });
    expect(() => installModules(both.host)).not.toThrow();
    expect([...both.server.intents.keys()].filter((name) => name.startsWith("browser."))).toContain("browser.navigate");
  });

  test("세션을 켜지 않으면 엔진이 없다", () => {
    const { server, host } = make({ modules: ["meetings", "wiki"] });
    installModules(host);
    expect(host.module("sessionEngine")).toBeUndefined();
    expect([...server.intents.keys()].filter((name) => name.startsWith("session.") || name.startsWith("sessions."))).toEqual([]);
  });

  test("관문 연산은 세션 모듈과 무관하게 늘 꽂힌다 — 미팅만 켠 서버와 온보딩에서도 셸 훅으로 묻는 에이전트의 도구가 답을 받는다", async () => {
    for (const saved of [{ modules: ["meetings"] as ModuleID[] }, { modules: ["sessions"] as ModuleID[] }, undefined]) {
      const { server, host } = make(saved);
      installModules(host);
      const gate = server.intents.get("cli:session.gate");
      expect(gate).toBeDefined();
      const answer = await gate!({ key: "nope", agent: "agy", payload: { toolCall: { name: "write_file", args: {} } } }) as { output: { decision: string } };
      expect(answer.output.decision).toBe("force_ask");
    }
  });

  test("전부 켠 설치는 의도 이름이 겹치지 않고 다 꽂힌다", () => {
    const { host } = make({});
    expect(() => installModules(host)).not.toThrow();
    for (const id of MODULE_IDS) expect(host.module(id)).toBeDefined();
  });
});

describe("애드온", () => {
  test("내장 모듈에 얹은 것은 그 모듈을 켰을 때만 그 모듈 뒤에 꽂힌다", () => {
    const seen: string[] = [];
    const addons = {
      modules: {},
      extensions: {
        git: (host: AppHost) => { seen.push(host.module("git") === undefined ? "먼저" : "뒤"); return [{ name: "git-extra" }]; },
      },
    };
    const on = make({ modules: ["git"] });
    installModules(on.host, addons);
    expect(on.host.module("git-extra")).toBeDefined();
    expect(seen).toEqual(["뒤"]);

    const off = make({ modules: ["wiki"] });
    installModules(off.host, addons);
    expect(off.host.module("git-extra")).toBeUndefined();
  });

  test("명세에 없는 애드온 모듈은 꽂히지 않고 내장 모듈을 갈아 끼우지 못한다", () => {
    const addons = {
      modules: { ghost: () => [{ name: "ghost" }], wiki: () => [{ name: "wiki-replaced" }] },
      extensions: {},
    };
    const { host } = make({ modules: ["wiki"] });
    installModules(host, addons);
    expect(host.module("ghost")).toBeUndefined();
    expect(host.module("wiki-replaced")).toBeUndefined();
    expect(host.module("wiki")).toBeDefined();
  });
});

describe("온보딩", () => {
  test("설정 행이 없으면 아무 모듈도 켜지 않고 화면에 알린다", async () => {
    const { server, host } = make();
    installModules(host);
    expect(host.onboarding).toBe(true);
    expect(host.enabledModules).toEqual([]);
    const intents = [...server.intents.keys()].sort();
    expect(intents.filter((name) => !name.startsWith("cli:"))).toEqual([
      "app.update.check", "app.update.restart",
      "onboarding.chat.action", "onboarding.chat.send", "onboarding.chat.start", "onboarding.chat.stop", "onboarding.draft.patch", "onboarding.open", "onboarding.start",
      "settings.check", "settings.packs", "settings.save", "settings.setup", "settings.suggest", "settings.terminal",
    ]);
    const gateway = new Set<string>();
    installGateway({ cli: (name: string) => void gateway.add(`cli:${name}`) } as unknown as AppHost);
    expect(gateway.size).toBeGreaterThan(0);
    for (const name of ["cli:packs.link", "cli:packs.status", "cli:server.setup", ...gateway]) expect(intents).toContain(name);
    expect(intents.filter((name) => /^cli:(calendar|meeting|knowledge)\./.test(name))).toEqual([]);
    await host.bootstrap();
    const app = server.last<AppStateValue>("app")!;
    expect(app).toMatchObject({ onboarding: true, bootstrapped: true, sections: [] });
    expect(app.modules.map((module) => module.id)).toEqual([...MODULE_IDS]);
    expect(server.last<IntegrationSettings>("settings")?.soguemRepoPath).toBe("/default");
    const draft = server.last<{ draft: IntegrationSettings }>("onboarding.draft")?.draft;
    expect(draft?.soguemRepoPath).toBe("/default");
    expect(draft?.modules).toEqual(["sessions", "meetings", "wiki"]);
    expect(server.last<{ availability: unknown }>("onboarding.chat")?.availability).toEqual({ state: "checking" });
  });

  test("온보딩의 첫 저장은 의존을 채워 적고 데몬을 다시 띄운다", async () => {
    const { server, store, host, restarts } = make();
    installModules(host);
    await host.bootstrap();
    await server.intents.get("settings.save")!({
      settings: { ...newIntegrationSettings({ soguemRepoPath: "/default" }), modules: ["meetings", "git"], theme: { mode: "dark" } },
    });
    expect(restarts).toHaveLength(1);
    const saved = store.fetch("setting", INTEGRATION_SETTINGS_ID, integrationSettingsSchema)!;
    expect(saved.modules).toEqual(["meetings", "git"]);
    expect(saved.theme).toEqual({ mode: "dark" });
    expect(server.last<AppStateValue>("app")?.onboarding).toBe(true);
  });
});

describe("준비물 점검", () => {
  interface Present {
    agy?: boolean;
    claude?: boolean; vault?: boolean; repo?: boolean;
    meeting?: boolean; whisper?: boolean;
    source?: boolean;
    helper?: boolean; screen?: boolean;
    knowledge?: boolean; wikiTools?: boolean;
    android?: boolean; xcode?: boolean; baguette?: boolean;
    desktop?: boolean; access?: boolean;
  }
  const seams = (present: Present = {}): SettingsCheckSeams => {
    return {
      which: (name) => ((name === "claude" && present.claude === true) || (name === "agy" && present.agy === true) || (name === "baguette" && present.baguette === true)
        ? `/bin/${name}` : null),
      isDirectory: (path) => (path.endsWith("/packs") || path.includes("/packs/") ? present.repo === true : present.vault === true),
      isFile: () => false,
      audioHelper: () => (present.helper === true ? "/app/meeting-audio" : undefined),
      audioHelperBuildCommand: () => (present.source === true ? "swift build --package-path /repo/native" : undefined),
      transcriptionReady: () => present.meeting === true,
      transcriptionModelReady: () => present.meeting === true && present.whisper !== false,
      diarizationReady: () => present.meeting === true,
      screenCaptureAllowed: () => present.screen === true,
      androidSdk: () => (present.android === true ? "/sdk" : undefined),
      xcodeSimulator: () => present.xcode === true,
      knowledgeProblem: () => (present.knowledge === true ? undefined : "임베딩 모델 이 없습니다."),
      wikiToolsReady: () => present.wikiTools === true,
      packsRoot: () => "/repo/server/packs",
      desktopBinary: () => (present.desktop === true ? "/data/tools/agent-desktop" : undefined),
      desktopAccessAllowed: () => present.access === true,
      browserBinary: () => undefined,
      browserChrome: () => undefined,
    };
  };
  const check = (modules: ModuleID[], present: Present = {}) => checkSettings(
    newIntegrationSettings({ soguemRepoPath: "/repo", modules }),
    seams(present),
  );
  const marks = (items: ReturnType<typeof checkSettings>) => items.map((item) => `${item.label}:${item.ok}`);

  test("생성 UI 는 켰을 때만 스킬 팩을 본다", () => {
    const genui = marks(checkSettings(
      newIntegrationSettings({ soguemRepoPath: "/repo", modules: ["sessions", "genui"] }), seams({ claude: true, vault: true, repo: true }),
    )).filter((mark) => mark.startsWith("생성 UI"));
    expect(genui).toEqual(["생성 UI 스킬 팩:true"]);
    expect(marks(check(["sessions"])).some((mark) => mark.startsWith("생성 UI"))).toBe(false);
  });
  test("기기 화면은 켰을 때만 에뮬레이터·시뮬레이터 도구를 보고, baguette 는 터미널 명령으로 채운다", () => {
    const rows = (present: Present) => check(["sessions", "devices"], { claude: true, repo: true, ...present })
      .filter((item) => item.modules.includes("devices"));
    expect(rows({}).map((item) => `${item.label}:${item.ok}`)).toEqual(["Android 에뮬레이터:false", "Xcode 시뮬레이터:false", "baguette:false"]);
    expect(rows({}).find((item) => item.label === "baguette")).toMatchObject({
      detail: "없습니다. 없으면 iOS 시뮬레이터 화면을 띄우지 못합니다.", command: "brew install baguette",
    });
    expect(rows({ android: true, xcode: true, baguette: true }).map((item) => `${item.label}:${item.ok}:${item.detail}`)).toEqual([
      "Android 에뮬레이터:true:/sdk", "Xcode 시뮬레이터:true:있습니다.", "baguette:true:/bin/baguette",
    ]);
    expect(check(["sessions"]).some((item) => item.modules.includes("devices"))).toBe(false);
  });
  test("데스크톱 조작은 켰을 때만 agent-desktop 를 보고, 받아 둔 뒤에야 손쉬운 사용 권한을 묻는다 — 둘 다 앱이 채운다", () => {
    const rows = (present: Present) => check(["sessions", "desktop"], { claude: true, repo: true, ...present })
      .filter((item) => item.modules.includes("desktop"));
    expect(rows({}).map((item) => `${item.label}:${item.ok}`)).toEqual(["agent-desktop:false"]);
    expect(rows({})[0]).toMatchObject({ detail: "없습니다. 없으면 세션이 데스크톱 앱을 읽거나 조작하지 못합니다.", setup: { id: "desktop" } });
    expect(rows({})[0]!.setup!.note).toContain("PATH 에는 올리지 않습니다");
    expect(rows({ desktop: true }).map((item) => `${item.label}:${item.ok}`)).toEqual(["agent-desktop:true", "손쉬운 사용 권한:false"]);
    expect(rows({ desktop: true })[1]).toMatchObject({ setup: { id: "desktopAccess" } });
    expect(rows({ desktop: true, access: true }).map((item) => `${item.label}:${item.ok}:${item.detail}`)).toEqual([
      "agent-desktop:true:/data/tools/agent-desktop", "손쉬운 사용 권한:true:허용돼 있습니다. 붙인 앱의 화면을 읽고 조작합니다.",
    ]);
    expect(check(["sessions"]).some((item) => item.modules.includes("desktop"))).toBe(false);
  });
  test("세션을 켜면 엔진 팩(CLI 공통·디자인 지침)을 본다 — 앱이 레포에서 바로 싣는다", () => {
    const missing = check(["sessions"]).find((item) => item.label === "soguem 스킬 팩");
    expect(missing).toMatchObject({
      modules: ["sessions"], ok: false,
      detail: "/repo/server/packs 에 soguem·soguem-design 팩이 없습니다. 없으면 세션이 그 팩의 스킬(soguem CLI 사용법·디자인 지침) 없이 뜹니다.",
    });
    expect(check(["sessions"], { repo: true }).find((item) => item.label === "soguem 스킬 팩")).toMatchObject({ modules: ["sessions"], ok: true, detail: "/repo/server/packs" });
    expect(check(["wiki", "meetings"]).some((item) => item.label === "soguem 스킬 팩")).toBe(false);
  });
  test("켠 모듈이 필요로 하는 것만 묻는다", () => {
    const items = check(["wiki"]);
    expect(items.map((item) => item.label)).toEqual(["vault 폴더", "지식 검색 모델", "문서 추출·전사 도구"]);
    expect(items[0]).toMatchObject({ modules: ["wiki"], ok: false });
    expect(check(["wiki"], { knowledge: true, vault: true }).find((item) => item.label === "지식 검색 모델")).toEqual(
      { modules: ["wiki"], label: "지식 검색 모델", ok: true, detail: "갖춰져 있습니다. 뜻으로 찾고 재순위까지 매깁니다." },
    );
  });

  test("지식 검색 모델이 빠졌으면 앱이 설치한다 — 무엇을 하는지 버튼에 붙일 설명이 함께 온다", () => {
    const line = check(["wiki", "meetings"]).find((item) => item.label === "지식 검색 모델")!;
    expect(line).toMatchObject({ modules: ["wiki", "meetings"], ok: false, detail: "임베딩 모델 이 없습니다.", setup: { id: "knowledge" } });
    expect(line.setup!.note).toContain("재순위 모델을 이 맥에서 만듭니다");
  });

  test("위키를 켜면 문서 추출·전사 도구를 본다 — 빠졌으면 앱이 환경과 OCR·전사 모델을 갖춘다", () => {
    const missing = check(["wiki"]).find((item) => item.label === "문서 추출·전사 도구")!;
    expect(missing).toMatchObject({ modules: ["wiki"], ok: false, setup: { id: "wikiTools" } });
    expect(missing.setup!.note).toContain("OCR 모델");
    expect(missing.setup!.note).toContain("앱이 뜰 때 스스로 설치합니다");
    expect(check(["wiki"], { wikiTools: true }).find((item) => item.label === "문서 추출·전사 도구")).toMatchObject({ ok: true });
    expect(check(["meetings"]).some((item) => item.label === "문서 추출·전사 도구")).toBe(false);
  });

  test("전사 환경이 있어도 모델을 받지 않았으면 빠진 것으로 보고 같은 설치로 채운다", () => {
    const row = check(["meetings"], { meeting: true, whisper: false }).find((item) => item.label === "전사 환경")!;
    expect(row).toMatchObject({ ok: false, setup: { id: "transcription" } });
    expect(row.detail).toContain("전사 모델");
    expect(row.setup!.note).toContain("전사 모델(약 1.5GB)을 받습니다");
  });

  test("앱이 스스로 까는 것은 모델 넷뿐이다 — 점검이 설치를 내미는 줄과 늘 같다", () => {
    const flags = ["meeting", "whisper", "knowledge", "wikiTools"] as const;
    const moduleSets: ModuleID[][] = [[], ["sessions"], ["wiki"], ["meetings"], ["wiki", "meetings"], ["sessions", "wiki", "meetings", "desktop"]];
    for (const modules of moduleSets) {
      for (let bits = 0; bits < 1 << flags.length; bits += 1) {
        const present: Present = { helper: true, desktop: true };
        flags.forEach((flag, index) => { present[flag] = (bits & (1 << index)) !== 0; });
        const settings = newIntegrationSettings({ soguemRepoPath: "/repo", modules });
        const offered = checkSettings(settings, seams(present))
          .flatMap((item) => (!item.ok && item.setup !== undefined && (AUTO_SETUP_IDS as readonly string[]).includes(item.setup.id) ? [item.setup.id] : []));
        expect(missingModelSetups(settings, seams(present)).toSorted()).toEqual([...new Set(offered)].toSorted());
      }
    }
    expect(missingModelSetups(newIntegrationSettings({ modules: ["wiki", "meetings"] }), seams({ helper: true }))).toEqual(["knowledge", "diarization", "transcription", "wikiTools"]);
    const permission = check(["meetings"], { helper: true }).find((item) => item.setup?.id === "screenCapture")!;
    expect(permission.setup!.note).not.toContain("스스로 설치합니다");
  });

  test("세션·미팅·위키 — 있는 것은 통과로, 빠진 것은 까닭과 함께", () => {
    const items = check(["sessions", "meetings", "wiki"], { claude: true, vault: true });
    expect(marks(items)).toEqual([
      "claude 실행 파일:true", "vault 폴더:true",
      "녹음 도구(meeting-audio):false", "전사 환경:false", "화자 구분 환경:false", "지식 검색 모델:false", "문서 추출·전사 도구:false",
      "soguem 스킬 팩:false",
    ]);
    expect(items[0]).toMatchObject({ modules: ["sessions", "meetings"], detail: "/bin/claude" });
  });

  test("에이전트는 하나만 있어도 통과다 — 찾은 것만 한 줄씩 보이고 하나도 없을 때만 빠진 것으로 친다", () => {
    const agents = (items: ReturnType<typeof checkSettings>) => marks(items).filter((mark) => mark.includes("실행 파일") || mark.startsWith("미팅 요약"));
    expect(agents(check(["sessions"], { agy: true }))).toEqual(["agy 실행 파일:true"]);
    expect(agents(check(["sessions", "meetings"], { claude: true, agy: true }))).toEqual(["claude 실행 파일:true", "agy 실행 파일:true"]);
    const none = check(["meetings"]).find((item) => item.label === "에이전트 실행 파일")!;
    expect(none).toMatchObject({ modules: ["meetings"], ok: false, field: "claudeExecutable", detail: "찾지 못했습니다. Claude Code 나 Antigravity(agy)를 설치하거나 경로를 적어 주십시오." });
    expect(agents(check(["meetings"]))).toEqual(["에이전트 실행 파일:false"]);
    expect(agents(check(["wiki"], { claude: true }))).toEqual([]);
  });

  test("미팅 요약은 고른 모델의 에이전트로 돈다 — 그 에이전트만 없으면 따로 알린다", () => {
    const summary = (summaryModel: string, present: Present) => checkSettings(
      newIntegrationSettings({ soguemRepoPath: "/repo", modules: ["meetings"], summaryModel }), seams(present),
    ).find((item) => item.label === "미팅 요약 모델");
    expect(summary("agy:gemini-4-neon-high", { claude: true })).toMatchObject({ ok: false, modules: ["meetings"] });
    expect(summary("agy:gemini-4-neon-high", { claude: true })!.detail).toContain("agy");
    expect(summary("agy:gemini-4-neon-high", { claude: true, agy: true })).toBeUndefined();
    expect(summary("", { claude: true })).toBeUndefined();
    expect(summary("agy:gemini-4-neon-high", {})).toBeUndefined();
  });

  test("빠진 줄은 까닭 한 문장에 채우는 길을 따로 단다 — 앱이 하는 설치 또는 터미널 명령", () => {
    const find = (items: ReturnType<typeof checkSettings>, label: string) => items.find((item) => item.label.startsWith(label))!;
    const missing = check(["meetings"], { source: true });
    expect(find(missing, "전사 환경")).toMatchObject({ detail: "없습니다. 없으면 녹음만 남습니다.", setup: { id: "transcription" } });
    expect(find(missing, "화자 구분 환경")).toMatchObject({ detail: "없습니다. 없으면 화자를 나누지 않습니다.", setup: { id: "diarization" } });
    expect(find(missing, "전사 환경").setup!.note).toContain("mlx-whisper");
    expect(find(missing, "전사 환경").command).toBeUndefined();
    expect(find(missing, "녹음 도구")).toMatchObject({ detail: "없습니다. 소스에서 돌릴 때는 빌드해야 합니다.", command: "swift build --package-path /repo/native" });
    expect(find(check(["meetings"]), "녹음 도구")).toEqual({ modules: ["meetings"], label: "녹음 도구(meeting-audio)", ok: false, detail: "없습니다. 앱을 다시 설치해 주십시오." });
    expect(find(check(["meetings"]), "화면 기록 권한")).toBeUndefined();
    expect(find(check(["meetings"], { helper: true }), "화면 기록 권한"))
      .toMatchObject({ ok: false, detail: "허용되지 않았습니다. 없으면 일정에 없는 통화가 회의 제목 대신 앱 이름으로 저장됩니다.", setup: { id: "screenCapture" } });
    expect(find(check(["meetings"], { helper: true, screen: true }), "화면 기록 권한")).toMatchObject({ ok: true });
    const ready = find(check(["meetings"], { meeting: true }), "전사 환경");
    expect(ready).toEqual({ modules: ["meetings"], label: "전사 환경", ok: true, detail: "갖춰져 있습니다." });

    const settings = newIntegrationSettings({ soguemRepoPath: "/repo", modules: ["meetings"] });
    const during = checkSettings(settings, seams(), [
      { id: "transcription", state: "running", detail: "mlx-whisper 설치" },
      { id: "diarization", state: "failed", detail: "설치하지 못했습니다. 연결이 끊겼습니다." },
    ]);
    expect(find(during, "전사 환경")).toMatchObject({ ok: false, detail: "mlx-whisper 설치", setup: { id: "transcription", state: "running" } });
    expect(find(during, "화자 구분 환경")).toMatchObject({ ok: false, detail: "설치하지 못했습니다. 연결이 끊겼습니다.", setup: { state: "failed" } });
    const after = find(checkSettings(settings, seams(), [{ id: "transcription", state: "done", detail: "설치했습니다." }]), "전사 환경");
    expect(after.detail).toBe("없습니다. 없으면 녹음만 남습니다.");
    expect(after.setup!.state).toBeUndefined();

    expect(find(check(["devices"]), "baguette")).toMatchObject({ command: "brew install baguette" });
    expect(find(check(["devices"], { baguette: true }), "baguette").command).toBeUndefined();
  });

  test("모든 줄이 내용을 갖는다 — 표시만 있는 줄이 없다", () => {
    const all = [...MODULE_IDS];
    expect(check(all, {}).filter((item) => item.detail.trim() === "")).toEqual([]);
    const present = { claude: true, vault: true, repo: true, baguette: true, android: true, xcode: true };
    expect(check(all, present).filter((item) => item.detail.trim() === "")).toEqual([]);
  });
});

describe("준비물 설치", () => {
  test("설치가 끝나면 설정은 그대로 두고 다시 조립한다 — 첫 조립 전에는 하지 않는다", async () => {
    const { host, assembled, restarts } = make({ modules: ["sessions"] });
    installModules(host);
    await host.reassemble();
    expect(assembled).toHaveLength(0);
    await host.bootstrap();
    expect(assembled).toHaveLength(1);
    await host.reassemble();
    expect(assembled).toHaveLength(2);
    expect(restarts).toHaveLength(0);
  });

  test("온보딩에서도 설치 상태를 내보낸다 — 누른 것이 없으면 빈 목록이다", async () => {
    const { server, host } = make();
    installModules(host);
    await host.bootstrap();
    expect(server.last<SettingsSetupStateValue>("settings.setup")).toEqual({ jobs: [] });
  });
});

describe("모듈 변경", () => {
  test("켠 모듈이 바뀐 저장은 다시 띄우고, 그대로면 재조립만 한다", async () => {
    const { server, host, restarts, assembled } = make({ modules: ["sessions", "wiki"] });
    installModules(host);
    await host.bootstrap();
    const save = server.intents.get("settings.save")!;
    await save({ settings: { ...host.settings, claudeExecutable: "/opt/claude" } });
    expect(restarts).toHaveLength(0);
    expect(assembled).toHaveLength(2);
    await save({ settings: { ...host.settings, modules: ["sessions", "wiki", "git"] } });
    expect(restarts).toHaveLength(1);
    expect(assembled).toHaveLength(2);
  });

  test("녹음 중에는 모듈을 바꾸는 저장을 거절하고 값도 적지 않는다", async () => {
    const { server, store, host, restarts } = make({ modules: ["sessions", "wiki"] });
    installModules(host);
    await host.bootstrap();
    let recording = true;
    host.blockReassembly(() => recording);
    const save = server.intents.get("settings.save")!;
    await expect(save({ settings: { ...host.settings, modules: ["sessions", "wiki", "git"] } }))
      .rejects.toThrow("녹음 중에는 켠 기능을 바꿀 수 없습니다.");
    expect(restarts).toHaveLength(0);
    expect(store.fetch("setting", INTEGRATION_SETTINGS_ID, integrationSettingsSchema)?.modules).toEqual(["sessions", "wiki"]);
    await save({ settings: { ...host.settings, claudeExecutable: "/opt/claude" } });
    expect(host.settings.claudeExecutable).toBe("/opt/claude");
    recording = false;
    await save({ settings: { ...host.settings, modules: ["sessions", "wiki", "git"] } });
    expect(restarts).toHaveLength(1);
  });
});
