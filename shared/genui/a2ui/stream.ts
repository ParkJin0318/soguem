import type { JSONObject, JSONValue } from "../../session/json-value.ts";
import type { A2UIComponent, A2UIServerMessage } from "./messages.ts";
import { parsePartialJSON } from "./partial-json.ts";
import { applyMessages, type A2UISurface, type A2UISurfaces } from "./surface.ts";

function object(value: JSONValue | undefined): JSONObject | undefined {
  return value !== undefined && value !== null && typeof value === "object" && !Array.isArray(value) ? value : undefined;
}

function partialMessage(value: JSONValue): A2UIServerMessage | undefined {
  const entry = object(value);
  if (entry === undefined) return undefined;
  const create = object(entry.createSurface);
  if (create !== undefined && typeof create.surfaceId === "string" && typeof create.catalogId === "string") {
    return { createSurface: { surfaceId: create.surfaceId, catalogId: create.catalogId } };
  }
  const update = object(entry.updateComponents);
  if (update !== undefined && typeof update.surfaceId === "string") {
    const components = (Array.isArray(update.components) ? update.components : [])
      .map(object).filter((component): component is JSONObject => component !== undefined && typeof component.id === "string" && typeof component.component === "string");
    return { updateComponents: { surfaceId: update.surfaceId, components: components as A2UIComponent[] } };
  }
  const data = object(entry.updateDataModel);
  if (data !== undefined && typeof data.surfaceId === "string" && Object.hasOwn(data, "value")) {
    return { updateDataModel: { surfaceId: data.surfaceId, ...(typeof data.path === "string" ? { path: data.path } : {}), value: data.value! } };
  }
  return undefined;
}

export function previewMessages(partialInput: string): A2UIServerMessage[] {
  const parsed = object(parsePartialJSON(partialInput));
  const messages = parsed?.messages;
  if (!Array.isArray(messages)) return [];
  return messages.flatMap((message) => {
    const found = partialMessage(message);
    return found === undefined ? [] : [found];
  });
}

export function previewSurfaces(surfaces: A2UISurfaces, partialInput: string): A2UISurface[] {
  const applied = applyMessages(surfaces, previewMessages(partialInput), { partial: true });
  return applied.touched.flatMap((id) => {
    const surface = applied.surfaces[id];
    return surface === undefined ? [] : [surface];
  });
}
