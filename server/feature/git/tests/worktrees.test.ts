import { afterEach, beforeAll, describe, expect, test } from "bun:test";
import { existsSync, readFileSync, realpathSync, rmSync } from "node:fs";
import { join } from "node:path";
import { AppHost, type AppModule } from "../../../core/host/host.ts";
import type { BaseServices } from "../../../core/host/services.ts";
import { LocalStore } from "../../../core/data/local-store.ts";
import { newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import { GIT_INTENTS, type GitBranchesValue, type GitRepositoryValue } from "../../../../shared/protocol/git.ts";
import { install } from "../module.ts";
import { FakeServer, IsolatedRunner, cleanup, open, repo, sh, temp, write } from "./support.ts";

afterEach(cleanup);
beforeAll(() => { LocalStore.temporary(); }, 60_000);

async function start(work: string, extra: AppModule[] = []) {
  const server = new FakeServer();
  const store = LocalStore.temporary();
  const home = temp("soguem-git-home-");
  const host = new AppHost({
    server, store, assemble: () => ({}) as unknown as BaseServices,
    defaultSettings: () => newIntegrationSettings({ modules: ["git"] }),
  });
  for (const module of extra) host.use(module);
  host.use(install(host, { runner: new IsolatedRunner(), home, pollMs: 60_000, autoFetchMs: 0 }));
  await host.bootstrap();
  const repository = async (): Promise<GitRepositoryValue> => {
    for (let tries = 0; tries < 200 && server.state().repository === undefined; tries += 1) await Bun.sleep(10);
    return server.state().repository!;
  };
  await server.run(GIT_INTENTS.addRepository, { path: work });
  await server.run(GIT_INTENTS.select, { id: work });
  return { server, host, repository };
}

describe("worktree", () => {
  test("만들면 그리로 옮겨 보고, 다른 worktree 의 브랜치를 고르면 그 worktree 로, 이름을 바꾸고 지운다", async () => {
    const work = repo();
    const { server, host, repository } = await start(work);
    expect((await repository()).worktrees.map((worktree) => [worktree.main, worktree.current])).toEqual([[true, true]]);

    await server.run(GIT_INTENTS.addWorktree, { name: "feature x" });
    const created = realpathSync(join(work, ".claude", "worktrees", "feature x"));
    let value = await repository();
    expect(server.state().selectedID).toBe(work);
    expect(value).toMatchObject({ id: created, branch: "feature-x" });
    expect(value.worktrees.map((worktree) => [worktree.name, worktree.current, worktree.main])).toEqual([[value.worktrees[0]!.name, false, true], ["feature x", true, false]]);
    expect(value.worktrees[0]!.locked).toContain("주 worktree");
    expect(readFileSync(join(work, ".git", "info", "exclude"), "utf8")).toContain("/.claude/worktrees/");

    expect(await server.run(GIT_INTENTS.previewWorktree, { name: "hotfix login" })).toMatchObject({
      branch: "hotfix-login", hint: "지금 HEAD 에서 새 브랜치 hotfix-login 를 만듭니다.",
    });
    expect(await server.run(GIT_INTENTS.previewWorktree, { name: "again", branch: "feature-x" })).toMatchObject({ blocked: "feature-x 는 feature x worktree 가 쓰는 중이라 체크아웃할 수 없습니다." });
    expect(await server.run(GIT_INTENTS.previewWorktree, { name: "feature x" })).toMatchObject({ blocked: "그 자리에 폴더가 이미 있습니다. 다른 이름을 골라 주십시오." });
    await expect(server.run(GIT_INTENTS.addWorktree, { name: "again", branch: "feature-x" })).rejects.toThrow("쓰는 중이라");

    await server.run(GIT_INTENTS.switchWorktree, { path: work });
    value = await repository();
    expect(value.id).toBe(work);
    expect(value.files).toEqual([]);
    const branches = await server.run(GIT_INTENTS.branches, {}) as GitBranchesValue;
    expect(branches.groups.flatMap((group) => group.branches).find((branch) => branch.name === "feature-x")?.worktree).toEqual({ path: created, name: "feature x" });
    await server.run(GIT_INTENTS.checkout, { branch: "feature-x" });
    expect((await repository()).id).toBe(created);

    await server.run(GIT_INTENTS.moveWorktree, { path: created, name: "renamed" });
    const renamed = realpathSync(join(work, ".claude", "worktrees", "renamed"));
    expect((await repository()).id).toBe(renamed);
    expect(existsSync(created)).toBe(false);

    write(renamed, "dirty.txt", "x\n");
    await expect(server.run(GIT_INTENTS.removeWorktree, { path: renamed })).rejects.toThrow("커밋하지 않은 변경");
    expect((await repository()).id).toBe(work);
    await server.run(GIT_INTENTS.removeWorktree, { path: renamed, force: true });
    expect(existsSync(renamed)).toBe(false);
    expect((await repository()).worktrees).toHaveLength(1);
    expect(sh(work, "branch", "--list", "feature-x")).toContain("feature-x");
    await host.shutdown();
  });

  test("열린 세션이 쓰는 worktree 는 지우지 않는다 — 이음매가 까닭을 준다", async () => {
    const work = repo();
    const busy = join(work, ".claude", "worktrees", "busy");
    sh(work, "worktree", "add", "-q", "-b", "busy", busy);
    const locked = realpathSync(busy);
    const sessions = { name: "sessions", publishLive: () => undefined, worktreeOpenIn: (path: string) => (path === locked ? "열린 세션이 쓰는 중입니다." : undefined) };
    const { server, host, repository } = await start(work, [sessions]);
    expect((await repository()).worktrees.find((worktree) => worktree.path === locked)?.locked).toBe("열린 세션이 쓰는 중입니다.");
    await expect(server.run(GIT_INTENTS.removeWorktree, { path: locked })).rejects.toThrow("열린 세션이 쓰는 중입니다.");
    expect(existsSync(locked)).toBe(true);
    await host.shutdown();
  });

  test("목록에 있는 저장소의 다른 worktree 를 추가하면 줄을 더하지 않고 그 worktree 를 본다. 사라진 worktree 는 정리한다", async () => {
    const work = repo();
    const side = join(temp("soguem-git-side-"), "side");
    sh(work, "worktree", "add", "-q", "-b", "side", side);
    const gone = join(temp("soguem-git-gone-"), "gone");
    sh(work, "worktree", "add", "-q", "-b", "gone", gone);
    rmSync(gone, { recursive: true, force: true });
    const { server, host, repository } = await start(work);
    await server.run(GIT_INTENTS.addRepository, { path: side });
    expect(server.state().repositories).toHaveLength(1);
    expect(server.state().selectedID).toBe(work);
    expect((await repository()).id).toBe(realpathSync(side));
    const missing = (await repository()).worktrees.find((worktree) => worktree.missing);
    expect(missing?.name).toBe("gone");
    await expect(server.run(GIT_INTENTS.switchWorktree, { path: missing!.path })).rejects.toThrow("폴더가 사라진");
    await server.run(GIT_INTENTS.pruneWorktrees, {});
    expect((await repository()).worktrees.map((worktree) => worktree.name)).toEqual([(await repository()).worktrees[0]!.name, "side"]);
    await host.shutdown();
  });
});

describe("태그·되돌리기", () => {
  test("태그를 달면 다음 푸시에 함께 올라가고, 지우면 이 컴퓨터에서만 지운다", async () => {
    const remote = temp("soguem-git-remote-");
    sh(remote, "init", "-q", "--bare", "-b", "main");
    const root = repo();
    sh(root, "remote", "add", "origin", remote);
    const { repository, value } = open(root);
    await repository.refresh();
    await repository.push();
    const head = value().head!;
    await repository.createTag("v1.0.0", head);
    expect(value().remote).toMatchObject({ kind: "push", tags: 1, detail: "태그 1개를 함께 올립니다" });
    await repository.push();
    expect(sh(remote, "tag", "--list")).toBe("v1.0.0\n");
    expect(value().remote).toMatchObject({ kind: "fetch", tags: 0 });
    expect((await repository.commitDetail(head)).tags).toEqual(["v1.0.0"]);
    await expect(repository.createTag("v1.0.0", head)).rejects.toThrow("같은 이름의 태그");
    await expect(repository.createTag("bad name", head)).rejects.toThrow("태그 이름으로 쓸 수 없는");
    await repository.deleteTag("v1.0.0");
    expect(sh(root, "tag", "--list")).toBe("");
    expect(sh(remote, "tag", "--list")).toBe("v1.0.0\n");
  });

  test("이 커밋으로 되돌리면 뒤의 커밋이 바꾼 것이 작업 트리에 남는다", async () => {
    const root = repo();
    write(root, "a.txt", "changed\n");
    sh(root, "commit", "-q", "-am", "second");
    write(root, "b.txt", "new\n");
    sh(root, "add", "-A");
    sh(root, "commit", "-q", "-m", "third");
    const { repository, value } = open(root);
    await repository.refresh();
    const first = (await repository.history(0)).commits.at(-1)!.sha;
    await repository.reset(first);
    expect(value().head).toBe(first);
    expect(value().files.map((file) => `${file.statusLabel}:${file.path}`)).toEqual(["수정:a.txt", "새 파일:b.txt"]);
    expect(readFileSync(join(root, "a.txt"), "utf8")).toBe("changed\n");
  });
});
