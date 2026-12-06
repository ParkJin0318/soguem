import { describe, expect, test } from "bun:test";
import { existsSync, mkdtempSync, mkdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ShellProcessRunner } from "../../data/process-runner.ts";
import { SessionCheckpoints } from "../checkpoints.ts";

const runner = new ShellProcessRunner();

async function git(cwd: string, ...args: string[]): Promise<string> {
  const result = await runner.run("git", args, { currentDirectory: cwd });
  if (result.exitCode !== 0) throw new Error(result.stderr);
  return result.stdout;
}

async function repo(): Promise<string> {
  const root = realpathSync(mkdtempSync(join(tmpdir(), "soguem-checkpoint-test-")));
  await git(root, "init", "-q");
  await git(root, "config", "user.email", "t@example.com");
  await git(root, "config", "user.name", "t");
  writeFileSync(join(root, ".gitignore"), "ignored/\n");
  writeFileSync(join(root, "a.txt"), "one\n");
  writeFileSync(join(root, "b.txt"), "keep\n");
  await git(root, "add", "-A");
  await git(root, "commit", "-q", "-m", "init");
  return root;
}

describe("SessionCheckpoints", () => {
  test("지점으로 되돌리면 바뀐 파일은 되돌리고 새 파일은 지우고 지운 파일은 되살린다 — 인덱스는 그대로다", async () => {
    const root = await repo();
    try {
      const checkpoints = new SessionCheckpoints(runner);
      writeFileSync(join(root, "a.txt"), "two\n");
      writeFileSync(join(root, "staged.txt"), "staged\n");
      await git(root, "add", "staged.txt");
      await checkpoints.capture("s1", root, "u1");
      expect(await checkpoints.has("s1", "u1")).toBe(true);
      const statusBefore = await git(root, "status", "--porcelain");

      writeFileSync(join(root, "a.txt"), "three\n");
      rmSync(join(root, "b.txt"));
      mkdirSync(join(root, "new dir"));
      writeFileSync(join(root, "new dir", "c d.txt"), "new\n");
      mkdirSync(join(root, "ignored"));
      writeFileSync(join(root, "ignored", "x.txt"), "ignored\n");

      const preview = await checkpoints.preview("s1", "u1");
      expect(preview?.map((change) => `${change.status} ${change.path}`).sort()).toEqual(["added new dir/c d.txt", "deleted b.txt", "modified a.txt"]);
      expect(readFileSync(join(root, "a.txt"), "utf8")).toBe("three\n");

      const restored = await checkpoints.restore("s1", "u1");
      expect(restored).toHaveLength(3);
      expect(readFileSync(join(root, "a.txt"), "utf8")).toBe("two\n");
      expect(readFileSync(join(root, "b.txt"), "utf8")).toBe("keep\n");
      expect(existsSync(join(root, "new dir", "c d.txt"))).toBe(false);
      expect(existsSync(join(root, "ignored", "x.txt"))).toBe(true);
      expect(await git(root, "status", "--porcelain")).toBe(statusBefore);
      expect((await git(root, "show", "refs/soguem/checkpoints/s1/undo:a.txt"))).toBe("three\n");
      expect(await checkpoints.preview("s1", "u1")).toEqual([]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  test("세션이 다른 세션으로 이어지면 지점을 넘겨받는다 — 앞 세션의 메시지에서도 되돌리고, 버릴 때 넘겨받은 ref 도 지운다", async () => {
    const root = await repo();
    try {
      const checkpoints = new SessionCheckpoints(runner);
      writeFileSync(join(root, "a.txt"), "two\n");
      const capturing = checkpoints.capture("s1", root, "u1");
      checkpoints.inherit("s1", "s2");
      await capturing;
      expect(await checkpoints.pointIDs("s2")).toEqual(new Set(["u1"]));
      expect(await checkpoints.has("s1", "u1")).toBe(false);
      writeFileSync(join(root, "a.txt"), "three\n");
      await checkpoints.capture("s2", root, "u2");
      writeFileSync(join(root, "a.txt"), "four\n");
      expect(await checkpoints.pointIDs("s2")).toEqual(new Set(["u1", "u2"]));
      checkpoints.retain(new Set(["s2"]));
      await checkpoints.restore("s2", "u1");
      expect(readFileSync(join(root, "a.txt"), "utf8")).toBe("two\n");
      const refs = async (): Promise<string[]> => (await git(root, "for-each-ref", "--format=%(refname)", "refs/soguem/checkpoints/")).trim().split("\n").filter((ref) => ref !== "");
      expect((await refs()).some((ref) => ref.startsWith("refs/soguem/checkpoints/s1/"))).toBe(true);
      checkpoints.forget("s2");
      for (let attempt = 0; attempt < 100 && (await refs()).length > 0; attempt += 1) await Bun.sleep(10);
      expect(await refs()).toEqual([]);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });

  test("git 저장소가 아니면 지점이 없다", async () => {
    const dir = mkdtempSync(join(tmpdir(), "soguem-checkpoint-plain-"));
    try {
      const checkpoints = new SessionCheckpoints(runner);
      await checkpoints.capture("s1", dir, "u1");
      expect(await checkpoints.has("s1", "u1")).toBe(false);
      expect(await checkpoints.preview("s1", "u1")).toBeUndefined();
      await expect(checkpoints.restore("s1", "u1")).rejects.toThrow("되돌릴 코드 상태가 없습니다");
    } finally {
      rmSync(dir, { recursive: true, force: true });
    }
  });

  test("세션을 버리면 ref 도 지운다", async () => {
    const root = await repo();
    try {
      const checkpoints = new SessionCheckpoints(runner);
      await checkpoints.capture("s1", root, "u1");
      writeFileSync(join(root, "a.txt"), "changed\n");
      await checkpoints.capture("s1", root, "u2");
      expect((await git(root, "for-each-ref", "refs/soguem/checkpoints/")).trim().split("\n")).toHaveLength(2);
      checkpoints.retain(new Set());
      for (let tries = 0; tries < 100 && (await git(root, "for-each-ref", "refs/soguem/checkpoints/")).trim() !== ""; tries += 1) await new Promise((r) => setTimeout(r, 20));
      expect((await git(root, "for-each-ref", "refs/soguem/checkpoints/")).trim()).toBe("");
      expect(await checkpoints.has("s1", "u1")).toBe(false);
    } finally {
      rmSync(root, { recursive: true, force: true });
    }
  });
});
