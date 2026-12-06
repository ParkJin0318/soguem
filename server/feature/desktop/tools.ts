import { createToolServer, tool, toolText, type AppTool, type AppToolServer, type ToolResult } from "../../../drivers/index.ts";
import { z } from "zod";
import { errorMessage } from "../../../shared/strings.ts";
import { t } from "../../../shared/i18n.ts";
import { desktopArgs, type DesktopEnvelope } from "./cli.ts";
import type { AttachedApp, DesktopCenter } from "./center.ts";

export const DESKTOP_MCP_SERVER = "desktop";

const fullName = (name: string): string => `mcp__${DESKTOP_MCP_SERVER}__${name}`;

const RESULT_LIMIT = 60_000;
const TOO_LARGE = (size: number): string =>
  `The result is ${size} characters, too large to return. Narrow it: pass skeleton: true to map the app and then root: <ref> to drill into one region; `
  + "interactive_only and compact drop static and wrapper nodes; desktop_find returns only the matching elements.";

const REF = z.string().regex(/^@[A-Za-z0-9]+:e\d+$/, "Use a qualified ref (@<snapshot_id>:eN) exactly as desktop_snapshot or desktop_find printed it");
const APP = z.string().min(1).optional().describe("Name of an attached app. Leave it out when exactly one app is attached");
const TIMEOUT = z.number().int().min(0).max(120_000).optional();
const SURFACES = ["window", "focused", "menu", "menubar", "sheet", "popover", "alert", "menu-bar-extras"] as const;

type Shape = z.ZodRawShape;

interface RefActionSpec {
  name: string;
  command: string;
  description: string;
  verb: string;
  extra?: Shape;
  build?: (args: Record<string, unknown>) => { options?: Record<string, string | number | boolean | undefined>; positionals?: string[]; note?: string };
}

const REF_TIMEOUT = "Maximum wait in milliseconds for the ref to resolve and become actionable (default 5000)";

const REF_ACTIONS: readonly RefActionSpec[] = [
  { name: "click", command: "click", get verb() { return t("Click"); }, description: "Click an element through its accessibility press action. Headless: it does not take focus or move the pointer." },
  { name: "double_click", command: "double-click", get verb() { return t("Double-click"); }, description: "Double-click an element. Works only where the element offers an open action (AXOpen); otherwise it returns POLICY_DENIED and you should use another control." },
  { name: "right_click", command: "right-click", get verb() { return t("Right-click"); }, description: "Open an element's context menu. Then read it with desktop_snapshot surface: \"menu\"." },
  {
    name: "type", command: "type", get verb() { return t("Type"); },
    description: "Insert text into a text field. It is inserted at once unless interval_ms is set.",
    extra: {
      text: z.string().max(20_000).describe("Text to type"),
      interval_ms: z.number().int().min(1).max(2000).optional().describe("Type one keystroke every N ms instead of inserting the text at once"),
    },
    build: (args) => ({ options: { interval_ms: args.interval_ms as number | undefined }, positionals: [String(args.text)], note: t("{count, plural, one {# character} other {# characters}}", { count: String(args.text).length }) }),
  },
  {
    name: "set_value", command: "set-value", get verb() { return t("Set value"); },
    description: "Set an element's value directly through its accessibility attribute (sliders, steppers, fields that reject typing).",
    extra: { value: z.string().max(20_000).describe("Value to set") },
    build: (args) => ({ positionals: [String(args.value)], note: t("{count, plural, one {# character} other {# characters}}", { count: String(args.value).length }) }),
  },
  { name: "clear", command: "clear", get verb() { return t({ message: "Clear", context: "desktop" }); }, description: "Clear a text field." },
  { name: "focus", command: "focus", get verb() { return t("Focus"); }, description: "Give an element keyboard focus inside its app, without bringing the app forward." },
  {
    name: "select", command: "select", get verb() { return t("Select"); },
    description: "Select an option in a list, pop-up button or combo box by its visible name.",
    extra: { value: z.string().min(1).max(2000).describe("Option to select") },
    build: (args) => ({ positionals: [String(args.value)], note: t("\"{value}\"", { value: String(args.value).slice(0, 40) }) }),
  },
  { name: "toggle", command: "toggle", get verb() { return t("Toggle"); }, description: "Toggle a switch or checkbox." },
  { name: "check", command: "check", get verb() { return t({ message: "Check", context: "desktop" }); }, description: "Check a checkbox. A checkbox that is already checked stays checked." },
  { name: "uncheck", command: "uncheck", get verb() { return t("Uncheck"); }, description: "Uncheck a checkbox. A checkbox that is already unchecked stays unchecked." },
  { name: "expand", command: "expand", get verb() { return t("Expand"); }, description: "Expand a disclosure, tree row or section." },
  { name: "collapse", command: "collapse", get verb() { return t("Collapse"); }, description: "Collapse a disclosure, tree row or section." },
  {
    name: "scroll", command: "scroll", get verb() { return t("Scroll"); },
    description: "Scroll a scrollable element.",
    extra: {
      direction: z.enum(["up", "down", "left", "right"]).optional().describe("Default down"),
      amount: z.number().int().min(1).max(100).optional().describe("Scroll units, default 3"),
    },
    build: (args) => ({ options: { direction: args.direction as string | undefined, amount: args.amount as number | undefined }, note: String(args.direction ?? "down") }),
  },
  { name: "scroll_to", command: "scroll-to", get verb() { return t("Scroll into view"); }, description: "Scroll an element into view." },
];

