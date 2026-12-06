import { optionOf, type ElicitationRequest, type PermissionDecision, type PermissionRequest } from "./agent-protocol.ts";
import { jarr, jget, jobj, jstr, jstrings, type JSONObject, type JSONValue } from "./json-value.ts";

export interface ElicitationField {
  name: string;
  title: string;
  description?: string;
  type: "string" | "number" | "integer" | "boolean";
  required: boolean;
  choices?: { value: string; label: string; description?: string }[];
  multiple?: boolean;
  defaultValue?: string | number | boolean;
}

export type PendingInteraction =
  | { kind: "permission"; requestID: string; request: PermissionRequest }
  | { kind: "elicitation"; requestID: string; elicitation: ElicitationRequest; fields: ElicitationField[] }
  | { kind: "mcpApproval"; requestID: string; server: string };

export function mcpApprovalRequestID(server: string): string {
  return `mcp-approval:${server}`;
}

export type PermissionPending = Extract<PendingInteraction, { kind: "permission" }>;

export function isPermissionPending(pending: PendingInteraction): pending is PermissionPending {
  return pending.kind === "permission";
}

export function newPermissionPending(requestID: string, request: PermissionRequest): PermissionPending {
  return { kind: "permission", requestID, request };
}

export function pendingToolUseID(pending: PendingInteraction): string | undefined {
  return isPermissionPending(pending) ? pending.request.toolUseID : undefined;
}

export function newElicitationPending(requestID: string, elicitation: ElicitationRequest): PendingInteraction {
  return { kind: "elicitation", requestID, elicitation, fields: elicitationFields(elicitation.requestedSchema) };
}

function choicesOf(property: JSONValue | undefined): ElicitationField["choices"] {
  const values = jstrings(jget(property, "enum"));
  if (values.length > 0) {
    const names = jstrings(jget(property, "enumNames"));
    return values.map((value, index) => ({ value, label: names[index] ?? value }));
  }
  const options = jarr(jget(property, "oneOf")) ?? jarr(jget(property, "anyOf")) ?? [];
  const choices = options.flatMap((option) => {
    const value = jstr(jget(option, "const"));
    if (value === undefined) return [];
    const description = jstr(jget(option, "description"));
    return [{ value, label: jstr(jget(option, "title")) ?? value, ...(description !== undefined ? { description } : {}) }];
  });
  return choices.length > 0 ? choices : undefined;
}

function elicitationFields(schema: JSONValue | undefined): ElicitationField[] {
  const properties = jobj(jget(schema, "properties"));
  if (properties === undefined) return [];
  const required = new Set(jstrings(jget(schema, "required")));
  return Object.entries(properties).flatMap(([name, property]): ElicitationField[] => {
    const rawType = jstr(jget(property, "type"));
    const multiple = rawType === "array";
    const choices = choicesOf(multiple ? jget(property, "items") : property);
    const type = rawType === "number" || rawType === "integer" || rawType === "boolean" ? rawType : "string";
    const description = jstr(jget(property, "description"));
    const fallback = jget(property, "default");
    const defaultValue = typeof fallback === "string" || typeof fallback === "number" || typeof fallback === "boolean" ? fallback : undefined;
    return [{
      name, title: jstr(jget(property, "title")) ?? name, type, required: required.has(name),
      ...(description !== undefined ? { description } : {}),
      ...(choices !== undefined ? { choices } : {}),
      ...(multiple ? { multiple: true } : {}),
      ...(defaultValue !== undefined ? { defaultValue } : {}),
    }];
  });
}

export function elicitationContent(fields: readonly ElicitationField[], values: Readonly<Record<string, string | boolean>>):
  { content: JSONObject } | { invalid: string } {
  const content: JSONObject = {};
  for (const field of fields) {
    const raw = values[field.name];
    if (field.type === "boolean") {
      const value = typeof raw === "boolean" ? raw : field.defaultValue === true;
      content[field.name] = value;
      continue;
    }
    const text = typeof raw === "string" ? raw.trim() : field.defaultValue !== undefined ? String(field.defaultValue) : "";
    if (text === "") {
      if (field.required) return { invalid: field.title };
      continue;
    }
    if (field.multiple === true) {
      content[field.name] = text.split(", ").map((part) => part.trim()).filter((part) => part !== "");
      continue;
    }
    if (field.type === "number" || field.type === "integer") {
      const number = Number(text);
      if (!Number.isFinite(number) || (field.type === "integer" && !Number.isInteger(number))) return { invalid: field.title };
      content[field.name] = number;
    } else {
      content[field.name] = text;
    }
  }
  return { content };
}

export function elicitationAnswer(action: "accept" | "decline" | "cancel", content?: JSONObject): JSONValue {
  return action === "accept" && content !== undefined ? { action, content } : { action };
}

export function fieldInitialValue(field: ElicitationField): string | boolean {
  if (field.type === "boolean") return field.defaultValue === true;
  if (field.defaultValue !== undefined) return String(field.defaultValue);
  return field.choices?.[0] !== undefined && field.required ? field.choices[0].value : "";
}

export function allow(pending: PermissionPending): PermissionDecision | undefined {
  const option = optionOf(pending.request.options, "allow");
  return option === undefined ? undefined : { kind: "selected", optionId: option.optionId };
}

export function deny(pending: PermissionPending): PermissionDecision {
  const option = optionOf(pending.request.options, "reject");
  return option === undefined ? { kind: "cancelled" } : { kind: "selected", optionId: option.optionId };
}

export function choose(pending: PermissionPending, optionId: string): PermissionDecision | undefined {
  return pending.request.options.some((option) => option.optionId === optionId) ? { kind: "selected", optionId } : undefined;
}

export function denialFeedbackPrompt(feedback: string): string {
  return `방금 거부한 도구 호출에 대해 이렇게 진행해 주세요:\n${feedback.trim()}`;
}
