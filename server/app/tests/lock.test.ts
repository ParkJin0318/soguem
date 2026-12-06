import { afterEach, describe, expect, test } from "bun:test";
import { mkdtempSync, rmSync, writeFileSync, existsSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { acquireLock } from "../lock.ts";

const dirs: string[] = [];
const lockPath = () => {
  const dir = mkdtempSync(join(tmpdir(), "daemon-lock-"));
  dirs.push(dir);
  return join(dir, "daemon.lock");
};
afterEach(() => { for (const d of dirs.splice(0)) rmSync(d, { recursive: true, force: true }); });

describe("acquireLock", () => {
  test("빈 자리면 잡고 자기 pid 를 적는다", () => {
    const path = lockPath();
    const lock = acquireLock(path);
    expect(lock).not.toBeNull();
    expect(readFileSync(path, "utf8")).toBe(String(process.pid));
  });

  test("살아 있는 프로세스가 쥔 락은 잡지 못한다", () => {
    const path = lockPath();
    writeFileSync(path, String(process.ppid));
    expect(acquireLock(path)).toBeNull();
    expect(readFileSync(path, "utf8")).toBe(String(process.ppid));
  });

  test("죽은 프로세스가 남긴 락은 걷어내고 잡는다", () => {
    const path = lockPath();
    writeFileSync(path, "999999");
    expect(acquireLock(path)).not.toBeNull();
    expect(readFileSync(path, "utf8")).toBe(String(process.pid));
  });

  test("내용이 깨진 락은 걷어내고 잡는다", () => {
    const path = lockPath();
    writeFileSync(path, "not-a-pid");
    expect(acquireLock(path)).not.toBeNull();
  });

  test("release 는 자기 락만 지운다", () => {
    const path = lockPath();
    const lock = acquireLock(path)!;
    lock.release();
    expect(existsSync(path)).toBe(false);

    const mine = acquireLock(path)!;
    writeFileSync(path, String(process.ppid));
    mine.release();
    expect(existsSync(path)).toBe(true);
  });
});
