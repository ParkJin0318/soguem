use std::rc::Rc;

use futures::StreamExt;
use jskit::rt::LocalFuture;
use jskit::{Map, Result, Value, bail, json, text, value};
use serde::{Deserialize, Serialize};
use shared_base::error_message;

use super::invoke::{InvokeScope, invoke};
use crate::core::command::{CommandDef, FlagSpec, FlagType, NamespaceDef, ToolArg, ToolFace, flags_of};
use crate::core::errors::{NamedError, report_error, wt_error};
use crate::core::globals::global_flags;
use crate::core::io::{CliIO, MemoryIOInput, Written, memory_io};
use crate::core::json_text::parse_json;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct McpInputSchema {
    pub r#type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub required: Option<Vec<String>>,
    pub properties: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpToolDefinition {
    pub name: String,
    pub description: String,
    pub input_schema: McpInputSchema,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolReply {
    pub text: String,
    pub is_error: bool,
}

pub fn tool_commands(ns: &NamespaceDef) -> impl Iterator<Item = (&CommandDef, &ToolFace)> {
    ns.commands.iter().filter_map(|cmd| Some((cmd, cmd.tool.as_ref()?)))
}

fn flag_of<'a>(cmd: &CommandDef, arg: &ToolArg, flag: &str, specs: &'a [FlagSpec]) -> Result<&'a FlagSpec> {
    match specs.iter().find(|spec| spec.name == flag) {
        Some(found) => Ok(found),
        None => bail!("{} 의 도구 인자 {} 가 선언에 없는 플래그 --{flag} 를 가리킵니다", cmd.name, arg.name),
    }
}

fn flag_schema(flag: &FlagSpec) -> Map<String, Value> {
    let kind = match flag.r#type {
        FlagType::Boolean => "boolean",
        FlagType::Number => "number",
        FlagType::List | FlagType::String => "string",
    };
    let mut schema = Map::from_iter([("type".to_owned(), Value::from(kind))]);
    if let (FlagType::List | FlagType::String, Some(choices)) = (flag.r#type, &flag.choices) {
        schema.insert("enum".to_owned(), json::to_value(choices));
    }
    if flag.r#type == FlagType::List {
        return Map::from_iter([("type".to_owned(), Value::from("array")), ("items".to_owned(), Value::Object(schema))]);
    }
    schema
}

pub fn tool_definitions(ns: &NamespaceDef) -> Result<Vec<McpToolDefinition>> {
    tool_commands(ns)
        .map(|(cmd, tool)| {
            let specs = flags_of(cmd, &global_flags());
            let mut properties = Map::new();
            for arg in &tool.args {
                let flag = arg.flag.as_ref().map(|flag| flag_of(cmd, arg, flag, &specs)).transpose()?;
                let mut property = flag.map_or_else(|| Map::from_iter([("type".to_owned(), Value::from("string"))]), flag_schema);
                if let Some(description) = arg.description.as_ref().or_else(|| flag.map(|flag| &flag.description)) {
                    property.insert("description".to_owned(), Value::from(description.as_str()));
                }
                if let Some(schema) = &arg.schema {
                    json::assign(&mut property, schema);
                }
                properties.insert(arg.name.clone(), Value::Object(property));
            }
            let required: Vec<String> = tool.args.iter().filter(|arg| arg.required).map(|arg| arg.name.clone()).collect();
            Ok(McpToolDefinition {
                name: tool.name.clone(),
                description: tool.description.clone(),
                input_schema: McpInputSchema { r#type: "object".to_owned(), required: Some(required).filter(|names| !names.is_empty()), properties },
            })
        })
        .collect()
}

fn token(value: &Value) -> String {
    match value {
        Value::Array(_) | Value::Object(_) => json::stringify(value),
        value => json::display(value),
    }
}

pub fn tool_argv(ns: &NamespaceDef, cmd: &CommandDef, tool: &ToolFace, args: &Map<String, Value>) -> Result<Vec<String>> {
    let specs = flags_of(cmd, &global_flags());
    let mut argv = vec![ns.name.clone(), cmd.name.clone()];
    let mut positional = Vec::new();
    for arg in &tool.args {
        let Some(value) = args.get(&arg.name).filter(|value| !value.is_null()) else { continue };
        let Some(flag) = &arg.flag else {
            positional.push(token(value));
            continue;
        };
        let flag = flag_of(cmd, arg, flag, &specs)?;
        if flag.r#type == FlagType::Boolean {
            if *value == true || *value == "true" {
                argv.push(format!("--{}", flag.name));
            }
            continue;
        }
        let one = |value: &Value| format!("--{}={}", flag.name, token(value));
        match value {
            Value::Array(items) => argv.extend(items.iter().map(one)),
            value => argv.push(one(value)),
        }
    }
    if !cmd.flags.iter().any(|flag| flag.name == "format") {
        argv.push("--format=compact".to_owned());
    }
    argv.extend(["--no-spool", "--quiet", "--"].map(str::to_owned));
    argv.extend(positional);
    Ok(argv)
}

