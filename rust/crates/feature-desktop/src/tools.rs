use std::rc::Rc;

use agent_drivers::{AppTool, AppToolServer, JsonObject, ToolExtras, ToolResult, create_tool_server, tool_error, tool_text, tool_with};
use jskit::rt;
use jskit::{Result, Value, json, text};
use serde::Deserialize;
use serde_json::json as value;
use shared_base::{error_message, t, tc};
use zodlite::{Schema, Shape, array, boolean, enumeration, number, shape, string};

use crate::center::{AttachOptions, AttachedApp, DesktopCenter};
use crate::cli::{DesktopEnvelope, desktop_args};

pub const DESKTOP_MCP_SERVER: &str = "desktop";

const PREFIX: &str = "mcp__desktop__desktop_";
const RESULT_LIMIT: usize = 60_000;
const INSTRUCTIONS: &str = "Reads and operates macOS apps through the accessibility tree (agent-desktop). Attach an app with desktop_attach first; only attached apps can be read or operated. Read desktop_skills_get (name \"desktop\", then \"macos\") before the first use: its examples use CLI syntax, and each command is the tool of the same name with the same arguments.";
const REF_TIMEOUT: &str = "Maximum wait in milliseconds for the ref to resolve and become actionable (default 5000)";
const SURFACES: [&str; 8] = ["window", "focused", "menu", "menubar", "sheet", "popover", "alert", "menu-bar-extras"];
const READ_TOOLS: &[&str] = &["list_apps", "detach", "skills_get", "snapshot", "find", "get", "is", "list_windows", "list_surfaces", "wait"];
const APP_ACTIONS: &[&str] = &["press", "close_app"];
const ATTACH_TOOL: &str = "attach";

fn reference() -> Schema {
    string().js_regex_or(r"^@[A-Za-z0-9]+:e\d+$", "Use a qualified ref (@<snapshot_id>:eN) exactly as desktop_snapshot or desktop_find printed it")
}

fn app_name() -> Schema {
    string().min(1).optional().describe("Name of an attached app. Leave it out when exactly one app is attached")
}

fn timeout() -> Schema {
    number().int().min(0).max(120_000).optional()
}

#[derive(Default)]
struct Built {
    options: JsonObject,
    positionals: Vec<String>,
    note: Option<String>,
}

struct RefAction {
    name: &'static str,
    command: &'static str,
    description: &'static str,
    verb: fn() -> String,
    fields: fn() -> Shape,
    build: fn(&JsonObject) -> Built,
}

const PLAIN: RefAction = RefAction {
    name: "",
    command: "",
    description: "",
    verb: String::new,
    fields: Shape::new,
    build: |_| Built { options: JsonObject::new(), positionals: Vec::new(), note: None },
};

fn written(args: &JsonObject, name: &str) -> String {
    args.get(name).map_or_else(|| "undefined".to_owned(), json::display)
}

fn picked(args: &JsonObject, names: &[&str]) -> JsonObject {
    names.iter().filter_map(|name| Some(((*name).to_owned(), args.get(*name)?.clone()))).collect()
}

fn characters(value: &str) -> String {
    t!("{count, plural, one {# character} other {# characters}}", count = text::len(value) as i64)
}

