import { existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { LEGACY_AGENT_KIND, optionOf } from "../../shared/session/agent-protocol.ts";
import type { JSONValue } from "../../shared/session/json-value.ts";
import { t } from "../../shared/i18n.ts";
import type { AgentSessionSpec } from "../agents/agent.ts";
import type { AgentConnection } from "../connection/connection.ts";
import { connectionErrorText } from "../connection/errors.ts";
import type { Agents } from "../agents/agents.ts";
import { promptAsset, renderPrompt } from "../prompt/prompt-asset.ts";
import { AgentSession } from "../session/agent-session.ts";
import { SessionClaims } from "../session/session-claims.ts";
import { wireSession } from "../session/wiring.ts";
import { McpHttpEndpoints } from "../tools/http-endpoint.ts";
import { createToolServer, toolText, type AppTool } from "../tools/tool-server.ts";
import { AgentRunError, type AgentRunRequest, type AgentRunResult, type AgentRunner } from "./agent-runner.ts";
import submitText from "./prompts/submit-result.md" with { type: "text" };

const SUBMIT_PROMPT = promptAsset("submit-result", submitText);
const RESULT_SERVER = "result";
const SUBMIT_TOOL = "submit_result";
const SUBMIT_FULL_NAME = `mcp__${RESULT_SERVER}__${SUBMIT_TOOL}`;
const TERMINATED_EXIT_CODE = 15;

export interface HeadlessRunnerInit {
  agents: Agents;
  environment?: () => Promise<Readonly<Record<string, string>>>;
  hostEnvironment?: (runID: string, base: Readonly<Record<string, string>>) => Record<string, string>;
  defaultCwd?: string;
  resolveExecutable?: (name: string, path: string | undefined) => string | undefined;
  connection?: (spec: AgentSessionSpec) => AgentConnection;
  endpoints?: McpHttpEndpoints;
}

function schemaProblem(schema: Record<string, unknown>, value: unknown): string | undefined {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return "결과는 오브젝트여야 합니다.";
  const record = value as Record<string, unknown>;
  const required = Array.isArray(schema.required) ? schema.required.filter((key): key is string => typeof key === "string") : [];
  for (const key of required) if (!(key in record)) return `필수 칸이 없습니다: ${key}`;
  const properties = typeof schema.properties === "object" && schema.properties !== null ? schema.properties as Record<string, Record<string, unknown>> : {};
  for (const [key, property] of Object.entries(properties)) {
    if (!(key in record)) continue;
    const type = property.type;
    const actual = Array.isArray(record[key]) ? "array" : record[key] === null ? "null" : typeof record[key];
    if (type === "string" && actual !== "string") return `${key} 는 글이어야 합니다.`;
    if ((type === "number" || type === "integer") && actual !== "number") return `${key} 는 숫자여야 합니다.`;
    if (type === "boolean" && actual !== "boolean") return `${key} 는 참·거짓이어야 합니다.`;
    if (type === "array" && actual !== "array") return `${key} 는 배열이어야 합니다.`;
  }
  return undefined;
}

function submitTool(schema: Record<string, unknown>, accept: (value: Record<string, unknown>) => void): AppTool {
  return {
    name: SUBMIT_TOOL,
    description: "Submit the final result of this run. Call exactly once; the input is the result.",
    inputSchema: schema as Record<string, JSONValue>,
    async call(args) {
      const problem = schemaProblem(schema, args);
      if (problem !== undefined) return toolText(`${problem} 고쳐서 다시 제출하십시오.`, true);
      accept(args as Record<string, unknown>);
      return toolText("Submitted. End your turn now.");
    },
  };
}

export class HeadlessRunner implements AgentRunner {
  private readonly environment: () => Promise<Readonly<Record<string, string>>>;
  private readonly resolveExecutable: (name: string, path: string | undefined) => string | undefined;
  private readonly endpoints: McpHttpEndpoints;

  constructor(private readonly init: HeadlessRunnerInit) {
    this.environment = init.environment ?? (async () => ({}));
    this.resolveExecutable = init.resolveExecutable ?? ((name) => (name.startsWith("/") ? name : Bun.which(name) ?? undefined));
    this.endpoints = init.endpoints ?? McpHttpEndpoints.shared;
  }

  private defaultCwd(): string {
    const preferred = this.init.defaultCwd;
    return preferred !== undefined && existsSync(preferred) ? preferred : tmpdir();
  }

  async run(request: AgentRunRequest): Promise<AgentRunResult> {
    const { plan } = request;
    const agent = plan.agent ?? LEGACY_AGENT_KIND;
    const base = await this.environment();
    const env: Record<string, string> = {
      ...Object.fromEntries(Object.entries(process.env).filter((entry): entry is [string, string] => entry[1] !== undefined)),
      ...base, ...request.environment,
      ...this.init.hostEnvironment?.(request.runID, base),
    };
    const executable = this.resolveExecutable(request.executable, env.PATH) ?? request.executable;
    let submitted: Record<string, unknown> | undefined;
    const servers = plan.outputSchema === undefined ? [] : [createToolServer({
      name: RESULT_SERVER, tools: [submitTool(plan.outputSchema, (value) => { submitted ??= value; })],
    })];
    const toolsOff = plan.builtinTools !== undefined && plan.builtinTools.length === 0;
    const wiring = wireSession({
      key: request.runID, toolsKey: `run-${request.runID}`, env, servers, endpoints: this.endpoints, resolveExecutable: this.resolveExecutable,
      gate: {
        judge: (call) => (!toolsOff || call.toolName === SUBMIT_FULL_NAME ? undefined
          : { kind: "deny", reason: `이 런에서는 ${SUBMIT_TOOL} 도구만 씁니다. 다른 도구를 부르지 말고 결과를 제출하십시오.` }),
      },
    });
    const append = [
      plan.appendSystemPrompt ?? "",
      plan.outputSchema !== undefined ? renderPrompt(SUBMIT_PROMPT, { tool: SUBMIT_TOOL }) : "",
    ].filter((part) => part.trim() !== "").join("\n\n");
    const spec: AgentSessionSpec = {
      agent, cwd: request.cwd ?? this.defaultCwd(), env, executable,
      packs: plan.pluginDirs, additionalDirectories: plan.addDirs, ...wiring.spec,
      ...(append !== "" ? { systemPromptAppend: append } : {}),
      ...(toolsOff ? { noBuiltinTools: true } : {}),
    };
    let stderr = "";
    let exitCode: number | undefined;
    let text = "";
    let failure: string | undefined;
    try {
      const connection = this.init.connection?.(spec);
      const session = new AgentSession({
        id: `run-${request.runID}`, agent: this.init.agents.get(agent), spec,
        preferences: { model: plan.model, ...(plan.effort !== undefined ? { effort: plan.effort } : {}) },
        policy: {
          permission: (permission) => {
            const option = optionOf(permission.options, permission.toolName === SUBMIT_FULL_NAME ? "allow" : "reject");
            return option === undefined ? { kind: "cancelled" } : { kind: "selected", optionId: option.optionId };
          },
          elicitation: () => ({ action: "decline" }),
        },
        claims: new SessionClaims(() => false),
        ...(connection !== undefined ? { connection } : {}),
      });
      session.listen((event) => {
        if (event.kind === "update" && event.update.kind === "agentText" && event.update.parentToolUseID === undefined) text += event.update.text;
        else if (event.kind === "exited") {
          exitCode = event.code;
          stderr = event.stderrTail;
        }
      });
      try {
        session.start();
      } catch (error) {
        throw AgentRunError.launchFailed(error instanceof Error ? error.message : String(error));
      }
      let timer: ReturnType<typeof setTimeout> | undefined;
      const timeout = new Promise<"timeout">((resolve) => {
        timer = setTimeout(() => resolve("timeout"), request.timeout * 1000);
      });
      const work = session.prompt({ text: plan.prompt, images: [], files: [] }).then((result) => {
        if (result.stopReason !== "end_turn" && submitted === undefined) failure = t("The run ended with {stopReason}.", { stopReason: result.stopReason });
      }, (error: unknown) => {
        failure = connectionErrorText(error);
      });
      const outcome = await Promise.race([work.then(() => "done" as const), timeout]);
      if (timer !== undefined) clearTimeout(timer);
      if (outcome === "timeout") {
        session.terminateNow();
        throw AgentRunError.timedOut(request.timeout);
      }
      await session.shutdown();
    } finally {
      wiring.release();
    }
    const failed = failure !== undefined && submitted === undefined;
    return {
      text,
      ...(submitted !== undefined ? { structured: submitted } : {}),
      ...(failed ? { failure } : {}),
      exitCode: failed ? (exitCode ?? TERMINATED_EXIT_CODE) || 1 : 0,
      stderr,
    };
  }
}
