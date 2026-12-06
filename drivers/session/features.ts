import { closeSync, openSync, readSync, statSync } from "node:fs";
import type { ConversationItem, ConversationModel } from "../../shared/session/conversation-model.ts";
import { conversationHandoff, type ConversationHandoff } from "../../shared/session/handoff.ts";
import type { ForkPoint, SessionAbilities, SessionOpen, TaskOutput } from "../connection/connection.ts";
import { AgentError } from "../connection/errors.ts";
import { t } from "../../shared/i18n.ts";

export type Fidelity = "native" | "emulated" | "unavailable";

export const SESSION_FEATURES = [
  "branch", "steering", "denyFeedback", "sideQuestion", "stopTask", "taskOutput", "fileRewind", "reload", "inspect", "mcp", "background", "rename",
] as const;
export type SessionFeature = (typeof SESSION_FEATURES)[number];

const FEATURE_ABILITY: Record<SessionFeature, keyof SessionAbilities> = {
  branch: "fork", steering: "steering", denyFeedback: "denyFeedback", sideQuestion: "sideQuestion", stopTask: "stopTask", taskOutput: "taskOutput",
  fileRewind: "fileRewind", reload: "reload", inspect: "inspect", mcp: "mcpControl", background: "background", rename: "rename",
};

export const FEATURE_EMULATIONS: Record<SessionFeature, { how: string; needs?: "runner" | "host" | "cli" } | undefined> = {
  branch: { how: "앞 대화를 글로 묶어 새 세션에 건넨다(`shared/session/handoff.ts`)" },
  steering: { how: "두 번째 프롬프트로 보낸다 — 도는 턴에 합쳐지거나 다음 턴이 된다" },
  denyFeedback: { how: "거부한 뒤 그 말을 도는 턴에 바로 보낸다" },
  sideQuestion: { how: "지금까지의 대화를 글로 실은 도구 없는 사람 없는 런에 묻는다", needs: "runner" },
  stopTask: { how: "에이전트에게 제 도구로 멈추라고 시킨다" },
  taskOutput: { how: "에이전트가 알린 출력 파일의 끝, 없으면 그 작업을 띄운 호출의 결과를 읽는다" },
  fileRewind: { how: "앱이 사람 턴마다 찍은 git 지점으로 되돌린다", needs: "host" },
  reload: { how: "같은 대화를 이어 받아 세션을 다시 띄운다", needs: "host" },
  inspect: undefined,
  mcp: { how: "그 에이전트의 CLI 로 목록을 읽고 켜고 끈다(다음 세션부터 든다). 세션에 실은 앱 서버는 관문이 그 호출을 막아 끈다", needs: "cli" },
  background: undefined,
  rename: { how: "제목은 앱의 탭 행이 쥔다 — 그 에이전트의 지난 세션 목록에는 에이전트가 지은 제목이 남는다", needs: "host" },
};

export interface FidelityContext {
  running: boolean;
  abilities: SessionAbilities;
  runner: boolean;
  cli: boolean;
}

export function featureFidelity(feature: SessionFeature, context: FidelityContext): Fidelity {
  if (context.running && context.abilities[FEATURE_ABILITY[feature]]) return "native";
  const emulation = FEATURE_EMULATIONS[feature];
  if (emulation === undefined) return "unavailable";
  if (emulation.needs === "runner" && !context.runner) return "unavailable";
  if (emulation.needs === "cli" && !context.cli) return "unavailable";
  return "emulated";
}

export type BranchPlan =
  | { kind: "empty" }
  | { kind: "native"; point?: ForkPoint }
  | { kind: "handoff"; handoff: ConversationHandoff };

export interface BranchCarry {
  items: ConversationItem[];
  span: "earlier" | "all" | "part";
}

export type Branch =
  | { kind: "empty" }
  | { kind: "native"; open: SessionOpen; carried: BranchCarry }
  | { kind: "handoff"; handoff: ConversationHandoff; carried: BranchCarry };

function mainItems(items: readonly ConversationItem[]): ConversationItem[] {
  return items.filter((item) => item.parentToolUseID === undefined);
}

export function humanTurnPoint(model: Pick<ConversationModel, "items">, itemID: string): ForkPoint | undefined {
  const items = mainItems(model.items);
  const index = items.findIndex((item) => item.id === itemID);
  const target = index === -1 ? undefined : items[index];
  if (target === undefined || target.content.kind !== "user" || target.carried === true) return undefined;
  if (target.messageID !== undefined) return { cursor: target.messageID };
  return { turn: items.slice(0, index).filter(ownUserTurn).length };
}

function ownUserTurn(item: ConversationItem): boolean {
  return item.content.kind === "user" && item.carried !== true;
}

export function branchPlan(model: Pick<ConversationModel, "items">, native: boolean, beforeItemID?: string): BranchPlan {
  const items = mainItems(model.items);
  let prior = items;
  let target: ConversationItem | undefined;
  if (beforeItemID !== undefined) {
    const index = items.findIndex((item) => item.id === beforeItemID);
    target = index === -1 ? undefined : items[index];
    if (target === undefined || target.content.kind !== "user") throw new AgentError("not-found", t("Couldn't find the point to fork from."));
    prior = items.slice(0, index);
  }
  if (!prior.some((item) => item.content.kind === "user")) return { kind: "empty" };
  if (native && prior.some(ownUserTurn)) {
    if (target === undefined) return { kind: "native" };
    if (target.messageID !== undefined) return { kind: "native", point: { cursor: target.messageID } };
    return { kind: "native", point: { turn: prior.filter(ownUserTurn).length } };
  }
  const handoff = conversationHandoff(prior);
  return handoff === undefined ? { kind: "empty" } : { kind: "handoff", handoff };
}

export function branchCarry(model: Pick<ConversationModel, "items">, plan: BranchPlan, beforeItemID?: string): BranchCarry {
  if (plan.kind === "empty") return { items: [], span: "earlier" };
  if (plan.kind === "native") return { items: model.items.filter((item) => item.carried === true), span: "earlier" };
  const cut = beforeItemID === undefined ? -1 : model.items.findIndex((item) => item.id === beforeItemID);
  const items = cut === -1 ? [...model.items] : model.items.slice(0, cut);
  const own = mainItems(items).some(ownUserTurn);
  if (cut === -1) return { items, span: own ? "all" : "earlier" };
  const whole = !own && !model.items.slice(cut).some((item) => item.carried === true);
  return { items, span: whole ? "earlier" : "part" };
}

export const TASK_OUTPUT_TAIL = 32 * 1024;

export function outputTail(text: string, cut = false): TaskOutput {
  return text.length > TASK_OUTPUT_TAIL ? { text: text.slice(-TASK_OUTPUT_TAIL), truncated: true } : { text, truncated: cut };
}

export function outputFileTail(path: string): TaskOutput | undefined {
  try {
    const size = statSync(path).size;
    const start = Math.max(0, size - TASK_OUTPUT_TAIL);
    const descriptor = openSync(path, "r");
    try {
      const buffer = Buffer.alloc(size - start);
      readSync(descriptor, buffer, 0, buffer.length, start);
      return { text: buffer.toString("utf8"), truncated: start > 0 };
    } finally {
      closeSync(descriptor);
    }
  } catch {
    return undefined;
  }
}

export function isAppTrackedTask(taskID: string): boolean {
  return taskID.startsWith("tool:");
}