const REF_ACTIONS: &[RefAction] = &[
    RefAction {
        name: "click",
        command: "click",
        verb: || t!("Click"),
        description: "Click an element through its accessibility press action. Headless: it does not take focus or move the pointer.",
        ..PLAIN
    },
    RefAction {
        name: "double_click",
        command: "double-click",
        verb: || t!("Double-click"),
        description: "Double-click an element. Works only where the element offers an open action (AXOpen); otherwise it returns POLICY_DENIED and you should use another control.",
        ..PLAIN
    },
    RefAction {
        name: "right_click",
        command: "right-click",
        verb: || t!("Right-click"),
        description: "Open an element's context menu. Then read it with desktop_snapshot surface: \"menu\".",
        ..PLAIN
    },
    RefAction {
        name: "type",
        command: "type",
        verb: || t!("Type"),
        description: "Insert text into a text field. It is inserted at once unless interval_ms is set.",
        fields: || {
            shape! {
                "text": string().max(20_000).describe("Text to type"),
                "interval_ms": number().int().min(1).max(2000).optional().describe("Type one keystroke every N ms instead of inserting the text at once"),
            }
        },
        build: |args| {
            let text = written(args, "text");
            Built { options: picked(args, &["interval_ms"]), note: Some(characters(&text)), positionals: vec![text] }
        },
    },
    RefAction {
        name: "set_value",
        command: "set-value",
        verb: || t!("Set value"),
        description: "Set an element's value directly through its accessibility attribute (sliders, steppers, fields that reject typing).",
        fields: || shape! { "value": string().max(20_000).describe("Value to set") },
        build: |args| {
            let value = written(args, "value");
            Built { note: Some(characters(&value)), positionals: vec![value], ..Built::default() }
        },
    },
    RefAction { name: "clear", command: "clear", verb: || tc!("desktop", "Clear"), description: "Clear a text field.", ..PLAIN },
    RefAction {
        name: "focus",
        command: "focus",
        verb: || t!("Focus"),
        description: "Give an element keyboard focus inside its app, without bringing the app forward.",
        ..PLAIN
    },
    RefAction {
        name: "select",
        command: "select",
        verb: || t!("Select"),
        description: "Select an option in a list, pop-up button or combo box by its visible name.",
        fields: || shape! { "value": string().min(1).max(2000).describe("Option to select") },
        build: |args| {
            let value = written(args, "value");
            Built { note: Some(t!("\"{value}\"", value = text::slice(&value, 0, 40))), positionals: vec![value], ..Built::default() }
        },
    },
    RefAction { name: "toggle", command: "toggle", verb: || t!("Toggle"), description: "Toggle a switch or checkbox.", ..PLAIN },
    RefAction {
        name: "check",
        command: "check",
        verb: || tc!("desktop", "Check"),
        description: "Check a checkbox. A checkbox that is already checked stays checked.",
        ..PLAIN
    },
    RefAction {
        name: "uncheck",
        command: "uncheck",
        verb: || t!("Uncheck"),
        description: "Uncheck a checkbox. A checkbox that is already unchecked stays unchecked.",
        ..PLAIN
    },
    RefAction { name: "expand", command: "expand", verb: || t!("Expand"), description: "Expand a disclosure, tree row or section.", ..PLAIN },
    RefAction { name: "collapse", command: "collapse", verb: || t!("Collapse"), description: "Collapse a disclosure, tree row or section.", ..PLAIN },
    RefAction {
        name: "scroll",
        command: "scroll",
        verb: || t!("Scroll"),
        description: "Scroll a scrollable element.",
        fields: || {
            shape! {
                "direction": enumeration(["up", "down", "left", "right"]).optional().describe("Default down"),
                "amount": number().int().min(1).max(100).optional().describe("Scroll units, default 3"),
            }
        },
        build: |args| Built {
            options: picked(args, &["direction", "amount"]),
            note: Some(args.get("direction").and_then(Value::as_str).unwrap_or("down").to_owned()),
            ..Built::default()
        },
    },
    RefAction { name: "scroll_to", command: "scroll-to", verb: || t!("Scroll into view"), description: "Scroll an element into view.", ..PLAIN },
];

fn listed(tool_name: &str, names: &[&str]) -> bool {
    tool_name.strip_prefix(PREFIX).is_some_and(|name| names.contains(&name))
}

fn is_ref_action(tool_name: &str) -> bool {
    tool_name.strip_prefix(PREFIX).is_some_and(|name| REF_ACTIONS.iter().any(|action| action.name == name))
}

pub fn is_desktop_action(tool_name: &str) -> bool {
    is_ref_action(tool_name) || listed(tool_name, APP_ACTIONS)
}

pub fn desktop_action_target(session_id: &str, center: &DesktopCenter, tool_name: &str, input: &JsonObject) -> Option<Rc<AttachedApp>> {
    let given = |name: &str| input.get(name).and_then(Value::as_str);
    if is_ref_action(tool_name) {
        return center.ref_owner(session_id, given("ref_id")?).ok();
    }
    if listed(tool_name, APP_ACTIONS) { center.scope(session_id, given("app")).ok() } else { None }
}

