use std::rc::Rc;

use agent_drivers::{AppTool, AppToolServer, ToolContent, ToolExtras, ToolResult, create_tool_server, tool_error, tool_text, tool_with};
use jskit::rt::LocalFuture;
use jskit::{Map, Result, Value, json, text};
use serde::Deserialize;
use shared_base::error_message;
use shared_protocol::{BrowserHistoryAction, browser_address};
use zodlite::{Schema, Shape, array, boolean, enumeration, number, shape, string};

use crate::center::{BrowserCenter, BrowserOpenOptions, BrowserRunOptions, BrowserScreenshotOptions, TabRecord};
use crate::cli::BrowserEnvelope;

pub const BROWSER_MCP_SERVER: &str = "browser";

const PREFIX: &str = "mcp__browser__";

const RESULT_LIMIT: usize = 60_000;

const READ_TOOLS: &[&str] = &[
    "browser_tabs",
    "browser_tab_select",
    "browser_tab_close",
    "browser_history",
    "browser_snapshot",
    "browser_screenshot",
    "browser_get",
    "browser_console",
    "browser_errors",
    "browser_wait",
    "browser_scroll",
    "browser_hover",
];
const ACTION_TOOLS: &[&str] = &["browser_click", "browser_fill", "browser_type", "browser_press", "browser_select", "browser_check", "browser_eval"];
const OPEN_TOOL: &str = "browser_open";
const ALWAYS_LOADED: &[&str] =
    &["browser_tabs", "browser_open", "browser_snapshot", "browser_screenshot", "browser_click", "browser_fill", "browser_type", "browser_press"];

fn target() -> Schema {
    string().min(1).describe("The element: a ref from browser_snapshot (@e3), a CSS selector, or a locator such as text=Sign in")
}

fn listed(name: &str, tools: &[&str]) -> bool {
    name.strip_prefix(PREFIX).is_some_and(|name| tools.contains(&name))
}

pub fn is_browser_action(name: &str) -> bool {
    listed(name, ACTION_TOOLS)
}

pub fn browser_auto_allowed(session_id: &str, center: &BrowserCenter, name: &str, input: &Value) -> bool {
    if listed(name, READ_TOOLS) {
        return true;
    }
    if listed(name, &[OPEN_TOOL]) {
        return input.get("url").and_then(Value::as_str).and_then(browser_address).is_some_and(|url| center.trusted_url(&url));
    }
    is_browser_action(name) && center.trusted(session_id)
}

type Data = Map<String, Value>;

fn payload(reply: &BrowserEnvelope) -> Data {
    let mut data = reply.data.as_ref().and_then(Value::as_object).cloned().unwrap_or_default();
    data.shift_remove("lifecycle");
    data
}

fn written<'a>(data: &'a Data, name: &str) -> Option<&'a str> {
    data.get(name).and_then(Value::as_str)
}

fn clip(value: String) -> String {
    if text::len(&value) <= RESULT_LIMIT {
        return value;
    }
    format!(
        "{}\n…(cut at {RESULT_LIMIT} characters — narrow it: browser_snapshot with selector or depth, or browser_get on one element)",
        text::slice(&value, 0, RESULT_LIMIT as i64)
    )
}

fn failed(reply: BrowserEnvelope) -> ToolResult {
    tool_error(reply.error.unwrap_or_else(|| "agent-browser failed without a reason.".to_owned()))
}

fn settled(result: Result<ToolResult>) -> Result<ToolResult> {
    Ok(result.unwrap_or_else(|error| tool_error(error_message(error))))
}

fn tab_line(tab: &TabRecord) -> String {
    let title = if tab.title.is_empty() { "(untitled)" } else { &tab.title };
    format!("{}{} {title} — {}", tab.tab_id, if tab.active { " (active)" } else { "" }, tab.url)
}

fn message_lines(value: Option<&Value>) -> String {
    let Some(entries) = value.and_then(Value::as_array).filter(|entries| !entries.is_empty()) else { return "(none)".to_owned() };
    let lines: Vec<String> = entries
        .iter()
        .map(|entry| {
            if !entry.is_object() && !entry.is_array() {
                return json::display(entry);
            }
            let written = |name: &str| entry.get(name).and_then(Value::as_str);
            let kind = written("type").or(written("level")).unwrap_or("log");
            let body = written("text").or(written("message")).map_or_else(|| json::stringify(entry), str::to_owned);
            format!("[{kind}] {body}")
        })
        .collect();
    lines.join("\n")
}

