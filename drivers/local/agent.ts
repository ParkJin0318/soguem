import { join } from "node:path";
import { t } from "../../shared/i18n.ts";
import type { AgentDefinition, AgentGateDialect, AgentSessionSpec } from "../agents/agent.ts";
import { AgentUnsupported } from "../connection/errors.ts";
import type { GateCall } from "../gate/gate-call.ts";
import { LocalConnection } from "./connection.ts";
import { ModelEndpoint } from "./endpoint.ts";
import { INSTRUCTION_FILES } from "./prompt.ts";
import { LocalModelServers } from "./server.ts";
import { LocalSessionFiles, localSessionStore } from "./store.ts";

export interface LocalAgentOptions {
  dataDirectory: string;
  endpoint?: () => string | undefined;
  servers?: LocalModelServers;
  fetcher?: typeof fetch;
}

export function localSessionsDirectory(dataDirectory: string): string {
  return join(dataDirectory, "local-sessions");
}

function record(value: unknown): Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value) ? value as Record<string, unknown> : {};
}

function text(value: unknown): string | undefined {
  return typeof value === "string" ? value : undefined;
}

export const localGate: AgentGateDialect = {
  toolName: (name) => name,
  call(payload): GateCall | undefined {
    const root = record(payload);
    const toolName = text(root.tool_name);
    if (toolName === undefined) return undefined;
    const cwd = text(root.cwd);
    return { toolName, input: record(root.tool_input), ...(cwd !== undefined ? { cwd } : {}) };
  },
  command: (input) => text(record(input).command),
  output: (decision) => decision ?? {},
  hookCommand: (command) => command,
};

export function localAgent(options: LocalAgentOptions): AgentDefinition {
  const files = new LocalSessionFiles(localSessionsDirectory(options.dataDirectory));
  const servers = options.servers ?? LocalModelServers.shared;
  const launchable = (spec: AgentSessionSpec): boolean => spec.executable.trim() !== "" && (spec.executable.startsWith("/") || Bun.which(spec.executable, { PATH: spec.env.PATH ?? "" }) !== null);
  const definition: AgentDefinition = {
    kind: "local",
    get label() { return t("Local model"); },
    capabilities: { ultrathinkKeyword: false },
    gate: localGate,
    places: {
      instructionFiles: ({ cwd }) => INSTRUCTION_FILES.map((name) => ({ path: join(cwd, name), label: t("Project · {name}", { name }) })),
      userScopes: () => [],
      settingsFiles: () => [],
    },
    mcp: { action: () => undefined },
    sessions: () => localSessionStore(files),
    get loginHint() { return t("The local model server isn't ready. Check the local model address and launch command in Settings."); },
    validate(spec: AgentSessionSpec) {
      if (spec.persona !== undefined && spec.persona !== "") throw new AgentUnsupported(t("Local model sessions can't take an agent persona."));
      if (spec.subagents !== undefined && Object.keys(spec.subagents).length > 0) throw new AgentUnsupported(t("Local model sessions can't run subagents."));
    },
    command(spec: AgentSessionSpec) {
      return { argv: [spec.executable], cwd: options.dataDirectory, env: { ...spec.env } };
    },
    connect(spec, open) {
      const launch = launchable(spec) ? { ...definition.command(spec), log: join(options.dataDirectory, "local-model.log") } : undefined;
      return new LocalConnection({
        spec, open, files, servers,
        endpoint: new ModelEndpoint(options.endpoint?.(), options.fetcher),
        modelsCache: join(options.dataDirectory, "local-models.json"),
        ...(launch !== undefined ? { launch: { executable: launch.argv[0]!, cwd: launch.cwd, env: launch.env, log: launch.log } } : {}),
        ...(options.fetcher !== undefined ? { fetcher: options.fetcher } : {}),
      });
    },
  };
  return definition;
}