pub fn desktop_auto_allowed(session_id: &str, center: &DesktopCenter, name: &str, input: &Value) -> bool {
    if listed(name, READ_TOOLS) {
        return true;
    }
    let app = input.get("app").and_then(Value::as_str).filter(|_| listed(name, &[ATTACH_TOOL]) && input.get("activate") != Some(&Value::Bool(true)));
    app.is_some_and(|app| center.attached(session_id, app).is_some())
}

fn reply(envelope: &DesktopEnvelope) -> ToolResult {
    let text = json::stringify(envelope);
    let size = text::len(&text);
    if size > RESULT_LIMIT {
        return tool_error(format!(
            "The result is {size} characters, too large to return. Narrow it: pass skeleton: true to map the app and then root: <ref> to drill into one region; interactive_only and compact drop static and wrapper nodes; desktop_find returns only the matching elements."
        ));
    }
    if envelope.is_ok() { tool_text(text) } else { tool_error(text) }
}

fn seconds(ms: Option<f64>, fallback: f64) -> f64 {
    (ms.unwrap_or(fallback) / 1000.0).ceil() + 15.0
}

fn describe_app(app: &AttachedApp) -> String {
    format!(
        "{}{}{}",
        app.name,
        if app.development() { " (a build from this session's folder: actions follow the permission mode)" } else { " (actions ask the user each time)" },
        if app.running() { "" } else { " — not running" }
    )
}

fn taken(args: &mut JsonObject, name: &str) -> Option<String> {
    args.shift_remove(name)?.as_str().map(str::to_owned)
}

struct Bench {
    session_id: String,
    center: Rc<DesktopCenter>,
}

impl Bench {
    fn scope(&self, app: Option<&str>) -> Result<Rc<AttachedApp>> {
        self.center.scope(&self.session_id, app)
    }

    async fn read(&self, app: &AttachedApp, args: Vec<String>, timeout: Option<f64>) -> Result<ToolResult> {
        let envelope = self.center.run(&self.session_id, args, timeout).await?;
        self.center.remember(&self.session_id, app, &envelope);
        Ok(reply(&envelope))
    }

    async fn attach(&self, args: AttachArgs) -> Result<ToolResult> {
        let options = AttachOptions { announce: true, activate: args.activate == Some(true) };
        let outcome = self.center.attach(&self.session_id, &args.app, options).await?;
        let windows = if outcome.windows.is_empty() {
            "It has no window yet: wait with desktop_wait window, or attach again with activate: true.".to_owned()
        } else {
            let listed: Vec<String> = outcome.windows.iter().map(|window| format!("{} \"{}\"", window.id, window.title)).collect();
            format!("Windows: {}.", listed.join(", "))
        };
        let done = if outcome.launched { "Launched and attached" } else { "Attached" };
        Ok(tool_text(format!("{done} {}. {windows} Use this name as app.", describe_app(&outcome.app))))
    }

    fn detach(&self, args: &AppArgs) -> ToolResult {
        let removed = self.center.detach(&self.session_id, args.app.as_deref());
        if removed.is_empty() {
            return tool_text("Nothing was attached under that name.");
        }
        tool_text(format!("Detached {}.", removed.iter().map(|app| app.name.as_str()).collect::<Vec<_>>().join(", ")))
    }

    async fn list_apps(&self) -> Result<ToolResult> {
        let choices = self.center.choices(&self.session_id).await?;
        let attached = self.center.session(&self.session_id).apps;
        let lines: Vec<String> = choices
            .iter()
            .map(|choice| format!("- {}{}", choice.name, if choice.attached { " — attached" } else { "" }))
            .chain(attached.iter().filter(|app| !app.running).map(|app| format!("- {} — attached, not running", app.name)))
            .collect();
        Ok(tool_text(if lines.is_empty() { "No apps with windows are running.".to_owned() } else { lines.join("\n") }))
    }

