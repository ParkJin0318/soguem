import type { AppHost, AppModule } from "../host/host.ts";
import { gatewayOn, type Gateway } from "./gateway.ts";
import { register as system } from "./system.ts";
import { register as wiki } from "./wiki.ts";

export const GATEWAY_MODULE = "gateway";

export const GATEWAY_NAMESPACES: readonly ((gateway: Gateway, host: AppHost) => void)[] = [
  wiki, system,
];

export function install(host: AppHost): AppModule {
  const gateway = gatewayOn(host);
  for (const register of GATEWAY_NAMESPACES) register(gateway, host);
  return { name: GATEWAY_MODULE };
}
