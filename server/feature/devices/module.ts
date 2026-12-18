import { z } from "zod";
import type { AppHost, AppModule } from "../../core/host/host.ts";
import { ShellProcessRunner } from "../../core/data/process-runner.ts";
import { promptAsset, renderPrompt } from "@parkjin/agent-drivers";
import type { SessionEngine } from "../../core/session/engine.ts";
import type { SessionContribution, SessionExtension, SessionExtensionContext } from "../../core/session/extensions.ts";
import { DEVICE_SCREEN_STREAM } from "../../../shared/protocol/devices.ts";
import { AndroidDevices, androidSdk } from "./android.ts";
import { AndroidPhysical } from "./android-physical.ts";
import { findAdb } from "./adb.ts";
import type { DeviceBackend } from "./backend.ts";
import { DeviceCenter } from "./device-center.ts";
import { IosDevices } from "./ios.ts";
import { DEVICE_MCP_SERVER, deviceAutoAllowed, deviceMcpServer } from "./tools.ts";
import devicesText from "./prompts/devices.md" with { type: "text" };

const DEVICES_MODULE = "devices";
const DEVICES_PROMPT = promptAsset("devices", devicesText);

class DevicesExtension implements SessionExtension {
  readonly name = DEVICES_MODULE;

  constructor(private readonly center: DeviceCenter) {}

  contribute(context: SessionExtensionContext): SessionContribution {
    const sessionID = context.sessionID;
    if (sessionID === undefined) return {};
    return {
      mcpServers: { [DEVICE_MCP_SERVER]: deviceMcpServer(sessionID, this.center) },
      autoAllowWhen: (name, input) => deviceAutoAllowed(sessionID, this.center, name, input),
      systemPrompt: renderPrompt(DEVICES_PROMPT),
      environment: this.center.environment(),
    };
  }
}

export function install(host: AppHost, engine: SessionEngine, backends?: readonly DeviceBackend[]): AppModule {
  const runner = new ShellProcessRunner();
  const center = new DeviceCenter({
    backends: backends ?? [new IosDevices({ runner }), new AndroidDevices({ runner }), new AndroidPhysical({ runner, adb: () => findAdb(androidSdk()) })],
    publish: (topic, value) => host.publish(topic, value),
    emit: (topic, value) => host.emit(topic, value),
  });
  host.intent("devices.refresh", z.unknown(), async () => {
    await center.refresh();
    return null;
  });
  host.intent("devices.attach", z.object({ id: z.string(), device: z.string() }), ({ id, device }) => center.attach(id, device));
  host.intent("devices.detach", z.object({ id: z.string() }), ({ id }) => {
    center.detach(id);
    return null;
  });
  host.intent("devices.shutdown", z.object({ device: z.string() }), async ({ device }) => {
    await center.shutdown(device);
    return null;
  });
  host.intent("devices.record", z.object({ id: z.string(), action: z.enum(["start", "stop"]), closing: z.boolean().optional() }), async ({ id, action, closing }) => {
    if (action === "start") await center.startRecording(id);
    else await center.stopRecording(id, closing === true);
    return null;
  });
  host.intent("devices.screenshot", z.object({ id: z.string() }), async ({ id }) => {
    await center.saveScreenshot(id);
    return null;
  });
  host.intent("devices.dismiss", z.object({ id: z.string(), notice: z.string() }), ({ id, notice }) => {
    center.dismissSaved(id, notice);
    return null;
  });
  host.stream(DEVICE_SCREEN_STREAM, (params, peer) => center.openScreen(params, peer));
  return {
    name: DEVICES_MODULE,
    bootstrapped(): void {
      void center.refresh().catch(() => undefined);
      center.watch();
    },
    assembled(): void {
      engine.extend(new DevicesExtension(center));
    },
    shutdown(): void {
      engine.unextend(DEVICES_MODULE);
      center.close();
    },
  };
}
