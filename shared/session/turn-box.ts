import { jarr, jbool, jget, jint, jstr, type JSONValue } from "./json-value.ts";
import { taskStatus, type TaskEntry } from "./task-entry.ts";

export const TURN_MCP_SERVER = "turn";
export const UPDATE_PLAN_TOOL = "update_plan";
export const WRAP_UP_TOOL = "wrap_up";
export const UPDATE_PLAN_FULL_NAME = `mcp__${TURN_MCP_SERVER}__${UPDATE_PLAN_TOOL}`;
export const WRAP_UP_FULL_NAME = `mcp__${TURN_MCP_SERVER}__${WRAP_UP_TOOL}`;

export const TURN_LIMITS = { steps: 12, recap: 300, ask: 180, actions: 2, label: 24, message: 300 } as const;

export const TURN_APP_ACTIONS = ["commit"] as const;
export type TurnAppAction = (typeof TURN_APP_ACTIONS)[number];

export const UPDATE_PLAN_DESCRIPTION = [
  "Keep the task list the app shows under your latest message while you work: the user follows your progress by it and will never ask for it, so it is part of the task. Every request that edits files or runs more than one command gets one (implement-and-test, investigate-then-fix, anything the user listed); only a single-command answer or pure conversation does not.",
  "",
  "Never spend a message on this tool alone: send it IN THE SAME MESSAGE as another tool call (in parallel), so it costs no extra round trip.",
  "- First call: with the VERY FIRST tool call of the turn, even one that only reads or lists files: {\"items\": [...]}, the whole plan in order, short imperative phrases in the language the user writes in (at most ~7 words, no numbering), the step you are starting \"in_progress\", the rest \"pending\". If you must look around first, make \"Look at how X is set up\" step one and refine the list once you know.",
  "- Next step: {\"advance\": true} alongside the call that begins it (completes the in_progress step, starts the next pending one); after the last step, advance alongside wrap_up.",
  "- Out of order: {\"done\": [2], \"start\": 4} (1-based).",
  "- Plan changed, including right after the user interrupts or sends a new instruction mid-task: {\"items\": [...]} again, the new whole list, so the pinned list never shows an abandoned plan.",
  "- Every {\"items\"} call says in \"scope\" what this request is to the session: \"first_task\" (nothing finished here yet); after that, \"new_task\" (unrelated work: it builds on nothing done, found or decided here) or \"continuation\" (everything else; when unsure, this one).",
  "Keep exactly one step in_progress while working and none when everything is done. Do not also write the plan as a numbered list in your message: the pinned list is the plan.",
].join("\n");

export const WRAP_UP_DELIVERABLE =
  "What the user asked to read (a draft, an answer, a list) is not detail: if your messages do not show it yet, write it out in full, whatever its length — text that is only inside a command, a file you wrote or a tool's input stays folded away and the user never reads it.";

export const WRAP_UP_DESCRIPTION = [
  "Fill the \"next step\" box the app shows at the end of your turn: a two-or-three-sentence recap and, when this turn leaves the user a decision to make or a step to take, one question and buttons that answer it; a turn with nothing pending ends with the recap alone, and the app then draws no box. Call it once in EVERY turn in which you kept a task list, changed files, ran commands, or completed multi-step work: when this turn's work is done and before your closing message (it also checks off the task list; no closing update_plan is needed). Skip it for short answers, pure conversation, or a brief read-and-explain turn — a reply that names a follow-up is not brief: propose it and call this.",
  "",
  "Your closing message is ordinary text right after this call, the last thing you say this turn. Box drawn: only detail the recap does not carry — what changed and how to check it, what failed and what you did about it, what you did not run or verify; files, commands, numbers, most important first, about 120 words at most — or, with none, the turn ends on the call. No box: your answer to the user, in full.",
  WRAP_UP_DELIVERABLE,
  "",
  "Fields — recap and ask are said to the user, in the second person; a reply button's label and message are the user's words back to you. Write every field in the language the user writes in:",
  `- recap: what is now true or changed, then where it stands (for example: nothing committed, or not verified in the app). Two or three short sentences, about 40 words / ${TURN_LIMITS.recap} characters, in the project's own words. No recommendation here.`,
  `- ask (with actions, only when the next move is the user's call — a choice of approach, a go-ahead to commit, push, post or send, an approval): that ONE question in one sentence, never two joined by "and", naming your pick (it must be actions[0]) and its one-clause reason ("Start with fix 1, since fix 2 builds on it?"). At most ${TURN_LIMITS.ask} characters.`,
  "Every field is a top-level parameter holding plain prose (actions: a JSON array); none contains markup or another field.",
].join("\n");

export type TurnAction =
  | { kind: "reply"; label: string; message: string }
  | { kind: "app"; action: TurnAppAction };

export interface TurnWrapUp {
  recap: string;
  ask?: string;
  blocked?: boolean;
  actions: TurnAction[];
}

function isStep(value: number | undefined, count: number): value is number {
  return value !== undefined && Number.isInteger(value) && value >= 1 && value <= count;
}

