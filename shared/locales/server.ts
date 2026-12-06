import type { CatalogLoaders } from "./index.ts";

export const SERVER_CATALOGS: CatalogLoaders = {
  ko: [() => import("./ko/shared.json"), () => import("./ko/server.json")],
};
