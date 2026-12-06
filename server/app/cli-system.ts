import { existsSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { z } from "zod";
import { SYSTEM_OPERATIONS as OPS, type ServerLeaving, type ServerStatus } from "../../tools/src/app/gateway/system.ts";
import { WtError } from "../../shared/protocol/cli-errors.ts";
import { toISO } from "../../shared/time.ts";
import type { AppHost, AppModule } from "../core/host/host.ts";
import { confirmOrPreview, gatewayOn, type Gateway } from "../core/gateway/gateway.ts";
import { serverLabel, supportDirectory } from "../core/data/paths.ts";
import { ShellProcessRunner, succeeded } from "../core/data/process-runner.ts";
import { runtimeBuild } from "./service.ts";

export const CLI_SYSTEM_MODULE = "cliSystem";

const LEAVE_DELAY_MS = 100;

export interface CliSystemSeams {
  loaded(domain: string): Promise<boolean>;
  stop(): void;
  restart(host: AppHost): boolean;
  launchAgents: string;
  uid: number;
  build(): string | undefined;
  startedAt: string;
}

function realSeams(): CliSystemSeams {
  const runner = new ShellProcessRunner();
  return {
    loaded: async (domain) => succeeded(await runner.run("/bin/launchctl", ["print", domain], { timeout: 10 })),
    stop: () => void setTimeout(() => process.kill(process.pid, "SIGTERM"), LEAVE_DELAY_MS),
    restart: (host) => host.restart(),
    launchAgents: join(homedir(), "Library", "LaunchAgents"),
    uid: process.getuid?.() ?? 501,
    build: () => {
      const main = process.argv[1];
      return main !== undefined && main.endsWith("main.js") && existsSync(join(dirname(main), "bundle.json")) ? runtimeBuild(main) : undefined;
    },
    startedAt: toISO(new Date(Date.now() - process.uptime() * 1000)),
  };
}

export function cliSystemOperations(given: Partial<CliSystemSeams> = {}): (gateway: Gateway, host: AppHost) => void {
  return (gateway, host) => {
    const seams = { ...realSeams(), ...given };
    const label = (): string => serverLabel(supportDirectory());

    gateway.op(OPS.serverStatus, z.object({}), async (): Promise<ServerStatus> => {
      const home = supportDirectory();
      const name = serverLabel(home);
      const build = seams.build();
      return {
        label: name,
        installed: existsSync(join(seams.launchAgents, `${name}.plist`)),
        loaded: await seams.loaded(`gui/${seams.uid}/${name}`),
        home,
        reachable: true,
        pid: process.pid,
        attended: host.clients.attended,
        startedAt: seams.startedAt,
        ...(build === undefined ? {} : { build }),
      };
    });

    gateway.op(OPS.serverStop, z.object({ confirm: z.boolean().optional() }), ({ confirm }): ServerLeaving => {
      confirmOrPreview(confirm, "서버 내리기 — 도는 세션·녹음 정리가 끊긴다", label());
      seams.stop();
      return { label: label(), pid: process.pid };
    });

    gateway.op(OPS.serverRestart, z.object({ confirm: z.boolean().optional() }), ({ confirm }): ServerLeaving => {
      confirmOrPreview(confirm, "서버 다시 띄우기 — 도는 세션·녹음 정리가 끊긴다", label());
      if (!seams.restart(host)) {
        throw new WtError("이 서버는 스스로 다시 뜰 수 없습니다.", { hint: "launchd 가 띄운 서버가 아닙니다 — 띄운 쪽에서 내리고 다시 띄우세요." });
      }
      return { label: label(), pid: process.pid };
    });
  };
}

export function install(host: AppHost): AppModule {
  cliSystemOperations()(gatewayOn(host), host);
  return { name: CLI_SYSTEM_MODULE };
}
