import type { CatalogLoaders } from "./index.ts";

export const UI_CATALOGS: CatalogLoaders = {
  ko: [() => import("./ko/shared.json"), () => import("./ko/ui.json")],
};
