import { createToolServer, tool, type AppToolServer } from "../../../drivers/index.ts";
import { z } from "zod";
import { DEVICE_BUTTONS } from "../../../shared/protocol/devices.ts";
import { errorMessage } from "../../../shared/strings.ts";
import type { DeviceCenter } from "./device-center.ts";

export const DEVICE_MCP_SERVER = "device";

type Content = { type: "text"; text: string } | { type: "image"; data: string; mimeType: string };
const result = (content: Content[], isError = false) => ({ content, isError });
const text = (value: string, isError = false) => result([{ type: "text", text: value }], isError);

const toolName = (name: string) => `mcp__${DEVICE_MCP_SERVER}__${name}`;
const READ_TOOLS = new Set(["device_list", "device_detach", "device_screenshot", "device_inspect"].map(toolName));
const DRIVE_TOOLS = new Set(["device_tap", "device_swipe", "device_type", "device_button", "device_open_url", "device_launch"].map(toolName));

export function deviceAutoAllowed(sessionID: string, center: DeviceCenter, name: string, input?: unknown): boolean {
  if (name === toolName("device_screenshot") && typeof input === "object" && input !== null && (input as { save?: unknown }).save === true) return false;
  if (READ_TOOLS.has(name)) return true;
  if (!DRIVE_TOOLS.has(name)) return false;
  return center.session(sessionID).device?.physical !== true;
}

const COORDINATES = "Coordinates are pixels of the image device_screenshot returns for this device.";

async function guarded(run: () => Promise<ReturnType<typeof result>>): Promise<ReturnType<typeof result>> {
  try {
    return await run();
  } catch (error) {
    return text(errorMessage(error), true);
  }
}

