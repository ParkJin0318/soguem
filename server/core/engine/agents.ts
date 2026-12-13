import { existsSync } from "node:fs";
import { dirname } from "node:path";
import {
  HeadlessRunner, agyIsolatedHome, agyWorkspace, createAgents, setAppName,
  type AgentUserScope, type Agents, type GateCommand, type HeadlessRunnerInit,
} from "@parkjin/agent-drivers";
import type { IntegrationSettings } from "../../../shared/models/integration-settings.ts";
import type { AgentKind } from "../../../shared/session/agent-protocol.ts";
import { SESSION_GATE_ENV } from "../../../tools/src/app/protocol.ts";
import { SOGUEM_PACKS, skillsDirOff } from "../data/pack-links.ts";
import { serverCliPath, supportDirectory } from "../data/paths.ts";
import { shellQuote } from "../../../shared/strings.ts";

export const APP_NAME = "soguem";
setAppName(APP_NAME);

type ExecutableResolver = (name: string, path: string | undefined) => string | undefined;

const whichExecutable: ExecutableResolver = (name) => (name.startsWith("/") ? name : Bun.which(name) ?? undefined);

export function cliGateCommand(cli: string): GateCommand {
  return (agent) => `${cli} session hook pre-tool-use --agent ${agent}`;
}

export function gateCommandFor(env: Readonly<Record<string, string>>, resolve: ExecutableResolver = whichExecutable): GateCommand {
  return cliGateCommand(shellQuote(env.SOGUEM_CLI_BIN || resolve(APP_NAME, env.PATH) || APP_NAME));
}

export const DESKTOP_ONLY_SKILLS = ["anthropic-skills:built-in-browser", "anthropic-skills:chrome-browser", "anthropic-skills:computer-use"] as const;

let localModelURL: () => string | undefined = () => undefined;

export function followLocalModelURL(read: () => string | undefined): void {
  localModelURL = read;
}

export function serverAgents(workspace: string = agyWorkspace(supportDirectory())): Agents {
  return createAgents({
    claude: {
      flagSettings: () => ({
        enabledPlugins: skillsDirOff(),
        skillOverrides: Object.fromEntries(DESKTOP_ONLY_SKILLS.map((name) => [name, "off"])),
      }),
    },
    agy: { workspace, knownPacks: SOGUEM_PACKS, isolatedHome: agyIsolatedHome(dirname(workspace)) },
    local: { dataDirectory: dirname(workspace), endpoint: () => localModelURL() },
  });
}

export function agentUserScopes(home: string, agents: Agents = serverAgents()): AgentUserScope[] {
  return agents.all().flatMap((definition) => definition.places.userScopes(home));
}

export const EXECUTABLE_SETTING: Record<AgentKind, keyof Pick<IntegrationSettings, "claudeExecutable" | "agyExecutable" | "localExecutable">> = {
  claude: "claudeExecutable", agy: "agyExecutable", local: "localExecutable",
};

export function agentExecutableSetting(settings: IntegrationSettings, agent: AgentKind): string {
  return settings[EXECUTABLE_SETTING[agent]].trim();
}

export function agentExecutablesKey(settings: IntegrationSettings): string {
  return Object.values(EXECUTABLE_SETTING).map((key) => settings[key].trim()).join("\n");
}

export function headlessRunner(init: Omit<HeadlessRunnerInit, "agents" | "hostEnvironment" | "defaultCwd" | "gateCommand"> & { agents?: Agents } = {}): HeadlessRunner {
  return new HeadlessRunner({
    ...init,
    agents: init.agents ?? serverAgents(),
    defaultCwd: supportDirectory(),
    gateCommand: (env) => gateCommandFor(env, init.resolveExecutable),
    hostEnvironment: (runID, base) => {
      const cli = serverCliPath();
      return {
        SOGUEM_CLI_APP_HOME: supportDirectory(),
        ...(base.SOGUEM_CLI_BIN || !existsSync(cli) ? {} : { SOGUEM_CLI_BIN: cli }),
        [SESSION_GATE_ENV]: runID,
      };
    },
  });
}
