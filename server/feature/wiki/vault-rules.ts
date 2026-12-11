import { statSync, readFileSync } from "node:fs";
import { join, posix } from "node:path";
import { VAULT_RULES_FILE, parseVaultRules, type VaultRules } from "../../../shared/wiki/vault-rules.ts";

export class VaultRulesFile {
  private stamp: string | undefined;
  private value: VaultRules | undefined;

  constructor(readonly root: string) {}

  current(): VaultRules | undefined {
    const path = join(this.root, VAULT_RULES_FILE);
    let stamp: string;
    try {
      const stat = statSync(path);
      stamp = `${stat.mtimeMs}:${stat.size}`;
    } catch {
      this.stamp = undefined;
      this.value = undefined;
      return undefined;
    }
    if (stamp === this.stamp) return this.value;
    this.stamp = stamp;
    try {
      const parsed = parseVaultRules(readFileSync(path, "utf8"));
      this.value = "rules" in parsed ? parsed.rules : undefined;
    } catch {
      this.value = undefined;
    }
    return this.value;
  }
}

export class VaultWikis {
  private main: VaultRulesFile | undefined;
  private readonly subs = new Map<string, VaultRulesFile>();

  rules(root: string): VaultRules | undefined {
    if (this.main === undefined || this.main.root !== root) this.main = new VaultRulesFile(root);
    return this.main.current();
  }

  rawFolders(root: string): string[] {
    const folder = (dir: string | undefined): string => posix.normalize(dir ?? "raw").replace(/\/+$/, "");
    const out = [folder(this.rules(root)?.raw?.dir)];
    for (const given of Object.values(this.rules(root)?.vaults ?? {})) {
      const sub = posix.normalize(given).replace(/\/+$/, "");
      if (sub === "" || sub === "." || sub.startsWith("..") || sub.startsWith("/")) continue;
      const key = `${root}/${sub}`;
      let file = this.subs.get(key);
      if (file === undefined) this.subs.set(key, (file = new VaultRulesFile(key)));
      out.push(`${sub}/${folder(file.current()?.raw?.dir)}`);
    }
    return out.filter((each) => each !== "" && each !== "." && !each.startsWith(".."));
  }

  subWikiFolders(root: string): string[] {
    const out: string[] = [];
    for (const folder of Object.values(this.rules(root)?.vaults ?? {})) {
      const sub = posix.normalize(folder).replace(/\/+$/, "");
      if (sub === "" || sub === "." || sub.startsWith("..") || sub.startsWith("/")) continue;
      const key = `${root}/${sub}`;
      let file = this.subs.get(key);
      if (file === undefined) this.subs.set(key, (file = new VaultRulesFile(key)));
      const rules = file.current();
      if (rules !== undefined) out.push(`${sub}/${posix.normalize(rules.wiki.dir).replace(/\/+$/, "")}`);
    }
    return out;
  }
}
