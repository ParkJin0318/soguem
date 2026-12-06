import { createToolServer, tool, toolText, type AppToolServer } from "../../../drivers/index.ts";
import { z } from "zod";
import type { JSONValue } from "../../../shared/session/json-value.ts";
import type { TaskEntry } from "../../../shared/session/task-entry.ts";
import {
  TURN_APP_ACTIONS, TURN_LIMITS, TURN_MCP_SERVER, UPDATE_PLAN_DESCRIPTION, UPDATE_PLAN_TOOL, WRAP_UP_DELIVERABLE, WRAP_UP_DESCRIPTION, WRAP_UP_TOOL,
  applyPlanUpdate, completePlan, wrapUpContent,
} from "../../../shared/session/turn-box.ts";

export function turnMcpServer(seed: readonly TaskEntry[]): AppToolServer {
  const tasks: TaskEntry[] = seed.filter((task) => task.id.startsWith("plan-")).map((task) => ({ ...task }));
  return createToolServer({
    name: TURN_MCP_SERVER,
    version: "1.0.0",
    tools: [
      tool(UPDATE_PLAN_TOOL, UPDATE_PLAN_DESCRIPTION, {
        scope: z.enum(["first_task", "continuation", "new_task"]).optional()
          .describe('Required with items: "first_task", "continuation" or "new_task" (see the tool description). Omit on advance / done / start updates.'),
        items: z.array(z.object({
          content: z.string().describe("The step, as a short imperative phrase (≤7 words)."),
          status: z.enum(["pending", "in_progress", "completed"]),
        })).optional().describe(`The whole plan, in order (1–${TURN_LIMITS.steps} steps); replaces the previous list. Use on the first call and whenever the plan changes.`),
        advance: z.boolean().optional().describe("true: the in_progress step is done and the next pending step starts (the cheap, usual update)."),
        done: z.array(z.number().int()).optional().describe("1-based numbers of steps just completed (out-of-order updates)."),
        start: z.number().int().optional().describe("1-based number of the step now in progress (with done, for out-of-order updates)."),
      }, async (args) => {
        if (args.items !== undefined && args.scope === undefined) {
          return toolText('items also needs "scope": "first_task", "continuation" or "new_task" — what this request is to the session. Send the same items again with it.', true);
        }
        const result = applyPlanUpdate(tasks, args as unknown as JSONValue);
        return result.ok ? toolText(result.summary) : toolText(result.error, true);
      }, { alwaysLoad: true }),
      tool(WRAP_UP_TOOL, WRAP_UP_DESCRIPTION, {
        recap: z.string().describe(`Two or three short sentences to the user (≤${TURN_LIMITS.recap} chars): what is now true or changed, then where it stands.`),
        ask: z.string().optional().describe(`The one question (≤${TURN_LIMITS.ask} chars) when the next move is the user's call — a choice, a go-ahead, an approval — naming your pick (actions[0]) and why. Omit it, and actions, when nothing waits on the user.`),
        blocked: z.boolean().optional().describe("true when your work stops here until the user answers; omit when the answer can wait."),
        actions: z.array(z.object({
          action: z.enum(TURN_APP_ACTIONS).optional().describe("An app action: commit (commit the working tree). Omit for a reply."),
          label: z.string().optional().describe(`For a reply: the button text, 1–3 words / ${TURN_LIMITS.label} characters — "Yes, fix 1", "Not now". Ignored for an app action.`),
          message: z.string().optional().describe(`For a reply: what the click sends, up to ${TURN_LIMITS.message} characters of plain text. Omit when the label is the whole message.`),
        })).optional().describe(`1–${TURN_LIMITS.actions} buttons, recommendation first. They are answers to your ask: the first accepts your recommendation, and another is there only when it is a realistic alternative.`),
      }, async (args) => {
        const box = wrapUpContent(args as unknown as JSONValue);
        if (box === undefined) return toolText("recap is required: what is now true or changed and where it stands, said to the user in two or three sentences.", true);
        completePlan(tasks);
        return toolText(box.ask !== undefined
          ? `Box shown with your question and buttons. Write your closing message now, as the last thing you say this turn; do not repeat the question. ${WRAP_UP_DELIVERABLE}`
          : `Recap shown. Write your closing message now, as the last thing you say this turn, with only the detail the recap does not carry. ${WRAP_UP_DELIVERABLE}`);
      }, { alwaysLoad: true }),
    ],
  });
}