export function applyPlanUpdate(tasks: TaskEntry[], input: JSONValue): { ok: true; summary: string } | { ok: false; error: string } {
  const items = jarr(jget(input, "items"));
  if (items !== undefined) {
    const steps = items.flatMap((item): TaskEntry[] => {
      const content = jstr(jget(item, "content"))?.trim();
      if (content === undefined || content === "") return [];
      return [{ id: "", subject: content, status: taskStatus(jstr(jget(item, "status")) ?? "") ?? "pending" }];
    }).slice(0, TURN_LIMITS.steps).map((step, index) => ({ ...step, id: `plan-${index + 1}` }));
    if (steps.length === 0) return { ok: false, error: "items needs at least one step with content and status." };
    tasks.splice(0, tasks.length, ...steps);
    const working = steps.filter((step) => step.status === "in_progress").length;
    return { ok: true, summary: `Plan shown (${steps.length} steps).${working > 1 ? " Keep only one step in_progress." : ""}` };
  }
  const done = (jarr(jget(input, "done")) ?? []).map((value) => (typeof value === "number" ? value : Number.NaN));
  const start = jint(jget(input, "start"));
  const advance = jbool(jget(input, "advance")) === true || jstr(jget(input, "advance")) === "true";
  if (!advance && done.length === 0 && start === undefined) {
    return { ok: false, error: 'Pass {"items": [...]} (whole plan), {"advance": true}, or {"done": [n], "start": m}.' };
  }
  const count = tasks.length;
  if ([...done, ...(start !== undefined ? [start] : [])].some((value) => !isStep(value, count === 0 ? TURN_LIMITS.steps : count))) {
    return { ok: false, error: "Nothing changed: done and start take whole step numbers counted from 1. Send the update again with numbers that name a step, or the whole list ({\"items\": [...]}) if the plan changed." };
  }
  for (const value of done) if (isStep(value, count)) tasks[value - 1] = { ...tasks[value - 1]!, status: "completed" };
  if (isStep(start, count)) tasks[start - 1] = { ...tasks[start - 1]!, status: "in_progress" };
  if (advance) {
    const current = tasks.findIndex((task) => task.status === "in_progress");
    if (current >= 0) tasks[current] = { ...tasks[current]!, status: "completed" };
    const after = tasks.findIndex((task, index) => index > current && task.status === "pending");
    const next = after >= 0 ? after : tasks.findIndex((task) => task.status === "pending");
    if (next >= 0) tasks[next] = { ...tasks[next]!, status: "in_progress" };
  }
  const working = tasks.flatMap((task, index) => (task.status === "in_progress" ? [index + 1] : []));
  const finished = tasks.filter((task) => task.status === "completed").length;
  const where = working.length === 1 ? `step ${working[0]} of ${count} is in progress`
    : finished === count ? "every step is done" : `no step is in progress (${finished} of ${count} done)`;
  return { ok: true, summary: `Plan updated: ${where}.` };
}

export function completePlan(tasks: TaskEntry[]): void {
  for (let index = 0; index < tasks.length; index += 1) {
    if (tasks[index]!.id.startsWith("plan-")) tasks[index] = { ...tasks[index]!, status: "completed" };
  }
}

function clip(text: string | undefined, limit: number): string | undefined {
  const trimmed = text?.replace(/\s+/g, " ").trim();
  if (trimmed === undefined || trimmed === "") return undefined;
  const characters = [...trimmed];
  return characters.length <= limit ? trimmed : `${characters.slice(0, limit - 1).join("")}…`;
}

export function wrapUpContent(input: JSONValue): TurnWrapUp | undefined {
  const recap = clip(jstr(jget(input, "recap")), TURN_LIMITS.recap);
  if (recap === undefined) return undefined;
  const ask = clip(jstr(jget(input, "ask")), TURN_LIMITS.ask);
  const actions = (jarr(jget(input, "actions")) ?? []).flatMap((entry): TurnAction[] => {
    const action = jstr(jget(entry, "action"));
    if (action !== undefined) return (TURN_APP_ACTIONS as readonly string[]).includes(action) ? [{ kind: "app", action: action as TurnAppAction }] : [];
    const label = clip(jstr(jget(entry, "label")), TURN_LIMITS.label);
    if (label === undefined) return [];
    return [{ kind: "reply", label, message: clip(jstr(jget(entry, "message")), TURN_LIMITS.message) ?? label }];
  }).slice(0, TURN_LIMITS.actions);
  return {
    recap,
    ...(ask !== undefined ? { ask } : {}),
    ...(jbool(jget(input, "blocked")) === true ? { blocked: true } : {}),
    actions: ask === undefined ? [] : actions,
  };
}

export const TURN_SYSTEM_PROMPT = [
  "This app shows a pinned task list and an end-of-turn \"next step\" box for this session.",
  `Keep the task list with ${UPDATE_PLAN_FULL_NAME} (instead of TodoWrite) and close every turn that changed files, ran commands or did multi-step work with ${WRAP_UP_FULL_NAME} before your closing message.`,
].join(" ");
