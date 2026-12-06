import type { SessionPanelSpec } from "../core/session/panels.tsx";
import type { ModuleID } from "../../shared/catalog.ts";
import { addons } from "./addons.ts";
import { DEVICE_PANELS } from "../feature/devices/panel.tsx";
import { DESKTOP_PANELS } from "../feature/desktop/panel.tsx";
import { BROWSER_PANELS } from "../feature/browser/panel.tsx";

const MODULE_PANELS: Partial<Record<ModuleID, readonly SessionPanelSpec[]>> = {
  ...addons.panels,
  devices: DEVICE_PANELS,
  desktop: DESKTOP_PANELS,
  browser: BROWSER_PANELS,
};

export function sessionPanels(
  modules: readonly { id: ModuleID; enabled: boolean }[],
  table: Partial<Record<ModuleID, readonly SessionPanelSpec[]>> = MODULE_PANELS,
): SessionPanelSpec[] {
  return modules.flatMap((module) => (module.enabled ? [...(table[module.id] ?? [])] : []));
}
