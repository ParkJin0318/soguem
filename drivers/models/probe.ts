import { askBare, type BareInput } from "../session/bare.ts";
import type { AgentOptions } from "../connection/connection.ts";
import { t } from "../../shared/i18n.ts";

export type { AgentOptions } from "../connection/connection.ts";
export type ProbeInput = BareInput;

export function probeAgentOptions(input: ProbeInput): Promise<AgentOptions> {
  return askBare(input, (connection) => connection.options(), { ms: 30_000, message: t("The agent didn't report its settings.") });
}
