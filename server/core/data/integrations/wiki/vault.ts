import { existsSync, readdirSync, readFileSync, realpathSync, statSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { VAULT_RULES_FILE, parseVaultRules, type VaultRules } from "../../../../../shared/wiki/vault-rules.ts";
import { WtError } from "../../../../../shared/protocol/cli-errors.ts";

export interface Vault {
  root: string;
  rules: VaultRules;
}

export function findVaultRoot(start: string): string | undefined {
  let at = resolve(start);
  for (;;) {
    if (existsSync(join(at, VAULT_RULES_FILE))) return at;
    const up = dirname(at);
    if (up === at) return undefined;
    at = up;
  }
}

export function openVault(given: string | undefined, cwd: string): Vault {
  const root = given === undefined ? findVaultRoot(cwd) : resolve(cwd, given);
  if (root === undefined) {
    throw new WtError(`${VAULT_RULES_FILE} 가 있는 vault 를 찾지 못했습니다 (${cwd} 와 그 위).`, { hint: "vault 폴더 안에서 부르거나 --vault <폴더> 로 주세요." });
  }
  const file = join(root, VAULT_RULES_FILE);
  let text: string;
  try {
    text = readFileSync(file, "utf8");
  } catch {
    throw new WtError(`${file} 를 읽지 못했습니다.`, { hint: "--vault 가 vault 루트(vault.json 이 있는 폴더)를 가리키는지 보세요." });
  }
  const parsed = parseVaultRules(text);
  if ("error" in parsed) throw new WtError(parsed.error, { hint: `${file} 를 고치세요.` });
  return { root: realpathSync(root), rules: parsed.rules };
}

export function relativePath(vault: Vault, path: string): string {
  return relative(vault.root, path).split(sep).join("/");
}

export function comparePaths(a: string, b: string): number {
  const left = a.split("/");
  const right = b.split("/");
  for (let at = 0; at < Math.min(left.length, right.length); at += 1) {
    if (left[at] !== right[at]) return left[at]! < right[at]! ? -1 : 1;
  }
  return left.length - right.length;
}

export function suffixOf(name: string): string {
  const at = name.lastIndexOf(".");
  return at <= 0 || at === name.length - 1 ? "" : name.slice(at);
}

export function filesUnder(directory: string): string[] {
  const out: string[] = [];
  const walk = (dir: string) => {
    let names: string[];
    try {
      names = readdirSync(dir);
    } catch {
      return;
    }
    for (const name of names) {
      const path = join(dir, name);
      let stat;
      try {
        stat = statSync(path);
      } catch {
        continue;
      }
      if (stat.isDirectory()) walk(path);
      else if (stat.isFile()) out.push(path);
    }
  };
  walk(directory);
  return out.sort((a, b) => comparePaths(a, b));
}

export function readText(path: string): string | undefined {
  try {
    return readFileSync(path, "utf8");
  } catch {
    return undefined;
  }
}

export function typeOfFolder(rules: VaultRules): Map<string, string> {
  return new Map(Object.entries(rules.wiki.types).map(([type, folder]) => [folder, type]));
}

export function wikiPages(vault: Vault): Map<string, string> {
  const out = new Map<string, string>();
  const wiki = join(vault.root, vault.rules.wiki.dir);
  for (const folder of Object.values(vault.rules.wiki.types)) {
    let names: string[];
    try {
      names = readdirSync(join(wiki, folder)).filter((name) => name.endsWith(".html")).sort();
    } catch {
      continue;
    }
    for (const name of names) {
      const path = join(wiki, folder, name);
      try {
        if (statSync(path).isFile()) out.set(`${folder}/${name}`, path);
      } catch {
      }
    }
  }
  return out;
}
