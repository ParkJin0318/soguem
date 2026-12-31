use std::cell::RefCell;
use std::rc::Rc;

use agent_drivers::{AppTool, AppToolServer, ToolExtras, ToolResult, create_tool_server, tool, tool_error, tool_text, tool_with};
use indexmap::{IndexMap, IndexSet};
use jskit::rt::LocalFuture;
use jskit::text::trim;
use serde::Deserialize;
use server_session::{SessionContribution, SessionExtension, SessionExtensionContext};
use shared_base::new_id;
use shared_session::{
    AgentKind, CONSULT_DESCRIPTION, CONSULT_TIMEOUT, CONSULT_TOOL, ConsultQuestion, DELEGATE_DESCRIPTION, DELEGATE_SYSTEM_PROMPT, DELEGATE_TOOL,
    DISMISS_TASK_DESCRIPTION, DISMISS_TASK_TOOL, DelegatedTask, LIST_SESSIONS_DESCRIPTION, LIST_SESSIONS_TOOL, READ_SESSION_DESCRIPTION, READ_SESSION_TOOL,
    SEND_MESSAGE_DESCRIPTION, SEND_MESSAGE_TOOL, SESSION_ALLOWED_TOOLS, SESSION_MCP_SERVER, SPAWN_TASK_DESCRIPTION, SPAWN_TASK_SYSTEM_PROMPT, SPAWN_TASK_TOOL,
    STOP_WORKER_DESCRIPTION, STOP_WORKER_TOOL, WORKER_SYSTEM_PROMPT, WorkerIsolation,
};
use zodlite::{enumeration, number, shape, string};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkerReply {
    pub ok: bool,
    pub text: String,
}

impl WorkerReply {
    pub fn done(text: impl Into<String>) -> Self {
        WorkerReply { ok: true, text: text.into() }
    }

    pub fn refused(text: impl Into<String>) -> Self {
        WorkerReply { ok: false, text: text.into() }
    }
}

impl From<WorkerReply> for ToolResult {
    fn from(reply: WorkerReply) -> Self {
        if reply.ok { tool_text(reply.text) } else { tool_error(reply.text) }
    }
}

pub trait PeerSessions {
    fn list(&self, self_id: Option<&str>, limit: usize) -> Vec<String>;
    fn read(&self, session_id: &str, last: usize) -> Option<String>;
    fn send(&self, from_id: Option<&str>, to_id: &str, message: &str) -> WorkerReply;
}

pub trait WorkerTools {
    fn delegate(&self, self_id: Option<String>, task: DelegatedTask) -> LocalFuture<WorkerReply>;
    fn stop(&self, self_id: Option<&str>, worker_id: &str) -> WorkerReply;
    fn consult(&self, self_id: Option<String>, question: ConsultQuestion, timeout_seconds: Option<i64>) -> LocalFuture<WorkerReply>;
    fn model_hint(&self) -> String;
    fn retain(&self, ids: &IndexSet<String>);
}

