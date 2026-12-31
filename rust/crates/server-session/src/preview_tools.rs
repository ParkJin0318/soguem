use std::rc::Rc;

use agent_drivers::{AppToolServer, ToolExtras, ToolResult, create_tool_server, tool, tool_error, tool_text, tool_with};
use serde::Deserialize;
use shared_base::error_message;
use shared_session::{LAUNCH_FILE, PREVIEW_MCP_SERVER, PreviewServerState, PreviewServerStatus};
use zodlite::{number, shape, string};

use crate::preview::PreviewService;

const DEFAULT_LOG_LINES: usize = 100;

pub fn preview_system_prompt() -> String {
    format!(
        "Dev servers are configured in {LAUNCH_FILE} (created for you on first start when the project has a dev script). Never use Bash to run dev servers: start, stop and read them with the preview tools (preview_start, preview_stop, preview_list, preview_logs)."
    )
}

pub fn preview_allowed_tools() -> Vec<String> {
    ["preview_stop", "preview_list", "preview_logs"].iter().map(|name| format!("mcp__{PREVIEW_MCP_SERVER}__{name}")).collect()
}

#[derive(Deserialize)]
struct ServerArgs {
    name: Option<String>,
}

#[derive(Deserialize)]
struct LogArgs {
    name: Option<String>,
    lines: Option<usize>,
}

#[derive(Deserialize)]
struct NoArgs {}

fn started(server: &PreviewServerState, open: impl Fn(&str) -> bool) -> ToolResult {
    let name = &server.name;
    if server.status != PreviewServerStatus::Running {
        let error = server.error.as_deref().unwrap_or_default();
        return tool_error(format!("{name}: {}. {error} Check preview_logs.", server.status));
    }
    let Some(url) = &server.url else { return tool_text(format!("{name} is running (no URL).")) };
    if open(url) {
        tool_text(format!("{name} is running at {url}. It is open in the browser panel; read it with the browser_* tools."))
    } else {
        tool_text(format!("{name} is running at {url}. The app's built-in browser is not on, so it is not open anywhere; give the user the URL."))
    }
}

fn stopped(servers: &[PreviewServerState]) -> String {
    if servers.is_empty() {
        return "Nothing was running.".to_owned();
    }
    format!("Stopped: {}", servers.iter().map(|server| server.name.as_str()).collect::<Vec<_>>().join(", "))
}

fn listing(session_id: &str, previews: &PreviewService) -> String {
    let state = previews.state(session_id);
    let detected = if state.detected { " (detected from package.json, written on first start)" } else { "" };
    let configurations = if state.configurations.is_empty() { "none".to_owned() } else { state.configurations.join(", ") };
    let mut lines = Vec::from_iter(state.problem.map(|problem| format!("Problem: {problem}")));
    lines.push(format!("Configurations{detected}: {configurations}"));
    lines.extend(state.servers.iter().map(|server| {
        let url = server.url.as_ref().map(|url| format!(" {url}")).unwrap_or_default();
        let error = server.error.as_ref().map(|error| format!(" ({error})")).unwrap_or_default();
        format!("- {}: {}{url}{error}", server.name, server.status)
    }));
    lines.join("\n")
}

pub fn preview_mcp_server(session_id: &str, previews: &Rc<PreviewService>) -> AppToolServer {
    let on = || (session_id.to_owned(), previews.clone());
    let (session, service) = on();
    let start = tool_with(
        "preview_start",
        format!(
            "Start a dev server from {LAUNCH_FILE} (the first configuration when no name is given) and open it in a tab of the app's built-in browser. Returns its URL, or why it failed. A server that is already running is reused."
        ),
        shape! { "name": string().optional().describe("Configuration name from preview_list") },
        ToolExtras { always_load: true, ..Default::default() },
        move |args: ServerArgs| {
            let (session, service) = (session.clone(), service.clone());
            async move {
                Ok(match service.start(&session, args.name.as_deref()).await {
                    Ok(server) => started(&server, |url| service.open(&session, url)),
                    Err(error) => tool_error(error_message(error)),
                })
            }
        },
    );
    let (session, service) = on();
    let stop = tool(
        "preview_stop",
        "Stop a dev server (all of this project's servers when no name is given).",
        shape! { "name": string().optional() },
        move |args: ServerArgs| {
            let servers = service.stop(&session, args.name.as_deref());
            async move { Ok(servers.map_or_else(|error| tool_error(error_message(error)), |servers| tool_text(stopped(&servers)))) }
        },
    );
    let (session, service) = on();
    let list = tool(
        "preview_list",
        format!("List the dev server configurations in {LAUNCH_FILE} and the servers running now with their URLs."),
        shape! {},
        move |_: NoArgs| {
            let text = listing(&session, &service);
            async move { Ok(tool_text(text)) }
        },
    );
    let (session, service) = on();
    let logs = tool(
        "preview_logs",
        "Read a dev server's recent output (stdout and stderr).",
        shape! {
            "name": string().optional(),
            "lines": number().int().min(1.0).max(1000.0).optional().describe("How many lines (default 100)"),
        },
        move |args: LogArgs| {
            let logs = service.logs(&session, args.name.as_deref(), args.lines.unwrap_or(DEFAULT_LOG_LINES));
            async move { Ok(logs.map_or_else(|error| tool_error(error_message(error)), tool_text)) }
        },
    );
    create_tool_server(PREVIEW_MCP_SERVER, vec![start, stop, list, logs])
}
