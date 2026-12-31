#![allow(dead_code)]

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Once;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use shared_base::{SERVER_CATALOGS, TRANSLATED_LOCALES, UI_CATALOGS, load_catalogs, set_locale};
use shared_session::*;

pub fn korean() {
    static LOADED: Once = Once::new();
    LOADED.call_once(|| {
        load_catalogs(TRANSLATED_LOCALES, UI_CATALOGS).unwrap();
        load_catalogs(TRANSLATED_LOCALES, SERVER_CATALOGS).unwrap();
        set_locale(shared_base::Locale::Ko);
    });
}

pub fn read<T: DeserializeOwned>(value: &Value) -> T {
    T::deserialize(value).unwrap_or_else(|error| panic!("{error}: {value}"))
}

fn optional<T: DeserializeOwned>(event: &Value, key: &str) -> Option<T> {
    event.get(key).map(read)
}

fn string(event: &Value, key: &str) -> String {
    event[key].as_str().unwrap_or_else(|| panic!("{key} 이 없다: {event}")).to_owned()
}

fn image_attachments(value: &Value) -> Vec<ImageAttachment> {
    let image = |image: &Value| ImageAttachment {
        id: string(image, "id"),
        media_type: string(image, "mediaType"),
        data: STANDARD.decode(string(image, "data")).unwrap(),
    };
    value.as_array().unwrap().iter().map(image).collect()
}

fn image_store(value: &Value) -> ImageStore {
    let images = value.as_object().unwrap().iter().map(|(id, image)| (id.clone(), Rc::new(read::<StoredImage>(image)))).collect();
    Rc::new(RefCell::new(images))
}

pub fn event(value: &Value) -> ConversationEvent {
    match value["kind"].as_str().unwrap() {
        "update" => ConversationEvent::Update { update: read(&value["update"]) },
        "sessionReady" => {
            let ready = &value["ready"];
            let modes = ready.get("modes").map(|modes| SessionReadyModes { current: optional(modes, "current"), modes: read(&modes["modes"]) });
            ConversationEvent::SessionReady {
                ready: SessionReady {
                    session_id: string(ready, "sessionID"),
                    agent: read(&ready["agent"]),
                    modes,
                    config_options: optional(ready, "configOptions"),
                },
            }
        }
        "replay" => ConversationEvent::Replay { active: read(&value["active"]) },
        "carried" => ConversationEvent::Carried { items: read(&value["items"]), images: value.get("images").map(image_store) },
        "localUser" => ConversationEvent::LocalUser {
            id: string(value, "id"),
            text: string(value, "text"),
            image_count: optional(value, "imageCount"),
            images: value.get("images").map(image_attachments),
        },
        "turnStarted" => ConversationEvent::TurnStarted,
        "turnEnded" => ConversationEvent::TurnEnded {
            stop_reason: string(value, "stopReason"),
            usage: optional(value, "usage"),
            duration_ms: optional(value, "durationMS"),
        },
        "turnFailed" => ConversationEvent::TurnFailed { message: string(value, "message") },
        "permission" => ConversationEvent::Permission { request_id: string(value, "requestID"), request: read(&value["request"]) },
        "elicitation" => ConversationEvent::Elicitation { request_id: string(value, "requestID"), elicitation: read(&value["elicitation"]) },
        "pending" => ConversationEvent::Pending { pending: read(&value["pending"]) },
        "resolved" => ConversationEvent::Resolved { request_id: string(value, "requestID") },
        "processExited" => ConversationEvent::ProcessExited { code: read(&value["code"]) },
        "localNotice" => ConversationEvent::LocalNotice { notice: read(&value["notice"]) },
        "localTool" => ConversationEvent::LocalTool { call: read(&value["call"]) },
        "localCard" => ConversationEvent::LocalCard { id: string(value, "id"), card: read(&value["card"]) },
        "cwd" => ConversationEvent::Cwd { cwd: string(value, "cwd") },
        "subagentReplay" => ConversationEvent::SubagentReplay { parent_tool_use_id: string(value, "parentToolUseID"), updates: read(&value["updates"]) },
        "mcpServers" => ConversationEvent::McpServers { servers: read(&value["servers"]) },
        "backgroundTask" => ConversationEvent::BackgroundTask { update: read(&value["update"]) },
        "queue" => {
            let message = &value["message"];
            ConversationEvent::Queue {
                message: Rc::new(QueuedMessage { id: string(message, "id"), text: string(message, "text"), images: image_attachments(&message["images"]) }),
            }
        }
        "unqueue" => ConversationEvent::Unqueue { id: string(value, "id") },
        other => panic!("모르는 사건 {other}"),
    }
}

pub fn apply_at(model: &mut ConversationModel, value: Value, at: i64) {
    ConversationReducer::apply(event(&value), model, at);
}

pub fn apply(model: &mut ConversationModel, value: Value) {
    apply_at(model, value, 1_000);
}

pub fn update(model: &mut ConversationModel, value: Value) {
    apply(model, json!({ "kind": "update", "update": value }));
}

pub fn replay(updates: Value) -> ConversationModel {
    ConversationReducer::replay(read::<Vec<SessionUpdate>>(&updates))
}

pub fn find<'a>(model: &'a ConversationModel, id: &str) -> &'a ToolCall {
    let item = model.items.iter().find(|item| item.id == id).unwrap_or_else(|| panic!("{id} 가 없다"));
    item.call().expect("도구 항목이 아니다")
}

pub fn contains(actual: &impl serde::Serialize, expected: Value) {
    fn holds(actual: &Value, expected: &Value) -> bool {
        match (actual, expected) {
            (Value::Object(actual), Value::Object(expected)) => expected.iter().all(|(key, value)| actual.get(key).is_some_and(|actual| holds(actual, value))),
            (Value::Array(actual), Value::Array(expected)) => {
                actual.len() == expected.len() && actual.iter().zip(expected).all(|(actual, expected)| holds(actual, expected))
            }
            _ => actual == expected,
        }
    }
    let actual = serde_json::to_value(actual).unwrap();
    assert!(holds(&actual, &expected), "{actual} 이 {expected} 를 담지 않는다");
}
