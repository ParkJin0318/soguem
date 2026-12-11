import type { ToolCallUpdate, ToolImage } from "../../shared/session/agent-protocol.ts";
import { jarr, jget, jstr, type JSONValue } from "../../shared/session/json-value.ts";

export function isSessionMcpTool(name: string): boolean {
  return name.startsWith("mcp_");
}

const WRAPPED_MCP_TOOL = "call_mcp_tool";

export function unwrappedMcpCall(name: string | undefined, rawInput: JSONValue | undefined): { name?: string; input?: JSONValue } | undefined {
  if (name !== WRAPPED_MCP_TOOL) return undefined;
  const server = jstr(jget(rawInput, "ServerName")) ?? jstr(jget(rawInput, "serverName"));
  const tool = jstr(jget(rawInput, "ToolName")) ?? jstr(jget(rawInput, "toolName"));
  if (server === undefined || server === "" || tool === undefined || tool === "") return {};
  const input = jget(rawInput, "Arguments") ?? jget(rawInput, "arguments");
  return { name: `mcp__${server}__${tool}`, ...(input !== undefined && input !== null ? { input } : {}) };
}

const STAMPS = /^(?:Created At: [^\n]*\nCompleted At: [^\n]*(?:\n|$))+/;
const OFFLOADED = /^\[Resource offloaded to file:\/\/[^\]\n]*\]$/;

export function agyResultText(raw: string | undefined): string | undefined {
  if (raw === undefined) return undefined;
  const text = raw.replace(STAMPS, "").split("\n").filter((line) => !OFFLOADED.test(line)).join("\n");
  return text.trim() === "" ? undefined : text;
}

export interface AgyToolResult {
  text?: string;
  images?: ToolImage[];
}

export function resultUpdate(toolCallId: string, result: AgyToolResult, parentToolUseID?: string): ToolCallUpdate {
  return {
    toolCallId,
    ...(result.text !== undefined ? { text: result.text, rawOutput: result.text } : {}),
    ...(result.images !== undefined && result.images.length > 0 ? { images: result.images } : {}),
    ...(parentToolUseID !== undefined ? { parentToolUseID } : {}),
  };
}

export function agyStepResult(step: JSONValue | undefined): AgyToolResult | undefined {
  const result = jget(step, "generic", "result");
  if (result === undefined || result === null) return undefined;
  const text = agyResultText(jstr(jget(result, "result")));
  const images = (jarr(jget(result, "media")) ?? []).flatMap((media): ToolImage[] => {
    const mediaType = jstr(jget(media, "mimeType"));
    const data = jstr(jget(media, "inlineData"));
    return mediaType !== undefined && mediaType.startsWith("image/") && data !== undefined && data !== "" ? [{ mediaType, data }] : [];
  });
  if (text === undefined && images.length === 0) return undefined;
  return { ...(text !== undefined ? { text } : {}), ...(images.length > 0 ? { images } : {}) };
}
