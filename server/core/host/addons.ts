import type { BuiltinModuleID } from "../../../shared/catalog.ts";
import type { AppHost, AppModule } from "./host.ts";

export type AddonInstaller = (host: AppHost) => AppModule[];

export interface ServerAddons {
  modules: Readonly<Record<string, AddonInstaller>>;
  extensions: Readonly<Partial<Record<BuiltinModuleID, AddonInstaller>>>;
}
