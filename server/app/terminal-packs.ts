import { z } from "zod";
import type { Agents, TerminalPackRow } from "../../drivers/index.ts";
import { APP_OPERATIONS, type AppAgentPackRow, type AppAgentPacks, type AppPackLinks } from "../../tools/src/app/protocol.ts";
import { SOGUEM_PACKS, packLinkStatus, skillsDirectory, syncPackLinks, terminalPackFolders, type PackLinkInput } from "../core/data/pack-links.ts";
import { serverAgents } from "../core/engine/agents.ts";
import { liveSupportDirectory, supportDirectory } from "../core/data/paths.ts";
import type { AppHost, AppModule } from "../core/host/host.ts";
import type { BaseServices } from "../core/host/services.ts";
import { errorMessage } from "../../shared/strings.ts";

export const TERMINAL_PACKS_MODULE = "terminalPacks";

export interface TerminalPacksOptions {
  skillsDir?: string;
  automatic?: boolean;
  home?: string;
  agents?: Agents;
}

const AGENT_ROW_LABELS: Record<TerminalPackRow["state"], string> = { linked: "실림", missing: "없음", stale: "다른 자리", blocked: "막힘" };
const AGENT_ROW_DETAILS: Partial<Record<TerminalPackRow["state"], string>> = {
  stale: "다른 자리의 팩을 가리킵니다. 맞추면 이 서버의 팩으로 바꿉니다.",
  blocked: "같은 이름의 플러그인 폴더가 있어 건드리지 않습니다. 그 에이전트의 명령으로 거둔 뒤(plugin uninstall) 다시 맞추면 실립니다.",
};

function agentRow(row: TerminalPackRow): AppAgentPackRow {
  const detail = AGENT_ROW_DETAILS[row.state];
  return { name: row.name, state: row.state, label: AGENT_ROW_LABELS[row.state], path: row.path, ...(detail === undefined ? {} : { detail }) };
}

export function install(host: AppHost, options: TerminalPacksOptions = {}): AppModule {
  const skillsDir = options.skillsDir ?? skillsDirectory(host.home);
  const automatic = options.automatic ?? supportDirectory() === liveSupportDirectory;
  const home = options.home ?? host.home;
  const agents = options.agents ?? serverAgents();
  const input = (): PackLinkInput => ({
    skillsDir, packsRoot: host.servicesAs<BaseServices>()?.packsRoot, off: [...host.settings.packsOff].sort(),
  });
  const agentPacks = (given: PackLinkInput, apply: boolean): AppAgentPacks[] => agents.all().flatMap((definition): AppAgentPacks[] => {
    const packs = definition.terminal?.packs;
    if (packs === undefined || !packs.present(home)) return [];
    const wanted = terminalPackFolders(given);
    const directory = packs.directory(home);
    if (!apply) return [{ agent: definition.kind, directory, rows: packs.status(home, wanted, SOGUEM_PACKS).map(agentRow) }];
    try {
      const result = packs.sync(home, wanted, SOGUEM_PACKS);
      return [{ agent: definition.kind, directory, rows: result.rows.map(agentRow), created: result.created, removed: result.removed }];
    } catch (error) {
      return [{ agent: definition.kind, directory, rows: packs.status(home, wanted, SOGUEM_PACKS).map(agentRow), created: [], removed: [], failed: [errorMessage(error)] }];
    }
  });
  const withAgents = (links: AppPackLinks, given: PackLinkInput, apply: boolean): AppPackLinks => {
    const others = agentPacks(given, apply);
    return others.length === 0 ? links : { ...links, agents: others };
  };
  let applied: string | undefined;
  const sync = (): AppPackLinks => {
    const given = input();
    const result = withAgents(syncPackLinks(given), given, true);
    applied = JSON.stringify(given);
    const changed = (result.created?.length ?? 0) + (result.removed?.length ?? 0);
    if (changed > 0) console.log(`[packs] 터미널 팩 링크를 맞췄습니다 — 만듦 ${result.created?.length ?? 0} · 지움 ${result.removed?.length ?? 0}`);
    for (const failure of result.failed ?? []) console.error(`[packs] 터미널 팩 링크를 맞추지 못했습니다: ${failure}`);
    for (const other of result.agents ?? []) {
      const moved = (other.created?.length ?? 0) + (other.removed?.length ?? 0);
      if (moved > 0) console.log(`[packs] 터미널 ${other.agent} 의 팩을 맞췄습니다 — 지음 ${other.created?.length ?? 0} · 거둠 ${other.removed?.length ?? 0}`);
      for (const failure of other.failed ?? []) console.error(`[packs] 터미널 ${other.agent} 의 팩을 맞추지 못했습니다: ${failure}`);
    }
    return result;
  };
  host.cli(APP_OPERATIONS.packsStatus, z.object({}).passthrough(), (): AppPackLinks => {
    const given = input();
    return withAgents(packLinkStatus(given), given, false);
  });
  host.cli(APP_OPERATIONS.packsLink, z.object({}).passthrough(), (): AppPackLinks => sync());

  return {
    name: TERMINAL_PACKS_MODULE,
    reload(): void {
      if (!automatic || JSON.stringify(input()) === applied) return;
      try {
        sync();
      } catch (error) {
        console.error(`[packs] 터미널 팩 링크를 맞추지 못했습니다: ${errorMessage(error)}`);
      }
    },
  };
}
