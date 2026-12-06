import { lstatSync, mkdirSync, readFileSync, readlinkSync, renameSync, rmSync, symlinkSync } from "node:fs";
import { homedir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import { errorMessage } from "../../../shared/strings.ts";

export function terminalCliPath(home: string = homedir()): string {
  return join(home, ".local", "bin", "soguem");
}

const CLI_MARKS = ["/$bunfs/root/soguem", "SOGUEM_CLI_PROXY_FIXED", "x-soguem-protocol"];

export type CliLinkState =
  | "linked"
  | "missing"
  | "stale"
  | "blocked";

export interface CliLinkStatus {
  path: string;
  target: string;
  state: CliLinkState;
  found?: string;
}

export interface CliLinkResult extends CliLinkStatus {
  changed: boolean;
  failed?: string;
}

export function cliLinkStatus(path: string, target: string): CliLinkStatus {
  let entry;
  try {
    entry = lstatSync(path);
  } catch {
    return { path, target, state: "missing" };
  }
  if (entry.isSymbolicLink()) {
    const pointed = readlinkSync(path);
    if (resolve(dirname(path), pointed) === resolve(target)) return { path, target, state: "linked" };
    return basename(pointed) === "soguem" ? { path, target, state: "stale", found: `링크 → ${pointed}` } : { path, target, state: "blocked", found: `링크 → ${pointed}` };
  }
  if (entry.isFile() && bundledCli(path)) return { path, target, state: "stale", found: "옛 설치 스크립트가 복사한 실행 파일" };
  return { path, target, state: "blocked", found: entry.isDirectory() ? "폴더" : "soguem CLI 가 아닌 파일" };
}

function bundledCli(path: string): boolean {
  try {
    const bytes = readFileSync(path);
    return CLI_MARKS.every((mark) => bytes.includes(mark));
  } catch {
    return false;
  }
}

export function syncCliLink(path: string, target: string): CliLinkResult {
  const status = cliLinkStatus(path, target);
  if (status.state === "linked" || status.state === "blocked") return { ...status, changed: false };
  const staging = join(dirname(path), `.soguem.${process.pid}`);
  try {
    mkdirSync(dirname(path), { recursive: true });
    rmSync(staging, { force: true });
    symlinkSync(target, staging);
    renameSync(staging, path);
    return { path, target, state: "linked", changed: true };
  } catch (error) {
    rmSync(staging, { force: true });
    return { ...status, changed: false, failed: errorMessage(error) };
  }
}
