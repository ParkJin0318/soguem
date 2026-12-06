import { afterEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, readlinkSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join, resolve } from "node:path";
import type { CoreServices } from "../assembly.ts";
import { AppHost, type HostServer } from "../../core/host/host.ts";
import { LocalStore } from "../../core/data/local-store.ts";
import type { IntentHandler } from "../../../shared/protocol/daemon.ts";
import { INTEGRATION_SETTINGS_ID, newIntegrationSettings } from "../../../shared/models/integration-settings.ts";
import type { AppPackLinks } from "../../../tools/src/app/protocol.ts";
import { install } from "../terminal-packs.ts";

class FakeServer implements HostServer {
  intents = new Map<string, IntentHandler>();
  publish(): void {}
  emit(): void {}
  registerIntent(name: string, handler: IntentHandler): void { this.intents.set(name, handler); }
}

const roots: string[] = [];
const hosts: AppHost[] = [];
afterEach(async () => {
  for (const host of hosts.splice(0)) await host.shutdown();
  for (const root of roots.splice(0)) rmSync(root, { recursive: true, force: true });
});

function addPack(packsRoot: string, name: string): void {
  mkdirSync(join(packsRoot, name, ".claude-plugin"), { recursive: true });
  writeFileSync(join(packsRoot, name, ".claude-plugin", "plugin.json"), JSON.stringify({ name }));
}

function make(init: { automatic: boolean; packsOff?: string[] }) {
  const home = realpathSync(mkdtempSync(join(tmpdir(), "terminal-packs-")));
  roots.push(home);
  expect(home.startsWith(realpathSync(homedir()))).toBe(false);
  const repo = join(home, "src", "acme-soguem");
  for (const name of ["soguem", "soguem-meeting", "soguem-calendar", "soguem-genui"]) addPack(join(repo, "packs"), name);
  const server = new FakeServer();
  const store = LocalStore.temporary();
  store.upsert("setting", { ...newIntegrationSettings({ soguemRepoPath: repo, packsOff: init.packsOff ?? [] }), id: INTEGRATION_SETTINGS_ID });
  const host = new AppHost({
    server, store, home,
    assemble: (input) => ({ sources: [], meetingNotices: [], packsRoot: join(resolve(input.settings.soguemRepoPath), "packs") }) as unknown as CoreServices,
  });
  hosts.push(host);
  host.use(install(host, { automatic: init.automatic }));
  const skills = join(home, ".claude", "skills");
  const links = () => (existsSync(skills) ? readdirSync(skills).sort() : []);
  const call = (operation: string) => server.intents.get(`cli:${operation}`)!({}) as Promise<AppPackLinks>;
  return { host, home, repo, skills, links, call };
}

describe("팩을 제 플러그인 꼴로 놓는 에이전트", () => {
  test("이 맥에서 쓰는 에이전트에만 짓는다 — 링크와 같은 팩을 고르고, 끈 팩은 거두고, 남의 폴더는 막힘으로 알린다", async () => {
    const h = make({ automatic: true, packsOff: ["soguem-meeting"] });
    await h.host.bootstrap();
    expect(existsSync(join(h.home, ".gemini"))).toBe(false);
    expect((await h.call("packs.status")).agents).toBeUndefined();

    const plugins = join(h.home, ".gemini", "config", "plugins");
    mkdirSync(join(plugins, "soguem-calendar"), { recursive: true });
    const status = (await h.call("packs.status")).agents!;
    expect(status).toHaveLength(1);
    expect(status[0]).toMatchObject({ agent: "agy", directory: plugins });
    expect(status[0]!.rows.map((row) => [row.name, row.state, row.label])).toEqual([["soguem", "missing", "없음"], ["soguem-calendar", "blocked", "막힘"]]);

    const linked = (await h.call("packs.link")).agents![0]!;
    expect(linked.created).toEqual(["soguem"]);
    expect(linked.rows.map((row) => [row.name, row.state])).toEqual([["soguem", "linked"], ["soguem-calendar", "blocked"]]);
    expect(JSON.parse(readFileSync(join(plugins, "soguem", "plugin.json"), "utf8")).name).toBe("soguem");
    expect(readdirSync(plugins).sort()).toEqual(["soguem", "soguem-calendar"]);

    await h.host.saveSettings({ ...h.host.settings, packsOff: ["soguem"] });
    expect(existsSync(join(plugins, "soguem"))).toBe(false);
    expect(existsSync(join(plugins, "soguem-meeting", "plugin.json"))).toBe(true);
  });
});

describe("터미널 팩 링크를 맞추는 때", () => {
  test("기동 뒤 켠 팩을 링크하고, 끈 팩과 soguem 레포를 저장하면 그 뒤에 따라간다", async () => {
    const h = make({ automatic: true, packsOff: ["soguem-meeting"] });
    await h.host.bootstrap();
    expect(h.links()).toEqual(["soguem", "soguem-calendar"]);

    await h.host.saveSettings({ ...h.host.settings, packsOff: ["soguem-calendar"] });
    expect(h.links()).toEqual(["soguem", "soguem-meeting"]);

    const moved = join(h.home, "src", "acme-soguem-2");
    addPack(join(moved, "packs"), "soguem");
    await h.host.saveSettings({ ...h.host.settings, soguemRepoPath: moved });
    expect(h.links()).toEqual(["soguem"]);
    expect(readlinkSync(join(h.skills, "soguem"))).toBe(join(moved, "packs", "soguem"));
  });

  test("스스로 맞추지 않는 서버(개발 실행)는 기동 때 만지지 않고, 상태는 보이며 사람이 시킨 link 만 한다", async () => {
    const h = make({ automatic: false });
    await h.host.bootstrap();
    expect(existsSync(h.skills)).toBe(false);

    const status = await h.call("packs.status");
    expect(status).toMatchObject({ skillsDir: h.skills, packsRoot: join(h.repo, "packs"), stale: [] });
    expect(status.rows.map((row) => [row.name, row.state])).toEqual([["soguem", "missing"], ["soguem-calendar", "missing"], ["soguem-genui", "appOnly"], ["soguem-meeting", "missing"]]);
    expect(existsSync(h.skills)).toBe(false);

    const linked = await h.call("packs.link");
    expect(linked.created).toHaveLength(3);
    expect(h.links()).toEqual(["soguem", "soguem-calendar", "soguem-meeting"]);
  });
});
