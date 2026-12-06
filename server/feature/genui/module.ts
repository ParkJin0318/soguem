import { existsSync } from "node:fs";
import { join } from "node:path";
import type { SessionEngine } from "../../core/session/engine.ts";
import type { SessionContribution, SessionExtension } from "../../core/session/extensions.ts";
import type { AppModule } from "../../core/host/host.ts";
import type { BaseServices } from "../../core/host/services.ts";
import { GENUI_ALLOWED_TOOLS, GENUI_MCP_SERVER } from "../../../shared/session/generated-ui.ts";
import { genuiMcpServer } from "./tools.ts";

const GENUI_MODULE = "genui";
export const GENUI_PACK = "soguem-genui";

export interface GenuiExtensionInit {
  pluginDirectory?: string;
}

export class GenuiExtension implements SessionExtension {
  readonly name = GENUI_MODULE;

  constructor(private readonly init: GenuiExtensionInit = {}) {}

  contribute(): SessionContribution {
    const { pluginDirectory } = this.init;
    return {
      mcpServers: { [GENUI_MCP_SERVER]: genuiMcpServer() },
      autoAllow: GENUI_ALLOWED_TOOLS,
      ...(pluginDirectory !== undefined ? { pluginDirs: [pluginDirectory] } : {}),
    };
  }
}

export function install(engine: SessionEngine): AppModule {
  return {
    name: GENUI_MODULE,
    assembled(services: BaseServices): void {
      const pack = join(services.packsRoot, GENUI_PACK);
      engine.extend(new GenuiExtension(existsSync(pack) ? { pluginDirectory: pack } : {}));
    },
    shutdown(): void {
      engine.unextend(GENUI_MODULE);
    },
  };
}
