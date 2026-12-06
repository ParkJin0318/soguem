import type { JSONObject, JSONValue } from "../../session/json-value.ts";
import { messageKind, messageSurfaceID, type A2UIComponent, type A2UIServerMessage } from "./messages.ts";
import { writePointer } from "./pointer.ts";

export const ROOT_COMPONENT_ID = "root";

export interface A2UISurface {
  surfaceId: string;
  catalogId: string;
  components: Record<string, A2UIComponent>;
  dataModel: JSONObject;
}

export type A2UISurfaces = Readonly<Record<string, A2UISurface>>;

export interface ApplyResult {
  surfaces: Record<string, A2UISurface>;
  errors: string[];
  touched: string[];
  deleted: string[];
}

export function childIDs(component: A2UIComponent): string[] {
  const out: string[] = [];
  const children = component.children;
  if (Array.isArray(children)) for (const child of children) if (typeof child === "string") out.push(child);
  if (typeof component.child === "string") out.push(component.child);
  return out;
}

function asObject(value: JSONValue | undefined): JSONObject {
  return value !== undefined && value !== null && typeof value === "object" && !Array.isArray(value) ? value : {};
}

export function applyMessages(
  surfaces: A2UISurfaces, messages: readonly A2UIServerMessage[], options: { partial?: boolean } = {},
): ApplyResult {
  const next: Record<string, A2UISurface> = { ...surfaces };
  const errors: string[] = [];
  const touched: string[] = [];
  const deleted: string[] = [];
  const touch = (id: string): void => {
    if (!touched.includes(id)) touched.push(id);
  };
  messages.forEach((message, index) => {
    const at = `messages[${index}] ${messageKind(message)}`;
    const id = messageSurfaceID(message);
    const current = next[id];
    if ("createSurface" in message) {
      if (current !== undefined) {
        errors.push(`${at}: 화면 ${id} 는 이미 있습니다. 고치려면 updateComponents·updateDataModel 을, 새 화면이면 다른 surfaceId 를 씁니다`);
        return;
      }
      next[id] = { surfaceId: id, catalogId: message.createSurface.catalogId, components: {}, dataModel: {} };
      touch(id);
      return;
    }
    if (current === undefined) {
      if (!options.partial) errors.push(`${at}: 화면 ${id} 가 없습니다. 먼저 createSurface 로 엽니다`);
      return;
    }
    if ("deleteSurface" in message) {
      delete next[id];
      deleted.push(id);
      return;
    }
    if ("updateComponents" in message) {
      const components = { ...current.components };
      for (const component of message.updateComponents.components) {
        if (options.partial && (typeof component.id !== "string" || typeof component.component !== "string")) continue;
        components[component.id] = component;
      }
      next[id] = { ...current, components };
      touch(id);
      return;
    }
    const { path = "/", value } = message.updateDataModel;
    next[id] = { ...current, dataModel: asObject(writePointer(current.dataModel, path, value)) };
    touch(id);
  });
  return { surfaces: next, errors, touched, deleted };
}

export function surfaceProblems(surface: A2UISurface): string[] {
  const problems: string[] = [];
  const root = surface.components[ROOT_COMPONENT_ID];
  if (root === undefined) {
    problems.push(`화면 ${surface.surfaceId} 에 id 가 "${ROOT_COMPONENT_ID}" 인 부품이 없습니다`);
    return problems;
  }
  for (const component of Object.values(surface.components)) {
    for (const child of childIDs(component)) {
      if (surface.components[child] === undefined) problems.push(`부품 ${component.id} 의 자식 ${child} 가 없습니다`);
    }
  }
  const seen = new Set<string>();
  const walk = (id: string, path: readonly string[]): void => {
    if (path.includes(id)) {
      problems.push(`부품 ${[...path, id].join(" → ")} 가 고리를 이룹니다`);
      return;
    }
    if (seen.has(id)) return;
    seen.add(id);
    const component = surface.components[id];
    if (component === undefined) return;
    for (const child of childIDs(component)) walk(child, [...path, id]);
  };
  walk(ROOT_COMPONENT_ID, []);
  return problems;
}

export function reachableComponents(surface: A2UISurface): A2UIComponent[] {
  const out: A2UIComponent[] = [];
  const seen = new Set<string>();
  const walk = (id: string): void => {
    if (seen.has(id)) return;
    seen.add(id);
    const component = surface.components[id];
    if (component === undefined) return;
    out.push(component);
    for (const child of childIDs(component)) walk(child);
  };
  walk(ROOT_COMPONENT_ID);
  return out;
}
