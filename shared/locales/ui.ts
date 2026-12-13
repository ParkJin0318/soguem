import type { CatalogLoaders } from "./index.ts";

export const UI_CATALOGS: CatalogLoaders = {
  ko: [() => import("@parkjin/agent-drivers/locales/ko.json"), () => import("./ko/shared.json"), () => import("./ko/ui.json")],
};