    async fn guide(&self, args: GuideArgs) -> Result<ToolResult> {
        let names: Vec<&str> = std::iter::once(args.name.as_str()).chain(args.reference.as_deref()).collect();
        let envelope = self.center.plain(desktop_args(&["skills", "get"], &Value::Null, &names), None).await?;
        Ok(envelope.text("content").map_or_else(|| reply(&envelope), tool_text))
    }

    async fn observe(&self, command: &str, mut args: JsonObject, fallback: f64) -> Result<ToolResult> {
        let (name, root) = (taken(&mut args, "app"), taken(&mut args, "root"));
        let (app, mut options) = match root {
            Some(root) => {
                let app = self.center.ref_owner(&self.session_id, &root)?;
                (app, JsonObject::from_iter([("root".to_owned(), Value::from(root))]))
            }
            None => {
                let app = self.scope(name.as_deref())?;
                let options = JsonObject::from_iter([("app".to_owned(), Value::from(app.name.clone()))]);
                (app, options)
            }
        };
        let timeout = seconds(args.get("timeout_ms").and_then(Value::as_f64), fallback);
        options.extend(args);
        self.read(&app, desktop_args(&[command], &Value::Object(options), &[]), Some(timeout)).await
    }

    async fn property(&self, command: &str, args: PropertyArgs) -> Result<ToolResult> {
        let app = self.center.ref_owner(&self.session_id, &args.ref_id)?;
        self.read(&app, desktop_args(&[command], &value!({ "property": args.property }), &[&args.ref_id]), None).await
    }

    async fn list(&self, command: &str, args: AppArgs) -> Result<ToolResult> {
        let app = self.scope(args.app.as_deref())?;
        self.read(&app, desktop_args(&[command], &value!({ "app": app.name }), &[]), None).await
    }

    async fn wait(&self, mut args: JsonObject) -> Result<ToolResult> {
        let name = taken(&mut args, "app");
        let pause = args.shift_remove("ms");
        let modes = ["text", "element", "window", "event"].iter().filter(|mode| args.contains_key(**mode)).count()
            + ["menu", "menu_closed"].iter().filter(|mode| args.get(**mode) == Some(&Value::Bool(true))).count()
            + usize::from(pause.is_some());
        if modes != 1 {
            return Ok(tool_error("Give exactly one of ms, text, element, window, event, menu or menu_closed."));
        }
        if let Some(ms) = pause {
            let line = desktop_args(&["wait"], &Value::Null, &[&json::display(&ms)]);
            return Ok(reply(&self.center.plain(line, Some(seconds(ms.as_f64(), 0.0))).await?));
        }
        let app = match args.get("element").and_then(Value::as_str) {
            Some(element) => self.center.ref_owner(&self.session_id, element)?,
            None => self.scope(name.as_deref())?,
        };
        let timeout = seconds(args.get("timeout").and_then(Value::as_f64), 30_000.0);
        let mut options = JsonObject::from_iter([("app".to_owned(), Value::from(app.name.clone()))]);
        options.extend(args);
        self.read(&app, desktop_args(&["wait"], &Value::Object(options), &[]), Some(timeout)).await
    }

    async fn act(&self, action: &RefAction, args: JsonObject) -> Result<ToolResult> {
        let reference = written(&args, "ref_id");
        let app = self.center.ref_owner(&self.session_id, &reference)?;
        let Built { mut options, positionals, note } = (action.build)(&args);
        let parts = [Some((action.verb)()), self.center.ref_label(&self.session_id, &reference), note];
        let label = parts.into_iter().flatten().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
        options.extend(picked(&args, &["timeout_ms"]));
        let positionals: Vec<&str> = std::iter::once(reference.as_str()).chain(positionals.iter().map(String::as_str)).collect();
        let typing = args.get("text").and_then(Value::as_str).map_or(0.0, |text| (text::len(text) as f64 * 0.05).ceil());
        let timeout = seconds(args.get("timeout_ms").and_then(Value::as_f64), 5000.0) + typing;
        let outcome = self.center.run(&self.session_id, desktop_args(&[action.command], &Value::Object(options), &positionals), Some(timeout)).await;
        self.center.note_action(&self.session_id, &label, &app.name, outcome.as_ref());
        Ok(reply(&outcome?))
    }

