import { readFileSync } from "node:fs";
import { join } from "node:path";
import type { AgentDefinition, AgentRoots } from "../../../drivers/index.ts";
import { addToSettingsList, setSettingsValue, settingsValue } from "./settings-files.ts";

function mcpServersInFile(path: string): string[] {
  try {
    const parsed: unknown = JSON.parse(readFileSync(path, "utf8"));
    const servers = typeof parsed === "object" && parsed !== null ? (parsed as { mcpServers?: unknown }).mcpServers : undefined;
    if (typeof servers !== "object" || servers === null || Array.isArray(servers)) return [];
    return Object.keys(servers);
  } catch {
    return [];
  }
}

export function projectMcpServers(cwd: string): string[] {
  const names = new Set<string>([
    ...mcpServersInFile(join(cwd, ".mcp.json")),
    ...mcpServersInFile(join(cwd, ".agents", "mcp_config.json")),
  ]);
  return [...names];
}

export function pendingProjectMcpServers(definition: AgentDefinition, roots: AgentRoots): string[] {
  const servers = projectMcpServers(roots.cwd);
  if (servers.length === 0) return [];
  const decided = new Set<string>();
  for (const file of definition.places.settingsFiles(roots)) {
    if (settingsValue(file.path, "enableAllProjectMcpServers") === true) return [];
    const trusted = settingsValue(file.path, "trustedWorkspaces");
    if (Array.isArray(trusted) && trusted.includes(roots.cwd)) return [];
    for (const key of ["enabledMcpjsonServers", "disabledMcpjsonServers"]) {
      const list = settingsValue(file.path, key);
      if (Array.isArray(list)) for (const name of list) if (typeof name === "string") decided.add(name);
    }
  }
  return servers.filter((name) => !decided.has(name));
}

export function recordMcpApproval(
  definition: AgentDefinition,
  roots: AgentRoots,
  server: string,
  choice: "use" | "useAll" | "reject",
): void {
  const files = definition.places.settingsFiles(roots);
  const target = files.at(-1);
  if (target === undefined) return;
  switch (choice) {
    case "use":
      addToSettingsList(target.path, "enabledMcpjsonServers", [server]);
      break;
    case "useAll":
      setSettingsValue(target.path, "enableAllProjectMcpServers", true);
      break;
    case "reject":
      addToSettingsList(target.path, "disabledMcpjsonServers", [server]);
      break;
  }
}
