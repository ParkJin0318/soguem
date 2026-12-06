import { afterAll, afterEach, beforeAll, describe, expect, test } from "bun:test";
import { chmodSync, existsSync, mkdirSync, readFileSync, realpathSync, symlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { assemble, defaultSettings, soguemMeetingProfile, vaultDirectory, type AssembleOverrides, type CoreServices } from "../assembly.ts";
import { serverPacksRoot } from "../../core/session/packs.ts";
import { AppNotifier } from "../../core/host/notifier.ts";
import { newIntegrationSettings, type IntegrationSettings } from "../../../shared/models/integration-settings.ts";
import { meetingSettings } from "../../feature/meetings/integration-settings-meeting.ts";
import { bundledScriptPath } from "../../feature/meetings/diarization-setup.ts";
import { legacySupportDirectory } from "../../core/data/paths.ts";
import { LocalStore } from "../../core/data/local-store.ts";
import { tempFolders } from "../../tests/support/temp.ts";

const temp = tempFolders("inv-app-");
const opened: CoreServices[] = [];
let previousHome: string | undefined;

beforeAll(() => {
  previousHome = process.env.SOGUEM_HOME;
  process.env.SOGUEM_HOME = temp("inv-home-");
});
afterAll(() => {
  if (previousHome === undefined) delete process.env.SOGUEM_HOME;
  else process.env.SOGUEM_HOME = previousHome;
});
afterEach(() => {
  for (const services of opened.splice(0)) services.wiki?.close();
});

function repoFixture(options: { vault?: boolean } = {}): string {
  const root = temp("inv-repo-");
  if (options.vault === true) mkdirSync(join(root, "llm-wiki/wiki"), { recursive: true });
  return root;
}

function bare(): AssembleOverrides {
  return { audioHelper: () => undefined, meetingProfile: soguemMeetingProfile(temp("inv-meeting-")) };
}

function build(settings: IntegrationSettings, overrides: AssembleOverrides = bare(), modules?: readonly string[]): CoreServices {
  const services = assemble({
    settings, store: LocalStore.temporary(), notifier: new AppNotifier({ emit: () => {} }),
    ...(modules === undefined ? {} : { modules: new Set(modules) }),
  }, overrides);
  opened.push(services);
  return services;
}

describe("조립", () => {
  test("soguem 레포가 비어 있어도 조립은 끝까지 간다", () => {
    const root = repoFixture();
    const services = build(newIntegrationSettings({ soguemRepoPath: root }));
    expect(services.packsRoot).toBe(serverPacksRoot());
    expect(services.meetings).toBeDefined();
  });
});

describe("켠 모듈만 조립한다", () => {
  const settings = () => newIntegrationSettings({
    soguemRepoPath: repoFixture({ vault: true }), calendarICSURL: "https://example.com/a.ics",
  });

  test("미팅·위키만 켜면 일정 몫이 없다", () => {
    const services = build(settings(), bare(), ["meetings", "wiki"]);
    expect(services.meetings).toBeDefined();
    expect(services.wiki).toBeDefined();
    expect(services.calendarFeed).toBeUndefined();
  });

  test("아무것도 안 켜면(온보딩) 바탕만 남는다", () => {
    const services = build(settings(), bare(), []);
    expect(services.meetings).toBeUndefined();
    expect(services.wiki).toBeUndefined();
    expect(services.vaultNotice).toBeUndefined();
    expect(services.meetingNotices).toEqual([]);
  });

  test("일정은 켰을 때만", () => {
    const services = build(settings(), bare(), ["calendar"]);
    expect(services.calendarFeed).toBeDefined();
    expect(services.wiki).toBeUndefined();
  });

  test("vault 경로를 직접 적으면 soguem 레포의 마운트보다 먼저다", () => {
    const vault = temp("inv-vault-");
    mkdirSync(join(vault, "wiki"), { recursive: true });
    const services = build(newIntegrationSettings({ soguemRepoPath: repoFixture(), vaultPath: vault }), bare(), ["wiki"]);
    expect(services.wiki?.vaultRoot).toBe(realpathSync(vault));
  });
});

describe("vault 안내", () => {
  test("llm-wiki 가 없으면 위키 인덱스가 없고 마운트 안내가 뜬다", () => {
    const services = build(newIntegrationSettings({ soguemRepoPath: repoFixture() }));
    expect(services.wiki).toBeUndefined();
    expect(services.vaultNotice).toBe(
      "vault가 마운트되지 않아 위키 탭이 비어 있습니다. 설정의 vault 경로 또는 soguem 레포의 llm-wiki 심볼릭 링크를 확인해 주십시오.");
  });

  test("llm-wiki 가 파일이면 vault 로 보지 않는다", () => {
    const root = repoFixture();
    writeFileSync(join(root, "llm-wiki"), "");
    expect(build(newIntegrationSettings({ soguemRepoPath: root })).wiki).toBeUndefined();
  });

  test("vault 가 있으면 안내가 없다", () => {
    const root = repoFixture({ vault: true });
    const services = build(newIntegrationSettings({ soguemRepoPath: root }));
    expect(services.wiki).toBeDefined();
    expect(services.vaultNotice).toBeUndefined();
  });

  test("링크로 마운트된 vault 도 vault 로 읽는다", () => {
    const vault = temp("inv-vault-");
    mkdirSync(join(vault, "wiki"));
    const root = repoFixture();
    symlinkSync(vault, join(root, "llm-wiki"));
    const services = build(newIntegrationSettings({ soguemRepoPath: root }));
    expect(services.wiki?.vaultRoot).toBe(vault);
    expect(services.vaultNotice).toBeUndefined();
  });
});

describe("미팅 조립", () => {
  test("헬퍼와 전사 환경이 없어도 조립은 끝나고 안내가 남는다", async () => {
    const services = build(newIntegrationSettings({ soguemRepoPath: repoFixture() }));
    expect(services.meetings!.center).toBeDefined();
    expect(services.meetingNotices.some((notice) => notice.startsWith("녹음 도구(meeting-audio)가 없어"))).toBe(true);
    expect(services.meetingNotices).toContain("전사 환경이 없어 녹음만 남습니다. 설정의 미팅 카드에서 설치합니다.");
    expect(services.meetings!.modelReady()).toBe(false);
    await expect(services.meetings!.recorder.start("m1")).rejects.toThrow("녹음 도구(meeting-audio)가 없어");
  });

  test("헬퍼가 있으면 헬퍼 안내가 빠진다", () => {
    const helper = join(temp(), "meeting-audio");
    writeFileSync(helper, "#!/bin/bash\necho '{}'\n");
    chmodSync(helper, 0o755);
    const services = build(newIntegrationSettings({ soguemRepoPath: repoFixture() }), { ...bare(), audioHelper: () => helper });
    expect(services.meetingNotices.some((notice) => notice.includes("meeting-audio"))).toBe(false);
  });

  test("캐시는 프로필의 지원 폴더 아래 자리를 그대로 쓴다", () => {
    const base = temp();
    const profile = soguemMeetingProfile(base);
    expect(profile.appSupportName).toBe("soguem");
    expect(profile.displayName).toBe("soguem");
    expect(profile.paths.recordings).toBe(join(base, "recordings"));
    expect(profile.paths.models).toBe(join(base, "models"));
    expect(profile.paths.diarization).toBe(join(base, "diarization"));
  });

  test("화자 구분 스크립트가 기본으로 보는 자리는 앱 캐시의 diarization 이다", () => {
    const script = readFileSync(bundledScriptPath()!, "utf8");
    expect(script.includes("~/Library/Application Support/soguem/diarization")).toBe(true);
    expect(soguemMeetingProfile(legacySupportDirectory).paths.diarization.endsWith("/Library/Application Support/soguem/diarization")).toBe(true);
  });

  test("meetingSettings 는 설정 한 행에서 미팅 값을 내린다 — 미팅은 vault 를 보지 않는다", () => {
    const settings = newIntegrationSettings({
      claudeExecutable: "/bin/claude", transcriptionLanguage: "en", transcriptionGlossary: "용어",
      boostInputVolume: false,
    });
    expect(meetingSettings(settings)).toEqual({
      summaryAgent: "claude", summaryExecutable: "/bin/claude", summaryModel: settings.claudeModel,
      transcriptionLanguage: "en", transcriptionGlossary: "용어", boostInputVolume: false,
    });
  });

  test("미팅 요약은 고른 모델의 에이전트로 돈다 — 그 에이전트의 실행 파일과 모델 값이 내려간다", () => {
    const settings = newIntegrationSettings({ claudeExecutable: "/bin/claude", agyExecutable: "/bin/agy", summaryModel: "agy:gemini-4-neon-high" });
    expect(meetingSettings(settings)).toMatchObject({ summaryAgent: "agy", summaryExecutable: "/bin/agy", summaryModel: "gemini-4-neon-high" });
    expect(meetingSettings({ ...settings, summaryModel: "opus" })).toMatchObject({ summaryAgent: "claude", summaryExecutable: "/bin/claude", summaryModel: settings.claudeModel });
    expect(meetingSettings({ ...settings, agyExecutable: "  " }).summaryExecutable).toBe("");
  });
});

describe("defaultSettings", () => {
  test("체크아웃을 못 찾으면 soguem 레포 경로를 비우고 vault 기본 자리도 두지 않는다", () => {
    const home = temp("inv-userhome-");
    const settings = defaultSettings(home, []);
    expect(settings.soguemRepoPath).toBe("");
    expect(vaultDirectory(settings)).toBe("");
  });

  test("server/packs 가 있는 체크아웃이 soguem 레포다", () => {
    const home = temp("inv-userhome-");
    const stale = temp("inv-stale-");
    const checkout = temp("inv-any-name-");
    mkdirSync(join(checkout, "server", "packs"), { recursive: true });
    expect(defaultSettings(home, ["", stale, checkout]).soguemRepoPath).toBe(checkout);
    expect(existsSync(join(defaultSettings(home).soguemRepoPath, "server", "packs"))).toBe(true);
  });

  test("홈의 claude 실행 파일을 먼저 잡는다", () => {
    const home = temp("inv-userhome-");
    mkdirSync(join(home, ".local/bin"), { recursive: true });
    writeFileSync(join(home, ".local/bin/claude"), "#!/bin/sh\n");
    chmodSync(join(home, ".local/bin/claude"), 0o755);
    expect(defaultSettings(home).claudeExecutable).toBe(join(home, ".local/bin/claude"));
  });

  test("실행 권한이 없는 파일은 claude 로 잡지 않는다", () => {
    const home = temp("inv-userhome-");
    mkdirSync(join(home, ".local/bin"), { recursive: true });
    writeFileSync(join(home, ".local/bin/claude"), "");
    chmodSync(join(home, ".local/bin/claude"), 0o644);
    expect(defaultSettings(home).claudeExecutable).not.toBe(join(home, ".local/bin/claude"));
  });
});
