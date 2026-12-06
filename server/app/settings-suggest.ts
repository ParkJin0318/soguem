import { accessSync, constants, statSync } from "node:fs";
import { homedir } from "node:os";
import { scanPacks, scanUserScopes } from "../feature/plugins/pack-catalog.ts";
import { agentUserScopes } from "../core/engine/agents.ts";
import { serverPacksRoot } from "../core/session/packs.ts";
import { userScopeTitle, type PackSnapshot } from "../feature/plugins/pack-models.ts";
import { userToolPath } from "../core/data/process-runner.ts";
import type { ModuleID } from "../../shared/catalog.ts";
import type { SettingsOption, SettingsSuggestArgs, SettingsSuggestValue } from "../../shared/protocol/app.ts";

export interface SettingsSuggestSeams {
  home: string;
  which(name: string): string | null;
  isExecutable(path: string): boolean;
  scanPacks(packsRoot: string): PackSnapshot[];
  scanUserScopes(home: string): PackSnapshot[];
  packsRoot: string;
}

function isExecutable(path: string): boolean {
  try {
    accessSync(path, constants.X_OK);
    return statSync(path).isFile();
  } catch {
    return false;
  }
}

function realSeams(): SettingsSuggestSeams {
  return {
    home: homedir(),
    which: (name) => Bun.which(name, { PATH: userToolPath() }),
    isExecutable,
    scanPacks,
    scanUserScopes: (home) => scanUserScopes(agentUserScopes(home)),
    packsRoot: serverPacksRoot(),
  };
}

function attempt<T>(body: () => T): T | undefined {
  try {
    return body();
  } catch {
    return undefined;
  }
}

export class SettingsSuggester {
  private readonly seams: SettingsSuggestSeams;

  constructor(seams: Partial<SettingsSuggestSeams> = {}) {
    this.seams = { ...realSeams(), ...seams };
  }

  async suggest(args: SettingsSuggestArgs): Promise<SettingsSuggestValue> {
    const enabled = new Set<ModuleID>(args.modules);
    const sessions = enabled.has("sessions");
    const claude = sessions || enabled.has("meetings");
    return {
      skills: sessions || enabled.has("wiki") ? this.skills() : [],
      claudeExecutable: claude ? this.executables("claude", [`${this.seams.home}/.local/bin/claude`]) : [],
      agyExecutable: claude ? this.executables("agy", [`${this.seams.home}/.local/bin/agy`]) : [],
    };
  }

  private skills(): SettingsOption[] {
    const options: SettingsOption[] = [];
    const add = (value: string, summary: string | undefined, group: string): void => {
      if (options.some((option) => option.value === value)) return;
      const detail = summary?.replace(/\s+/g, " ").trim();
      options.push({ value, ...(detail ? { detail } : {}), group });
    };
    for (const user of attempt(() => this.seams.scanUserScopes(this.seams.home)) ?? []) {
      for (const skill of user.skills) add(skill.name, skill.summary, user.title ?? userScopeTitle());
    }
    for (const pack of attempt(() => this.seams.scanPacks(this.seams.packsRoot)) ?? []) {
      const plugin = pack.manifest?.name ?? pack.id;
      for (const skill of pack.skills) add(`${plugin}:${skill.name}`, skill.summary, plugin);
    }
    return options;
  }

  private executables(name: string, extra: readonly string[]): SettingsOption[] {
    const found = [this.seams.which(name), ...extra, `/opt/homebrew/bin/${name}`, `/usr/local/bin/${name}`]
      .filter((path): path is string => path !== null && this.seams.isExecutable(path));
    return [...new Set(found)].map((value, index) => ({ value, ...(index === 0 ? { recommended: true } : {}) }));
  }
}
