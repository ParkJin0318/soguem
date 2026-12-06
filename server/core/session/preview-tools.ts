import { createToolServer, tool, type AppToolServer } from "../../../drivers/index.ts";
import { z } from "zod";
import { LAUNCH_FILE, PREVIEW_MCP_SERVER } from "../../../shared/session/preview.ts";
import { errorMessage } from "../../../shared/strings.ts";
import type { PreviewService } from "./preview.ts";

const text = (value: string, isError = false) => ({ content: [{ type: "text" as const, text: value }], isError });

export const PREVIEW_SYSTEM_PROMPT = `Dev servers are configured in ${LAUNCH_FILE} (created for you on first start when the project has a dev script). Never use Bash to run dev servers: start, stop and read them with the preview tools (preview_start, preview_stop, preview_list, preview_logs).`;

export const PREVIEW_ALLOWED_TOOLS = ["preview_stop", "preview_list", "preview_logs"].map((name) => `mcp__${PREVIEW_MCP_SERVER}__${name}`);

export function previewMcpServer(sessionID: string, previews: PreviewService): AppToolServer {
  return createToolServer({
    name: PREVIEW_MCP_SERVER,
    version: "1.0.0",
    tools: [
      tool("preview_start", `Start a dev server from ${LAUNCH_FILE} (the first configuration when no name is given) and open it in a tab of the app's built-in browser. Returns its URL, or why it failed. A server that is already running is reused.`, {
        name: z.string().optional().describe("Configuration name from preview_list"),
      }, async (args) => {
        try {
          const server = await previews.start(sessionID, args.name);
          if (server.status !== "running") return text(`${server.name}: ${server.status}. ${server.error ?? ""} Check preview_logs.`, true);
          if (server.url === undefined) return text(`${server.name} is running (no URL).`);
          return previews.open(sessionID, server.url)
            ? text(`${server.name} is running at ${server.url}. It is open in the browser panel; read it with the browser_* tools.`)
            : text(`${server.name} is running at ${server.url}. The app's built-in browser is not on, so it is not open anywhere; give the user the URL.`);
        } catch (error) {
          return text(errorMessage(error), true);
        }
      }, { alwaysLoad: true }),
      tool("preview_stop", "Stop a dev server (all of this project's servers when no name is given).", {
        name: z.string().optional(),
      }, async (args) => {
        try {
          const stopped = previews.stop(sessionID, args.name);
          return text(stopped.length === 0 ? "Nothing was running." : `Stopped: ${stopped.map((server) => server.name).join(", ")}`);
        } catch (error) {
          return text(errorMessage(error), true);
        }
      }),
      tool("preview_list", `List the dev server configurations in ${LAUNCH_FILE} and the servers running now with their URLs.`, {}, async () => {
        const state = previews.state(sessionID);
        const lines = [
          state.problem !== undefined ? `Problem: ${state.problem}` : undefined,
          `Configurations${state.detected ? " (detected from package.json, written on first start)" : ""}: ${state.configurations.join(", ") || "none"}`,
          ...state.servers.map((server) => `- ${server.name}: ${server.status}${server.url !== undefined ? ` ${server.url}` : ""}${server.error !== undefined ? ` (${server.error})` : ""}`),
        ].filter((line): line is string => line !== undefined);
        return text(lines.join("\n"));
      }),
      tool("preview_logs", "Read a dev server's recent output (stdout and stderr).", {
        name: z.string().optional(),
        lines: z.number().int().min(1).max(1000).optional().describe("How many lines (default 100)"),
      }, async (args) => {
        try {
          return text(previews.logs(sessionID, args.name, args.lines ?? 100));
        } catch (error) {
          return text(errorMessage(error), true);
        }
      }),
    ],
  });
}
