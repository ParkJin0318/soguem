import { jarr, jget, jnum, jstr, type JSONValue } from "../../shared/session/json-value.ts";
import { planResetLabel, type PlanUsage, type PlanUsageLimit } from "../../shared/session/plan-usage.ts";
import { t } from "../../shared/i18n.ts";

const windows = (): Record<string, { label: string; order: number }> => ({
  "5h": { label: t("5-hour limit"), order: 0 },
  weekly: { label: t({ message: "Weekly", context: "quota" }), order: 1 },
});

export function agyPlanUsage(reply: JSONValue, now = Date.now()): PlanUsage {
  const summary = jget(reply, "response") ?? reply;
  const limits: PlanUsageLimit[] = [];
  for (const group of jarr(jget(summary, "groups")) ?? []) {
    const name = jstr(jget(group, "displayName"));
    const buckets = (jarr(jget(group, "buckets")) ?? []).flatMap((bucket) => {
      const remaining = jnum(jget(bucket, "remainingFraction"));
      if (remaining === undefined) return [];
      const window = jstr(jget(bucket, "window")) ?? "";
      const known = windows()[window];
      const label = known?.label ?? jstr(jget(bucket, "displayName")) ?? window;
      const resetsAt = jstr(jget(bucket, "resetTime"));
      return [{
        order: known?.order ?? 9,
        limit: {
          label: name === undefined ? label : `${label} · ${name}`,
          utilization: Math.round(Math.min(1, Math.max(0, 1 - remaining)) * 1000) / 10,
          ...(resetsAt !== undefined ? { resetsAt: planResetLabel(resetsAt) } : {}),
        } satisfies PlanUsageLimit,
      }];
    });
    limits.push(...buckets.sort((lhs, rhs) => lhs.order - rhs.order).map((entry) => entry.limit));
  }
  return { limits, fetchedAt: now, ...(limits.length === 0 ? { note: t("No limits apply right now.") } : {}) };
}
