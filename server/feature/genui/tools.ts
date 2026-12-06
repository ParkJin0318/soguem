import { createToolServer, tool, toolText, type AppToolServer } from "../../../drivers/index.ts";
import { z } from "zod";
import { GENERATED_UI_TOOL, GENUI_MCP_SERVER, TABLE_LIMITS, TABLE_TOOL, TRIP_IMAGES_TOOL, generatedTable } from "../../../shared/session/generated-ui.ts";
import type { JSONValue } from "../../../shared/session/json-value.ts";
import { TRIP_TITLES_MAX, TRIP_TITLE_CHARS_MAX, tripStopImages, validTripTitles } from "./trip-images.ts";

const GENERATED_UI_RESULT = "UI generated";

const GENERATED_UI_DESCRIPTION = [
  "Generate sandboxed UI and show it to the user inline in the conversation. Use it for diagrams, charts, calculators, simulations, maps and other answers that are clearer to look at or operate than to read. Before the first call in a session, load the genui skills (master-playbook; advanced-visualization for charts, 3D, maps and itineraries; svg-diagrams for diagrams).",
  "",
  "IMPORTANT: The generated code runs in a sandboxed iframe WITHOUT same-origin access. Do NOT use localStorage, sessionStorage, document.cookie, IndexedDB, or fetch/XMLHttpRequest to same-origin URLs. To communicate with the host application, use Websandbox.connection.remote.<functionName>(args) which returns a Promise.",
  "",
  "Host functions: sendPrompt({ text }) puts a follow-up into the user's message box for them to send (call it only from a user click; it does not send by itself), and openLink({ url }) asks the user to open an https link in their browser.",
  "",
  "External libraries: three, gsap, d3 and chart.js resolve through the page's import map (use `await import('three')` inside an async function). Other scripts may be loaded with <script> tags from cdnjs.cloudflare.com, esm.sh, cdn.jsdelivr.net or unpkg.com only. Remote stylesheets are blocked; inline your CSS. Scripts run as classic scripts, so top-level await is invalid.",
  "",
  "PARAMETER ORDER IS CRITICAL — generate parameters in exactly this order:",
  "1. initialHeight + placeholderMessages (shown to user while generating)",
  "2. css (all styles FIRST — the user sees a placeholder until CSS is complete)",
  "3. html (streams in live — the user watches the UI build as HTML is generated)",
  "4. jsFunctions (reusable helper functions)",
  "5. jsExpressions (applied one-by-one — the user sees each expression take effect)",
  "",
  `The tool returns "${GENERATED_UI_RESULT}" once the UI is on screen. Do not regenerate it after that; a follow-up request produces a new UI.`,
].join("\n");

const TABLE_DESCRIPTION = [
  "Show a basic table inline in the conversation: exact values, records, or a simple side-by-side comparison with no custom interaction.",
  `Limits: at most ${TABLE_LIMITS.columns} columns and ${TABLE_LIMITS.rows} rows; every row must have exactly as many cells as there are columns. Cells are rendered as plain text.`,
  "`source` is required: say honestly where the values come from (retrieved from which tool or file, sample values, or calculated). Do not invent live data.",
  "For charts, diagrams or anything interactive use generateSandboxedUi instead.",
].join("\n");

const TRIP_IMAGES_DESCRIPTION = [
  "Fetch destination photos with creator, license and source links for itinerary cards.",
  `Pass 1–${TRIP_TITLES_MAX} precise English Wikipedia article titles (for example "Half Moon Bay, California").`,
  "Render available images with visible creator/license credits linked to credit_url.",
  "Unavailable results must be acknowledged; do not invent photos or replace them with unrelated stock imagery.",
  "This retrieves images only, not driving directions, road conditions, mileage, or travel times.",
].join("\n");

export function genuiMcpServer(): AppToolServer {
  return createToolServer({
    name: GENUI_MCP_SERVER,
    version: "1.0.0",
    tools: [
      tool(GENERATED_UI_TOOL, GENERATED_UI_DESCRIPTION, {
        initialHeight: z.number().optional().describe("Initial frame height in px before the UI reports its own height"),
        placeholderMessages: z.array(z.string()).optional().describe("Short phrases shown while the UI is being generated"),
        css: z.string().optional().describe("All styles. No <style> tags"),
        html: z.string().optional().describe("Body markup. Do not put <style> blocks here"),
        jsFunctions: z.string().optional().describe("Helper function declarations, run once as a classic script"),
        jsExpressions: z.array(z.string()).optional().describe("Statements run one by one, in order, after jsFunctions"),
      }, async () => toolText(GENERATED_UI_RESULT), { alwaysLoad: true }),
      tool(TABLE_TOOL, TABLE_DESCRIPTION, {
        title: z.string().optional().describe("Caption"),
        columns: z.array(z.string()).describe("Column headers"),
        rows: z.array(z.array(z.union([z.string(), z.number(), z.boolean(), z.null()]))).describe("Rows of cells, each as wide as columns"),
        source: z.string().describe("Honest provenance of the values"),
      }, async (args) => {
        const result = generatedTable(args as unknown as JSONValue);
        return "error" in result ? toolText(`표를 그리지 못했습니다: ${result.error}`, true) : toolText("Table rendered");
      }, { alwaysLoad: true }),
      tool(TRIP_IMAGES_TOOL, TRIP_IMAGES_DESCRIPTION, {
        wikipedia_titles: z.array(z.string()).describe("English Wikipedia article titles"),
      }, async (args) => {
        const titles = validTripTitles(args.wikipedia_titles);
        if (titles === undefined) {
          return toolText(`Provide 1–${TRIP_TITLES_MAX} nonempty Wikipedia titles, at most ${TRIP_TITLE_CHARS_MAX} characters each.`, true);
        }
        return toolText(JSON.stringify(await tripStopImages(titles)));
      }, { alwaysLoad: true }),
    ],
  });
}
