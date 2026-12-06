import { afterEach, describe, expect, test } from "bun:test";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join } from "node:path";
import type { CoreServices } from "../assembly.ts";
import { AppHost, type HostServer } from "../../core/host/host.ts";
import type { IntentHandler } from "../../../shared/protocol/daemon.ts";
import { LocalStore } from "../../core/data/local-store.ts";
import type { ProcessResult } from "../../core/data/process-runner.ts";
import { INTEGRATION_SETTINGS_ID, newIntegrationSettings } from "../../../shared/models/integration-settings.ts";
import type { ModuleID } from "../../../shared/catalog.ts";
import type { SettingsSetupStateValue } from "../../../shared/protocol/app.ts";
import type { SettingsCheckSeams } from "../settings-check.ts";
import { install } from "../settings-form.ts";
import { runInTerminal, terminalScript } from "../../core/data/terminal-launch.ts";
import { tempFolders } from "../../tests/support/temp.ts";

class FakeServer implements HostServer {
  published: { topic: string; value: unknown }[] = [];
  intents = new Map<string, IntentHandler>();
  publish(topic: string, value: unknown): void { this.published.push({ topic, value: structuredClone(value) }); }
  emit(): void {}
  registerIntent(name: string, handler: IntentHandler): void { this.intents.set(name, handler); }
  last<T>(topic: string): T | undefined { return this.published.findLast((entry) => entry.topic === topic)?.value as T | undefined; }
}

const temp = tempFolders("soguem-fixes-");
const hosts: AppHost[] = [];
afterEach(async () => {
  for (const host of hosts.splice(0)) await host.shutdown();
});

const MISSING: SettingsCheckSeams = {
  which: () => null, isDirectory: () => false, isFile: () => false, audioHelper: () => undefined,
  audioHelperBuildCommand: () => "swift build --package-path /repo/native",
  transcriptionReady: () => false, transcriptionModelReady: () => false, diarizationReady: () => false, screenCaptureAllowed: () => false,
  androidSdk: () => undefined, xcodeSimulator: () => false, knowledgeProblem: () => undefined, wikiToolsReady: () => false, packsRoot: () => "/repo/server/packs",
  desktopBinary: () => undefined, desktopAccessAllowed: () => false,
  browserBinary: () => undefined, browserChrome: () => undefined,
};

function make() {
  const server = new FakeServer();
  const opened: string[][] = [];
  const directory = temp();
  const host = new AppHost({
    server, store: LocalStore.temporary(), home: "/nonexistent-home",
    assemble: () => ({ sources: [], meetingNotices: [], packsRoot: "/packs" }) as unknown as CoreServices,
  });
  hosts.push(host);
  host.use(install(host, {
    check: MISSING,
    terminal: {
      directory, name: () => "run",
      runner: { run: async (executable, args): Promise<ProcessResult> => { opened.push([executable, ...args]); return { exitCode: 0, stdout: "", stderr: "" }; } },
    },
  }));
  const run = <T>(name: string, args: unknown) => server.intents.get(name)!(args) as Promise<T>;
  return { server, opened, directory, run };
}

