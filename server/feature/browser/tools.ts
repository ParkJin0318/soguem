import { createToolServer, tool, toolText, type AppToolServer, type ToolResult } from "../../../drivers/index.ts";
import { z } from "zod";
import { browserAddress } from "../../../shared/protocol/browser.ts";
import { errorMessage } from "../../../shared/strings.ts";
import type { BrowserCenter, TabRecord } from "./center.ts";
import type { BrowserEnvelope } from "./cli.ts";

export const BROWSER_MCP_SERVER = "browser";

const fullName = (name: string): string => `mcp__${BROWSER_MCP_SERVER}__${name}`;

const RESULT_LIMIT = 60_000;

const TARGET = z.string().min(1).describe("The element: a ref from browser_snapshot (@e3), a CSS selector, or a locator such as text=Sign in");

const READ_TOOLS = new Set([
  "browser_tabs", "browser_tab_select", "browser_tab_close", "browser_history", "browser_snapshot", "browser_screenshot",
  "browser_get", "browser_console", "browser_errors", "browser_wait", "browser_scroll", "browser_hover",
].map(fullName));
const ACTION_TOOLS = new Set([
  "browser_click", "browser_fill", "browser_type", "browser_press", "browser_select", "browser_check", "browser_eval",
].map(fullName));
const OPEN_TOOL = fullName("browser_open");
const ALWAYS_LOADED: ReadonlySet<string> = new Set(["browser_tabs", "browser_open", "browser_snapshot", "browser_screenshot", "browser_click", "browser_fill", "browser_type", "browser_press"]);

export function isBrowserAction(name: string): boolean {
  return ACTION_TOOLS.has(name);
}

export function browserAutoAllowed(sessionID: string, center: BrowserCenter, name: string, input: unknown): boolean {
  if (READ_TOOLS.has(name)) return true;
  if (name === OPEN_TOOL) {
    const url = typeof (input as { url?: unknown } | undefined)?.url === "string" ? browserAddress((input as { url: string }).url) : null;
    return url !== null && center.trustedURL(url);
  }
  if (ACTION_TOOLS.has(name)) return center.trusted(sessionID);
  return false;
}

function payload(reply: BrowserEnvelope): Record<string, unknown> {
  const data = reply.data;
  if (typeof data !== "object" || data === null || Array.isArray(data)) return {};
  const { lifecycle: _lifecycle, ...rest } = data as Record<string, unknown>;
  return rest;
}

function clip(text: string): string {
  return text.length <= RESULT_LIMIT
    ? text
    : `${text.slice(0, RESULT_LIMIT)}\n…(cut at ${RESULT_LIMIT} characters — narrow it: browser_snapshot with selector or depth, or browser_get on one element)`;
}

function failed(reply: BrowserEnvelope): ToolResult {
  return toolText(reply.error ?? "agent-browser failed without a reason.", true);
}

function tabLine(tab: TabRecord): string {
  return `${tab.tabId}${tab.active ? " (active)" : ""} ${tab.title === "" ? "(untitled)" : tab.title} — ${tab.url}`;
}

function messageLines(value: unknown): string {
  if (!Array.isArray(value) || value.length === 0) return "(none)";
  return value.map((entry) => {
    if (typeof entry === "object" && entry !== null) {
      const { type, level, text, message } = entry as Record<string, unknown>;
      const kind = typeof type === "string" ? type : typeof level === "string" ? level : "log";
      const body = typeof text === "string" ? text : typeof message === "string" ? message : JSON.stringify(entry);
      return `[${kind}] ${body}`;
    }
    return String(entry);
  }).join("\n");
}

const literal = (value: string): string => (value.startsWith("-") ? ` ${value}` : value);

type Shape = z.ZodRawShape;

