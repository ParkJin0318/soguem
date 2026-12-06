import { z } from "zod";
import { t } from "../i18n.ts";

export type BrowserReadiness = "ready" | "missing" | "failed";

export interface BrowserStatusValue {
  state: BrowserReadiness;
  title?: string;
  detail?: string;
  version?: string;
}

export interface BrowserTabView {
  id: string;
  title: string;
  url: string;
  active: boolean;
}

export interface BrowserSessionValue {
  tabs: BrowserTabView[];
  starting: boolean;
  trusted: boolean;
  host?: string;
  error?: string;
}

export interface BrowserDomainsValue {
  hosts: string[];
}

export const BROWSER_STATUS_TOPIC = "browser.status";
export const BROWSER_DOMAINS_TOPIC = "browser.domains";
export const BROWSER_SCREEN_STREAM = "browser.screen";
export const browserSessionTopic = (sessionID: string): string => `browser.session:${sessionID}`;
export const browserOpenTopic = (sessionID: string): string => `browser.open:${sessionID}`;

export const EMPTY_BROWSER_SESSION: BrowserSessionValue = { tabs: [], starting: false, trusted: true };

export const BROWSER_VIEWPORTS = [
  { id: "fit", get label() { return t("Fit to panel"); } },
  { id: "phone", get label() { return t({ message: "Phone", context: "browser" }); }, width: 390, height: 844 },
  { id: "tablet", get label() { return t("Tablet"); }, width: 820, height: 1180 },
  { id: "desktop", get label() { return t("Desktop"); }, width: 1280, height: 800 },
] as const satisfies readonly { id: string; label: string; width?: number; height?: number }[];
export type BrowserViewportID = (typeof BROWSER_VIEWPORTS)[number]["id"];

export function browserViewportLabel(id: BrowserViewportID): string {
  const viewport = BROWSER_VIEWPORTS.find((each) => each.id === id) ?? BROWSER_VIEWPORTS[0];
  return "width" in viewport ? `${viewport.label} ${viewport.width}×${viewport.height}` : viewport.label;
}

export interface BrowserPickedElement {
  url: string;
  selector: string;
  html: string;
  text: string;
}

export interface BrowserIntents {
  "browser.refresh": { args: Record<string, never>; reply: BrowserStatusValue };
  "browser.navigate": { args: { id: string; url: string }; reply: null };
  "browser.history": { args: { id: string; action: "back" | "forward" | "reload" }; reply: null };
  "browser.tab.new": { args: { id: string; url?: string }; reply: null };
  "browser.tab.select": { args: { id: string; tab: string }; reply: null };
  "browser.tab.close": { args: { id: string; tab: string }; reply: null };
  "browser.viewport": { args: { id: string; width: number; height: number; scale: number }; reply: null };
  "browser.pick": { args: { id: string }; reply: BrowserPickedElement | null };
  "browser.allowDomain": { args: { host: string; allow: boolean }; reply: null };
}

export const BROWSER_FRAME_TAG = 0x01;
export const BROWSER_FRAME_HEADER = 5;

export function browserFrame(width: number, height: number, jpeg: Uint8Array): Uint8Array {
  const bytes = new Uint8Array(BROWSER_FRAME_HEADER + jpeg.length);
  bytes[0] = BROWSER_FRAME_TAG;
  bytes[1] = (width >> 8) & 0xff;
  bytes[2] = width & 0xff;
  bytes[3] = (height >> 8) & 0xff;
  bytes[4] = height & 0xff;
  bytes.set(jpeg, BROWSER_FRAME_HEADER);
  return bytes;
}

export function decodeBrowserFrame(bytes: Uint8Array): { width: number; height: number; jpeg: Uint8Array } | null {
  if (bytes.length <= BROWSER_FRAME_HEADER || bytes[0] !== BROWSER_FRAME_TAG) return null;
  return {
    width: (bytes[1]! << 8) | bytes[2]!,
    height: (bytes[3]! << 8) | bytes[4]!,
    jpeg: bytes.subarray(BROWSER_FRAME_HEADER),
  };
}

export type BrowserNotice =
  | { type: "clipboard"; text: string }
  | { type: "error"; message: string };

const finite = z.number().finite();
const MODIFIERS = z.number().int().min(0).max(15).optional();

const browserInputSchema = z.discriminatedUnion("type", [
  z.object({
    type: z.literal("mouse"),
    event: z.enum(["mousePressed", "mouseReleased", "mouseMoved", "mouseWheel"]),
    x: finite, y: finite,
    button: z.enum(["none", "left", "middle", "right"]).optional(),
    buttons: z.number().int().min(0).max(31).optional(),
    clickCount: z.number().int().min(0).max(3).optional(),
    deltaX: finite.optional(), deltaY: finite.optional(),
    modifiers: MODIFIERS,
  }),
  z.object({
    type: z.literal("key"),
    event: z.enum(["keyDown", "rawKeyDown", "keyUp"]),
    key: z.string().max(32), code: z.string().max(32),
    text: z.string().max(8).optional(),
    keyCode: z.number().int().min(0).max(255),
    modifiers: MODIFIERS,
    commands: z.array(z.string().max(64)).max(4).optional(),
  }),
  z.object({ type: z.literal("text"), text: z.string().min(1).max(100_000) }),
  z.object({ type: z.literal("copy"), cut: z.boolean().optional() }),
  z.object({ type: z.literal("viewport"), width: z.number().int().min(200).max(4000), height: z.number().int().min(200).max(4000), scale: z.number().min(1).max(3) }),
]);
export type BrowserInput = z.infer<typeof browserInputSchema>;

export function parseBrowserInput(text: string): BrowserInput | null {
  try {
    const parsed = browserInputSchema.safeParse(JSON.parse(text));
    return parsed.success ? parsed.data : null;
  } catch {
    return null;
  }
}

export function browserAddress(input: string): string | null {
  const text = input.trim();
  if (text === "") return null;
  const scheme = /^[a-z][a-z0-9+.-]*:\/\//i.test(text) || /^(about|data|javascript|mailto|blob|file|chrome|view-source):/i.test(text);
  const withScheme = scheme
    ? text
    : /^([a-z0-9-]+\.)*(localhost|127\.0\.0\.1|\[::1\])(:\d+)?(\/|$)/i.test(text) ? `http://${text}` : `https://${text}`;
  try {
    const url = new URL(withScheme);
    if (url.protocol === "http:" || url.protocol === "https:") return url.toString();
    if (url.protocol === "about:" && url.href === "about:blank") return url.href;
    return null;
  } catch {
    return null;
  }
}

export function isLoopbackHost(host: string): boolean {
  const name = host.toLowerCase();
  return name === "localhost" || name === "127.0.0.1" || name === "[::1]" || name === "::1" || name.endsWith(".localhost");
}

export function isTrustedURL(url: string, allowed: readonly string[]): boolean {
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return false;
  }
  if (parsed.protocol === "about:" || parsed.protocol === "data:") return true;
  if (parsed.protocol !== "http:" && parsed.protocol !== "https:") return false;
  const host = parsed.hostname.toLowerCase();
  if (isLoopbackHost(host)) return true;
  return allowed.some((domain) => host === domain || host.endsWith(`.${domain}`));
}

export function hostOf(url: string): string | undefined {
  try {
    const host = new URL(url).hostname.toLowerCase();
    return host === "" ? undefined : host;
  } catch {
    return undefined;
  }
}
