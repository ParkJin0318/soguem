import { CLIENT_ADDONS } from "../../addons/client.tsx";
import type { ClientAddons } from "../core/ui/addons.ts";
import { registerSections } from "../core/ui/sections.ts";

export const addons: ClientAddons = CLIENT_ADDONS;

registerSections(Object.entries(addons.sections).map(([id, section]) => ({ id, title: section.title, icon: section.icon })));
