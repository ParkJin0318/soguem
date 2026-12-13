import { homedir } from "node:os";
import { createAgents, SessionClaims, type AgentSessionSpec, type SessionOpen } from "@parkjin/agent-drivers";
import { isAgentKind } from "../../shared/session/agent-protocol.ts";
import type { ConversationItem } from "../../shared/session/conversation-model.ts";
import { LiveSessionController } from "../core/session/live-session-controller.ts";

const args = process.argv.slice(2);
const [agentArg, cwd] = args;
if (!isAgentKind(agentArg) || cwd === undefined) {
  console.error("사용법: agent-replay-check.ts <claude|agy> <cwd> [--limit N] [세션 id…]");
  process.exit(2);
}
const limitAt = args.indexOf("--limit");
const limit = limitAt === -1 ? 5 : Number(args[limitAt + 1] ?? 5);
const given = args.slice(2).filter((arg, index, all) => arg !== "--limit" && all[index - 1] !== "--limit");
const home = process.env.HOME ?? homedir();
const env = Object.fromEntries(Object.entries(process.env).filter(([key, value]) => value !== undefined && !key.startsWith("CLAUDE") && !key.startsWith("SOGUEM_"))) as Record<string, string>;
const executable = Bun.which(agentArg) ?? agentArg;
const definition = createAgents({ agy: { workspace: `${cwd}/.agy-app` } }).get(agentArg);
const store = definition.sessions({ home });
const ids = given.length > 0 ? given : store.list(cwd, limit).map((entry) => entry.sessionID);

function shown(items: readonly ConversationItem[]): unknown[] {
  return items.flatMap((item): unknown[] => {
    const content = item.content;
    const parent = item.parentToolUseID;
    if (content.kind === "notice" || content.kind === "card") return [];
    if (content.kind === "tool") {
      const call = content.call;
      return [{
        kind: "tool", parent, id: call.toolUseID, name: call.name, toolKind: call.kind, title: call.title, state: call.state, input: call.input,
        result: call.result, diffs: call.diffs, locations: call.locations, subagent: call.subagent, facts: call.facts,
      }];
    }
    return [{ kind: content.kind, parent, text: content.text }];
  });
}

function controllerFor(spec: AgentSessionSpec, open: SessionOpen): LiveSessionController {
  return new LiveSessionController({ id: `replay-check-${Math.random().toString(36).slice(2)}`, claims: new SessionClaims(() => false), start: { agent: definition, spec, open } });
}

async function relayed(sessionID: string, spec: AgentSessionSpec): Promise<ConversationItem[]> {
  const controller = controllerFor(spec, { kind: "resume", sessionID, replay: true });
  controller.start();
  try {
    const deadline = Date.now() + 120_000;
    let seen = -1;
    let quietSince = Date.now();
    for (;;) {
      const snapshot = controller.snapshot;
      if (snapshot.status.exitCode !== undefined) throw new Error("에이전트가 끝났습니다 — 다시 흘려 받지 못했습니다.");
      const settled = snapshot.replaying !== true && snapshot.status.sessionID !== undefined && snapshot.status.isStarting !== true;
      const size = JSON.stringify(shown(snapshot.items)).length;
      if (size !== seen) {
        seen = size;
        quietSince = Date.now();
      }
      if (settled && Date.now() - quietSince > 2_500) return [...snapshot.items];
      if (Date.now() > deadline) throw new Error("다시 흘려 받는 데 너무 오래 걸립니다.");
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  } finally {
    await controller.close();
  }
}

function firstDifference(lhs: unknown[], rhs: unknown[]): string | undefined {
  if (lhs.length !== rhs.length) return `항목 수 — 저장소 ${lhs.length}, 다시 흘려 받은 것 ${rhs.length}`;
  for (let index = 0; index < lhs.length; index += 1) {
    const left = JSON.stringify(lhs[index]);
    const right = JSON.stringify(rhs[index]);
    if (left === right) continue;
    const a = lhs[index] as Record<string, unknown>;
    const b = rhs[index] as Record<string, unknown>;
    const keys = [...new Set([...Object.keys(a), ...Object.keys(b)])].filter((key) => JSON.stringify(a[key]) !== JSON.stringify(b[key]));
    return `#${index} ${String(a.kind)}${a.name !== undefined ? `(${String(a.name)})` : ""} — 다른 칸: ${keys.join(", ")}`;
  }
  return undefined;
}

let same = 0;
let unread = 0;
const different: string[] = [];
for (const sessionID of ids) {
  const spec: AgentSessionSpec = { agent: agentArg, cwd, env, executable, packs: [], mcpServers: [], additionalDirectories: [], bare: true };
  const recorded = store.read(sessionID, cwd);
  if (recorded === undefined) {
    unread += 1;
    console.log(`${sessionID.slice(0, 8)}  저장소가 읽지 못했습니다(앱은 이 세션을 맨몸으로 띄워 읽습니다)`);
    continue;
  }
  const offline = controllerFor(spec, { kind: "resume", sessionID, replay: true });
  offline.replayRecorded(recorded);
  try {
    const difference = firstDifference(shown(offline.snapshot.items), shown(await relayed(sessionID, spec)));
    if (difference === undefined) {
      same += 1;
      console.log(`${sessionID.slice(0, 8)}  같음 (${shown(offline.snapshot.items).length}개 항목)`);
    } else {
      different.push(sessionID);
      console.log(`${sessionID.slice(0, 8)}  다름 — ${difference}`);
    }
  } catch (error) {
    different.push(sessionID);
    console.log(`${sessionID.slice(0, 8)}  견주지 못함 — ${error instanceof Error ? error.message : String(error)}`);
  }
}
console.log(`\n같음 ${same} · 다름 ${different.length} · 저장소가 읽지 못함 ${unread} (전체 ${ids.length})`);
process.exit(different.length === 0 ? 0 : 1);
