import { z } from "zod";
import type { JSONObject, JSONValue } from "../../shared/session/json-value.ts";

export type ToolContent =
  | { type: "text"; text: string }
  | { type: "image"; data: string; mimeType: string };

export interface ToolResult {
  content: ToolContent[];
  isError?: boolean;
}

export const toolText = (value: string, isError = false): ToolResult => ({ content: [{ type: "text", text: value }], isError });

export interface AppTool {
  name: string;
  description: string;
  inputSchema: JSONObject;
  alwaysLoad?: boolean;
  longRunning?: boolean;
  annotations?: JSONObject;
  call(args: unknown): Promise<ToolResult>;
}

export interface AppToolServer {
  name: string;
  version: string;
  instructions?: string;
  tools: AppTool[];
}

function jsonSchema(schema: z.ZodType): JSONObject {
  const { $schema: _schema, ...rest } = z.toJSONSchema(schema, { io: "input", unrepresentable: "any" }) as Record<string, unknown>;
  return rest as JSONObject;
}

export function tool<Shape extends z.ZodRawShape>(
  name: string,
  description: string,
  shape: Shape,
  handler: (args: z.infer<z.ZodObject<Shape>>) => Promise<ToolResult>,
  extras: { alwaysLoad?: boolean; longRunning?: boolean; annotations?: JSONObject } = {},
): AppTool {
  const schema = z.object(shape);
  return {
    name, description, inputSchema: jsonSchema(schema),
    ...(extras.alwaysLoad === true ? { alwaysLoad: true } : {}),
    ...(extras.longRunning === true ? { longRunning: true } : {}),
    ...(extras.annotations !== undefined ? { annotations: extras.annotations } : {}),
    async call(args) {
      const parsed = schema.safeParse(args ?? {});
      if (!parsed.success) {
        const issues = parsed.error.issues.map((issue) => `${issue.path.join(".") || "(인자)"}: ${issue.message}`).join("; ");
        return toolText(`입력이 스키마와 맞지 않습니다 — ${issues}`, true);
      }
      return handler(parsed.data);
    },
  };
}

export function createToolServer(config: { name: string; version?: string; instructions?: string; tools: AppTool[] }): AppToolServer {
  return {
    name: config.name, version: config.version ?? "1.0.0", tools: config.tools,
    ...(config.instructions !== undefined ? { instructions: config.instructions } : {}),
  };
}

export function toolListing(tool: AppTool): JSONValue {
  return {
    name: tool.name, description: tool.description, inputSchema: tool.inputSchema,
    ...(tool.annotations !== undefined ? { annotations: tool.annotations } : {}),
    ...(tool.alwaysLoad === true ? { _meta: { "anthropic/alwaysLoad": true } } : {}),
  };
}