const READ_TOOLS = new Set([
  "desktop_list_apps", "desktop_detach", "desktop_skills_get", "desktop_snapshot", "desktop_find", "desktop_get", "desktop_is",
  "desktop_list_windows", "desktop_list_surfaces", "desktop_wait",
].map(fullName));
const REF_ACTION_TOOLS = new Set(REF_ACTIONS.map((spec) => fullName(`desktop_${spec.name}`)));
const APP_ACTION_TOOLS = new Set(["desktop_press", "desktop_close_app"].map(fullName));
const ATTACH_TOOL = fullName("desktop_attach");

export function isDesktopAction(toolName: string): boolean {
  return REF_ACTION_TOOLS.has(toolName) || APP_ACTION_TOOLS.has(toolName);
}

export function desktopActionTarget(sessionID: string, center: DesktopCenter, toolName: string, input: unknown): AttachedApp | undefined {
  const args = typeof input === "object" && input !== null ? input as Record<string, unknown> : {};
  try {
    if (REF_ACTION_TOOLS.has(toolName)) return typeof args.ref_id === "string" ? center.refOwner(sessionID, args.ref_id) : undefined;
    if (APP_ACTION_TOOLS.has(toolName)) return center.scope(sessionID, typeof args.app === "string" ? args.app : undefined);
  } catch {
    return undefined;
  }
  return undefined;
}

export function desktopAutoAllowed(sessionID: string, center: DesktopCenter, name: string, input?: unknown): boolean {
  if (READ_TOOLS.has(name)) return true;
  if (name !== ATTACH_TOOL) return false;
  const args = typeof input === "object" && input !== null ? input as { app?: unknown; activate?: unknown } : {};
  return typeof args.app === "string" && args.activate !== true && center.attached(sessionID, args.app) !== undefined;
}

function reply(envelope: DesktopEnvelope): ToolResult {
  const text = JSON.stringify(envelope);
  return text.length > RESULT_LIMIT ? toolText(TOO_LARGE(text.length), true) : toolText(text, !envelope.ok);
}

async function guarded(run: () => Promise<ToolResult>): Promise<ToolResult> {
  try {
    return await run();
  } catch (error) {
    return toolText(errorMessage(error), true);
  }
}

const seconds = (ms: number | undefined, fallback: number): number => Math.ceil((ms ?? fallback) / 1000) + 15;

function describeApp(app: AttachedApp): string {
  return `${app.name}${app.development ? " (a build from this session's folder: actions follow the permission mode)" : " (actions ask the user each time)"}${app.running ? "" : " — not running"}`;
}