jskit::string_enum! {
    pub enum SpawnedTaskStatus { Offered = "offered", Started = "started", Dismissed = "dismissed" }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpawnedTaskRecord {
    pub task_id: String,
    pub title: String,
    pub prompt: String,
    pub cwd: Option<String>,
    pub worktree_of: Option<String>,
    pub status: SpawnedTaskStatus,
}

#[derive(Default)]
struct TaskList(RefCell<IndexMap<String, SpawnedTaskRecord>>);

impl TaskList {
    fn status(&self, task_id: &str) -> Option<SpawnedTaskStatus> {
        self.0.borrow().get(task_id).map(|task| task.status)
    }

    fn put(&self, task: SpawnedTaskRecord) {
        self.0.borrow_mut().insert(task.task_id.clone(), task);
    }

    fn mark(&self, task_id: &str, status: SpawnedTaskStatus) {
        if let Some(task) = self.0.borrow_mut().get_mut(task_id) {
            task.status = status;
        }
    }
}

pub struct SpawnedTasks {
    tasks: Rc<TaskList>,
    peers: Rc<dyn PeerSessions>,
    workers: Option<Rc<dyn WorkerTools>>,
    pack_directory: RefCell<Option<String>>,
}

#[derive(Deserialize)]
struct ConsultArgs {
    prompt: String,
    agent: Option<AgentKind>,
    model: Option<String>,
    timeout_seconds: Option<i64>,
}

#[derive(Deserialize)]
struct DelegateArgs {
    title: String,
    prompt: String,
    agent: Option<AgentKind>,
    model: Option<String>,
    isolation: Option<WorkerIsolation>,
}

#[derive(Deserialize)]
struct StopWorkerArgs {
    session_id: String,
}

#[derive(Deserialize)]
struct SpawnTaskArgs {
    title: String,
    prompt: String,
}

#[derive(Deserialize)]
struct DismissTaskArgs {
    task_id: String,
}

#[derive(Deserialize)]
struct ListSessionsArgs {
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct ReadSessionArgs {
    session_id: String,
    last: Option<usize>,
}

#[derive(Deserialize)]
struct SendMessageArgs {
    session_id: String,
    message: String,
}

fn named_model(model: Option<String>) -> Option<String> {
    model.map(|model| trim(&model).to_owned()).filter(|model| !model.is_empty())
}

fn always_loaded() -> ToolExtras {
    ToolExtras { always_load: true, ..ToolExtras::default() }
}

impl SpawnedTasks {
    pub fn new(peers: Rc<dyn PeerSessions>, workers: Option<Rc<dyn WorkerTools>>) -> Rc<Self> {
        Rc::new(SpawnedTasks { tasks: Rc::default(), peers, workers, pack_directory: RefCell::default() })
    }

    pub fn set_pack_directory(&self, directory: Option<String>) {
        self.pack_directory.replace(directory);
    }

    pub fn get(&self, task_id: &str) -> Option<SpawnedTaskRecord> {
        self.tasks.0.borrow().get(task_id).cloned()
    }

    pub fn put(&self, task: SpawnedTaskRecord) {
        self.tasks.put(task);
    }

    pub fn claim(&self, task_id: &str) -> bool {
        match self.tasks.status(task_id) {
            None => true,
            Some(SpawnedTaskStatus::Offered) => {
                self.tasks.mark(task_id, SpawnedTaskStatus::Started);
                true
            }
            Some(_) => false,
        }
    }

    pub fn release(&self, task_id: &str) {
        if self.tasks.status(task_id) == Some(SpawnedTaskStatus::Started) {
            self.tasks.mark(task_id, SpawnedTaskStatus::Offered);
        }
    }

    pub fn extension(self: &Rc<Self>) -> Rc<dyn SessionExtension> {
        Rc::new(SpawnTasksExtension(self.clone()))
    }

    fn worker_tools(&self, context: &SessionExtensionContext) -> Vec<AppTool> {
        let Some(workers) = &self.workers else { return Vec::new() };
        let hint = workers.model_hint();
        let hint = if hint.is_empty() { String::new() } else { format!(" {hint}") };
        let model = |subject: &str| {
            string().optional().describe(&format!("Model for {subject}, as that agent names it. Omit for the model last chosen for that agent.{hint}"))
        };
        let agent = || enumeration(AgentKind::ALL).optional();
        let timeout = number()
            .int()
            .min(CONSULT_TIMEOUT.min as f64)
            .max(CONSULT_TIMEOUT.max as f64)
            .optional()
            .describe(&format!("How long to wait for the answer (default {}).", CONSULT_TIMEOUT.default));
        let consult = {
            let (workers, self_id) = (workers.clone(), context.session_id.clone());
            tool_with(
                CONSULT_TOOL,
                CONSULT_DESCRIPTION,
                shape! {
                    "prompt": string().describe("The whole question, self-contained: paste the text, diff or facts the other agent needs."),
                    "agent": agent().describe("Which agent to ask. Omit for the same agent as this session, or the agent that offers the model you name."),
                    "model": model("the answer"),
                    "timeout_seconds": timeout,
                },
                ToolExtras { long_running: true, ..ToolExtras::default() },
                move |args: ConsultArgs| {
                    let question = ConsultQuestion { prompt: trim(&args.prompt).to_owned(), agent: args.agent, model: named_model(args.model) };
                    let asked = workers.consult(self_id.clone(), question, args.timeout_seconds);
                    async move { Ok(asked.await.into()) }
                },
            )
        };
        if context.worker_of.is_some() {
            return vec![consult];
        }
        let delegate = {
            let (workers, self_id) = (workers.clone(), context.session_id.clone());
            tool(
                DELEGATE_TOOL,
                DELEGATE_DESCRIPTION,
                shape! {
                    "title": string().describe("Under 60 characters; names the worker session."),
                    "prompt": string().describe("The standalone task for the worker: file paths, what to do, what done looks like, what to report back."),
                    "agent": agent().describe("Which agent runs the worker. Omit for the same agent as this session, or the agent that offers the model you name."),
                    "model": model("the worker"),
                    "isolation": enumeration(WorkerIsolation::ALL).optional().describe("\"shared\" (default) runs in this session's folder; \"worktree\" runs in a new git worktree of this repository."),
                },
                move |args: DelegateArgs| {
                    let (workers, self_id) = (workers.clone(), self_id.clone());
                    async move {
                        let title = trim(&args.title).to_owned();
                        let prompt = trim(&args.prompt).to_owned();
                        if title.is_empty() || prompt.is_empty() {
                            return Ok(tool_error("title and prompt must not be empty."));
                        }
                        let task = DelegatedTask { title, prompt, agent: args.agent, model: named_model(args.model), isolation: args.isolation };
                        Ok(workers.delegate(self_id, task).await.into())
                    }
                },
            )
        };
        let stop = {
            let (workers, self_id) = (workers.clone(), context.session_id.clone());
            tool(
                STOP_WORKER_TOOL,
                STOP_WORKER_DESCRIPTION,
                shape! { "session_id": string().describe("The worker's session_id, from delegate or list_sessions.") },
                move |args: StopWorkerArgs| {
                    let reply = workers.stop(self_id.as_deref(), &args.session_id);
                    async move { Ok(reply.into()) }
                },
            )
        };
        vec![delegate, stop, consult]
    }

    fn spawn_tool(&self, context: &SessionExtensionContext) -> AppTool {
        let tasks = self.tasks.clone();
        let (cwd, worktree_of) = (context.cwd.clone(), context.worktree_of.clone());
        tool_with(
            SPAWN_TASK_TOOL,
            SPAWN_TASK_DESCRIPTION,
            shape! {
                "title": string().describe("Under 60 characters; names the task."),
                "prompt": string().describe("The standalone prompt for the new session: file paths, what is wrong, what done looks like."),
                "tldr": string().optional().describe("One sentence for the chip: why this matters."),
            },
            always_loaded(),
            move |args: SpawnTaskArgs| {
                let task_id = format!("task_{}", &new_id().replace('-', "").to_lowercase()[..8]);
                let shown = format!("Chip shown to the user (task_id: {task_id}). Continue your current work; the user decides whether to start it.");
                tasks.put(SpawnedTaskRecord {
                    task_id,
                    title: trim(&args.title).to_owned(),
                    prompt: trim(&args.prompt).to_owned(),
                    cwd: cwd.clone(),
                    worktree_of: worktree_of.clone(),
                    status: SpawnedTaskStatus::Offered,
                });
                async move { Ok(tool_text(shown)) }
            },
        )
    }

    fn dismiss_tool(&self) -> AppTool {
        let tasks = self.tasks.clone();
        tool_with(
            DISMISS_TASK_TOOL,
            DISMISS_TASK_DESCRIPTION,
            shape! {
                "task_id": string().describe("The task_id returned by the spawn_task call that created the chip."),
                "reason": string().optional().describe("Optional one-line reason the suggestion is no longer needed, e.g. \"fixed in this session\"."),
            },
            always_loaded(),
            move |args: DismissTaskArgs| {
                let result = match tasks.status(&args.task_id) {
                    None => tool_error(format!("No chip with task_id {}. Nothing to withdraw.", args.task_id)),
                    Some(SpawnedTaskStatus::Started) => tool_text("The user already started this task in its own session; it cannot be withdrawn."),
                    Some(_) => {
                        tasks.mark(&args.task_id, SpawnedTaskStatus::Dismissed);
                        tool_text("Chip withdrawn.")
                    }
                };
                async move { Ok(result) }
            },
        )
    }

    fn peer_tools(&self, context: &SessionExtensionContext) -> [AppTool; 3] {
        let (peers, self_id) = (self.peers.clone(), context.session_id.clone());
        let list = tool(
            LIST_SESSIONS_TOOL,
            LIST_SESSIONS_DESCRIPTION,
            shape! { "limit": number().int().min(1.0).max(50.0).optional().describe("How many to list (default 20).") },
            move |args: ListSessionsArgs| {
                let rows = peers.list(self_id.as_deref(), args.limit.unwrap_or(20));
                async move { Ok(tool_text(if rows.is_empty() { "No other sessions are open in this app.".to_owned() } else { rows.join("\n") })) }
            },
        );
        let peers = self.peers.clone();
        let read = tool(
            READ_SESSION_TOOL,
            READ_SESSION_DESCRIPTION,
            shape! {
                "session_id": string().describe("The id from list_sessions."),
                "last": number().int().min(1.0).max(100.0).optional().describe("How many recent messages to read (default 20)."),
            },
            move |args: ReadSessionArgs| {
                let result = match peers.read(&args.session_id, args.last.unwrap_or(20)) {
                    None => tool_error(format!("No session with id {}. Call list_sessions.", args.session_id)),
                    Some(transcript) => tool_text(transcript),
                };
                async move { Ok(result) }
            },
        );
        let (peers, self_id) = (self.peers.clone(), context.session_id.clone());
        let send = tool(
            SEND_MESSAGE_TOOL,
            SEND_MESSAGE_DESCRIPTION,
            shape! {
                "session_id": string().describe("The id from list_sessions."),
                "message": string().describe("Plain text for the other session."),
            },
            move |args: SendMessageArgs| {
                let reply = peers.send(self_id.as_deref(), &args.session_id, &args.message);
                async move { Ok(reply.into()) }
            },
        );
        [list, read, send]
    }

    fn server(&self, context: &SessionExtensionContext) -> AppToolServer {
        let mut tools = vec![self.spawn_tool(context), self.dismiss_tool()];
        tools.extend(self.peer_tools(context));
        tools.extend(self.worker_tools(context));
        create_tool_server(SESSION_MCP_SERVER, tools)
    }
}

struct SpawnTasksExtension(Rc<SpawnedTasks>);

impl SessionExtension for SpawnTasksExtension {
    fn name(&self) -> &str {
        "sessions.spawnTasks"
    }

    fn contribute(&self, context: &SessionExtensionContext) -> SessionContribution {
        let spawned = &self.0;
        let lineage = if context.worker_of.is_none() { DELEGATE_SYSTEM_PROMPT } else { WORKER_SYSTEM_PROMPT };
        let mut prompt = vec![SPAWN_TASK_SYSTEM_PROMPT];
        prompt.extend(spawned.workers.is_some().then_some(lineage));
        SessionContribution {
            mcp_servers: IndexMap::from([(SESSION_MCP_SERVER.to_owned(), spawned.server(context))]),
            plugin_dirs: spawned.pack_directory.borrow().iter().cloned().collect(),
            auto_allow: SESSION_ALLOWED_TOOLS.iter().map(|&name| name.to_owned()).collect(),
            system_prompt: Some(prompt.join("\n\n")),
            ..SessionContribution::default()
        }
    }

    fn retain(&self, ids: &IndexSet<String>) {
        if let Some(workers) = &self.0.workers {
            workers.retain(ids);
        }
    }
}
