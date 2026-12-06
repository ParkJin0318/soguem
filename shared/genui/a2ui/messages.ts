import { z } from "zod";
import type { JSONObject, JSONValue } from "../../session/json-value.ts";

export const A2UI_VERSIONS = ["v0.9", "v0.9.1"] as const;

export interface A2UIBinding {
  path: string;
}

export type A2UIDynamic = JSONValue | A2UIBinding;

export interface A2UIComponent {
  id: string;
  component: string;
  [prop: string]: JSONValue;
}

export interface A2UICreateSurface {
  surfaceId: string;
  catalogId: string;
  sendDataModel?: boolean;
}

export interface A2UIUpdateComponents {
  surfaceId: string;
  components: A2UIComponent[];
}

export interface A2UIUpdateDataModel {
  surfaceId: string;
  path?: string;
  value?: JSONValue;
}

export interface A2UIDeleteSurface {
  surfaceId: string;
}

export type A2UIServerMessage =
  | { version?: string; createSurface: A2UICreateSurface }
  | { version?: string; updateComponents: A2UIUpdateComponents }
  | { version?: string; updateDataModel: A2UIUpdateDataModel }
  | { version?: string; deleteSurface: A2UIDeleteSurface };

export interface A2UIAction {
  name: string;
  surfaceId: string;
  sourceComponentId: string;
  timestamp: string;
  context: JSONObject;
}

const jsonValue: z.ZodType<JSONValue> = z.lazy(() => z.union([
  z.null(), z.boolean(), z.number(), z.string(), z.array(jsonValue), z.record(z.string(), jsonValue),
]));

const version = z.enum(A2UI_VERSIONS).optional();
const surfaceId = z.string().min(1).max(80);
const component = z.object({ id: z.string().min(1).max(80), component: z.string().min(1).max(80) }).catchall(jsonValue);

export const a2uiServerMessageSchema: z.ZodType<A2UIServerMessage> = z.union([
  z.object({ version, createSurface: z.object({ surfaceId, catalogId: z.string().min(1), sendDataModel: z.boolean().optional() }) }).strict(),
  z.object({ version, updateComponents: z.object({ surfaceId, components: z.array(component).min(1) }) }).strict(),
  z.object({ version, updateDataModel: z.object({ surfaceId, path: z.string().optional(), value: jsonValue.optional() }) }).strict(),
  z.object({ version, deleteSurface: z.object({ surfaceId }) }).strict(),
]) as z.ZodType<A2UIServerMessage>;

export const a2uiActionSchema: z.ZodType<A2UIAction> = z.object({
  name: z.string().min(1).max(80),
  surfaceId,
  sourceComponentId: z.string().min(1).max(80),
  timestamp: z.string(),
  context: z.record(z.string(), jsonValue),
});

export function messageKind(message: A2UIServerMessage): "createSurface" | "updateComponents" | "updateDataModel" | "deleteSurface" {
  if ("createSurface" in message) return "createSurface";
  if ("updateComponents" in message) return "updateComponents";
  if ("updateDataModel" in message) return "updateDataModel";
  return "deleteSurface";
}

export function messageSurfaceID(message: A2UIServerMessage): string {
  if ("createSurface" in message) return message.createSurface.surfaceId;
  if ("updateComponents" in message) return message.updateComponents.surfaceId;
  if ("updateDataModel" in message) return message.updateDataModel.surfaceId;
  return message.deleteSurface.surfaceId;
}

export function isBinding(value: unknown): value is A2UIBinding {
  return value !== null && typeof value === "object" && !Array.isArray(value)
    && Object.keys(value).length === 1 && typeof (value as { path?: unknown }).path === "string";
}
