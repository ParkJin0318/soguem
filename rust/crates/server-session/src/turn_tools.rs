use std::cell::RefCell;
use std::rc::Rc;

use agent_drivers::{AppToolServer, ToolExtras, create_tool_server, tool_error, tool_text, tool_with};
use serde_json::Value;
use shared_session::{
    TURN_APP_ACTIONS, TURN_LIMITS, TURN_MCP_SERVER, TaskEntry, UPDATE_PLAN_DESCRIPTION, UPDATE_PLAN_TOOL, WRAP_UP_DELIVERABLE, WRAP_UP_DESCRIPTION,
    WRAP_UP_TOOL, apply_plan_update, complete_plan, wrap_up_content,
};
use zodlite::{array, boolean, enumeration, number, object, shape, string};

const LOADED: ToolExtras = ToolExtras { always_load: true, long_running: false, annotations: None };

pub fn turn_mcp_server(seed: &[TaskEntry]) -> AppToolServer {
    let tasks: Vec<TaskEntry> = seed.iter().filter(|task| task.id.starts_with("plan-")).cloned().collect();
    let tasks = Rc::new(RefCell::new(tasks));
    let planned = tasks.clone();
    let update_plan = tool_with(
        UPDATE_PLAN_TOOL,
        UPDATE_PLAN_DESCRIPTION,
        shape! {
            "scope": enumeration(["first_task", "continuation", "new_task"]).optional().describe(
                r#"Required with items: "first_task", "continuation" or "new_task" (see the tool description). Omit on advance / done / start updates."#,
            ),
            "items": array(object(shape! {
                "content": string().describe("The step, as a short imperative phrase (≤7 words)."),
                "status": enumeration(["pending", "in_progress", "completed"]),
            })).optional().describe(&format!(
                "The whole plan, in order (1–{} steps); replaces the previous list. Use on the first call and whenever the plan changes.",
                TURN_LIMITS.steps
            )),
            "advance": boolean().optional().describe("true: the in_progress step is done and the next pending step starts (the cheap, usual update)."),
            "done": array(number().int()).optional().describe("1-based numbers of steps just completed (out-of-order updates)."),
            "start": number().int().optional().describe("1-based number of the step now in progress (with done, for out-of-order updates)."),
        },
        LOADED,
        move |args: Value| {
            let reply = if args.get("items").is_some() && args.get("scope").is_none() {
                tool_error(
                    r#"items also needs "scope": "first_task", "continuation" or "new_task" — what this request is to the session. Send the same items again with it."#,
                )
            } else {
                apply_plan_update(&mut planned.borrow_mut(), &args).map_or_else(tool_error, tool_text)
            };
            async move { Ok(reply) }
        },
    );
    let wrap_up = tool_with(
        WRAP_UP_TOOL,
        WRAP_UP_DESCRIPTION,
        shape! {
            "recap": string().describe(&format!(
                "Two or three short sentences to the user (≤{} chars): what is now true or changed, then where it stands.",
                TURN_LIMITS.recap
            )),
            "ask": string().optional().describe(&format!(
                "The one question (≤{} chars) when the next move is the user's call — a choice, a go-ahead, an approval — naming your pick (actions[0]) and why. Omit it, and actions, when nothing waits on the user.",
                TURN_LIMITS.ask
            )),
            "blocked": boolean().optional().describe("true when your work stops here until the user answers; omit when the answer can wait."),
            "actions": array(object(shape! {
                "action": enumeration(TURN_APP_ACTIONS).optional().describe("An app action: commit (commit the working tree). Omit for a reply."),
                "label": string().optional().describe(&format!(
                    "For a reply: the button text, 1–3 words / {} characters — \"Yes, fix 1\", \"Not now\". Ignored for an app action.",
                    TURN_LIMITS.label
                )),
                "message": string().optional().describe(&format!(
                    "For a reply: what the click sends, up to {} characters of plain text. Omit when the label is the whole message.",
                    TURN_LIMITS.message
                )),
            })).optional().describe(&format!(
                "1–{} buttons, recommendation first. They are answers to your ask: the first accepts your recommendation, and another is there only when it is a realistic alternative.",
                TURN_LIMITS.actions
            )),
        },
        LOADED,
        move |args: Value| {
            let reply = match wrap_up_content(&args) {
                None => tool_error("recap is required: what is now true or changed and where it stands, said to the user in two or three sentences."),
                Some(shown) => {
                    complete_plan(&mut tasks.borrow_mut());
                    tool_text(if shown.ask.is_some() {
                        format!(
                            "Box shown with your question and buttons. Write your closing message now, as the last thing you say this turn; do not repeat the question. {WRAP_UP_DELIVERABLE}"
                        )
                    } else {
                        format!(
                            "Recap shown. Write your closing message now, as the last thing you say this turn, with only the detail the recap does not carry. {WRAP_UP_DELIVERABLE}"
                        )
                    })
                }
            };
            async move { Ok(reply) }
        },
    );
    create_tool_server(TURN_MCP_SERVER, vec![update_plan, wrap_up])
}
