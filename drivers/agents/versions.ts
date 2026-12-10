import type { AgentKind } from "../../shared/session/agent-protocol.ts";
import type { InspectSection } from "../connection/connection.ts";
import agyWire from "../coverage/agy-wire.json";
import claudeWire from "../coverage/claude-wire.json";
import { LOCAL_TESTED_BUILD } from "../local/endpoint.ts";
import { t } from "../../shared/i18n.ts";

export const TESTED_VERSIONS: Record<AgentKind, string> = { claude: claudeWire.source.cli, agy: agyWire.source.cli, local: LOCAL_TESTED_BUILD };

export type VersionDrift = "same" | "newer" | "older" | "unknown";

export interface AgentVersionStatus {
  running?: string;
  tested: string;
  drift: VersionDrift;
}

function parts(version: string): number[] | undefined {
  const match = /(\d+)\.(\d+)\.(\d+)/.exec(version);
  return match === null ? undefined : [Number(match[1]), Number(match[2]), Number(match[3])];
}

export function compareVersions(lhs: string, rhs: string): number | undefined {
  const left = parts(lhs);
  const right = parts(rhs);
  if (left === undefined || right === undefined) return undefined;
  for (let index = 0; index < 3; index += 1) {
    if (left[index] !== right[index]) return left[index]! < right[index]! ? -1 : 1;
  }
  return 0;
}

export function versionStatus(agent: AgentKind, running: string | undefined): AgentVersionStatus {
  const tested = TESTED_VERSIONS[agent];
  const order = running === undefined ? undefined : compareVersions(running, tested);
  const drift: VersionDrift = order === undefined ? "unknown" : order === 0 ? "same" : order > 0 ? "newer" : "older";
  return { tested, drift, ...(running !== undefined ? { running } : {}) };
}

export function versionSection(status: AgentVersionStatus): InspectSection {
  const rows: InspectSection["rows"] = [
    { title: t("Running version"), trailing: status.running ?? t("Unknown") },
    { title: t("Tested version"), trailing: status.tested, detail: t("The version this app's protocol support was verified against") },
  ];
  if (status.drift === "newer") {
    rows.push({
      title: t("Newer than the tested version"),
      detail: t("If the protocol changed, some features may turn off or behave differently. Conversations still work."),
    });
  } else if (status.drift === "older") {
    rows.push({
      title: t("Older than the tested version"),
      detail: t("This version may lack features the app uses. Update the agent."),
    });
  }
  return { title: t("Agent version"), rows };
}