fn literal(value: &str) -> String {
    if value.starts_with('-') { format!(" {value}") } else { value.to_owned() }
}

fn words(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|part| (*part).to_owned()).collect()
}

struct Bench {
    session_id: String,
    center: Rc<BrowserCenter>,
}

impl Bench {
    async fn command(&self, args: Vec<String>, describe: impl FnOnce(&Data) -> String) -> Result<ToolResult> {
        self.timed(args, None, describe).await
    }

    async fn timed(&self, args: Vec<String>, timeout: Option<f64>, describe: impl FnOnce(&Data) -> String) -> Result<ToolResult> {
        let reply = self.center.run(&self.session_id, args, BrowserRunOptions { timeout, ..BrowserRunOptions::default() }).await;
        settled(reply.map(|reply| if reply.success { tool_text(clip(describe(&payload(&reply)))) } else { failed(reply) }))
    }

    async fn told(&self, reply: LocalFuture<Result<BrowserEnvelope>>, done: String) -> Result<ToolResult> {
        settled(reply.await.map(|reply| if reply.success { tool_text(done) } else { failed(reply) }))
    }

    async fn open(&self, args: OpenArgs) -> Result<ToolResult> {
        let Some(url) = browser_address(&args.url) else {
            return Ok(tool_error(format!("Cannot open {}: only http and https pages (and about:blank) open in the built-in browser.", args.url)));
        };
        let reply = self.center.open(&self.session_id, &url, BrowserOpenOptions { new_tab: args.new_tab == Some(true), reveal: true }).await;
        settled(reply.map(|reply| {
            if !reply.success {
                return failed(reply);
            }
            let data = payload(&reply);
            let active = self.center.active_tab(&self.session_id);
            let title = written(&data, "title").filter(|title| !title.is_empty()).or(active.as_ref().map(|tab| tab.title.as_str())).unwrap_or_default();
            let head = if title.is_empty() { String::new() } else { format!("{title} — ") };
            let place = active.as_ref().map(|tab| format!(" in tab {}", tab.tab_id)).unwrap_or_default();
            tool_text(format!("Opened {head}{}{place}. It shows in the browser panel.", written(&data, "url").unwrap_or(&url)))
        }))
    }

    async fn snapshot(&self, args: SnapshotArgs) -> Result<ToolResult> {
        let mut line = words(&["snapshot"]);
        if args.interactive_only != Some(false) {
            line.push("-i".to_owned());
        }
        if args.compact == Some(true) {
            line.push("-c".to_owned());
        }
        if let Some(depth) = args.depth {
            line.extend(["-d".to_owned(), depth.to_string()]);
        }
        if let Some(selector) = &args.selector {
            line.extend(["-s".to_owned(), literal(selector)]);
        }
        self.command(line, |data| {
            let origin = written(data, "origin").map_or_else(|| self.center.active_tab(&self.session_id).map(|tab| tab.url).unwrap_or_default(), str::to_owned);
            let tree = written(data, "snapshot").filter(|tree| !text::trim(tree).is_empty()).unwrap_or("(no elements — try interactive_only: false)");
            format!("URL: {origin}\n\n{tree}")
        })
        .await
    }

    async fn screenshot(&self, args: ScreenshotArgs) -> Result<ToolResult> {
        let options = BrowserScreenshotOptions { full: args.full_page == Some(true), annotate: args.annotate == Some(true) };
        let shot = self.center.screenshot(&self.session_id, options).await;
        settled(shot.map(|shot| {
            let Some(data) = shot.image else { return failed(shot.reply) };
            let mut content = vec![ToolContent::Image { data, mime_type: "image/png".to_owned() }];
            if let Some(tab) = self.center.active_tab(&self.session_id) {
                content.push(ToolContent::Text { text: format!("URL: {}", tab.url) });
            }
            ToolResult { content, is_error: None }
        }))
    }

