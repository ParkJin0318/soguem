import { readdir, realpath, stat } from "node:fs/promises";
import { join, resolve } from "node:path";
import { gitHubWebURL } from "./presentation.ts";
import type { GitRunner } from "./git-runner.ts";
import type { GitProtocol } from "./github.ts";
import { t } from "../../../shared/i18n.ts";

export interface CloneTarget {
  url: string;
  name?: string;
  fullName?: string;
}

const UNSUPPORTED_PROTOCOLS = ["ext", "fd"] as const;

export function cloneTarget(input: string, protocol: GitProtocol): CloneTarget | undefined {
  const url = input.trim();
  if (url === "" || url.startsWith("-")) return undefined;
  const web = gitHubWebURL(url);
  if (web !== undefined) {
    const fullName = web.slice("https://github.com/".length);
    return { url, fullName, ...nameOf(fullName) };
  }
  const short = /^([\w.-]+)\/([\w.-]+?)(?:\.git)?$/.exec(url);
  if (short !== null && !url.startsWith(".")) {
    const fullName = `${short[1]}/${short[2]}`;
    return { url: protocol === "ssh" ? `git@github.com:${fullName}.git` : `https://github.com/${fullName}.git`, fullName, ...nameOf(fullName) };
  }
  return { url, ...nameOf(url) };
}

function nameOf(url: string): { name?: string } {
  const name = cloneName(url);
  return name === undefined ? {} : { name };
}

export function cloneName(url: string): string | undefined {
  const last = url.split(/[/\\:]/).filter((part) => part !== "").at(-1);
  if (last === undefined) return undefined;
  const name = last.endsWith(".git") ? last.slice(0, -4) : last;
  return name === "" || name === "." || name === ".." ? undefined : name;
}

export function sensitiveClonePath(path: string, home: string): boolean {
  const target = resolve(path).toLowerCase();
  const root = resolve(home).toLowerCase();
  if (target === root) return true;
  return [".ssh", ".gnupg", ".config", ".gitconfig"].map((name) => join(root, name))
    .some((location) => target === location || target.startsWith(`${location}/`));
}

export type ClonePlan =
  | { action: "clone"; path: string; url: string; hint: string }
  | { action: "add"; path: string; hint: string }
  | { action: "open"; path: string; id: string; hint: string }
  | { action: "blocked"; path: string; blocked: string };

export interface ClonePlanInput {
  input: string;
  parent: string;
  protocol: GitProtocol;
  home: string;
  listed: ReadonlyMap<string, string>;
  cloning: (path: string) => boolean;
}

export async function planClone(git: GitRunner, args: ClonePlanInput): Promise<ClonePlan> {
  const target = cloneTarget(args.input, args.protocol);
  if (target === undefined) return { action: "blocked", path: args.parent, blocked: t("Enter a repository URL or a GitHub owner/name.") };
  const listed = target.fullName === undefined ? undefined : args.listed.get(target.fullName.toLowerCase());
  if (listed !== undefined) return { action: "open", path: listed, id: listed, hint: t("{fullName} is already in your list. It will open instead of being cloned.", { fullName: target.fullName }) };
  if (target.name === undefined) return { action: "blocked", path: args.parent, blocked: t("Couldn't read a repository name from the URL. Check the URL.") };
  const unsupported = UNSUPPORTED_PROTOCOLS.find((protocol) => target.url.startsWith(`${protocol}::`));
  if (unsupported !== undefined) return { action: "blocked", path: args.parent, blocked: t("{unsupported}:: URLs can't be cloned.", { unsupported }) };
  const path = join(args.parent, target.name);
  if (path.toLowerCase().endsWith(".app")) return { action: "blocked", path, blocked: t("On macOS, a folder ending in .app looks like an app. Choose a location with another name.") };
  if (sensitiveClonePath(path, args.home)) return { action: "blocked", path, blocked: t("Can't clone into your home folder or a credentials or settings folder.") };
  if (args.cloning(path)) return { action: "blocked", path, blocked: t("A clone into that location is already in progress.") };
  const what = target.fullName ?? target.url;
  const info = await stat(path).catch(() => undefined);
  if (info === undefined) return { action: "clone", path, url: target.url, hint: t("Clones {what}.", { what }) };
  if (!info.isDirectory()) return { action: "blocked", path, blocked: t("A file with that name already exists. Git can only clone into a folder.") };
  if ((await readdir(path).catch(() => [])).length === 0) return { action: "clone", path, url: target.url, hint: t("Clones {what} into the empty folder.", { what }) };
  if (await sameRepository(git, path, target)) return { action: "add", path, hint: t("This repository is already there. It will be added to the list instead of cloned.") };
  return { action: "blocked", path, blocked: t("A folder with files in it already exists there. Git can only clone into an empty folder. Choose another location.") };
}

async function sameRepository(git: GitRunner, path: string, target: CloneTarget): Promise<boolean> {
  const top = (await git.optional(path, ["rev-parse", "--show-toplevel"]))?.trim();
  if (top === undefined || top === "") return false;
  const [root, folder] = await Promise.all([realpath(top).catch(() => top), realpath(path).catch(() => path)]);
  if (root !== folder) return false;
  const remotes = (await git.optional(path, ["config", "--get-regexp", "^remote\\..*\\.url$"])) ?? "";
  return remotes.split("\n").map((line) => line.slice(line.indexOf(" ") + 1).trim()).filter((url) => url !== "")
    .some((url) => (target.fullName !== undefined ? gitHubWebURL(url)?.toLowerCase() === `https://github.com/${target.fullName.toLowerCase()}` : sameURL(url, target.url)));
}

function sameURL(a: string, b: string): boolean {
  const plain = (url: string) => url.trim().replace(/\/+$/, "").replace(/\.git$/, "");
  return plain(a) === plain(b);
}

const CLONE_TIMEOUT = 3_600;

export async function cloneRepository(git: GitRunner, url: string, path: string, parent: string): Promise<void> {
  await git.run(parent, [
    ...UNSUPPORTED_PROTOCOLS.flatMap((protocol) => ["-c", `protocol.${protocol}.allow=never`]),
    "clone", "--recursive", "--", url, path,
  ], { network: true, timeout: CLONE_TIMEOUT, action: t("Couldn't clone") });
}
