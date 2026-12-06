import type { AgentDefinition, AgentSessionSpec } from "../agents/agent.ts";
import type { AgentConnection, SessionOpen } from "../connection/connection.ts";
import { AgentSession } from "./agent-session.ts";
import { SessionClaims } from "./session-claims.ts";

export interface BareInput {
  definition: AgentDefinition;
  spec: Pick<AgentSessionSpec, "cwd" | "env" | "executable">;
  connection?: (spec: AgentSessionSpec, open: SessionOpen) => AgentConnection;
  timeoutMs?: number;
}

export function bareSpec(definition: AgentDefinition, spec: BareInput["spec"]): AgentSessionSpec {
  return { ...spec, agent: definition.kind, packs: [], mcpServers: [], additionalDirectories: [], bare: true };
}

let asked = 0;

export async function askBare<Answer>(
  input: BareInput, ask: (connection: AgentConnection) => Promise<Answer>, timeout: { ms: number; message: string },
): Promise<Answer> {
  const { definition } = input;
  const spec = bareSpec(definition, input.spec);
  const connection = input.connection?.(spec, { kind: "new" });
  const session = new AgentSession({
    id: `bare-${definition.kind}-${++asked}`, agent: definition, spec,
    policy: { permission: () => ({ kind: "cancelled" }), elicitation: () => ({ action: "cancel" }) },
    claims: new SessionClaims(() => false),
    ...(connection !== undefined ? { connection } : {}),
  });
  return session.ask(ask, { ms: input.timeoutMs ?? timeout.ms, message: timeout.message });
}
