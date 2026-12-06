import { z } from "zod";
import type { JSONObject, JSONValue } from "../../session/json-value.ts";
import { a2uiServerMessageSchema, isBinding, type A2UIAction, type A2UIComponent, type A2UIServerMessage } from "./messages.ts";
import { pointerTokens, readPointer } from "./pointer.ts";
import { applyMessages, childIDs, surfaceProblems, type A2UISurface, type A2UISurfaces, type ApplyResult } from "./surface.ts";

export interface A2UIComponentSpec {
  description: string;
  signature: string;
  props: z.ZodType<Record<string, unknown>>;
  container?: boolean;
  emitsAction?: boolean;
}

export interface A2UICatalog {
  id: string;
  components: Readonly<Record<string, A2UIComponentSpec>>;
  check?(surface: A2UISurface): string[];
}

export const bindingProp = z.object({ path: z.string().refine((path) => pointerTokens(path) !== undefined, "경로는 / 로 시작한다") }).strict();

export const dynamicStringProp = z.union([z.string(), bindingProp]);

const jsonValue: z.ZodType<JSONValue> = z.lazy(() => z.union([
  z.null(), z.boolean(), z.number(), z.string(), z.array(jsonValue), z.record(z.string(), jsonValue),
]));

export const actionProp = z.object({
  event: z.object({
    name: z.string().min(1).max(80),
    context: z.record(z.string(), z.union([bindingProp, jsonValue])).optional(),
  }),
});

export const childrenProp = z.array(z.string().min(1)).max(40);

export function catalogReference(catalog: A2UICatalog): string {
  return Object.entries(catalog.components).map(([name, spec]) => `- ${name} ${spec.signature} ${spec.description}`).join("\n");
}

export interface RenderCheck extends ApplyResult {
  errors: string[];
}

function issues(error: z.ZodError, prefix: string): string[] {
  return error.issues.slice(0, 4).map((issue) => {
    const path = issue.path.length === 0 ? "" : `.${issue.path.join(".")}`;
    return `${prefix}${path}: ${issue.message}`;
  });
}

function componentProblems(catalog: A2UICatalog, component: A2UIComponent): string[] {
  const spec = catalog.components[component.component];
  const at = `부품 ${component.id}(${component.component})`;
  if (spec === undefined) return [`${at}: 카탈로그에 없는 부품입니다. 쓸 수 있는 것: ${Object.keys(catalog.components).join(", ")}`];
  const { id: _id, component: _name, ...props } = component;
  const problems: string[] = [];
  const parsed = spec.props.safeParse(props);
  if (!parsed.success) problems.push(...issues(parsed.error, at));
  if (!spec.container && childIDs(component).length > 0) problems.push(`${at}: 자식을 갖지 않는 부품입니다. Column·Row·Card 로 감쌉니다`);
  return problems;
}

export function validateRender(catalog: A2UICatalog, surfaces: A2UISurfaces, raw: unknown): RenderCheck {
  const fail = (errors: string[]): RenderCheck => ({ surfaces: { ...surfaces }, errors, touched: [], deleted: [] });
  if (!Array.isArray(raw) || raw.length === 0) return fail(["messages 는 A2UI 메시지 배열이고 하나 이상이어야 합니다"]);
  const messages: A2UIServerMessage[] = [];
  const errors: string[] = [];
  raw.forEach((entry, index) => {
    const parsed = a2uiServerMessageSchema.safeParse(entry);
    if (!parsed.success) {
      errors.push(`messages[${index}]: createSurface·updateComponents·updateDataModel·deleteSurface 가운데 하나의 모양이 아닙니다`
        + ` (${parsed.error.issues.slice(0, 2).map((issue) => issue.path.join(".") || issue.message).join(", ")})`);
      return;
    }
    const message = parsed.data;
    if ("createSurface" in message && message.createSurface.catalogId !== catalog.id) {
      errors.push(`messages[${index}]: catalogId 는 "${catalog.id}" 입니다`);
      return;
    }
    messages.push(message);
  });
  if (errors.length > 0) return fail(errors);
  const applied = applyMessages(surfaces, messages);
  if (applied.errors.length > 0) return fail(applied.errors);
  for (const id of applied.touched) {
    const surface = applied.surfaces[id];
    if (surface === undefined) continue;
    errors.push(...surfaceProblems(surface));
    for (const component of Object.values(surface.components)) errors.push(...componentProblems(catalog, component));
    if (errors.length === 0) errors.push(...(catalog.check?.(surface) ?? []));
  }
  return errors.length > 0 ? fail(errors) : { ...applied, errors: [] };
}

export function readDynamic(value: JSONValue | undefined, dataModel: JSONValue | undefined): JSONValue | undefined {
  return isBinding(value) ? readPointer(dataModel, value.path) : value;
}

export function boundPath(component: A2UIComponent): string | undefined {
  const value = component.value;
  return isBinding(value) ? value.path : undefined;
}

export function buildAction(
  catalog: A2UICatalog, surface: A2UISurface, componentID: string, dataModel: JSONObject, timestamp: string,
): A2UIAction | undefined {
  const component = surface.components[componentID];
  if (component === undefined || catalog.components[component.component]?.emitsAction !== true) return undefined;
  const parsed = actionProp.safeParse(component.action);
  if (!parsed.success) return undefined;
  const context: JSONObject = {};
  for (const [key, value] of Object.entries(parsed.data.event.context ?? {})) {
    const resolved = readDynamic(value as JSONValue, dataModel);
    if (resolved !== undefined) context[key] = resolved;
  }
  return { name: parsed.data.event.name, surfaceId: surface.surfaceId, sourceComponentId: componentID, timestamp, context };
}
