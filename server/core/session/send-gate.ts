import { SESSION_MODE } from "../../../shared/session/agent-protocol.ts";
import { ExternalSendGuard } from "../engine/bridge/external-send-guard.ts";
import type { SessionGate } from "./extensions.ts";

const UNGUARDED_MODE = SESSION_MODE.bypass;

export function sendGate(): SessionGate {
  return {
    decide(call) {
      if (call.mode === UNGUARDED_MODE) return undefined;
      const command = typeof call.input.command === "string" ? call.input.command : undefined;
      const action = typeof call.input.action === "string" ? call.input.action : undefined;
      const decision = ExternalSendGuard.default.decision(call.toolName, command, action);
      return decision.kind === "ask" ? { kind: "ask", reason: decision.reason } : undefined;
    },
  };
}
