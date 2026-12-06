import { afterEach, describe, expect, test } from "bun:test";
import { mkdirSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { AppHost } from "../../../core/host/host.ts";
import type { BaseServices } from "../../../core/host/services.ts";
import { LocalStore } from "../../../core/data/local-store.ts";
import { newIntegrationSettings } from "../../../../shared/models/integration-settings.ts";
import { GIT_INTENTS, type GitCleanupValue, type GitPullAllValue } from "../../../../shared/protocol/git.ts";
import { PROTECTED_BRANCH, parseLocalBranches, stashItem } from "../cleanup.ts";
import { GitRunner } from "../git-runner.ts";
import { install } from "../module.ts";
import { GitRepository } from "../repository.ts";
import { trashMover } from "../trash.ts";
import { FakeServer, IsolatedRunner, cleanup, repo, sh, temp, write } from "./support.ts";

afterEach(cleanup);

function commit(root: string, path: string, content: string, message: string): void {
  write(root, path, content);
  sh(root, "add", "-A");
  sh(root, "commit", "-q", "-m", message);
}

function withRemote(): { root: string; remote: string } {
  const remote = temp("soguem-git-remote-");
  sh(remote, "init", "-q", "--bare", "-b", "main");
  const root = repo();
  sh(root, "remote", "add", "origin", remote);
  sh(root, "push", "-q", "-u", "origin", "main");
  sh(root, "remote", "set-head", "origin", "main");
  return { root, remote };
}

function openRepository(root: string) {
  const repository = new GitRepository({
    root, git: new GitRunner(new IsolatedRunner()), moveToTrash: trashMover(temp("soguem-git-home-")), onChange: () => undefined,
  });
  return repository;
}

const names = (value: GitCleanupValue) => value.branchGroups.map((group) => [group.title, group.branches.map((branch) => branch.name)]);

describe("정리의 판정", () => {
  test("보호 이름 — main·master·develop·trunk 와 release 류", () => {
    for (const name of ["main", "master", "develop", "trunk", "release", "releases", "release/1.2", "release-3"]) expect(PROTECTED_BRANCH.test(name)).toBe(true);
    for (const name of ["feature/main", "mainline", "develop-x", "hotfix/1", "pre-release"]) expect(PROTECTED_BRANCH.test(name)).toBe(false);
  });

  test("for-each-ref 줄 — 사라진 upstream 은 [gone]", () => {
    expect(parseLocalBranches("a\x1fsha1\x1forigin/a\x1f[gone]\x1f100\nb\x1fsha2\x1f\x1f\x1f200\n")).toEqual([
      { name: "a", sha: "sha1", upstream: "origin/a", gone: true, committedAt: 100 },
      { name: "b", sha: "sha2", gone: false, committedAt: 200 },
    ]);
  });

  test("숨긴 변경의 제목 — GitHub Desktop 표식·메시지·WIP·분리된 HEAD", () => {
    const at = 1_763_800_000;
    expect(stashItem({ name: "stash@{0}", sha: "a", subject: "On feature/x: !!GitHub_Desktop<feature/x>", at }, "feature/x"))
      .toMatchObject({ message: "브랜치를 바꿀 때 남겨 둔 변경", branch: "feature/x", desktop: true, current: true });
    expect(stashItem({ name: "stash@{1}", sha: "b", subject: "On main: 실험 메모", at }, "feature/x"))
      .toMatchObject({ message: "실험 메모", branch: "main", desktop: false, current: false });
    expect(stashItem({ name: "stash@{2}", sha: "c", subject: "WIP on main: abc1234 첫 커밋", at }, undefined))
      .toMatchObject({ message: "작업 중이던 변경 · abc1234 첫 커밋", branch: "main" });
    expect(stashItem({ name: "stash@{3}", sha: "d", subject: "WIP on (no branch): abc1234 x", at }, undefined).branch).toBeUndefined();
  });
});

describe("저장소의 정리", () => {
  test("병합된 것·원격에서 사라진 것을 가르고, 지금·worktree 가 쓰는 브랜치와 보호 이름은 남기며, 병합 안 된 것은 따로 확인해야 지운다", async () => {
    const { root } = withRemote();
    const first = sh(root, "rev-parse", "HEAD").trim();
    sh(root, "checkout", "-q", "-b", "feature-a");
    commit(root, "a.txt", "a\n", "a");
    sh(root, "checkout", "-q", "main");
    sh(root, "merge", "-q", "--no-ff", "-m", "merge a", "feature-a");
    sh(root, "checkout", "-q", "-b", "feature-b");
    commit(root, "b.txt", "b\n", "b");
    sh(root, "push", "-q", "-u", "origin", "feature-b");
    sh(root, "checkout", "-q", "main");
    sh(root, "merge", "-q", "--ff-only", "feature-b");
    sh(root, "push", "-q", "origin", "main");
    sh(root, "checkout", "-q", "-b", "feature-c");
    commit(root, "c.txt", "c\n", "c1");
    commit(root, "c.txt", "cc\n", "c2");
    sh(root, "push", "-q", "-u", "origin", "feature-c");
    sh(root, "checkout", "-q", "-b", "alive", first);
    commit(root, "d.txt", "d\n", "d");
    sh(root, "push", "-q", "-u", "origin", "alive");
    sh(root, "branch", "develop", "main");
    sh(root, "branch", "used", "main");
    const worktree = join(temp("soguem-git-wt-"), "used");
    sh(root, "worktree", "add", "-q", worktree, "used");
    sh(root, "push", "-q", "origin", "--delete", "feature-b", "feature-c");
    sh(root, "fetch", "-q", "--prune");
    const repository = openRepository(root);
    await repository.refresh();

    const value = await repository.cleanup();
    expect(value.base).toBe("main");
    expect(value.baseLabel).toStartWith("main 기준 · 마지막 가져오기");
    expect(names(value)).toEqual([
      ["main 에 병합됨", ["feature-a", "feature-b"]],
      ["원격에서 사라짐 · 병합 안 됨", ["feature-c"]],
      ["남겨 두는 브랜치", ["used"]],
    ]);
    const [merged, unmerged, kept] = value.branchGroups;
    expect(merged!.branches.map((branch) => [branch.detail, branch.checked, branch.force])).toEqual([
      ["로컬에만 있습니다.", true, false], ["origin/feature-b 가 원격에서 사라졌습니다.", true, false],
    ]);
    expect(unmerged!.branches[0]).toMatchObject({ detail: "origin/feature-c 가 원격에서 사라졌습니다 · main 에 없는 커밋 2개.", checked: false, force: true });
    expect(kept!.branches[0]).toMatchObject({ detail: "used worktree 가 쓰는 중입니다.", kept: true });
    expect(value.worktrees.map((item) => [item.name, item.action, item.detail])).toEqual([["used", "remove", "main 에 병합된 브랜치를 씁니다."]]);
    expect(value.branchNote).toContain("기본 브랜치(main)");

    const reply = await repository.deleteBranches({ names: ["feature-a", "feature-b", "feature-c", "alive", "used"] });
    expect(reply.message).toBe("브랜치 2개를 지웠습니다. 지우지 못한 것: feature-c(병합하지 않은 브랜치는 따로 확인해야 지웁니다), alive(이제 정리할 브랜치가 아닙니다), used(이제 정리할 브랜치가 아닙니다)");
    expect(sh(root, "branch", "--format=%(refname:short)").split("\n").filter(Boolean).sort()).toEqual(["alive", "develop", "feature-c", "main", "used"]);
    expect((await repository.deleteBranches({ names: ["feature-c"], force: ["feature-c"] })).message).toBe("브랜치 1개를 지웠습니다.");
    await expect(repository.deleteBranches({ names: ["feature-c"] })).rejects.toThrow("이제 정리할 브랜치가 아닙니다");
    expect(readFileSync(join(root, ".git", "config"), "utf8")).not.toContain("feature-c");
  });

  test("숨긴 변경을 표식과 상관없이 싣고, 고른 것을 sha 로 다시 찾아 버린다", async () => {
    const root = repo();
    const repository = openRepository(root);
    write(root, "a.txt", "desktop\n");
    await repository.refresh();
    await repository.stash();
    write(root, "a.txt", "note\n");
    sh(root, "stash", "push", "-q", "-m", "실험 메모");
    write(root, "a.txt", "wip\n");
    sh(root, "stash", "push", "-q");
    await repository.refresh();
    const value = await repository.cleanup();
    expect(value.stashes.map((stash) => [stash.name, stash.message, stash.desktop, stash.current])).toEqual([
      ["stash@{0}", "작업 중이던 변경 · " + sh(root, "log", "-1", "--format=%h %s").trim(), false, false],
      ["stash@{1}", "실험 메모", false, false],
      ["stash@{2}", "브랜치를 바꿀 때 남겨 둔 변경", true, true],
    ]);
    expect(value.empty).toBe(false);
    const reply = await repository.dropStashes([value.stashes[0]!.sha, value.stashes[2]!.sha, "0".repeat(40)]);
    expect(reply.message).toBe("숨긴 변경 2개를 버렸습니다. 이미 없는 1개는 건너뛰었습니다.");
    expect(sh(root, "stash", "list", "--format=%gs").trim()).toBe("On main: 실험 메모");
  });
});

describe("모든 저장소 끌어오기", () => {
  test("깨끗하고 따라가는 브랜치가 있으면 빨리 감기로 받고, 아니면 가져오기만 하고 까닭을 남긴다", async () => {
    const behind = withRemote();
    const other = temp("soguem-git-other-");
    sh(other, "clone", "-q", behind.remote, ".");
    commit(other, "a.txt", "remote\n", "remote");
    sh(other, "push", "-q");
    const dirty = withRemote();
    const otherDirty = temp("soguem-git-other-");
    sh(otherDirty, "clone", "-q", dirty.remote, ".");
    commit(otherDirty, "a.txt", "remote\n", "remote");
    sh(otherDirty, "push", "-q");
    write(dirty.root, "a.txt", "local edit\n");
    const current = withRemote();
    const local = repo();

    const server = new FakeServer();
    const home = temp("soguem-git-home-");
    const host = new AppHost({
      server, store: LocalStore.temporary(), assemble: () => ({}) as unknown as BaseServices,
      defaultSettings: () => newIntegrationSettings({ modules: ["git"] }),
    });
    host.use(install(host, { runner: new IsolatedRunner(), home, pollMs: 60_000, autoFetchMs: 0 }));
    await host.bootstrap();
    const gone = join(home, "없는 레포");
    mkdirSync(gone);
    sh(gone, "init", "-q");
    await server.run(GIT_INTENTS.addRepository, { path: gone });
    rmSync(gone, { recursive: true, force: true });
    for (const path of [behind.root, dirty.root, current.root, local]) await server.run(GIT_INTENTS.addRepository, { path });

    const result = await server.run(GIT_INTENTS.pullAll) as GitPullAllValue;
    expect(result.running).toBe(false);
    const byID = new Map(result.rows.map((row) => [row.id, row]));
    expect(byID.get(behind.root)).toMatchObject({ status: "updated", label: "커밋 1개를 받았습니다", detail: "main ← origin/main" });
    expect(readFileSync(join(behind.root, "a.txt"), "utf8")).toBe("remote\n");
    expect(byID.get(dirty.root)).toMatchObject({ status: "skipped", detail: "커밋하지 않은 변경이 1개 있습니다." });
    expect(readFileSync(join(dirty.root, "a.txt"), "utf8")).toBe("local edit\n");
    expect(sh(dirty.root, "rev-list", "--count", "main..origin/main").trim()).toBe("1");
    expect(byID.get(current.root)).toMatchObject({ status: "current", label: "이미 최신입니다" });
    expect(byID.get(local)).toMatchObject({ status: "skipped", detail: "원격이 없습니다." });
    expect(result.rows.find((row) => row.name === "없는 레포")).toMatchObject({ status: "skipped" });
    expect(result.title).toBe("저장소 5개 · 받음 1 · 이미 최신 1 · 건너뜀 3");
    expect(server.published.some((entry) => (entry.value as { pullAll?: GitPullAllValue }).pullAll?.running === true)).toBe(true);
    expect(server.state().pullAll).toBeUndefined();
    await host.shutdown();
  });
});
