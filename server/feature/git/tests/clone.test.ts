import { afterEach, describe, expect, test } from "bun:test";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { AppHost } from "../../../core/host/host.ts";
import type { BaseServices } from "../../../core/host/services.ts";
import { LocalStore } from "../../../core/data/local-store.ts";
import type { ProcessResult, ProcessRunOptions, ProcessRunning } from "../../../core/data/process-runner.ts";
import { newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import { GIT_INTENTS, type GitClonePreview, type GitHubRepositoriesValue } from "../../../../shared/protocol/git.ts";
import { cloneName, cloneTarget, sensitiveClonePath } from "../clone.ts";
import { GitHubRepositories, gitHubGroups, parseRepositoryLines } from "../github.ts";
import { install } from "../module.ts";
import { FakeServer, IsolatedRunner, cleanup, repo, sh, temp } from "./support.ts";

afterEach(cleanup);

class FakeGh implements ProcessRunning {
  readonly calls: string[][] = [];
  private readonly git = new IsolatedRunner();
  constructor(private readonly answer: (args: string[]) => Partial<ProcessResult> | Promise<Partial<ProcessResult>>) {}
  async run(executable: string, args: string[], options: ProcessRunOptions = {}): Promise<ProcessResult> {
    if (executable !== "gh") return this.git.run(executable, args, options);
    this.calls.push(args);
    return { exitCode: 0, stdout: "", stderr: "", ...(await this.answer(args)) };
  }
}

function line(fullName: string, extra: Record<string, unknown> = {}): string {
  const [owner, name] = fullName.split("/");
  return JSON.stringify({
    full_name: fullName, name, owner, private: false, fork: false, archived: false,
    clone_url: `https://github.com/${fullName}.git`, ssh_url: `git@github.com:${fullName}.git`, html_url: `https://github.com/${fullName}`, description: null, ...extra,
  });
}

describe("주소", () => {
  test("GitHub 주소·줄임·그 밖의 주소에서 클론할 것을 읽는다", () => {
    expect(cloneTarget("https://github.com/acme/app.git", "https")).toEqual({ url: "https://github.com/acme/app.git", fullName: "acme/app", name: "app" });
    expect(cloneTarget("git@github.com:acme/app.git", "https")).toEqual({ url: "git@github.com:acme/app.git", fullName: "acme/app", name: "app" });
    expect(cloneTarget(" acme/app ", "https")).toEqual({ url: "https://github.com/acme/app.git", fullName: "acme/app", name: "app" });
    expect(cloneTarget("acme/app", "ssh")?.url).toBe("git@github.com:acme/app.git");
    expect(cloneTarget("https://gitlab.com/group/sub/tool.git", "https")).toEqual({ url: "https://gitlab.com/group/sub/tool.git", name: "tool" });
    expect(cloneTarget("file:///tmp/origin.git/", "https")?.name).toBe("origin");
    expect(cloneTarget("--upload-pack=touch /tmp/x", "https")).toBeUndefined();
    expect(cloneTarget("  ", "https")).toBeUndefined();
    expect(cloneName("https://example.com/..")).toBeUndefined();
    expect(cloneName("https://example.com/.git")).toBeUndefined();
  });

  test("홈 그 자체와 자격 증명·설정 폴더에는 클론하지 않는다", () => {
    expect(sensitiveClonePath("/Users/me", "/Users/me")).toBe(true);
    expect(sensitiveClonePath("/Users/me/.ssh/keys", "/Users/me")).toBe(true);
    expect(sensitiveClonePath("/Users/me/.config", "/Users/me")).toBe(true);
    expect(sensitiveClonePath("/Users/me/Documents/GitHub/app", "/Users/me")).toBe(false);
    expect(sensitiveClonePath("/Users/me/.configs/app", "/Users/me")).toBe(false);
  });
});

describe("GitHub 저장소 목록", () => {
  test("주인이 없는 줄은 빼고, 프로토콜에 맞는 클론 주소를 싣는다", () => {
    const output = [line("acme/app", { private: true, description: "  앱  " }), JSON.stringify({ full_name: "ghost/x", name: "x", owner: null }), "깨진 줄", ""].join("\n");
    expect(parseRepositoryLines(output, "ssh")).toEqual([{
      fullName: "acme/app", name: "app", owner: "acme", url: "git@github.com:acme/app.git", webURL: "https://github.com/acme/app", description: "앱",
      private: true, fork: false, archived: false,
    }]);
  });

  test("내 저장소가 먼저, 그다음 주인 이름 순이고 줄은 이름 순 — 목록에 있는 저장소는 그 id 를 싣는다", () => {
    const rows = parseRepositoryLines([line("zeta/b"), line("Me/zz"), line("acme/b"), line("acme/a"), line("me/aa")].join("\n"), "https");
    const groups = gitHubGroups(rows, "me", new Map([["acme/a", "/repos/a"]]));
    expect(groups.map((group) => [group.title, group.repositories.map((item) => item.fullName)])).toEqual([
      ["내 저장소", ["me/aa", "Me/zz"]], ["acme", ["acme/a", "acme/b"]], ["zeta", ["zeta/b"]],
    ]);
    expect(groups[1]!.repositories[0]!.listed).toBe("/repos/a");
    expect(groups[1]!.repositories[1]!.listed).toBeUndefined();
  });

  test("쪽 넷을 나란히 읽고 짧은 쪽에서 멈춘다 — 읽은 것은 담아 두고 refresh 면 다시 읽는다", async () => {
    const full = (page: number) => Array.from({ length: 100 }, (_, index) => line(`acme/r${page}-${index}`)).join("\n");
    const gh = new FakeGh((args) => {
      if (args[0] === "config") return { stdout: "https\n" };
      if (args[1] === "user") return { stdout: "me\n" };
      const page = Number(/&page=(\d+)/.exec(args[1] ?? "")?.[1]);
      return { stdout: page <= 5 ? full(page) : page === 6 ? line("acme/last") : "" };
    });
    const repositories = new GitHubRepositories(gh);
    const list = await repositories.list();
    expect(list).toMatchObject({ login: "me" });
    expect(list.rows).toHaveLength(501);
    const pages = () => gh.calls.filter((args) => args[1]?.startsWith("user/repos")).map((args) => Number(/&page=(\d+)/.exec(args[1]!)![1]));
    expect(pages()).toEqual([1, 2, 3, 4, 5, 6, 7, 8]);
    await repositories.list();
    expect(pages()).toHaveLength(8);
    await repositories.list(true);
    expect(pages()).toHaveLength(16);
  });

  test("gh 로 로그인하지 않았으면 까닭을 싣고 담아 두지 않는다", async () => {
    let signedIn = false;
    const gh = new FakeGh((args) => {
      if (args[1] === "user") return signedIn ? { stdout: "me\n" } : { exitCode: 4, stderr: "To get started with GitHub CLI, please run:  gh auth login\n" };
      return { stdout: args[0] === "api" ? line("me/app") : "" };
    });
    const repositories = new GitHubRepositories(gh);
    expect(await repositories.list()).toEqual({ rows: [], error: "gh 로 GitHub 에 로그인하지 않았습니다. 터미널에서 gh auth login 을 실행해 주십시오." });
    signedIn = true;
    expect((await repositories.list()).rows.map((row) => row.fullName)).toEqual(["me/app"]);
  });
});

describe("클론", () => {
  test("미리 보기가 열기·목록에 추가·막기·클론을 가르고, 클론하면 목록에 더해 연다", async () => {
    const parent = temp("soguem-git-clones-");
    const work = repo();
    sh(work, "remote", "add", "origin", "https://github.com/acme/work.git");
    const origin = repo({ "readme.md": "hi\n" });
    const bare = join(temp("soguem-git-origin-"), "tool.git");
    sh(origin, "clone", "-q", "--bare", origin, bare);
    const already = join(parent, "already");
    sh(parent, "clone", "-q", `file://${bare}`, already);
    mkdirSync(join(parent, "busy"));
    writeFileSync(join(parent, "busy", "notes.txt"), "x");

    const server = new FakeServer();
    const home = temp("soguem-git-home-");
    const host = new AppHost({
      server, store: LocalStore.temporary(), assemble: () => ({}) as unknown as BaseServices,
      defaultSettings: () => newIntegrationSettings({ modules: ["git"] }),
    });
    const gh = new FakeGh((args) => {
      if (args[0] === "config") return { stdout: "https\n" };
      if (args[1] === "user") return { stdout: "me\n" };
      return { stdout: args[1] === "user/repos?per_page=100&page=1" ? [line("acme/work"), line("me/tool")].join("\n") : "" };
    });
    host.use(install(host, { runner: gh, home, pollMs: 60_000, autoFetchMs: 0 }));
    await host.bootstrap();
    await server.run(GIT_INTENTS.addRepository, { path: work });
    expect(server.state().repositories[0]!.gitHub).toEqual({ fullName: "acme/work", webURL: "https://github.com/acme/work" });

    const listed = await server.run(GIT_INTENTS.gitHubRepositories) as GitHubRepositoriesValue;
    expect(listed.groups.map((group) => [group.title, group.repositories.map((item) => [item.fullName, item.listed])])).toEqual([
      ["내 저장소", [["me/tool", undefined]]], ["acme", [["acme/work", work]]],
    ]);

    const preview = (url: string, at?: string) => server.run(GIT_INTENTS.previewClone, { url, ...(at !== undefined ? { parent: at } : {}) }) as Promise<GitClonePreview>;
    expect(await preview("acme/work")).toMatchObject({ path: work, confirmLabel: "열기" });
    expect((await preview(`file://${bare}`)).path).toBe(join(work, "..", "tool"));
    expect(await preview(`file://${join(bare, "..", "tool.git")}`, parent)).toMatchObject({ path: join(parent, "tool"), confirmLabel: "클론" });
    expect(await preview(`file://${bare.replace(/tool\.git$/, "busy.git")}`, parent)).toMatchObject({ path: join(parent, "busy"), blocked: expect.stringContaining("빈 폴더에만") });
    expect(await preview(`file://${bare.replace(/tool\.git$/, "already.git")}`, parent)).toMatchObject({ path: already, blocked: expect.stringContaining("빈 폴더에만") });
    expect(await preview("", parent)).toMatchObject({ blocked: "저장소 주소나 GitHub 의 주인/이름을 적어 주십시오." });

    sh(already, "remote", "set-url", "origin", `file://${bare.replace(/tool\.git$/, "already.git")}`);
    expect(await preview(`file://${bare.replace(/tool\.git$/, "already.git")}`, parent)).toMatchObject({ path: already, confirmLabel: "목록에 추가" });
    await server.run(GIT_INTENTS.clone, { url: `file://${bare.replace(/tool\.git$/, "already.git")}`, parent });
    expect(server.state().selectedID).toBe(already);

    await server.run(GIT_INTENTS.clone, { url: `file://${bare}`, parent });
    const cloned = join(parent, "tool");
    expect(existsSync(join(cloned, "readme.md"))).toBe(true);
    expect(server.state()).toMatchObject({ selectedID: cloned });
    expect(server.state().cloning).toBeUndefined();
    expect(server.state().repositories.some((item) => item.id === cloned)).toBe(true);
    expect(server.published.some((entry) => (entry.value as { cloning?: { name: string }[] }).cloning?.[0]?.name === "tool")).toBe(true);
    expect((await preview("me/next")).path).toBe(join(parent, "next"));
    await expect(server.run(GIT_INTENTS.clone, { url: "ext::sh -c touch% /tmp/pwned", parent })).rejects.toThrow("ext:: 주소는 클론하지 않습니다.");
    await host.shutdown();
  });
});