    async fn press(&self, args: PressArgs) -> Result<ToolResult> {
        let app = self.scope(args.app.as_deref())?;
        let label = t!("Key · {combo}", combo = args.combo.clone());
        let line = desktop_args(&["press"], &value!({ "app": app.name, "window_id": args.window_id }), &[&args.combo]);
        let envelope = self.center.run(&self.session_id, line, None).await?;
        self.center.note_action(&self.session_id, &label, &app.name, Ok(&envelope));
        Ok(reply(&envelope))
    }

    async fn close_app(&self, args: CloseArgs) -> Result<ToolResult> {
        let app = self.scope(args.app.as_deref())?;
        let line = desktop_args(&["close-app"], &value!({ "force": args.force }), &[&app.name]);
        let envelope = self.center.run(&self.session_id, line, Some(60.0)).await?;
        let label = if args.force == Some(true) { t!("Force quit app") } else { t!("Quit app") };
        self.center.note_action(&self.session_id, &label, &app.name, Ok(&envelope));
        Ok(reply(&envelope))
    }
}

#[derive(Deserialize)]
struct NoFields {}

#[derive(Deserialize)]
struct AttachArgs {
    app: String,
    activate: Option<bool>,
}

#[derive(Deserialize)]
struct AppArgs {
    app: Option<String>,
}

#[derive(Deserialize)]
struct GuideArgs {
    name: String,
    reference: Option<String>,
}

#[derive(Deserialize)]
struct PropertyArgs {
    ref_id: String,
    property: Option<String>,
}

#[derive(Deserialize)]
struct PressArgs {
    combo: String,
    app: Option<String>,
    window_id: Option<String>,
}

#[derive(Deserialize)]
struct CloseArgs {
    app: Option<String>,
    force: Option<bool>,
}