export function desktopMcpServer(sessionID: string, center: DesktopCenter): AppToolServer {
  const read = async (app: AttachedApp, args: string[], timeout?: number): Promise<ToolResult> => {
    const envelope = await center.run(sessionID, args, timeout === undefined ? {} : { timeout });
    center.remember(sessionID, app, envelope);
    return reply(envelope);
  };

  const refActions: AppTool[] = REF_ACTIONS.map((spec) => tool(
    `desktop_${spec.name}`, spec.description,
    { ref_id: REF.describe("Qualified ref from desktop_snapshot or desktop_find (@<snapshot_id>:eN)"), ...spec.extra, timeout_ms: TIMEOUT.describe(REF_TIMEOUT) },
    (input) => guarded(async () => {
      const args = input as Record<string, unknown>;
      const ref = String(args.ref_id);
      const app = center.refOwner(sessionID, ref);
      const built = spec.build?.(args) ?? {};
      const label = [spec.verb, center.refLabel(sessionID, ref), built.note].filter((part) => part !== undefined && part !== "").join(" · ");
      let envelope: DesktopEnvelope;
      try {
        envelope = await center.run(
          sessionID,
          desktopArgs([spec.command], { ...built.options, timeout_ms: args.timeout_ms as number | undefined }, [ref, ...(built.positionals ?? [])]),
          { timeout: seconds(args.timeout_ms as number | undefined, 5000) + (typeof args.text === "string" ? Math.ceil(args.text.length * 0.05) : 0) },
        );
      } catch (error) {
        center.noteAction(sessionID, { label, app: app.name }, { failure: errorMessage(error) });
        throw error;
      }
      center.noteAction(sessionID, { label, app: app.name }, envelope);
      return reply(envelope);
    }),
  ));

  return createToolServer({
    name: DESKTOP_MCP_SERVER,
    version: "1.0.0",
    instructions: "Reads and operates macOS apps through the accessibility tree (agent-desktop). Attach an app with desktop_attach first; only attached apps can be read or operated. "
      + "Read desktop_skills_get (name \"desktop\", then \"macos\") before the first use: its examples use CLI syntax, and each command is the tool of the same name with the same arguments.",
    tools: [
      tool("desktop_attach", "Attach a macOS app to this session so you can read and operate its UI through the accessibility tree (no screenshots, no pixel coordinates). Only attached apps can be read or operated, and the user sees which apps are attached. Pass the app's name as desktop_list_apps prints it, a bundle id, or the path of an .app bundle you built; an app that is not running is launched in the background without taking focus. Call this before desktop_snapshot.", {
        app: z.string().min(1).describe("App name from desktop_list_apps, bundle id (com.example.App), or path to an .app bundle"),
        activate: z.boolean().optional().describe("Bring the app forward and wait for a window. This takes the user's focus; use it only when the app shows no window otherwise"),
      }, (args) => guarded(async () => {
        const outcome = await center.attach(sessionID, args.app, { announce: true, ...(args.activate === true ? { activate: true } : {}) });
        const windows = outcome.windows.length === 0
          ? "It has no window yet: wait with desktop_wait window, or attach again with activate: true."
          : `Windows: ${outcome.windows.map((window) => `${window.id} "${window.title}"`).join(", ")}.`;
        return toolText(`${outcome.launched ? "Launched and attached" : "Attached"} ${describeApp(outcome.app)}. ${windows} Use this name as app.`);
      }), { alwaysLoad: true }),
      tool("desktop_detach", "Detach an app from this session. The app keeps running; its refs stop working.", {
        app: z.string().min(1).optional().describe("Attached app name. Leave it out to detach every app"),
      }, (args) => guarded(async () => {
        const removed = center.detach(sessionID, args.app);
        return toolText(removed.length === 0 ? "Nothing was attached under that name." : `Detached ${removed.map((app) => app.name).join(", ")}.`);
      })),
      tool("desktop_list_apps", "List the running apps that have windows, and which of them are attached to this session.", {}, () => guarded(async () => {
        const choices = await center.choices(sessionID);
        const attached = center.session(sessionID).apps;
        const lines = [
          ...choices.map((choice) => `- ${choice.name}${choice.attached ? " — attached" : ""}`),
          ...attached.filter((app) => !app.running).map((app) => `- ${app.name} — attached, not running`),
        ];
        return toolText(lines.length === 0 ? "No apps with windows are running." : lines.join("\n"));
      })),
      tool("desktop_skills_get", "Read the guide that ships inside agent-desktop, version-matched: \"desktop\" is the observe-act-verify loop, refs and retry rules; \"macos\" is what differs on this OS. Read both before the first use. Examples use CLI syntax: `agent-desktop snapshot --app Finder -i` is desktop_snapshot with { app: \"Finder\", interactive_only: true }. Global flags (--session, --headed, --wait-for) and commands that have no tool here are not available.", {
        name: z.enum(["desktop", "macos"]).describe("Which guide"),
        reference: z.string().min(1).max(100).optional().describe("A reference file the guide names, e.g. workflows or troubleshooting. Omit for the main guide"),
      }, (args) => guarded(async () => {
        const envelope = await center.plain(desktopArgs(["skills", "get"], {}, [args.name, ...(args.reference !== undefined ? [args.reference] : [])]));
        const content = envelope.ok && typeof (envelope.data as { content?: unknown } | null)?.content === "string" ? (envelope.data as { content: string }).content : undefined;
        return content !== undefined ? toolText(content) : reply(envelope);
      })),
      tool("desktop_snapshot", "Capture an attached app's accessibility tree as JSON, with a ref for every element you can act on. Refs belong to this snapshot and go stale when the UI changes. For a dense app (Electron, browsers) map it first with skeleton: true, interactive_only: true, compact: true, then drill into one region with root.", {
        app: APP,
        window_id: z.string().min(1).optional().describe("Scope to one window (from desktop_list_windows). Needed when the app has several windows"),
        root: REF.optional().describe("Start from this ref instead of the window root. Adds refs to the same snapshot id"),
        surface: z.enum(SURFACES).optional().describe("Surface to capture instead of the window: a menu, sheet, alert or popover that is open, or the app's menubar"),
        interactive_only: z.boolean().optional().describe("Interactive elements only"),
        compact: z.boolean().optional().describe("Collapse single-child unnamed nodes"),
        skeleton: z.boolean().optional().describe("Shallow overview with children_count on cut branches"),
        max_depth: z.number().int().min(1).max(50).optional().describe("Maximum tree depth, default 10"),
        include_bounds: z.boolean().optional().describe("Include element bounds"),
        timeout_ms: TIMEOUT.describe("Observation deadline, default 3000. Raise it for a slow Chromium renderer"),
      }, (args) => guarded(async () => {
        const { app: name, root, ...options } = args;
        const app = root !== undefined ? center.refOwner(sessionID, root) : center.scope(sessionID, name);
        return read(app, desktopArgs(["snapshot"], { ...(root !== undefined ? { root } : { app: app.name }), ...options }), seconds(args.timeout_ms, 3000));
      })),
      tool("desktop_find", "Search an attached app's elements by role, name, value or text, and get refs for the matches. Cheaper than a snapshot when you know what you are looking for.", {
        app: APP,
        window_id: z.string().min(1).optional().describe("Scope to one window (from desktop_list_windows)"),
        root: REF.optional().describe("Search only inside this ref's subtree"),
        surface: z.enum(SURFACES).optional().describe("Surface to search instead of the window"),
        role: z.string().min(1).optional().describe("Accessibility role: button, textfield, checkbox, menuitem …"),
        name: z.string().optional().describe("Accessible name or label"),
        text: z.string().optional().describe("Text in name, value, title or description"),
        value: z.string().optional().describe("Current value"),
        description: z.string().optional().describe("Accessible description"),
        native_id: z.string().optional().describe("Native automation id (AXIdentifier)"),
        states: z.array(z.string().min(1)).max(10).optional().describe("State tokens; append =true or =false"),
        exact: z.boolean().optional().describe("Exact (case-insensitive) matches"),
        first: z.boolean().optional(),
        last: z.boolean().optional(),
        nth: z.number().int().min(0).optional().describe("Return the Nth match (0-indexed)"),
        limit: z.number().int().min(0).max(500).optional().describe("At most N matches, default 50"),
        count: z.boolean().optional().describe("Return the match count only"),
        timeout_ms: TIMEOUT.describe("Traversal deadline, default 5000"),
      }, (args) => guarded(async () => {
        const { app: name, root, ...options } = args;
        const app = root !== undefined ? center.refOwner(sessionID, root) : center.scope(sessionID, name);
        return read(app, desktopArgs(["find"], { ...(root !== undefined ? { root } : { app: app.name }), ...options }), seconds(args.timeout_ms, 5000));
      })),
      tool("desktop_get", "Read one property of an element. Use it to confirm an action took effect.", {
        ref_id: REF,
        property: z.enum(["text", "value", "title", "bounds", "role", "states"]).optional().describe("Default text"),
      }, (args) => guarded(async () => {
        const app = center.refOwner(sessionID, args.ref_id);
        return read(app, desktopArgs(["get"], { property: args.property }, [args.ref_id]));
      })),
      tool("desktop_is", "Check one state of an element.", {
        ref_id: REF,
        property: z.enum(["visible", "enabled", "checked", "focused", "expanded", "selected"]).optional().describe("Default visible"),
      }, (args) => guarded(async () => {
        const app = center.refOwner(sessionID, args.ref_id);
        return read(app, desktopArgs(["is"], { property: args.property }, [args.ref_id]));
      })),
      tool("desktop_list_windows", "List an attached app's windows with their ids and titles.", { app: APP }, (args) => guarded(async () => {
        const app = center.scope(sessionID, args.app);
        return read(app, desktopArgs(["list-windows"], { app: app.name }));
      })),
      tool("desktop_list_surfaces", "List the surfaces an attached app is showing now (menu, sheet, alert, popover). While one is open, refs from the window behind it are the wrong target.", { app: APP }, (args) => guarded(async () => {
        const app = center.scope(sessionID, args.app);
        return read(app, desktopArgs(["list-surfaces"], { app: app.name }));
      })),
      tool("desktop_wait", "Wait for the UI instead of sleeping: for text to appear, an element to reach a state, a window or menu to open, a lifecycle event, or a plain pause (ms). Give one mode.", {
        app: APP,
        ms: z.number().int().min(1).max(30_000).optional().describe("Plain pause in milliseconds"),
        text: z.string().min(1).optional().describe("Block until this text appears in the app"),
        count: z.number().int().min(0).optional().describe("Expected match count for a text wait"),
        element: REF.optional().describe("Block until this ref satisfies predicate"),
        predicate: z.enum(["exists", "enabled", "visible", "actionable", "value"]).optional(),
        value: z.string().optional().describe("Expected value for predicate value"),
        action: z.enum(["click", "type", "set-value", "clear"]).optional().describe("Action for predicate actionable"),
        window: z.string().min(1).optional().describe("Block until a window with this title appears"),
        window_id: z.string().min(1).optional().describe("Narrow an event wait to one window"),
        event: z.enum(["window-opened", "window-closed", "focus-changed", "surface-appeared", "surface-dismissed"]).optional(),
        menu: z.boolean().optional().describe("Block until a menu is open"),
        menu_closed: z.boolean().optional().describe("Block until the menu is dismissed"),
        timeout: z.number().int().min(0).max(120_000).optional().describe("Timeout in milliseconds, default 30000"),
      }, (args) => guarded(async () => {
        const { app: name, ms, ...options } = args;
        const modes = [ms, args.text, args.element, args.window, args.event, args.menu === true ? true : undefined, args.menu_closed === true ? true : undefined].filter((mode) => mode !== undefined);
        if (modes.length !== 1) return toolText("Give exactly one of ms, text, element, window, event, menu or menu_closed.", true);
        if (ms !== undefined) return reply(await center.plain(desktopArgs(["wait"], {}, [String(ms)]), { timeout: seconds(ms, 0) }));
        const app = args.element !== undefined ? center.refOwner(sessionID, args.element) : center.scope(sessionID, name);
        return read(app, desktopArgs(["wait"], { app: app.name, ...options }), seconds(args.timeout, 30_000));
      })),
      ...refActions,
      tool("desktop_press", "Send a key combo to an attached app without focusing it: return, escape, tab, cmd+s, shift+tab … It never runs a menu item; click the menu item instead. Quit shortcuts are refused: use desktop_close_app.", {
        combo: z.string().min(1).max(60).describe("Key combo: return, escape, cmd+c, shift+tab …"),
        app: APP,
        window_id: z.string().min(1).optional().describe("Target the instance that owns this window, when several share one name"),
      }, (args) => guarded(async () => {
        const app = center.scope(sessionID, args.app);
        const label = t("Key · {combo}", { combo: args.combo });
        const envelope = await center.run(sessionID, desktopArgs(["press"], { app: app.name, window_id: args.window_id }, [args.combo]));
        center.noteAction(sessionID, { label, app: app.name }, envelope);
        return reply(envelope);
      })),
      tool("desktop_close_app", "Quit an attached app gracefully. It stays attached, so desktop_attach launches it again.", {
        app: APP,
        force: z.boolean().optional().describe("Terminate the process instead of asking it to quit. Unsaved work is lost"),
      }, (args) => guarded(async () => {
        const app = center.scope(sessionID, args.app);
        const envelope = await center.run(sessionID, desktopArgs(["close-app"], { force: args.force }, [app.name]), { timeout: 60 });
        center.noteAction(sessionID, { label: args.force === true ? t("Force quit app") : t("Quit app"), app: app.name }, envelope);
        return reply(envelope);
      })),
    ],
  });
}
