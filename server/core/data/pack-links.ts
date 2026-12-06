import { lstatSync, mkdirSync, readdirSync, readlinkSync, statSync, symlinkSync, unlinkSync } from "node:fs";
import { homedir } from "node:os";
import { basename, dirname, join, resolve } from "node:path";
import type { AppPackLinkRow, AppPackLinks, AppPackLinkState } from "../../../tools/src/app/protocol.ts";
import { errorMessage } from "../../../shared/strings.ts";

export const LEGACY_PACK_LINK_PREFIX = "soguem-pack-";

export const SOGUEM_PACKS = [
  "soguem", "soguem-calendar", "soguem-meeting", "soguem-knowledge", "soguem-genui", "soguem-sessions", "soguem-design",
] as const;

export const APP_ONLY_PACKS: readonly string[] = ["soguem-genui", "soguem-sessions"];

function packShaped(name: string): boolean {
  return name === "soguem" || name.startsWith("soguem-");
}

export function skillsDirectory(home: string = homedir()): string {
  return join(home, ".claude", "skills");
}

export function skillsDirPluginID(name: string): string {
  return `${name}@skills-dir`;
}

export function skillsDirOff(): Record<string, false> {
  return Object.fromEntries(SOGUEM_PACKS.map((name) => [skillsDirPluginID(name), false]));
}

export interface PackLinkInput {
  skillsDir: string;
  packsRoot: string | undefined;
  off: readonly string[];
}

const LABELS: Record<AppPackLinkState, string> = {
  linked: "실림", missing: "링크 없음", off: "끔", appOnly: "앱 세션에만", blocked: "막힘", unknown: "모르는 팩",
};

type Existing = { kind: "none" } | { kind: "ours"; target: string } | { kind: "foreign"; detail: string };

interface Plan {
  rows: AppPackLinkRow[];
  remove: string[];
  create: { link: string; target: string }[];
}

export function packLinkStatus(input: PackLinkInput): AppPackLinks {
  return described(input, plan(input));
}

export function syncPackLinks(input: PackLinkInput): AppPackLinks {
  const planned = plan(input);
  const removed: string[] = [];
  const created: string[] = [];
  const failed: string[] = [];
  for (const link of planned.remove) {
    try {
      unlinkSync(link);
      removed.push(link);
    } catch (error) {
      failed.push(`${link}: ${errorMessage(error)}`);
    }
  }
  if (planned.create.length > 0) {
    try {
      mkdirSync(input.skillsDir, { recursive: true });
    } catch (error) {
      failed.push(`${input.skillsDir}: ${errorMessage(error)}`);
    }
  }
  for (const { link, target } of planned.create) {
    try {
      symlinkSync(target, link);
      created.push(link);
    } catch (error) {
      failed.push(`${link}: ${errorMessage(error)}`);
    }
  }
  return { ...described(input, plan(input)), created, removed, ...(failed.length > 0 ? { failed } : {}) };
}

function described(input: PackLinkInput, planned: Plan): AppPackLinks {
  return { skillsDir: input.skillsDir, packsRoot: input.packsRoot ?? "", rows: planned.rows, stale: planned.remove };
}

function plan(input: PackLinkInput): Plan {
  const known = new Set<string>(SOGUEM_PACKS);
  const rows: AppPackLinkRow[] = [];
  const create: Plan["create"] = [];
  const wanted = new Map<string, string>();
  const root = input.packsRoot;
  for (const name of root === undefined ? [] : packFolders(root)) {
    const link = join(input.skillsDir, name);
    const target = join(root!, name);
    const existing = existingAt(link);
    const row = (state: AppPackLinkState, detail?: string): void => {
      rows.push({ name, state, label: LABELS[state], link, target, ...(detail === undefined ? {} : { detail }) });
    };
    if (!known.has(name)) row("unknown", "이 서버가 모르는 팩이라 링크하지 않습니다. 서버가 새 판으로 올라가면 실립니다.");
    else if (APP_ONLY_PACKS.includes(name)) row("appOnly", "도구가 앱 프로세스 안에만 있어 앱이 띄운 세션에만 싣습니다.");
    else if (input.off.includes(name)) row("off", "설정의 팩에서 껐습니다.");
    else if (existing.kind === "foreign") row("blocked", existing.detail);
    else {
      wanted.set(link, target);
      if (existing.kind === "ours" && existing.target === target) row("linked");
      else {
        create.push({ link, target });
        row("missing", existing.kind === "ours" ? `다른 자리를 가리킵니다(${existing.target}). 맞추면 이 레포로 바꿉니다.` : undefined);
      }
    }
  }
  const remove = ourLinks(input.skillsDir).filter(({ link, target }) => wanted.get(link) !== target).map(({ link }) => link);
  return { rows, remove, create };
}

export function terminalPackFolders(input: Pick<PackLinkInput, "packsRoot" | "off">): string[] {
  const root = input.packsRoot;
  if (root === undefined) return [];
  const known = new Set<string>(SOGUEM_PACKS);
  return packFolders(root).filter((name) => known.has(name) && !APP_ONLY_PACKS.includes(name) && !input.off.includes(name)).map((name) => join(root, name));
}

function packFolders(packsRoot: string): string[] {
  let names: string[];
  try {
    names = readdirSync(packsRoot);
  } catch {
    return [];
  }
  return names.filter((name) => !name.startsWith(".") && isFile(join(packsRoot, name, ".claude-plugin", "plugin.json"))).sort();
}

function existingAt(link: string): Existing {
  let stat;
  try {
    stat = lstatSync(link);
  } catch {
    return { kind: "none" };
  }
  if (!stat.isSymbolicLink()) return { kind: "foreign", detail: `같은 이름의 ${stat.isDirectory() ? "폴더" : "파일"}가 있어 건드리지 않습니다.` };
  const target = resolve(dirname(link), readlinkSync(link));
  return isOurs(basename(link), target) ? { kind: "ours", target } : { kind: "foreign", detail: `다른 곳(${target})을 가리키는 링크가 있어 건드리지 않습니다.` };
}

function isOurs(linkName: string, target: string): boolean {
  if (basename(dirname(target)) !== "packs") return false;
  if (linkName.startsWith(LEGACY_PACK_LINK_PREFIX)) return basename(target) === linkName.slice(LEGACY_PACK_LINK_PREFIX.length);
  return packShaped(linkName) && basename(target) === linkName;
}

function ourLinks(skillsDir: string): { link: string; target: string }[] {
  let names: string[];
  try {
    names = readdirSync(skillsDir);
  } catch {
    return [];
  }
  return names.filter(packShaped).flatMap((name) => {
    const link = join(skillsDir, name);
    const existing = existingAt(link);
    return existing.kind === "ours" ? [{ link, target: existing.target }] : [];
  });
}

function isFile(path: string): boolean {
  try {
    return statSync(path).isFile();
  } catch {
    return false;
  }
}
