import { createToolServer, tool, toolText, type AppTool, type AppToolServer } from "../../../drivers/index.ts";
import { z } from "zod";
import type { SessionExtension, SessionExtensionContext } from "../../core/session/extensions.ts";
import {
  DISMISS_TASK_DESCRIPTION, DISMISS_TASK_TOOL, LIST_SESSIONS_DESCRIPTION, LIST_SESSIONS_TOOL, READ_SESSION_DESCRIPTION, READ_SESSION_TOOL,
  SEND_MESSAGE_DESCRIPTION, SEND_MESSAGE_TOOL, SESSION_ALLOWED_TOOLS, SESSION_MCP_SERVER, SPAWN_TASK_DESCRIPTION, SPAWN_TASK_SYSTEM_PROMPT, SPAWN_TASK_TOOL,
} from "../../../shared/session/spawn-task.ts";
import { AGENT_KINDS } from "../../../shared/session/agent-protocol.ts";
import {
  CONSULT_DESCRIPTION, CONSULT_TIMEOUT, CONSULT_TOOL, DELEGATE_DESCRIPTION, DELEGATE_SYSTEM_PROMPT, DELEGATE_TOOL, STOP_WORKER_DESCRIPTION, STOP_WORKER_TOOL,
  WORKER_ISOLATIONS, WORKER_SYSTEM_PROMPT, type ConsultQuestion, type DelegatedTask,
} from "../../../shared/session/delegate.ts";

export interface PeerSessions {
  list(selfID: string | undefined, limit: number): string[];
  read(sessionID: string, last: number): string | undefined;
  send(fromID: string | undefined, toID: string, message: string): { ok: boolean; text: string };
}

export interface WorkerTools {
  delegate(selfID: string | undefined, task: DelegatedTask): Promise<{ ok: boolean; text: string }>;
  stop(selfID: string | undefined, workerID: string): { ok: boolean; text: string };
  consult(selfID: string | undefined, question: ConsultQuestion, timeoutSeconds: number | undefined): Promise<{ ok: boolean; text: string }>;
  modelHint(): string;
  retain?(ids: ReadonlySet<string>): void;
}

export interface SpawnedTaskRecord {
  taskID: string;
  title: string;
  prompt: string;
  cwd?: string;
  worktreeOf?: string;
  status: "offered" | "started" | "dismissed";
}

export class SpawnedTasks {
  private readonly tasks = new Map<string, SpawnedTaskRecord>();
  packDirectory: string | undefined;

  constructor(private readonly peers: PeerSessions, private readonly workers?: WorkerTools) {}

  get(taskID: string): SpawnedTaskRecord | undefined {
    return this.tasks.get(taskID);
  }

  claim(taskID: string): boolean {
    const task = this.tasks.get(taskID);
    if (task === undefined) return true;
    if (task.status !== "offered") return false;
    task.status = "started";
    return true;
  }

  release(taskID: string): void {
    const task = this.tasks.get(taskID);
    if (task?.status === "started") task.status = "offered";
  }

  extension(): SessionExtension {
    return {
      name: "sessions.spawnTasks",
      contribute: (context) => ({
        mcpServers: { [SESSION_MCP_SERVER]: this.server(context) },
        ...(this.packDirectory !== undefined ? { pluginDirs: [this.packDirectory] } : {}),
        autoAllow: SESSION_ALLOWED_TOOLS,
        systemPrompt: [
          SPAWN_TASK_SYSTEM_PROMPT,
          ...(this.workers === undefined ? [] : [context.workerOf === undefined ? DELEGATE_SYSTEM_PROMPT : WORKER_SYSTEM_PROMPT]),
        ].join("\n\n"),
      }),
      retain: (ids) => this.workers?.retain?.(ids),
    };
  }

