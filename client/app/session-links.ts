import type { InAppLinkOpener } from "../core/session/links.ts";
import type { ModuleID } from "../../shared/catalog.ts";
import { addons } from "./addons.ts";

const MODULE_LINKS: Partial<Record<ModuleID, InAppLinkOpener>> = {
  ...addons.links,
};

export function sessionLinks(
  modules: readonly { id: ModuleID; enabled: boolean }[],
  table: Partial<Record<ModuleID, InAppLinkOpener>> = MODULE_LINKS,
): InAppLinkOpener | undefined {
  const openers = modules.flatMap((module) => {
    const open = module.enabled ? table[module.id] : undefined;
    return open === undefined ? [] : [open];
  });
  if (openers.length === 0) return undefined;
  return (url, options) => openers.some((open) => open(url, options));
}