    async fn get(&self, args: GetArgs) -> Result<ToolResult> {
        if !["title", "url"].contains(&args.what.as_str()) && args.target.is_none() {
            return Ok(tool_error(format!("Give target for what: {}.", args.what)));
        }
        let name = args.name.as_deref().filter(|_| args.what == "attr");
        if args.what == "attr" && name.is_none() {
            return Ok(tool_error("Give the attribute name."));
        }
        let mut line = words(&["get", &args.what]);
        line.extend(args.target.as_deref().into_iter().chain(name).map(literal));
        self.command(line, |data| {
            let mut rest = data.clone();
            rest.shift_remove("origin");
            match rest.values().next().filter(|_| rest.len() == 1) {
                Some(Value::String(only)) => only.clone(),
                Some(only) => json::pretty(only),
                None => json::pretty(&rest),
            }
        })
        .await
    }

    async fn messages(&self, command: &'static str, field: &'static str, args: ClearArgs) -> Result<ToolResult> {
        let line = if args.clear == Some(false) { words(&[command]) } else { words(&[command, "--clear"]) };
        self.command(line, |data| message_lines(data.get(field))).await
    }
}

#[derive(Deserialize)]
struct NoFields {}

#[derive(Deserialize)]
struct OpenArgs {
    url: String,
    new_tab: Option<bool>,
}

#[derive(Deserialize)]
struct TabArgs {
    tab: String,
}

#[derive(Deserialize)]
struct HistoryArgs {
    action: BrowserHistoryAction,
}

#[derive(Deserialize)]
struct SnapshotArgs {
    interactive_only: Option<bool>,
    compact: Option<bool>,
    depth: Option<i64>,
    selector: Option<String>,
}

#[derive(Deserialize)]
struct ScreenshotArgs {
    full_page: Option<bool>,
    annotate: Option<bool>,
}

#[derive(Deserialize)]
struct ClickArgs {
    target: String,
    double: Option<bool>,
}

#[derive(Deserialize)]
struct FillArgs {
    target: String,
    text: String,
}

#[derive(Deserialize)]
struct TypeArgs {
    text: String,
    target: Option<String>,
}

#[derive(Deserialize)]
struct PressArgs {
    key: String,
}

#[derive(Deserialize)]
struct SelectArgs {
    target: String,
    values: Vec<String>,
}

#[derive(Deserialize)]
struct CheckArgs {
    target: String,
    checked: bool,
}

#[derive(Deserialize)]
struct HoverArgs {
    target: String,
}

#[derive(Deserialize)]
struct ScrollArgs {
    direction: Option<String>,
    pixels: Option<i64>,
    target: Option<String>,
}

#[derive(Deserialize)]
struct WaitArgs {
    target: Option<String>,
    ms: Option<i64>,
}

#[derive(Deserialize)]
struct GetArgs {
    what: String,
    target: Option<String>,
    name: Option<String>,
}

#[derive(Deserialize)]
struct EvalArgs {
    expression: String,
}

#[derive(Deserialize)]
struct ClearArgs {
    clear: Option<bool>,
}