  private workerTools(context: SessionExtensionContext): AppTool[] {
    const workers = this.workers;
    if (workers === undefined) return [];
    const selfID = context.sessionID;
    const hint = workers.modelHint();
    const model = (subject: string): string => `Model for ${subject}, as that agent names it. Omit for the model last chosen for that agent.${hint === "" ? "" : ` ${hint}`}`;
    const agent = z.enum(AGENT_KINDS).optional();
    const consult = tool(CONSULT_TOOL, CONSULT_DESCRIPTION, {
      prompt: z.string().describe("The whole question, self-contained: paste the text, diff or facts the other agent needs."),
      agent: agent.describe("Which agent to ask. Omit for the same agent as this session, or the agent that offers the model you name."),
      model: z.string().optional().describe(model("the answer")),
      timeout_seconds: z.number().int().min(CONSULT_TIMEOUT.min).max(CONSULT_TIMEOUT.max).optional().describe(`How long to wait for the answer (default ${CONSULT_TIMEOUT.default}).`),
    }, async (args) => {
      const result = await workers.consult(selfID, {
        prompt: args.prompt.trim(), ...(args.agent !== undefined ? { agent: args.agent } : {}), ...(args.model !== undefined && args.model.trim() !== "" ? { model: args.model.trim() } : {}),
      }, args.timeout_seconds);
      return toolText(result.text, !result.ok);
    }, { longRunning: true });
    if (context.workerOf !== undefined) return [consult];
    return [
      tool(DELEGATE_TOOL, DELEGATE_DESCRIPTION, {
        title: z.string().describe("Under 60 characters; names the worker session."),
        prompt: z.string().describe("The standalone task for the worker: file paths, what to do, what done looks like, what to report back."),
        agent: agent.describe("Which agent runs the worker. Omit for the same agent as this session, or the agent that offers the model you name."),
        model: z.string().optional().describe(model("the worker")),
        isolation: z.enum(WORKER_ISOLATIONS).optional().describe('"shared" (default) runs in this session\'s folder; "worktree" runs in a new git worktree of this repository.'),
      }, async (args) => {
        const title = args.title.trim();
        const prompt = args.prompt.trim();
        if (title === "" || prompt === "") return toolText("title and prompt must not be empty.", true);
        const result = await workers.delegate(selfID, {
          title, prompt,
          ...(args.agent !== undefined ? { agent: args.agent } : {}),
          ...(args.model !== undefined && args.model.trim() !== "" ? { model: args.model.trim() } : {}),
          ...(args.isolation !== undefined ? { isolation: args.isolation } : {}),
        });
        return toolText(result.text, !result.ok);
      }),
      tool(STOP_WORKER_TOOL, STOP_WORKER_DESCRIPTION, {
        session_id: z.string().describe("The worker's session_id, from delegate or list_sessions."),
      }, async (args) => {
        const result = workers.stop(selfID, args.session_id);
        return toolText(result.text, !result.ok);
      }),
      consult,
    ];
  }

  private server(context: SessionExtensionContext): AppToolServer {
    const peers = this.peers;
    const selfID = context.sessionID;
    return createToolServer({
      name: SESSION_MCP_SERVER,
      version: "1.0.0",
      tools: [
        tool(SPAWN_TASK_TOOL, SPAWN_TASK_DESCRIPTION, {
          title: z.string().describe("Under 60 characters; names the task."),
          prompt: z.string().describe("The standalone prompt for the new session: file paths, what is wrong, what done looks like."),
          tldr: z.string().optional().describe("One sentence for the chip: why this matters."),
        }, async (args) => {
          const taskID = `task_${crypto.randomUUID().replaceAll("-", "").slice(0, 8)}`;
          this.tasks.set(taskID, {
            taskID, title: args.title.trim(), prompt: args.prompt.trim(), status: "offered",
            ...(context.cwd !== undefined ? { cwd: context.cwd } : {}), ...(context.worktreeOf !== undefined ? { worktreeOf: context.worktreeOf } : {}),
          });
          return toolText(`Chip shown to the user (task_id: ${taskID}). Continue your current work; the user decides whether to start it.`);
        }, { alwaysLoad: true }),
        tool(DISMISS_TASK_TOOL, DISMISS_TASK_DESCRIPTION, {
          task_id: z.string().describe("The task_id returned by the spawn_task call that created the chip."),
          reason: z.string().optional().describe('Optional one-line reason the suggestion is no longer needed, e.g. "fixed in this session".'),
        }, async (args) => {
          const task = this.tasks.get(args.task_id);
          if (task === undefined) return toolText(`No chip with task_id ${args.task_id}. Nothing to withdraw.`, true);
          if (task.status === "started") return toolText("The user already started this task in its own session; it cannot be withdrawn.");
          task.status = "dismissed";
          return toolText("Chip withdrawn.");
        }, { alwaysLoad: true }),
        tool(LIST_SESSIONS_TOOL, LIST_SESSIONS_DESCRIPTION, {
          limit: z.number().int().min(1).max(50).optional().describe("How many to list (default 20)."),
        }, async (args) => {
          const rows = peers.list(selfID, args.limit ?? 20);
          return toolText(rows.length === 0 ? "No other sessions are open in this app." : rows.join("\n"));
        }),
        tool(READ_SESSION_TOOL, READ_SESSION_DESCRIPTION, {
          session_id: z.string().describe("The id from list_sessions."),
          last: z.number().int().min(1).max(100).optional().describe("How many recent messages to read (default 20)."),
        }, async (args) => {
          const transcript = peers.read(args.session_id, args.last ?? 20);
          return transcript === undefined ? toolText(`No session with id ${args.session_id}. Call list_sessions.`, true) : toolText(transcript);
        }),
        tool(SEND_MESSAGE_TOOL, SEND_MESSAGE_DESCRIPTION, {
          session_id: z.string().describe("The id from list_sessions."),
          message: z.string().describe("Plain text for the other session."),
        }, async (args) => {
          const result = peers.send(selfID, args.session_id, args.message);
          return toolText(result.text, !result.ok);
        }),
        ...this.workerTools(context),
      ],
    });
  }
}
