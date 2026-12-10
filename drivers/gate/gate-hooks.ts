import { SESSION_MODE, type AgentKind } from "../../shared/session/agent-protocol.ts";
import { t } from "../../shared/i18n.ts";
import type { AgentGateDialect } from "../agents/agent.ts";
import { agyGate } from "../agy/agent.ts";
import { claudeGate } from "../claude/agent.ts";
import { localGate } from "../local/agent.ts";
import { BROWSER_GATE_TOOL, type GateCall, type GateDecision, type GateEntry } from "./gate-call.ts";

export { BROWSER_GATE_TOOL, type GateCall, type GateDecision, type GateEntry } from "./gate-call.ts";

const DIALECTS: Record<AgentKind, AgentGateDialect> = { claude: claudeGate, agy: agyGate, local: localGate };

export function gateDialect(agent: AgentKind): AgentGateDialect {
  return DIALECTS[agent];
}

export function gateToolName(agent: AgentKind, name: string): string {
  return gateDialect(agent).toolName(name);
}

export function gateCallFromHook(agent: AgentKind, payload: unknown): GateCall | undefined {
  return gateDialect(agent).call(payload);
}

export function hookOutput(agent: AgentKind, decision: GateDecision | undefined): unknown {
  return gateDialect(agent).output(decision);
}

export class GateHooks {
  static readonly shared = new GateHooks();

  private readonly entries = new Map<string, GateEntry>();

  register(key: string, entry: GateEntry): () => void {
    this.entries.set(key, entry);
    return () => {
      if (this.entries.get(key) === entry) this.entries.delete(key);
    };
  }

  judge(key: string, call: GateCall): GateDecision | undefined {
    const entry = this.entries.get(key);
    if (entry === undefined) return { kind: "ask", reason: t("Couldn't find this session's gate, so asking.") };
    let decision: GateDecision | undefined;
    try {
      const mode = call.mode ?? entry.mode?.();
      const filled: GateCall = mode === undefined || call.mode !== undefined ? call : { ...call, mode };
      decision = filled.toolName === BROWSER_GATE_TOOL && filled.mode !== SESSION_MODE.bypass
        ? { kind: "ask", reason: t("Browser tools can post text outside, so asking.") }
        : filled.toolName === BROWSER_GATE_TOOL ? undefined : entry.judge(filled);
    } catch {
      decision = { kind: "ask", reason: t("The gate couldn't judge this call, so asking.") };
    }
    if (decision === undefined) entry.passed?.(call);
    else if (decision.kind === "ask") entry.asked?.(call, decision.reason);
    return decision;
  }

  answer(key: string, agent: AgentKind, payload: unknown): unknown {
    const dialect = gateDialect(agent);
    if (!this.entries.has(key)) return dialect.output({ kind: "ask", reason: t("Couldn't find this session's gate, so asking.") });
    const call = dialect.call(payload);
    if (call === undefined) return dialect.output({ kind: "ask", reason: t("Couldn't read the tool call, so asking.") });
    return dialect.output(this.judge(key, call));
  }
}