fn plain<Args, Done>(name: &str, description: &str, fields: Shape, bench: &Rc<Bench>, handler: impl Fn(Rc<Bench>, Args) -> Done + 'static) -> AppTool
where
    Args: serde::de::DeserializeOwned + 'static,
    Done: Future<Output = Result<ToolResult>> + 'static,
{
    let bench = bench.clone();
    let extras = ToolExtras { always_load: ALWAYS_LOADED.contains(&name), ..ToolExtras::default() };
    tool_with(name, description, fields, extras, move |args| handler(bench.clone(), args))
}

struct Built {
    args: Vec<String>,
    done: String,
}

fn action<Args>(name: &str, description: &str, fields: Shape, bench: &Rc<Bench>, build: impl Fn(Args) -> Built + 'static) -> AppTool
where
    Args: serde::de::DeserializeOwned + 'static,
{
    plain(name, description, fields, bench, move |bench, args: Args| {
        let Built { args, done } = build(args);
        async move {
            bench.command(args, |_| format!("{done} Read the page again (browser_snapshot) to confirm the effect; refs go stale when the page changes.")).await
        }
    })
}

pub fn browser_mcp_server(session_id: &str, center: &Rc<BrowserCenter>) -> AppToolServer {
    let bench = Rc::new(Bench { session_id: session_id.to_owned(), center: center.clone() });
    let clear = || shape! { "clear": boolean().optional().describe("Clear them after reading (default true)") };
    create_tool_server(
        BROWSER_MCP_SERVER,
        vec![
            plain(
                "browser_tabs",
                "List this session's tabs in the built-in browser. The active tab is the one the other tools act on and the one the user sees in the browser panel.",
                shape! {},
                &bench,
                async |bench, _: NoFields| {
                    let tabs = bench.center.tabs(&bench.session_id);
                    Ok(tool_text(if tabs.is_empty() {
                        "No tabs yet. Open a page with browser_open.".to_owned()
                    } else {
                        tabs.iter().map(tab_line).collect::<Vec<_>>().join("\n")
                    }))
                },
            ),
            plain(
                "browser_open",
                "Open a URL in the built-in browser: in the active tab, or in a new tab with new_tab. localhost dev servers and sites the user allowed open without asking. Returns the page title and URL.",
                shape! {
                    "url": string().min(1).describe("http(s) URL; localhost:5173 and example.com are accepted"),
                    "new_tab": boolean().optional().describe("Open in a new tab and make it active (default false)"),
                },
                &bench,
                async |bench, args| bench.open(args).await,
            ),
            plain(
                "browser_tab_select",
                "Make one of this session's tabs active (a tab id from browser_tabs, like t2).",
                shape! { "tab": string().min(1) },
                &bench,
                async |bench, args: TabArgs| bench.told(bench.center.select(&bench.session_id, &args.tab), format!("Tab {} is active.", args.tab)).await,
            ),
            plain("browser_tab_close", "Close one of this session's tabs.", shape! { "tab": string().min(1) }, &bench, async |bench, args: TabArgs| {
                bench.told(bench.center.close_tab(&bench.session_id, &args.tab), format!("Closed tab {}.", args.tab)).await
            }),
            plain(
                "browser_history",
                "Go back, go forward or reload in the active tab.",
                shape! { "action": enumeration(BrowserHistoryAction::ALL) },
                &bench,
                async |bench, args: HistoryArgs| {
                    bench.command(words(&[args.action.as_str()]), |data| format!("Done. Now at {}.", written(data, "url").unwrap_or("the page"))).await
                },
            ),
            plain(
                "browser_snapshot",
                "Read the active tab as an accessibility tree with element refs (@e1) you pass to the other tools. Prefer it to screenshots for reading. Interactive elements only by default.",
                shape! {
                    "interactive_only": boolean().optional().describe("Only interactive elements (default true). Set false to read the page's text and structure"),
                    "compact": boolean().optional().describe("Drop empty structural nodes"),
                    "depth": number().int().min(1).max(50).optional(),
                    "selector": string().optional().describe("Read only inside this CSS selector"),
                },
                &bench,
                async |bench, args| bench.snapshot(args).await,
            ),
            plain(
                "browser_screenshot",
                "Take a screenshot of the active tab. Use it when the visual layout is the point; browser_snapshot reads the page better.",
                shape! {
                    "full_page": boolean().optional(),
                    "annotate": boolean().optional().describe("Number the interactive elements on the image, matching snapshot refs"),
                },
                &bench,
                async |bench, args| bench.screenshot(args).await,
            ),
            action("browser_click", "Click an element.", shape! { "target": target(), "double": boolean().optional() }, &bench, |args: ClickArgs| Built {
                args: words(&[if args.double == Some(true) { "dblclick" } else { "click" }, "--", &args.target]),
                done: format!("Clicked {}.", args.target),
            }),
            action(
                "browser_fill",
                "Clear an input or textarea and fill it with text (fires input and change events). Works for any language, including Korean.",
                shape! { "target": target(), "text": string() },
                &bench,
                |args: FillArgs| Built { args: words(&["fill", &literal(&args.target), "--", &args.text]), done: format!("Filled {}.", args.target) },
            ),
            action(
                "browser_type",
                "Type text with key events: into the element, or at the current focus when target is omitted. Use browser_fill to set a field's value.",
                shape! { "text": string().min(1), "target": target().optional() },
                &bench,
                |args: TypeArgs| Built {
                    args: match &args.target {
                        Some(target) => words(&["type", &literal(target), "--", &args.text]),
                        None => words(&["keyboard", "type", "--", &args.text]),
                    },
                    done: "Typed.".to_owned(),
                },
            ),
            action(
                "browser_press",
                "Press a key or a chord at the current focus: Enter, Tab, Escape, ArrowDown, Control+a, Meta+Enter.",
                shape! { "key": string().min(1) },
                &bench,
                |args: PressArgs| Built { args: words(&["press", "--", &args.key]), done: format!("Pressed {}.", args.key) },
            ),
            action(
                "browser_select",
                "Choose options in a select element by value.",
                shape! { "target": target(), "values": array(string()).min(1) },
                &bench,
                |args: SelectArgs| Built {
                    done: format!("Selected {}.", args.values.join(", ")),
                    args: words(&["select", "--", &args.target]).into_iter().chain(args.values).collect(),
                },
            ),
            action(
                "browser_check",
                "Check or uncheck a checkbox, radio or switch.",
                shape! { "target": target(), "checked": boolean() },
                &bench,
                |args: CheckArgs| Built {
                    args: words(&[if args.checked { "check" } else { "uncheck" }, "--", &args.target]),
                    done: format!("{} {}.", if args.checked { "Checked" } else { "Unchecked" }, args.target),
                },
            ),
            plain(
                "browser_hover",
                "Move the pointer over an element (menus and tooltips that open on hover).",
                shape! { "target": target() },
                &bench,
                async |bench, args: HoverArgs| bench.command(words(&["hover", "--", &args.target]), |_| format!("Hovering {}.", args.target)).await,
            ),
            plain(
                "browser_scroll",
                "Scroll the page, or scroll an element into view when target is given.",
                shape! {
                    "direction": enumeration(["up", "down", "left", "right"]).optional(),
                    "pixels": number().int().min(1).max(20_000).optional().describe("Default 300"),
                    "target": target().optional(),
                },
                &bench,
                async |bench, args: ScrollArgs| {
                    let line = match &args.target {
                        Some(target) => words(&["scrollintoview", "--", target]),
                        None => words(&["scroll", "--", args.direction.as_deref().unwrap_or("down"), &args.pixels.unwrap_or(300).to_string()]),
                    };
                    bench.command(line, |_| "Scrolled.".to_owned()).await
                },
            ),
            plain(
                "browser_wait",
                "Wait for an element to appear, or for some milliseconds.",
                shape! {
                    "target": target().optional(),
                    "ms": number().int().min(1).max(60_000).optional(),
                },
                &bench,
                async |bench, args: WaitArgs| {
                    let Some(what) = args.target.as_deref().map(literal).or(args.ms.map(|ms| ms.to_string())) else {
                        return Ok(tool_error("Give target or ms."));
                    };
                    bench.timed(words(&["wait", &what]), Some(90.0), |_| "Done waiting.".to_owned()).await
                },
            ),
            plain(
                "browser_get",
                "Read one thing from the page: an element's text, html, value, attribute or bounding box, how many elements match, or the page's title or URL.",
                shape! {
                    "what": enumeration(["text", "html", "value", "attr", "count", "box", "title", "url"]),
                    "target": target().optional().describe("The element (not needed for title and url)"),
                    "name": string().optional().describe("Attribute name for what: attr"),
                },
                &bench,
                async |bench, args| bench.get(args).await,
            ),
            plain(
                "browser_eval",
                "Evaluate JavaScript in the active tab and return the result as JSON (promises are awaited). Read state with it; drive the page with the other tools.",
                shape! { "expression": string().min(1) },
                &bench,
                async |bench, args: EvalArgs| {
                    bench
                        .command(words(&["eval", &literal(&args.expression)]), |data| match data.get("result") {
                            Some(Value::String(result)) => result.clone(),
                            Some(result) => json::pretty(result),
                            None => "undefined".to_owned(),
                        })
                        .await
                },
            ),
            plain("browser_console", "Read the active tab's console messages.", clear(), &bench, async |bench, args| {
                bench.messages("console", "messages", args).await
            }),
            plain("browser_errors", "Read the active tab's uncaught page errors.", clear(), &bench, async |bench, args| {
                bench.messages("errors", "errors", args).await
            }),
        ],
    )
}