export function browserMcpServer(sessionID: string, center: BrowserCenter): AppToolServer {
  const command = (args: readonly string[], describe: (data: Record<string, unknown>) => string, options: { timeout?: number } = {}) =>
    async (): Promise<ToolResult> => {
      try {
        const reply = await center.run(sessionID, args, options);
        return reply.success ? toolText(clip(describe(payload(reply)))) : failed(reply);
      } catch (error) {
        return toolText(errorMessage(error), true);
      }
    };
  const action = <S extends Shape>(name: string, description: string, shape: S, build: (args: z.infer<z.ZodObject<S>>) => { args: string[]; done: string }) =>
    tool(name, description, shape, async (args) => {
      const built = build(args);
      return command(built.args, () => `${built.done} Read the page again (browser_snapshot) to confirm the effect; refs go stale when the page changes.`)();
    }, ALWAYS_LOADED.has(name) ? { alwaysLoad: true } : {});

  return createToolServer({
    name: BROWSER_MCP_SERVER,
    version: "1.0.0",
    tools: [
      tool("browser_tabs", "List this session's tabs in the built-in browser. The active tab is the one the other tools act on and the one the user sees in the browser panel.", {}, async () => {
        const tabs = center.tabs(sessionID);
        return toolText(tabs.length === 0 ? "No tabs yet. Open a page with browser_open." : tabs.map(tabLine).join("\n"));
      }, { alwaysLoad: true }),
      tool("browser_open", "Open a URL in the built-in browser: in the active tab, or in a new tab with new_tab. localhost dev servers and sites the user allowed open without asking. Returns the page title and URL.", {
        url: z.string().min(1).describe("http(s) URL; localhost:5173 and example.com are accepted"),
        new_tab: z.boolean().optional().describe("Open in a new tab and make it active (default false)"),
      }, async (args) => {
        const url = browserAddress(args.url);
        if (url === null) return toolText(`Cannot open ${args.url}: only http and https pages (and about:blank) open in the built-in browser.`, true);
        try {
          const reply = await center.open(sessionID, url, { newTab: args.new_tab === true, reveal: true });
          if (!reply.success) return failed(reply);
          const data = payload(reply);
          const active = center.activeTab(sessionID);
          const title = typeof data.title === "string" && data.title !== "" ? data.title : active?.title ?? "";
          return toolText(`Opened ${title === "" ? "" : `${title} — `}${typeof data.url === "string" ? data.url : url}${active !== undefined ? ` in tab ${active.tabId}` : ""}. It shows in the browser panel.`);
        } catch (error) {
          return toolText(errorMessage(error), true);
        }
      }, { alwaysLoad: true }),
      tool("browser_tab_select", "Make one of this session's tabs active (a tab id from browser_tabs, like t2).", { tab: z.string().min(1) }, async (args) => {
        try {
          const reply = await center.select(sessionID, args.tab);
          return reply.success ? toolText(`Tab ${args.tab} is active.`) : failed(reply);
        } catch (error) {
          return toolText(errorMessage(error), true);
        }
      }),
      tool("browser_tab_close", "Close one of this session's tabs.", { tab: z.string().min(1) }, async (args) => {
        try {
          const reply = await center.closeTab(sessionID, args.tab);
          return reply.success ? toolText(`Closed tab ${args.tab}.`) : failed(reply);
        } catch (error) {
          return toolText(errorMessage(error), true);
        }
      }),
      tool("browser_history", "Go back, go forward or reload in the active tab.", { action: z.enum(["back", "forward", "reload"]) }, async (args) =>
        command([args.action], (data) => `Done. Now at ${typeof data.url === "string" ? data.url : "the page"}.`)()),
      tool("browser_snapshot", "Read the active tab as an accessibility tree with element refs (@e1) you pass to the other tools. Prefer it to screenshots for reading. Interactive elements only by default.", {
        interactive_only: z.boolean().optional().describe("Only interactive elements (default true). Set false to read the page's text and structure"),
        compact: z.boolean().optional().describe("Drop empty structural nodes"),
        depth: z.number().int().min(1).max(50).optional(),
        selector: z.string().optional().describe("Read only inside this CSS selector"),
      }, async (args) => command([
        "snapshot",
        ...(args.interactive_only !== false ? ["-i"] : []),
        ...(args.compact === true ? ["-c"] : []),
        ...(args.depth !== undefined ? ["-d", String(args.depth)] : []),
        ...(args.selector !== undefined ? ["-s", literal(args.selector)] : []),
      ], (data) => {
        const origin = typeof data.origin === "string" ? data.origin : center.activeTab(sessionID)?.url ?? "";
        const tree = typeof data.snapshot === "string" && data.snapshot.trim() !== "" ? data.snapshot : "(no elements — try interactive_only: false)";
        return `URL: ${origin}\n\n${tree}`;
      })(), { alwaysLoad: true }),
      tool("browser_screenshot", "Take a screenshot of the active tab. Use it when the visual layout is the point; browser_snapshot reads the page better.", {
        full_page: z.boolean().optional(),
        annotate: z.boolean().optional().describe("Number the interactive elements on the image, matching snapshot refs"),
      }, async (args) => {
        try {
          const shot = await center.screenshot(sessionID, { full: args.full_page === true, annotate: args.annotate === true });
          if (shot.image === undefined) return failed(shot.reply);
          const url = center.activeTab(sessionID)?.url;
          return { content: [{ type: "image", data: shot.image, mimeType: "image/png" }, ...(url !== undefined ? [{ type: "text" as const, text: `URL: ${url}` }] : [])] };
        } catch (error) {
          return toolText(errorMessage(error), true);
        }
      }, { alwaysLoad: true }),
      action("browser_click", "Click an element.", { target: TARGET, double: z.boolean().optional() }, (args) => ({
        args: [args.double === true ? "dblclick" : "click", "--", args.target], done: `Clicked ${args.target}.`,
      })),
      action("browser_fill", "Clear an input or textarea and fill it with text (fires input and change events). Works for any language, including Korean.", { target: TARGET, text: z.string() }, (args) => ({
        args: ["fill", literal(args.target), "--", args.text], done: `Filled ${args.target}.`,
      })),
      action("browser_type", "Type text with key events: into the element, or at the current focus when target is omitted. Use browser_fill to set a field's value.", { text: z.string().min(1), target: TARGET.optional() }, (args) => ({
        args: args.target !== undefined ? ["type", literal(args.target), "--", args.text] : ["keyboard", "type", "--", args.text], done: "Typed.",
      })),
      action("browser_press", "Press a key or a chord at the current focus: Enter, Tab, Escape, ArrowDown, Control+a, Meta+Enter.", { key: z.string().min(1) }, (args) => ({
        args: ["press", "--", args.key], done: `Pressed ${args.key}.`,
      })),
      action("browser_select", "Choose options in a select element by value.", { target: TARGET, values: z.array(z.string()).min(1) }, (args) => ({
        args: ["select", "--", args.target, ...args.values], done: `Selected ${args.values.join(", ")}.`,
      })),
      action("browser_check", "Check or uncheck a checkbox, radio or switch.", { target: TARGET, checked: z.boolean() }, (args) => ({
        args: [args.checked ? "check" : "uncheck", "--", args.target], done: `${args.checked ? "Checked" : "Unchecked"} ${args.target}.`,
      })),
      tool("browser_hover", "Move the pointer over an element (menus and tooltips that open on hover).", { target: TARGET }, async (args) =>
        command(["hover", "--", args.target], () => `Hovering ${args.target}.`)()),
      tool("browser_scroll", "Scroll the page, or scroll an element into view when target is given.", {
        direction: z.enum(["up", "down", "left", "right"]).optional(),
        pixels: z.number().int().min(1).max(20_000).optional().describe("Default 300"),
        target: TARGET.optional(),
      }, async (args) => command(
        args.target !== undefined ? ["scrollintoview", "--", args.target] : ["scroll", "--", args.direction ?? "down", String(args.pixels ?? 300)],
        () => "Scrolled.",
      )()),
      tool("browser_wait", "Wait for an element to appear, or for some milliseconds.", {
        target: TARGET.optional(),
        ms: z.number().int().min(1).max(60_000).optional(),
      }, async (args) => {
        if (args.target === undefined && args.ms === undefined) return toolText("Give target or ms.", true);
        return command(["wait", args.target !== undefined ? literal(args.target) : String(args.ms)], () => "Done waiting.", { timeout: 90 })();
      }),
      tool("browser_get", "Read one thing from the page: an element's text, html, value, attribute or bounding box, how many elements match, or the page's title or URL.", {
        what: z.enum(["text", "html", "value", "attr", "count", "box", "title", "url"]),
        target: TARGET.optional().describe("The element (not needed for title and url)"),
        name: z.string().optional().describe("Attribute name for what: attr"),
      }, async (args) => {
        if (!["title", "url"].includes(args.what) && args.target === undefined) return toolText(`Give target for what: ${args.what}.`, true);
        if (args.what === "attr" && args.name === undefined) return toolText("Give the attribute name.", true);
        return command(
          ["get", args.what, ...(args.target !== undefined ? [literal(args.target)] : []), ...(args.what === "attr" ? [literal(args.name!)] : [])],
          (data) => {
            const { origin: _origin, ...rest } = data;
            const keys = Object.keys(rest);
            const only = keys.length === 1 ? rest[keys[0]!] : undefined;
            return typeof only === "string" ? only : JSON.stringify(keys.length === 1 ? only : rest, null, 2);
          },
        )();
      }),
      tool("browser_eval", "Evaluate JavaScript in the active tab and return the result as JSON (promises are awaited). Read state with it; drive the page with the other tools.", { expression: z.string().min(1) }, async (args) =>
        command(["eval", literal(args.expression)], (data) => (typeof data.result === "string" ? data.result : JSON.stringify(data.result, null, 2) ?? "undefined"))()),
      tool("browser_console", "Read the active tab's console messages.", { clear: z.boolean().optional().describe("Clear them after reading (default true)") }, async (args) =>
        command(["console", ...(args.clear !== false ? ["--clear"] : [])], (data) => messageLines(data.messages))()),
      tool("browser_errors", "Read the active tab's uncaught page errors.", { clear: z.boolean().optional().describe("Clear them after reading (default true)") }, async (args) =>
        command(["errors", ...(args.clear !== false ? ["--clear"] : [])], (data) => messageLines(data.errors))()),
    ],
  });
}
