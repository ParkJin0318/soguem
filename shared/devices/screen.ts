import { z } from "zod";
import type { DeviceButton } from "../protocol/devices.ts";
import { DEVICE_BUTTONS } from "../protocol/devices.ts";

export const ScreenTag = {
  config: 0x01,
  key: 0x02,
  delta: 0x03,
  jpeg: 0x04,
  png: 0x05,
  rgb: 0x10,
} as const;

export type ScreenNotice =
  | { type: "screen"; width: number; height: number }
  | { type: "error"; message: string };

const point = { x: z.number().min(0).max(1), y: z.number().min(0).max(1) };

const screenInputSchema = z.discriminatedUnion("type", [
  z.object({ type: z.literal("touch"), phase: z.enum(["down", "move", "up"]), ...point }),
  z.object({ type: z.literal("scroll"), ...point, dx: z.number(), dy: z.number() }),
  z.object({
    type: z.literal("key"), key: z.string().max(32), code: z.string().max(32),
    modifiers: z.array(z.enum(["shift", "control", "option", "command"])).max(4),
  }),
  z.object({ type: z.literal("text"), text: z.string().min(1).max(10_000) }),
  z.object({ type: z.literal("button"), button: z.enum(DEVICE_BUTTONS) }),
]);

export type ScreenInput = z.infer<typeof screenInputSchema>;
export type ScreenModifier = Extract<ScreenInput, { type: "key" }>["modifiers"][number];
export type { DeviceButton };

export function parseScreenInput(text: string): ScreenInput | null {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return null;
  }
  const parsed = screenInputSchema.safeParse(value);
  return parsed.success ? parsed.data : null;
}

export function screenFrame(tag: number, payload: Uint8Array): Uint8Array {
  const out = new Uint8Array(payload.length + 1);
  out[0] = tag;
  out.set(payload, 1);
  return out;
}

export function rgbFrame(width: number, height: number, pixels: Uint8Array): Uint8Array {
  const out = new Uint8Array(pixels.length + 5);
  out[0] = ScreenTag.rgb;
  out[1] = (width >> 8) & 0xff;
  out[2] = width & 0xff;
  out[3] = (height >> 8) & 0xff;
  out[4] = height & 0xff;
  out.set(pixels, 5);
  return out;
}

export type DecodedScreenFrame =
  | { kind: "config"; description: Uint8Array; codec: string }
  | { kind: "key" | "delta" | "jpeg" | "png"; data: Uint8Array }
  | { kind: "rgb"; width: number; height: number; pixels: Uint8Array };

export function decodeScreenFrame(bytes: Uint8Array): DecodedScreenFrame | null {
  if (bytes.length < 1) return null;
  const body = bytes.subarray(1);
  switch (bytes[0]) {
    case ScreenTag.config: {
      const codec = avcCodec(body);
      return codec === null ? null : { kind: "config", description: body, codec };
    }
    case ScreenTag.key: return { kind: "key", data: body };
    case ScreenTag.delta: return { kind: "delta", data: body };
    case ScreenTag.jpeg: return { kind: "jpeg", data: body };
    case ScreenTag.png: return { kind: "png", data: body };
    case ScreenTag.rgb: {
      if (body.length < 4) return null;
      const width = (body[0]! << 8) | body[1]!;
      const height = (body[2]! << 8) | body[3]!;
      const pixels = body.subarray(4);
      return pixels.length === width * height * 3 ? { kind: "rgb", width, height, pixels } : null;
    }
    default: return null;
  }
}

export function avcCodec(description: Uint8Array): string | null {
  if (description.length < 4 || description[0] !== 1) return null;
  const hex = (value: number) => value.toString(16).padStart(2, "0");
  return `avc1.${hex(description[1]!)}${hex(description[2]!)}${hex(description[3]!)}`;
}

export function rgbToRgba(pixels: Uint8Array, reuse?: Uint8ClampedArray): Uint8ClampedArray {
  const count = pixels.length / 3;
  const out = reuse !== undefined && reuse.length === count * 4 ? reuse : new Uint8ClampedArray(count * 4);
  for (let source = 0, target = 0; source < pixels.length; source += 3, target += 4) {
    out[target] = pixels[source]!;
    out[target + 1] = pixels[source + 1]!;
    out[target + 2] = pixels[source + 2]!;
    out[target + 3] = 255;
  }
  return out;
}