export function deviceMcpServer(sessionID: string, center: DeviceCenter): AppToolServer {
  return createToolServer({
    name: DEVICE_MCP_SERVER,
    version: "1.0.0",
    tools: [
      tool("device_list", "List the Android emulators, iOS simulators and Android devices connected over USB or Wi-Fi adb, whether each is usable, and which one is attached to this session.", {}, () => guarded(async () => {
        const value = await center.refresh();
        const attached = center.session(sessionID).device?.id;
        const lines = [
          ...value.devices.map((device) => `- ${device.name}${device.detail !== undefined ? ` (${device.detail})` : ""} [${device.id}] ${device.power}${device.reason !== undefined ? ` (${device.reason})` : ""}${device.id === attached ? " — attached" : ""}`),
          ...value.unavailable.map((entry) => `${entry.platform} is unavailable: ${entry.reason}`),
        ];
        return text(lines.length === 0 ? "No devices." : lines.join("\n"));
      })),
      tool("device_attach", "Attach an emulator, simulator or connected Android device to this session and show it live in the panel next to the conversation, booting an emulator or simulator first if needed (this can take a minute). Call it before building or running a mobile app so the user can watch. Name a device from device_list (its name or id), or pass \"ios\" or \"android\"; leave it out to use the one booted device.", {
        device: z.string().optional().describe("Device name or id from device_list, or \"ios\" / \"android\""),
      }, (args) => guarded(async () => {
        const value = await center.attach(sessionID, args.device);
        const device = value.device;
        const target = center.target(sessionID);
        const shot = await target.backend.screenshot(target.id).catch(() => undefined);
        return text(`Attached ${device?.name ?? "the device"}${device?.detail !== undefined ? ` (${device.detail})` : ""}. It is showing in the panel.${shot !== undefined ? ` device_screenshot images are ${shot.width}×${shot.height}; ${COORDINATES}` : ""}`);
      }), { alwaysLoad: true }),
      tool("device_detach", "Detach the device from this session and close its panel. The device keeps running.", {}, () => guarded(async () => {
        center.detach(sessionID);
        return text("Detached.");
      })),
      tool("device_screenshot", `Take a screenshot of the attached device as the user sees it. ${COORDINATES}`, {
        save: z.boolean().optional().describe("Also save a full-resolution PNG to ~/Downloads and return its path"),
      }, (args) => guarded(async () => {
        const target = center.target(sessionID);
        const saved = args.save === true ? await center.saveScreenshot(sessionID) : undefined;
        const shot = await target.backend.screenshot(target.id);
        return result([
          { type: "image", data: Buffer.from(shot.png).toString("base64"), mimeType: "image/png" },
          { type: "text", text: `${target.device.name}: ${shot.width}×${shot.height}${saved !== undefined ? `. Saved to ${saved}` : ""}` },
        ]);
      })),
      tool("device_record", "Record the attached device's screen, for example to share a flow with others. start begins; stop saves an MP4 to ~/Downloads and returns its path. The panel shows the recording.", {
        action: z.enum(["start", "stop"]),
      }, (args) => guarded(async () => {
        if (args.action === "start") {
          await center.startRecording(sessionID);
          return text("Recording. Call device_record with action stop to save it.");
        }
        const outcome = await center.stopRecording(sessionID);
        if (outcome === undefined) {
          const last = center.lastRecording(sessionID);
          return text(last === undefined ? "No recording is running." : `No recording is running. The last one ended: ${last.title}${last.detail !== undefined ? ` — ${last.detail}` : ""}${last.path !== undefined ? ` (${last.path})` : ""}`);
        }
        return text(`Saved the recording to ${outcome.files.join(", ")}.${outcome.note !== undefined ? ` ${outcome.note}` : ""}`);
      })),
      tool("device_inspect", `List the on-screen elements of the attached device (accessibility tree on iOS, UI hierarchy on Android) with their text and center coordinates. ${COORDINATES}`, {}, () => guarded(async () => {
        const target = center.target(sessionID);
        return text(await target.backend.inspect(target.id));
      })),
      tool("device_tap", `Tap a point on the attached device. ${COORDINATES}`, {
        x: z.number(), y: z.number(),
      }, (args) => guarded(async () => {
        const target = center.target(sessionID);
        await target.backend.tap(target.id, args.x, args.y);
        return text(`Tapped (${args.x}, ${args.y}).`);
      })),
      tool("device_swipe", `Drag one finger from a point to another on the attached device — scroll, swipe between pages, pull to refresh. ${COORDINATES}`, {
        fromX: z.number(), fromY: z.number(), toX: z.number(), toY: z.number(),
        durationMs: z.number().int().min(50).max(5000).optional().describe("Default 300"),
      }, (args) => guarded(async () => {
        const target = center.target(sessionID);
        await target.backend.swipe(target.id, { x: args.fromX, y: args.fromY }, { x: args.toX, y: args.toY }, args.durationMs ?? 300);
        return text(`Swiped (${args.fromX}, ${args.fromY}) → (${args.toX}, ${args.toY}).`);
      })),
      tool("device_type", "Type text into the focused field of the attached device. Tap the field first.", {
        text: z.string().min(1).max(5000),
      }, (args) => guarded(async () => {
        const target = center.target(sessionID);
        await target.backend.typeText(target.id, args.text);
        return text("Typed.");
      })),
      tool("device_button", "Press a hardware button on the attached device. back is Android only.", {
        button: z.enum(DEVICE_BUTTONS),
      }, (args) => guarded(async () => {
        const target = center.target(sessionID);
        await target.backend.press(target.id, args.button);
        return text(`Pressed ${args.button}.`);
      })),
      tool("device_open_url", "Open a URL or deep link on the attached device.", {
        url: z.string().min(1),
      }, (args) => guarded(async () => {
        const target = center.target(sessionID);
        await target.backend.openURL(target.id, args.url);
        return text(`Opened ${args.url}.`);
      })),
      tool("device_launch", "Launch an installed app on the attached device: its bundle id on iOS, its package name (or package/activity) on Android.", {
        app: z.string().min(1),
      }, (args) => guarded(async () => {
        const target = center.target(sessionID);
        await target.backend.launch(target.id, args.app);
        return text(`Launched ${args.app}.`);
      })),
    ],
  });
}