fn guarded<Args, Done>(name: &str, description: &str, fields: Shape, bench: &Rc<Bench>, handler: impl Fn(Rc<Bench>, Args) -> Done + 'static) -> AppTool
where
    Args: serde::de::DeserializeOwned + 'static,
    Done: Future<Output = Result<ToolResult>> + 'static,
{
    let bench = bench.clone();
    let extras = ToolExtras { always_load: name == "desktop_attach", ..ToolExtras::default() };
    tool_with(name, description, fields, extras, move |args| {
        let work = rt::start(handler(bench.clone(), args));
        async move { Ok(work.wait().await.unwrap_or_else(|error| tool_error(error_message(error)))) }
    })
}

fn ref_tool(action: &'static RefAction, bench: &Rc<Bench>) -> AppTool {
    let mut fields = shape! { "ref_id": reference().describe("Qualified ref from desktop_snapshot or desktop_find (@<snapshot_id>:eN)") };
    fields.extend((action.fields)());
    fields.insert("timeout_ms".to_owned(), timeout().describe(REF_TIMEOUT));
    guarded(&format!("desktop_{}", action.name), action.description, fields, bench, async move |bench, args| bench.act(action, args).await)
}

pub fn desktop_mcp_server(session_id: &str, center: &Rc<DesktopCenter>) -> AppToolServer {
    let bench = Rc::new(Bench { session_id: session_id.to_owned(), center: center.clone() });
    let mut tools = vec![
        guarded(
            "desktop_attach",
            "Attach a macOS app to this session so you can read and operate its UI through the accessibility tree (no screenshots, no pixel coordinates). Only attached apps can be read or operated, and the user sees which apps are attached. Pass the app's name as desktop_list_apps prints it, a bundle id, or the path of an .app bundle you built; an app that is not running is launched in the background without taking focus. Call this before desktop_snapshot.",
            shape! {
                "app": string().min(1).describe("App name from desktop_list_apps, bundle id (com.example.App), or path to an .app bundle"),
                "activate": boolean().optional().describe("Bring the app forward and wait for a window. This takes the user's focus; use it only when the app shows no window otherwise"),
            },
            &bench,
            async |bench, args| bench.attach(args).await,
        ),
        guarded(
            "desktop_detach",
            "Detach an app from this session. The app keeps running; its refs stop working.",
            shape! {
                "app": string().min(1).optional().describe("Attached app name. Leave it out to detach every app"),
            },
            &bench,
            async |bench, args| Ok(bench.detach(&args)),
        ),
        guarded(
            "desktop_list_apps",
            "List the running apps that have windows, and which of them are attached to this session.",
            shape! {},
            &bench,
            async |bench, _: NoFields| bench.list_apps().await,
        ),
        guarded(
            "desktop_skills_get",
            "Read the guide that ships inside agent-desktop, version-matched: \"desktop\" is the observe-act-verify loop, refs and retry rules; \"macos\" is what differs on this OS. Read both before the first use. Examples use CLI syntax: `agent-desktop snapshot --app Finder -i` is desktop_snapshot with { app: \"Finder\", interactive_only: true }. Global flags (--session, --headed, --wait-for) and commands that have no tool here are not available.",
            shape! {
                "name": enumeration(["desktop", "macos"]).describe("Which guide"),
                "reference": string().min(1).max(100).optional().describe("A reference file the guide names, e.g. workflows or troubleshooting. Omit for the main guide"),
            },
            &bench,
            async |bench, args| bench.guide(args).await,
        ),
        guarded(
            "desktop_snapshot",
            "Capture an attached app's accessibility tree as JSON, with a ref for every element you can act on. Refs belong to this snapshot and go stale when the UI changes. For a dense app (Electron, browsers) map it first with skeleton: true, interactive_only: true, compact: true, then drill into one region with root.",
            shape! {
                "app": app_name(),
                "window_id": string().min(1).optional().describe("Scope to one window (from desktop_list_windows). Needed when the app has several windows"),
                "root": reference().optional().describe("Start from this ref instead of the window root. Adds refs to the same snapshot id"),
                "surface": enumeration(SURFACES).optional().describe("Surface to capture instead of the window: a menu, sheet, alert or popover that is open, or the app's menubar"),
                "interactive_only": boolean().optional().describe("Interactive elements only"),
                "compact": boolean().optional().describe("Collapse single-child unnamed nodes"),
                "skeleton": boolean().optional().describe("Shallow overview with children_count on cut branches"),
                "max_depth": number().int().min(1).max(50).optional().describe("Maximum tree depth, default 10"),
                "include_bounds": boolean().optional().describe("Include element bounds"),
                "timeout_ms": timeout().describe("Observation deadline, default 3000. Raise it for a slow Chromium renderer"),
            },
            &bench,
            async |bench, args| bench.observe("snapshot", args, 3000.0).await,
        ),
        guarded(
            "desktop_find",
            "Search an attached app's elements by role, name, value or text, and get refs for the matches. Cheaper than a snapshot when you know what you are looking for.",
            shape! {
                "app": app_name(),
                "window_id": string().min(1).optional().describe("Scope to one window (from desktop_list_windows)"),
                "root": reference().optional().describe("Search only inside this ref's subtree"),
                "surface": enumeration(SURFACES).optional().describe("Surface to search instead of the window"),
                "role": string().min(1).optional().describe("Accessibility role: button, textfield, checkbox, menuitem …"),
                "name": string().optional().describe("Accessible name or label"),
                "text": string().optional().describe("Text in name, value, title or description"),
                "value": string().optional().describe("Current value"),
                "description": string().optional().describe("Accessible description"),
                "native_id": string().optional().describe("Native automation id (AXIdentifier)"),
                "states": array(string().min(1)).max(10).optional().describe("State tokens; append =true or =false"),
                "exact": boolean().optional().describe("Exact (case-insensitive) matches"),
                "first": boolean().optional(),
                "last": boolean().optional(),
                "nth": number().int().min(0).optional().describe("Return the Nth match (0-indexed)"),
                "limit": number().int().min(0).max(500).optional().describe("At most N matches, default 50"),
                "count": boolean().optional().describe("Return the match count only"),
                "timeout_ms": timeout().describe("Traversal deadline, default 5000"),
            },
            &bench,
            async |bench, args| bench.observe("find", args, 5000.0).await,
        ),
        guarded(
            "desktop_get",
            "Read one property of an element. Use it to confirm an action took effect.",
            shape! {
                "ref_id": reference(),
                "property": enumeration(["text", "value", "title", "bounds", "role", "states"]).optional().describe("Default text"),
            },
            &bench,
            async |bench, args| bench.property("get", args).await,
        ),
        guarded(
            "desktop_is",
            "Check one state of an element.",
            shape! {
                "ref_id": reference(),
                "property": enumeration(["visible", "enabled", "checked", "focused", "expanded", "selected"]).optional().describe("Default visible"),
            },
            &bench,
            async |bench, args| bench.property("is", args).await,
        ),
        guarded(
            "desktop_list_windows",
            "List an attached app's windows with their ids and titles.",
            shape! { "app": app_name() },
            &bench,
            async |bench, args| bench.list("list-windows", args).await,
        ),
        guarded(
            "desktop_list_surfaces",
            "List the surfaces an attached app is showing now (menu, sheet, alert, popover). While one is open, refs from the window behind it are the wrong target.",
            shape! { "app": app_name() },
            &bench,
            async |bench, args| bench.list("list-surfaces", args).await,
        ),
        guarded(
            "desktop_wait",
            "Wait for the UI instead of sleeping: for text to appear, an element to reach a state, a window or menu to open, a lifecycle event, or a plain pause (ms). Give one mode.",
            shape! {
                "app": app_name(),
                "ms": number().int().min(1).max(30_000).optional().describe("Plain pause in milliseconds"),
                "text": string().min(1).optional().describe("Block until this text appears in the app"),
                "count": number().int().min(0).optional().describe("Expected match count for a text wait"),
                "element": reference().optional().describe("Block until this ref satisfies predicate"),
                "predicate": enumeration(["exists", "enabled", "visible", "actionable", "value"]).optional(),
                "value": string().optional().describe("Expected value for predicate value"),
                "action": enumeration(["click", "type", "set-value", "clear"]).optional().describe("Action for predicate actionable"),
                "window": string().min(1).optional().describe("Block until a window with this title appears"),
                "window_id": string().min(1).optional().describe("Narrow an event wait to one window"),
                "event": enumeration(["window-opened", "window-closed", "focus-changed", "surface-appeared", "surface-dismissed"]).optional(),
                "menu": boolean().optional().describe("Block until a menu is open"),
                "menu_closed": boolean().optional().describe("Block until the menu is dismissed"),
                "timeout": number().int().min(0).max(120_000).optional().describe("Timeout in milliseconds, default 30000"),
            },
            &bench,
            async |bench, args| bench.wait(args).await,
        ),
    ];
    tools.extend(REF_ACTIONS.iter().map(|action| ref_tool(action, &bench)));
    tools.push(guarded("desktop_press", "Send a key combo to an attached app without focusing it: return, escape, tab, cmd+s, shift+tab … It never runs a menu item; click the menu item instead. Quit shortcuts are refused: use desktop_close_app.", shape! {
        "combo": string().min(1).max(60).describe("Key combo: return, escape, cmd+c, shift+tab …"),
        "app": app_name(),
        "window_id": string().min(1).optional().describe("Target the instance that owns this window, when several share one name"),
    }, &bench, async |bench, args| bench.press(args).await));
    tools.push(guarded(
        "desktop_close_app",
        "Quit an attached app gracefully. It stays attached, so desktop_attach launches it again.",
        shape! {
            "app": app_name(),
            "force": boolean().optional().describe("Terminate the process instead of asking it to quit. Unsaved work is lost"),
        },
        &bench,
        async |bench, args| bench.close_app(args).await,
    ));
    AppToolServer { instructions: Some(INSTRUCTIONS.to_owned()), ..create_tool_server(DESKTOP_MCP_SERVER, tools) }
}
