import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import type { SessionEngine } from "./engine.ts";
import type { SessionContribution, SessionExtension } from "./extensions.ts";

export const ENGINE_PACKS = ["soguem", "soguem-design"] as const;

export const BUNDLED_PACKS = "packs";

const SOURCE_PACKS = join(import.meta.dir, "..", "..", "packs");

export function serverPacksRoot(mainScript: string | undefined = process.argv[1]): string {
  if (mainScript !== undefined && basename(mainScript) === "main.js") return join(dirname(dirname(mainScript)), "current", BUNDLED_PACKS);
  return SOURCE_PACKS;
}

export function packDirectory(packsRoot: string, pack: string): string | undefined {
  const path = join(packsRoot, pack);
  return existsSync(path) ? path : undefined;
}

export function enginePackDirectories(packsRoot: string): string[] {
  return ENGINE_PACKS.map((pack) => packDirectory(packsRoot, pack)).filter((path): path is string => path !== undefined);
}

export function isPackOff(path: string, packsRoot: string | undefined, off: readonly string[]): boolean {
  if (packsRoot === undefined || off.length === 0) return false;
  const target = resolve(path);
  return off.some((name) => resolve(packsRoot, name) === target);
}

export interface PackManifestInfo {
  name: string;
  title: string;
  description: string;
}

export function packCatalog(packsRoot: string): PackManifestInfo[] {
  let names: string[];
  try {
    names = readdirSync(packsRoot).filter((name) => !name.startsWith(".")).sort();
  } catch {
    return [];
  }
  return names.flatMap((name) => {
    const manifest = join(packsRoot, name, ".claude-plugin", "plugin.json");
    try {
      if (!statSync(join(packsRoot, name)).isDirectory() || !existsSync(manifest)) return [];
    } catch {
      return [];
    }
    const fields = readManifest(manifest);
    return [{ name, title: fields.displayName ?? name, description: fields.description ?? "" }];
  });
}

function readManifest(path: string): { displayName?: string; description?: string } {
  try {
    const value = JSON.parse(readFileSync(path, "utf8")) as Record<string, unknown>;
    const text = (key: string): string | undefined => (typeof value[key] === "string" && (value[key] as string).trim() !== "" ? (value[key] as string).trim() : undefined);
    const displayName = text("displayName");
    const description = text("description");
    return { ...(displayName === undefined ? {} : { displayName }), ...(description === undefined ? {} : { description }) };
  } catch {
    return {};
  }
}

export class PackExtension implements SessionExtension {
  constructor(readonly name: string, private readonly directory: string) {}

  contribute(): SessionContribution {
    return { pluginDirs: [this.directory] };
  }
}

export function attachPack(engine: SessionEngine | undefined, owner: string, packsRoot: string | undefined, pack: string): void {
  if (engine === undefined || packsRoot === undefined) return;
  const directory = packDirectory(packsRoot, pack);
  if (directory === undefined) engine.unextend(owner);
  else engine.extend(new PackExtension(owner, directory));
}
