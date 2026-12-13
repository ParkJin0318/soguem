import type { CatalogLoaders } from "./index.ts";

export const SERVER_CATALOGS: CatalogLoaders = {
  ko: [() => import("@parkjin/agent-drivers/locales/ko.json"), () => import("./ko/shared.json"), () => import("./ko/server.json")],
};
