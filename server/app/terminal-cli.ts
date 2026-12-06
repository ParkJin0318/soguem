import { existsSync } from "node:fs";
import { syncCliLink, terminalCliPath } from "../core/data/cli-link.ts";
import { liveSupportDirectory, serverCliPath, supportDirectory } from "../core/data/paths.ts";
import type { AppHost, AppModule } from "../core/host/host.ts";
import { errorMessage } from "../../shared/strings.ts";

export const TERMINAL_CLI_MODULE = "terminalCli";

export interface TerminalCliOptions {
  automatic?: boolean;
  dataDirectory?: string;
}

export function install(host: AppHost, options: TerminalCliOptions = {}): AppModule {
  const data = options.dataDirectory ?? supportDirectory();
  const automatic = options.automatic ?? data === liveSupportDirectory;
  const path = terminalCliPath(host.home);
  const target = serverCliPath(data);
  let reported: string | undefined;
  return {
    name: TERMINAL_CLI_MODULE,
    reload(): void {
      if (!automatic || !existsSync(target)) return;
      try {
        const result = syncCliLink(path, target);
        const line = result.failed !== undefined ? `맞추지 못했습니다: ${result.failed}`
          : result.state === "blocked" ? `${path} 에 ${result.found ?? "다른 것"}이 있어 두었습니다 — 서버의 CLI 는 ${target}` : undefined;
        if (result.changed) console.log(`[cli] 터미널의 soguem 를 서버의 CLI 로 링크했습니다 — ${path} → ${target}`);
        if (line !== undefined && line !== reported) console.error(`[cli] ${line}`);
        reported = line;
      } catch (error) {
        console.error(`[cli] 터미널의 soguem 링크를 맞추지 못했습니다: ${errorMessage(error)}`);
      }
    },
  };
}
