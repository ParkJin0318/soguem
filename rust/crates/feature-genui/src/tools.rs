use agent_drivers::{AppToolServer, ToolExtras, create_tool_server, tool_error, tool_text, tool_with};
use jskit::json;
use serde_json::Value;
use shared_session::{GENERATED_UI_TOOL, GENUI_MCP_SERVER, TABLE_LIMITS, TABLE_TOOL, TRIP_IMAGES_TOOL, generated_table};
use zodlite::{array, boolean, null, number, shape, string, union};

use crate::trip_images::{TRIP_TITLE_CHARS_MAX, TRIP_TITLES_MAX, trip_stop_images, trusted_fetch, valid_trip_titles};

const GENERATED_UI_RESULT: &str = "UI generated";

const GENERATED_UI_DESCRIPTION: &str = r#"Generate sandboxed UI and show it to the user inline in the conversation. Use it for diagrams, charts, calculators, simulations, maps and other answers that are clearer to look at or operate than to read. Before the first call in a session, load the genui skills (master-playbook; advanced-visualization for charts, 3D, maps and itineraries; svg-diagrams for diagrams).

IMPORTANT: The generated code runs in a sandboxed iframe WITHOUT same-origin access. Do NOT use localStorage, sessionStorage, document.cookie, IndexedDB, or fetch/XMLHttpRequest to same-origin URLs. To communicate with the host application, use Websandbox.connection.remote.<functionName>(args) which returns a Promise.

Host functions: sendPrompt({ text }) puts a follow-up into the user's message box for them to send (call it only from a user click; it does not send by itself), and openLink({ url }) asks the user to open an https link in their browser.

External libraries: three, gsap, d3 and chart.js resolve through the page's import map (use `await import('three')` inside an async function). Other scripts may be loaded with <script> tags from cdnjs.cloudflare.com, esm.sh, cdn.jsdelivr.net or unpkg.com only. Remote stylesheets are blocked; inline your CSS. Scripts run as classic scripts, so top-level await is invalid.

PARAMETER ORDER IS CRITICAL — generate parameters in exactly this order:
1. initialHeight + placeholderMessages (shown to user while generating)
2. css (all styles FIRST — the user sees a placeholder until CSS is complete)
3. html (streams in live — the user watches the UI build as HTML is generated)
4. jsFunctions (reusable helper functions)
5. jsExpressions (applied one-by-one — the user sees each expression take effect)

The tool returns "UI generated" once the UI is on screen. Do not regenerate it after that; a follow-up request produces a new UI."#;

fn table_description() -> String {
    [
        "Show a basic table inline in the conversation: exact values, records, or a simple side-by-side comparison with no custom interaction.",
        &format!(
            "Limits: at most {} columns and {} rows; every row must have exactly as many cells as there are columns. Cells are rendered as plain text.",
            TABLE_LIMITS.columns, TABLE_LIMITS.rows
        ),
        "`source` is required: say honestly where the values come from (retrieved from which tool or file, sample values, or calculated). Do not invent live data.",
        "For charts, diagrams or anything interactive use generateSandboxedUi instead.",
    ]
    .join("\n")
}

fn trip_images_description() -> String {
    [
        "Fetch destination photos with creator, license and source links for itinerary cards.",
        &format!("Pass 1–{TRIP_TITLES_MAX} precise English Wikipedia article titles (for example \"Half Moon Bay, California\")."),
        "Render available images with visible creator/license credits linked to credit_url.",
        "Unavailable results must be acknowledged; do not invent photos or replace them with unrelated stock imagery.",
        "This retrieves images only, not driving directions, road conditions, mileage, or travel times.",
    ]
    .join("\n")
}

pub fn genui_mcp_server() -> AppToolServer {
    let always = || ToolExtras { always_load: true, ..ToolExtras::default() };
    let page = shape! {
        "initialHeight": number().optional().describe("Initial frame height in px before the UI reports its own height"),
        "placeholderMessages": array(string()).optional().describe("Short phrases shown while the UI is being generated"),
        "css": string().optional().describe("All styles. No <style> tags"),
        "html": string().optional().describe("Body markup. Do not put <style> blocks here"),
        "jsFunctions": string().optional().describe("Helper function declarations, run once as a classic script"),
        "jsExpressions": array(string()).optional().describe("Statements run one by one, in order, after jsFunctions"),
    };
    let table = shape! {
        "title": string().optional().describe("Caption"),
        "columns": array(string()).describe("Column headers"),
        "rows": array(array(union([string(), number(), boolean(), null()]))).describe("Rows of cells, each as wide as columns"),
        "source": string().describe("Honest provenance of the values"),
    };
    let stops = shape! { "wikipedia_titles": array(string()).describe("English Wikipedia article titles") };
    create_tool_server(
        GENUI_MCP_SERVER,
        vec![
            tool_with(GENERATED_UI_TOOL, GENERATED_UI_DESCRIPTION, page, always(), |_: Value| async { Ok(tool_text(GENERATED_UI_RESULT)) }),
            tool_with(TABLE_TOOL, table_description(), table, always(), |args: Value| async move {
                Ok(match generated_table(&args) {
                    Ok(_) => tool_text("Table rendered"),
                    Err(error) => tool_error(format!("표를 그리지 못했습니다: {error}")),
                })
            }),
            tool_with(TRIP_IMAGES_TOOL, trip_images_description(), stops, always(), |args: Value| async move {
                let Some(titles) = valid_trip_titles(&args["wikipedia_titles"]) else {
                    return Ok(tool_error(format!("Provide 1–{TRIP_TITLES_MAX} nonempty Wikipedia titles, at most {TRIP_TITLE_CHARS_MAX} characters each.")));
                };
                Ok(tool_text(json::stringify(&trip_stop_images(&titles, &trusted_fetch()).await)))
            }),
        ],
    )
}
