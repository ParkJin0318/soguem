import type { PlanUsage } from "../../shared/session/plan-usage.ts";
import { askBare, type BareInput } from "../session/bare.ts";
import { AgentUnsupported } from "../connection/errors.ts";
import { t } from "../../shared/i18n.ts";

export function probePlanUsage(input: BareInput): Promise<PlanUsage> {
  return askBare(input, (connection) => {
    const read = connection.planUsage;
    if (read === undefined) throw new AgentUnsupported(t("This agent doesn't report plan limits."));
    return read.call(connection);
  }, { ms: 25_000, message: t("Checking plan limits timed out.") });
}
