import { flagsOf, type CommandDef, type FlagSpec, type NamespaceDef, type ToolArg, type ToolFace } from "../core/command.ts";
import { reportError, WtError } from "../core/errors.ts";
import { GLOBAL_FLAGS } from "../core/globals.ts";
import { memoryIO, type CliIO } from "../core/io.ts";
import { invoke, type InvokeScope } from "./invoke.ts";
import { errorMessage } from "../../../shared/strings.ts";

export interface McpToolDefinition {
  name: string;
  description: string;
  inputSchema: { type: "object"; properties: Record<string, Record<string, unknown>>; required?: string[] };
}

export interface ToolReply {
  text: string;
  isError: boolean;
}

type ToolCommand = CommandDef & { tool: ToolFace };

export function toolCommands(ns: NamespaceDef): ToolCommand[] {
  return ns.commands.filter((cmd): cmd is ToolCommand => cmd.tool !== undefined);
}

function flagOf(cmd: ToolCommand, arg: ToolArg & { flag: string }, specs: readonly FlagSpec[]): FlagSpec {
  const found = specs.find((spec) => spec.name === arg.flag);
  if (found === undefined) throw new Error(`${cmd.name} 의 도구 인자 ${arg.name} 가 선언에 없는 플래그 --${arg.flag} 를 가리킵니다`);
  return found;
}

function flagSchema(flag: FlagSpec): Record<string, unknown> {
  const choices = flag.choices !== undefined ? { enum: [...flag.choices] } : {};
  switch (flag.type) {
    case "boolean": return { type: "boolean" };
    case "number": return { type: "number" };
    case "list": return { type: "array", items: { type: "string", ...choices } };
    case "string": return { type: "string", ...choices };
  }
}

export function toolDefinitions(ns: NamespaceDef): McpToolDefinition[] {
  return toolCommands(ns).map((cmd) => {
    const specs = flagsOf(cmd, GLOBAL_FLAGS);
    const properties = Object.fromEntries(cmd.tool.args.map((arg) => {
      const flag = arg.flag === undefined ? undefined : flagOf(cmd, { ...arg, flag: arg.flag }, specs);
      const description = arg.description ?? flag?.description;
      return [arg.name, { ...(flag === undefined ? { type: "string" } : flagSchema(flag)), ...(description !== undefined ? { description } : {}), ...arg.schema }];
    }));
    const required = cmd.tool.args.filter((arg) => arg.required === true).map((arg) => arg.name);
    return { name: cmd.tool.name, description: cmd.tool.description, inputSchema: { type: "object", ...(required.length > 0 ? { required } : {}), properties } };
  });
}

function token(value: unknown): string {
  return typeof value === "string" ? value : typeof value === "object" ? JSON.stringify(value) : String(value);
}

export function toolArgv(ns: NamespaceDef, cmd: ToolCommand, args: Readonly<Record<string, unknown>>): string[] {
  const specs = flagsOf(cmd, GLOBAL_FLAGS);
  const flags: string[] = [];
  const positional: string[] = [];
  for (const arg of cmd.tool.args) {
    const value = args[arg.name];
    if (value === undefined || value === null) continue;
    if (arg.flag === undefined) {
      positional.push(token(value));
      continue;
    }
    const flag = flagOf(cmd, { ...arg, flag: arg.flag }, specs);
    if (flag.type === "boolean") {
      if (value === true || value === "true") flags.push(`--${flag.name}`);
      continue;
    }
    for (const one of Array.isArray(value) ? value : [value]) flags.push(`--${flag.name}=${token(one)}`);
  }
  const output = [...(cmd.flags?.some((flag) => flag.name === "format") ? [] : ["--format=compact"]), "--no-spool", "--quiet"];
  return [ns.name, cmd.name, ...flags, ...output, "--", ...positional];
}

export async function callTool(ns: NamespaceDef, name: string, args: Readonly<Record<string, unknown>>, scope: InvokeScope = {}): Promise<ToolReply> {
  const cmd = toolCommands(ns).find((candidate) => candidate.tool.name === name);
  if (cmd === undefined) return { text: `모르는 도구입니다: ${name}`, isError: true };
  const io = memoryIO();
  let code: number;
  try {
    code = await invoke(cmd, toolArgv(ns, cmd, args), 2, `${ns.name} ${cmd.name}`, io, scope);
  } catch (error) {
    code = reportError(error, io);
  }
  const { stdout, stderr } = io.written;
  return code === 0 ? { text: stdout.replace(/\n$/, ""), isError: false } : { text: (stderr === "" ? stdout : stderr).trim(), isError: true };
}

export interface StdioToolServer {
  name: string;
  tools(): readonly McpToolDefinition[];
  instructions(): Promise<string>;
  call(name: string, args: Readonly<Record<string, unknown>>): Promise<ToolReply>;
  alwaysLoad?: boolean;
}

const PROTOCOLS = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];
const ALWAYS_LOAD = { "anthropic/alwaysLoad": true };

export async function answerMcp(server: StdioToolServer, message: Record<string, unknown>): Promise<Record<string, unknown> | undefined> {
  const id = message.id;
  if (id === undefined || id === null) return undefined;
  const params = (typeof message.params === "object" && message.params !== null ? message.params : {}) as Record<string, unknown>;
  switch (message.method) {
    case "initialize": {
      const asked = typeof params.protocolVersion === "string" ? params.protocolVersion : "";
      return {
        jsonrpc: "2.0", id,
        result: {
          protocolVersion: PROTOCOLS.includes(asked) ? asked : PROTOCOLS[0], capabilities: { tools: {} },
          serverInfo: { name: server.name, version: "1.0.0" }, instructions: await server.instructions(),
        },
      };
    }
    case "ping":
      return { jsonrpc: "2.0", id, result: {} };
    case "tools/list":
      return { jsonrpc: "2.0", id, result: { tools: server.tools().map((tool) => ({ ...tool, ...(server.alwaysLoad === true ? { _meta: ALWAYS_LOAD } : {}) })) } };
    case "tools/call": {
      const args = typeof params.arguments === "object" && params.arguments !== null ? params.arguments as Record<string, unknown> : {};
      const reply = await server.call(String(params.name ?? ""), args);
      return { jsonrpc: "2.0", id, result: { content: [{ type: "text", text: reply.text }], isError: reply.isError } };
    }
    default:
      return { jsonrpc: "2.0", id, error: { code: -32601, message: `모르는 메서드: ${String(message.method)}` } };
  }
}

export async function serveStdio(server: StdioToolServer, io: CliIO): Promise<void> {
  const lines = io.stdinLines?.();
  if (lines === undefined) throw new WtError("이 실행 환경은 표준 입력을 줄로 읽지 못합니다.");
  for await (const line of lines) {
    if (line.trim() === "") continue;
    let reply: Record<string, unknown> | undefined;
    try {
      reply = await answerMcp(server, JSON.parse(line) as Record<string, unknown>);
    } catch (error) {
      reply = { jsonrpc: "2.0", id: null, error: { code: -32700, message: errorMessage(error) } };
    }
    if (reply !== undefined) io.stdout(`${JSON.stringify(reply)}\n`);
  }
}