describe("터미널에서 실행", () => {
  const settings = newIntegrationSettings({ soguemRepoPath: "/repo", modules: ["meetings", "devices"] });

  test("점검이 낸 명령이면 그 명령을 적은 파일을 만들어 연다", async () => {
    const h = make();
    await h.run("settings.terminal", { settings, command: "swift build --package-path /repo/native" });
    const file = join(h.directory, "run.command");
    expect(h.opened).toEqual([["/usr/bin/open", file]]);
    expect(readFileSync(file, "utf8")).toBe(terminalScript("swift build --package-path /repo/native"));
    expect(statSync(file).mode & 0o777).toBe(0o700);
  });

  test("점검에 없는 글은 돌리지 않는다 — 켜지 않은 기능의 명령도 마찬가지다", async () => {
    const h = make();
    await expect(h.run("settings.terminal", { settings, command: "rm -rf ~" })).rejects.toThrow("준비 상태에 없는 명령입니다.");
    await expect(h.run("settings.terminal", { settings: { ...settings, modules: ["meetings"] }, command: "brew install baguette" })).rejects.toThrow("준비 상태에 없는 명령입니다.");
    expect(h.opened).toEqual([]);
    expect(readdirSync(h.directory)).toEqual([]);
  });

  test("터미널이 돌릴 글은 명령을 보여 주고 돌린 뒤 스스로 지운다", () => {
    const script = terminalScript("gh auth login && echo 'done'");
    expect(script.split("\n")).toEqual([
      "#!/bin/zsh",
      "print -r -- '$ gh auth login && echo '\\''done'\\'''",
      "gh auth login && echo 'done'",
      "code=$?",
      "print",
      'if [ $code -eq 0 ]; then print "끝났습니다. 이 창은 닫아도 됩니다."; else print "실패했습니다(종료 코드 $code)."; fi',
      'rm -f -- "$0"',
      "",
    ]);
  });

  test("열지 못하면 알린다", async () => {
    const directory = temp();
    expect(runInTerminal("gh auth login", {
      directory, name: () => "run", runner: { run: async () => ({ exitCode: 1, stdout: "", stderr: "열 앱이 없습니다\n" }) },
    })).rejects.toThrow("터미널을 열지 못했습니다. 열 앱이 없습니다");
  });
});

describe("모델 자동 설치", () => {
  function boot(modules: ModuleID[] | undefined, autoSetup: boolean) {
    const server = new FakeServer();
    const store = LocalStore.temporary();
    if (modules !== undefined) store.upsert("setting", { ...newIntegrationSettings({ modules }), id: INTEGRATION_SETTINGS_ID });
    const host = new AppHost({
      server, store, home: "/nonexistent-home",
      assemble: () => ({ sources: [], meetingNotices: [], packsRoot: "/packs" }) as unknown as CoreServices,
    });
    hosts.push(host);
    const started: string[] = [];
    host.use(install(host, {
      check: { ...MISSING, knowledgeProblem: () => "임베딩 모델 이 없습니다." }, autoSetup,
      setup: {
        command: (id) => ({ executable: "/bin/bash", args: [id] }),
        runner: { runStreaming: async (_executable, args) => { started.push(args[0]!); return { exitCode: 1, stdout: "", stderr: "끊긴 망\n" }; } },
      },
    }));
    return { server, host, started };
  }
  const settle = async () => { for (let turn = 0; turn < 20; turn += 1) await Promise.resolve(); };

  test("앱이 뜨면 켠 기능이 쓰는 모델 가운데 빠진 것을 차례로 설치한다", async () => {
    const { server, host, started } = boot(["wiki", "meetings"], true);
    await host.bootstrap();
    await settle();
    expect(started).toEqual(["knowledge", "diarization", "transcription", "wikiTools"]);
    const jobs = server.last<SettingsSetupStateValue>("settings.setup")!.jobs;
    expect(jobs.map((job) => `${job.id}:${job.state}`)).toEqual(["knowledge:failed", "diarization:failed", "transcription:failed", "wikiTools:failed"]);
    expect(jobs[0]!.detail).toBe("설치하지 못했습니다. 끊긴 망");
  });

  test("켠 기능이 쓰지 않는 모델은 받지 않는다", async () => {
    const { host, started } = boot(["sessions", "wiki"], true);
    await host.bootstrap();
    await settle();
    expect(started).toEqual(["knowledge", "wikiTools"]);
  });

  test("온보딩 중이거나 자동 설치를 켜지 않은 서버(테스트·CLI 조립)는 아무것도 받지 않는다", async () => {
    const onboarding = boot(undefined, true);
    await onboarding.host.bootstrap();
    const off = boot(["wiki", "meetings"], false);
    await off.host.bootstrap();
    await settle();
    expect(onboarding.started).toEqual([]);
    expect(off.started).toEqual([]);
  });
});