pub async fn call_tool(ns: &NamespaceDef, name: &str, args: &Map<String, Value>, scope: InvokeScope) -> Result<ToolReply> {
    let Some((cmd, tool)) = tool_commands(ns).find(|(_, tool)| tool.name == name) else {
        return Ok(ToolReply { text: format!("모르는 도구입니다: {name}"), is_error: true });
    };
    let io = memory_io(MemoryIOInput::default());
    let done = match tool_argv(ns, cmd, tool, args) {
        Ok(argv) => invoke(cmd, &argv, 2, &format!("{} {}", ns.name, cmd.name), io.clone(), scope).await,
        Err(error) => Err(error),
    };
    let code = done.unwrap_or_else(|error| report_error(&error, io.as_ref()));
    let Written { stdout, stderr } = io.written();
    if code == 0 {
        return Ok(ToolReply { text: stdout.strip_suffix('\n').unwrap_or(&stdout).to_owned(), is_error: false });
    }
    let shown = if stderr.is_empty() { stdout } else { stderr };
    Ok(ToolReply { text: text::trim(&shown).to_owned(), is_error: true })
}

pub trait StdioToolServer {
    fn name(&self) -> String;
    fn tools(&self) -> Result<Vec<McpToolDefinition>>;
    fn instructions(&self) -> LocalFuture<Result<String>>;
    fn call(&self, name: &str, args: Map<String, Value>) -> LocalFuture<Result<ToolReply>>;
    fn always_load(&self) -> bool {
        false
    }
}

const PROTOCOLS: &[&str] = &["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

pub async fn answer_mcp(server: &dyn StdioToolServer, message: &Value) -> Result<Option<Value>> {
    if message.is_null() {
        return Err(NamedError::new("TypeError", "null is not an object (evaluating 'message.id')").into());
    }
    let Some(id) = message.get("id").filter(|id| !id.is_null()) else { return Ok(None) };
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    let method = message.get("method");
    let result = match method.and_then(Value::as_str) {
        Some("initialize") => {
            let asked = params.get("protocolVersion").and_then(Value::as_str).unwrap_or_default();
            value!({
                "protocolVersion": if PROTOCOLS.contains(&asked) { asked } else { PROTOCOLS[0] },
                "capabilities": { "tools": {} },
                "serverInfo": { "name": server.name(), "version": "1.0.0" },
                "instructions": server.instructions().await?,
            })
        }
        Some("ping") => value!({}),
        Some("tools/list") => {
            let mut tools = Vec::new();
            for tool in server.tools()? {
                let mut tool = json::to_value(tool);
                if server.always_load() {
                    tool["_meta"] = value!({ "anthropic/alwaysLoad": true });
                }
                tools.push(tool);
            }
            value!({ "tools": tools })
        }
        Some("tools/call") => {
            let args = params.get("arguments").and_then(Value::as_object).cloned().unwrap_or_default();
            let name = params.get("name").filter(|name| !name.is_null()).map(json::display).unwrap_or_default();
            let reply = server.call(&name, args).await?;
            value!({ "content": [{ "type": "text", "text": reply.text }], "isError": reply.is_error })
        }
        _ => {
            let shown = method.map_or_else(|| "undefined".to_owned(), json::display);
            return Ok(Some(value!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("모르는 메서드: {shown}") } })));
        }
    };
    Ok(Some(value!({ "jsonrpc": "2.0", "id": id, "result": result })))
}

pub async fn serve_stdio(server: &dyn StdioToolServer, io: &Rc<dyn CliIO>) -> Result<()> {
    let mut lines = io.stdin_lines().ok_or_else(|| wt_error("이 실행 환경은 표준 입력을 줄로 읽지 못합니다.", None))?;
    while let Some(line) = lines.next().await {
        let line = line?;
        if text::trim(&line).is_empty() {
            continue;
        }
        let answer = match parse_json(&line) {
            Ok(message) => answer_mcp(server, &message).await,
            Err(error) => Err(error),
        };
        let reply =
            answer.unwrap_or_else(|error| Some(value!({ "jsonrpc": "2.0", "id": null, "error": { "code": -32700, "message": error_message(&error) } })));
        if let Some(reply) = reply {
            io.stdout(&format!("{}\n", json::stringify(&reply)));
        }
    }
    Ok(())
}
