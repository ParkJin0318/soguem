import { jnum, jstr, type JSONObject } from "../../shared/session/json-value.ts";
import type { ChatTool } from "./endpoint.ts";
import type { McpTool } from "./mcp.ts";
import { estimateTokens } from "./tokens.ts";

export const TOOL_SEARCH = "ToolSearch";
export const CALL_TOOL = "CallTool";
export const DEFER_SHARE = 0.1;
const DEFAULT_RESULTS = 5;
const MAX_RESULTS = 20;
const DEFINITION_LENGTH = 2_000;

export function chatTool(tool: McpTool): ChatTool {
  return { type: "function", function: { name: tool.fullName, description: tool.description, parameters: tool.inputSchema } };
}

export function shouldDefer(tools: readonly McpTool[], contextSize: number): boolean {
  const deferrable = tools.filter((tool) => !tool.alwaysLoad);
  if (deferrable.length === 0) return false;
  return estimateTokens(JSON.stringify(tools.map(chatTool))) > contextSize * DEFER_SHARE;
}

export function toolSearchTool(deferred: readonly McpTool[]): ChatTool {
  const names = deferred.map((tool) => tool.fullName).join(", ");
  return {
    type: "function",
    function: {
      name: TOOL_SEARCH,
      description: [
        `이름만 보이는 도구의 정의(설명과 인자 스키마)를 읽는다. 읽은 도구는 ${CALL_TOOL} 로 부른다.`,
        "query 가 select:이름,이름 이면 그 도구들을, 아니면 낱말로 이름과 설명을 찾아 가장 맞는 것을 읽는다. +낱말 은 이름에 꼭 들어가야 한다.",
        `이름만 보이는 도구: ${names}`,
      ].join("\n"),
      parameters: {
        type: "object",
        properties: {
          query: { type: "string", description: "select:mcp__서버__도구,… 또는 찾을 낱말" },
          max_results: { type: "number", description: `낱말로 찾을 때 읽을 최대 개수(기본 ${DEFAULT_RESULTS})` },
        },
        required: ["query"],
      },
    },
  };
}

function matchesName(tool: McpTool, name: string): boolean {
  return tool.fullName === name || tool.name === name;
}

export function searchTools(tools: readonly McpTool[], input: JSONObject): McpTool[] {
  const query = (jstr(input.query) ?? "").trim();
  if (query.startsWith("select:")) {
    const names = query.slice("select:".length).split(",").map((name) => name.trim()).filter((name) => name !== "");
    return tools.filter((tool) => names.some((name) => matchesName(tool, name)));
  }
  const terms = query.toLowerCase().split(/\s+/).filter((term) => term !== "");
  const required = terms.filter((term) => term.startsWith("+") && term.length > 1).map((term) => term.slice(1));
  const words = terms.map((term) => term.replace(/^\+/, "")).filter((term) => term !== "");
  if (words.length === 0) return [];
  const limit = Math.min(Math.max(Math.floor(jnum(input.max_results) ?? DEFAULT_RESULTS), 1), MAX_RESULTS);
  return tools
    .flatMap((tool) => {
      const name = tool.fullName.toLowerCase();
      if (!required.every((term) => name.includes(term))) return [];
      const description = tool.description.toLowerCase();
      const score = words.reduce((sum, word) => sum + (name.includes(word) ? 3 : 0) + (description.includes(word) ? 1 : 0), 0);
      return score > 0 ? [{ tool, score }] : [];
    })
    .sort((a, b) => b.score - a.score)
    .slice(0, limit)
    .map((entry) => entry.tool);
}

export function callToolTool(): ChatTool {
  return {
    type: "function",
    function: {
      name: CALL_TOOL,
      description: `${TOOL_SEARCH} 로 정의를 읽은 도구를 부른다. name 에 도구 이름, arguments 에 그 도구의 인자를 그대로 넣는다.`,
      parameters: {
        type: "object",
        properties: {
          name: { type: "string", description: "부를 도구의 전체 이름(mcp__서버__도구)" },
          arguments: { type: "object", description: "그 도구의 인자 스키마에 맞춘 오브젝트" },
        },
        required: ["name", "arguments"],
      },
    },
  };
}

function definition(tool: McpTool): string {
  const description = tool.description.length > DEFINITION_LENGTH ? `${tool.description.slice(0, DEFINITION_LENGTH)}…` : tool.description;
  return `## ${tool.fullName}\n${description}\n인자 스키마: ${JSON.stringify(tool.inputSchema)}`;
}

export function searchResultText(found: readonly McpTool[]): string {
  if (found.length === 0) return `맞는 도구가 없습니다. 이름 목록은 ${TOOL_SEARCH} 설명에 있습니다. select:정확한이름 으로 다시 찾습니다.`;
  return [
    `도구 ${found.length}개의 정의입니다. ${CALL_TOOL} 의 name 에 도구 이름을, arguments 에 인자를 넣어 부릅니다.`,
    ...found.map(definition),
  ].join("\n\n");
}
