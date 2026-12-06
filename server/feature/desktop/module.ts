import { z } from "zod";
import type { AppHost, AppModule } from "../../core/host/host.ts";
import { ShellProcessRunner } from "../../core/data/process-runner.ts";
import { promptAsset, renderPrompt } from "../../../drivers/index.ts";
import type { SessionEngine } from "../../core/session/engine.ts";
import type { SessionContribution, SessionExtension, SessionExtensionContext } from "../../core/session/extensions.ts";
import { desktopBinary, desktopStateRoot } from "./binary.ts";
import { DesktopCenter } from "./center.ts";
import { DesktopCli, type DesktopRunning } from "./cli.ts";
import { desktopGate } from "./gate.ts";
import { DESKTOP_MCP_SERVER, desktopAutoAllowed, desktopMcpServer } from "./tools.ts";
import desktopText from "./prompts/desktop.md" with { type: "text" };

export const DESKTOP_MODULE = "desktop";
const DESKTOP_PROMPT = promptAsset("desktop", desktopText);

export interface DesktopSeams {
  cli: DesktopRunning;
  executableOf(pid: number): Promise<string | undefined>;
  alive(pid: number): boolean;
}

export class DesktopExtension implements SessionExtension {
  readonly name = DESKTOP_MODULE;

  constructor(private readonly center: DesktopCenter, private readonly available: () => boolean) {}

  contribute(context: SessionExtensionContext): SessionContribution {
    const sessionID = context.sessionID;
    if (sessionID === undefined || !this.available()) return {};
    this.center.track(sessionID, [context.cwd, context.worktreeOf].filter((root) => root !== undefined));
    return {
      mcpServers: { [DESKTOP_MCP_SERVER]: desktopMcpServer(sessionID, this.center) },
      gates: [desktopGate(sessionID, this.center)],
      autoAllowWhen: (name, input) => desktopAutoAllowed(sessionID, this.center, name, input),
      systemPrompt: renderPrompt(DESKTOP_PROMPT),
    };
  }

  retain(ids: ReadonlySet<string>): void {
    this.center.retain(ids);
  }
}

function processAlive(pid: number): boolean {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    return (error as { code?: string }).code === "EPERM";
  }
}

export function install(host: AppHost, engine: SessionEngine, seams: Partial<DesktopSeams> = {}): AppModule {
  const runner = new ShellProcessRunner();
  const dataDirectory = host.dataDirectory;
  const binary = (): string | undefined => (dataDirectory === undefined ? undefined : desktopBinary(dataDirectory));
  const center = new DesktopCenter({
    cli: seams.cli ?? new DesktopCli({
      binary,
      home: dataDirectory === undefined ? "" : desktopStateRoot(dataDirectory),
      runner,
    }),
    publish: (topic, value) => host.publish(topic, value),
    emit: (topic, value) => host.emit(topic, value),
    executableOf: seams.executableOf ?? (async (pid) => {
      const result = await runner.run("/bin/ps", ["-o", "comm=", "-p", String(pid)], { timeout: 10 });
      const path = result.stdout.trim();
      return result.exitCode === 0 && path !== "" ? path : undefined;
    }),
    alive: seams.alive ?? processAlive,
  });
  host.intent("desktop.refresh", z.unknown(), () => center.refreshStatus());
  host.intent("desktop.apps", z.object({ id: z.string() }), ({ id }) => center.choices(id));
  host.intent("desktop.attach", z.object({ id: z.string(), app: z.string() }), async ({ id, app }) => {
    await center.attach(id, app);
    return center.session(id);
  });
  host.intent("desktop.detach", z.object({ id: z.string(), app: z.string() }), ({ id, app }) => {
    center.detach(id, app);
    return null;
  });
  host.intent("desktop.cursor", z.object({ id: z.string(), on: z.boolean() }), async ({ id, on }) => {
    await center.setCursor(id, on);
    return null;
  });
  return {
    name: DESKTOP_MODULE,
    bootstrapped(): void {
      void center.sweep().catch(() => undefined).then(() => center.refreshStatus()).catch(() => undefined);
    },
    assembled(): void {
      engine.extend(new DesktopExtension(center, () => seams.cli !== undefined || binary() !== undefined));
      void center.refreshStatus().catch(() => undefined);
    },
    async shutdown(): Promise<void> {
      engine.unextend(DESKTOP_MODULE);
      await center.close();
    },
  };
}
