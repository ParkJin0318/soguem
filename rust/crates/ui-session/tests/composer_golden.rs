mod support;

use std::cell::Cell;
use std::rc::Rc;

use indexmap::IndexMap;
use jskit::Value;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;
use ui_session::attachments::{IncomingData, IncomingFile, sort_incoming};
use ui_session::composer_state::{ComposerMenuKind, ComposerPicker, ComposerState};
use ui_session::local::{
    LocalImage, PixelSize, bytes_from_base64, file_name, first_line, fitted_image_size, language_for_path, mention_at, percent_label, picker_time, pretty_json,
    tilde_path,
};
use ui_session::pastes::{expand_pastes, normalize_paste, paste_placeholder, referenced_pastes, renumber_pastes, should_collapse};

type Pastes = IndexMap<i64, String>;

fn arg<T: DeserializeOwned>(args: &[Value], index: usize) -> T {
    serde_json::from_value(args[index].clone()).unwrap()
}

fn pastes(args: &[Value], index: usize) -> Pastes {
    arg::<IndexMap<String, String>>(args, index).into_iter().map(|(id, body)| (id.parse().unwrap(), body)).collect()
}

fn listed(pastes: &Pastes) -> Vec<Value> {
    pastes.iter().map(|(id, body)| json!([id, body])).collect()
}

#[derive(Clone, Deserialize)]
struct Fake {
    name: String,
    r#type: String,
    size: f64,
    path: String,
}

impl IncomingData for Fake {
    fn name(&self) -> String {
        self.name.clone()
    }

    fn media_type(&self) -> String {
        self.r#type.clone()
    }

    fn size(&self) -> f64 {
        self.size
    }
}

#[derive(Deserialize)]
struct Incoming {
    file: Fake,
    directory: bool,
}

fn helper(name: &str, args: &[Value]) -> Value {
    let text = || arg::<String>(args, 0);
    match name {
        "mention" => mention_at(&text(), arg(args, 1)).map_or(Value::Null, |found| json!({ "start": found.start, "end": found.end, "query": found.query })),
        "firstLine" => json!(first_line(&text())),
        "percent" => json!(percent_label(arg(args, 0))),
        "tilde" => json!(tilde_path(&text())),
        "fileName" => json!(file_name(&text())),
        "language" => json!(language_for_path(Some(&text()))),
        "fit" => {
            let PixelSize { width, height } = fitted_image_size(arg(args, 0), arg(args, 1));
            json!({ "width": width as i64, "height": height as i64 })
        }
        "pickerTime" => json!(picker_time(Some(arg(args, 0)), arg(args, 1))),
        "prettyJSON" => json!(pretty_json(&args[0])),
        "normalize" => json!(normalize_paste(&text())),
        "collapse" => json!(should_collapse(&text())),
        "placeholder" => json!(paste_placeholder(arg(args, 0), &arg::<String>(args, 1))),
        "expand" => match expand_pastes(&text(), &pastes(args, 1)) {
            Ok(text) => json!({ "text": text }),
            Err(missing) => json!({ "missing": missing }),
        },
        "referenced" => json!(listed(&referenced_pastes(&text(), &pastes(args, 1)))),
        "renumber" => {
            let mut next = 30;
            let found = renumber_pastes(&text(), &pastes(args, 1), || {
                next += 1;
                next
            });
            json!([found.display, listed(&found.pastes)])
        }
        "sort" => {
            let incoming = arg::<Vec<Incoming>>(args, 0).into_iter().map(|item| IncomingFile { file: item.file, directory: item.directory });
            let sorted = sort_incoming(incoming.collect(), |file| file.path.clone());
            let images: Vec<String> = sorted.images.into_iter().map(|image| image.name).collect();
            json!({ "images": images, "files": sorted.files, "failures": sorted.failures })
        }
        _ => panic!("{name}"),
    }
}

fn report(failed: &[String], count: usize) {
    assert!(failed.is_empty(), "{} of {count}\n{}", failed.len(), failed[..failed.len().min(12)].join("\n"));
}

#[test]
fn 입력창의_도움_함수가_원본과_같은_값을_낸다() {
    support::korean();
    let cases: Vec<(String, Vec<Value>, Value)> = serde_json::from_str(include_str!("golden/composer-helpers.json")).unwrap();
    let mut failed = Vec::new();
    for (name, args, expected) in &cases {
        let actual = helper(name, args);
        if actual != *expected {
            failed.push(format!("{name}{args:?}\n  expected {expected}\n  actual   {actual}"));
        }
    }
    report(&failed, cases.len());
}

#[derive(Deserialize)]
struct Picture {
    id: String,
    #[serde(rename = "mediaType")]
    media_type: String,
    data: String,
}

fn picker(kind: &Value) -> Option<ComposerPicker> {
    match kind["kind"].as_str()? {
        "resume" => Some(ComposerPicker::Resume),
        "historySearch" => Some(ComposerPicker::HistorySearch),
        "rewind" => Some(ComposerPicker::Rewind),
        "compactConfirm" => Some(ComposerPicker::CompactConfirm),
        kind => panic!("{kind}"),
    }
}

fn act(composer: &ComposerState, name: &str, args: &[Value]) -> Value {
    let text = || arg::<String>(args, 0);
    match name {
        "setDraft" => composer.set_draft(text()),
        "edit" => composer.edit(text()),
        "addImages" => {
            let images =
                arg::<Vec<Picture>>(args, 0).into_iter().map(|image| LocalImage::new(image.id, image.media_type, bytes_from_base64(&image.data).unwrap()));
            composer.add_images(images.collect());
        }
        "removeImage" => composer.remove_image(&text()),
        "addFiles" => composer.add_files(arg(args, 0)),
        "removeFile" => composer.remove_file(&text()),
        "addSnippet" => composer.add_snippet(arg(args, 0)),
        "clearAttachments" => composer.clear_attachments(),
        "focus" => composer.focus(),
        "setPicker" => composer.set_picker(picker(&args[0])),
        "setMenu" => composer.set_menu(arg::<Option<ComposerMenuKind>>(args, 0)),
        "toggleExpandAll" => composer.toggle_expand_all(),
        "nextPasteID" => return json!(composer.next_paste_id()),
        "toggleStash" => return json!(composer.toggle_stash()),
        "restoreStash" => return json!(composer.restore_stash()),
        "seedHistory" => composer.seed_history(arg(args, 0)),
        "remember" => composer.remember(&text(), pastes(args, 1)),
        "recall" => return json!(composer.recall(arg(args, 0))),
        "setPaste" => composer.set_paste(arg(args, 0), arg::<String>(args, 1)),
        "inject" => composer.inject(arg(args, 0)),
        _ => panic!("{name}"),
    }
    Value::Null
}

fn joined<T>(items: &[T], separator: &str, text: impl Fn(&T) -> String) -> Value {
    json!(items.iter().map(text).collect::<Vec<_>>().join(separator))
}

type Step = (Vec<Value>, Value, IndexMap<String, Value>);

#[test]
fn 입력창_상태가_아무_순서로_불러도_원본과_같다() {
    let sessions: Vec<Vec<Step>> = serde_json::from_str(include_str!("golden/composer-state.json")).unwrap();
    let mut failed = Vec::new();
    for (index, steps) in sessions.iter().enumerate() {
        let composer = ComposerState::new();
        let told = Rc::new(Cell::new(0));
        let counter = Rc::clone(&told);
        let _held = composer.subscribe(move || counter.set(counter.get() + 1));
        let mut expected: IndexMap<String, Value> = IndexMap::new();
        for (at, (call, result, changed)) in steps.iter().enumerate() {
            let returned = act(&composer, call[0].as_str().unwrap(), &call[1..]);
            expected.extend(changed.clone());
            let now = composer.snapshot();
            let held: Vec<(i64, String)> = composer.pastes().iter().map(|(id, body)| (*id, body.clone())).collect();
            let actual: IndexMap<String, Value> = [
                ("draft", json!(now.draft)),
                ("images", joined(&now.images, " ", |image| image.id.clone())),
                ("files", joined(&now.files, " ", |file| file.path.clone())),
                ("snippets", joined(&now.snippets, "|", |snippet| format!("{}:{}", snippet.label.as_deref().unwrap_or_default(), snippet.text))),
                ("focus", json!(now.focus_request)),
                ("picker", json!(now.picker.as_ref().map(ComposerPicker::kind))),
                ("menu", json!(now.menu)),
                ("stashed", json!(now.stashed)),
                ("expandAll", json!(now.expand_all)),
                ("empty", json!(composer.is_empty())),
                ("told", json!(told.get())),
                ("pastes", joined(&held, "|", |(id, body)| format!("{id}={body}"))),
                ("history", joined(&composer.history_entries(), "|", |item| format!("{}{}", item.display, json!(item.pastes)))),
                ("carry", json!(composer.carry())),
            ]
            .map(|(name, value)| (name.to_owned(), value))
            .into();
            if returned != *result || actual != expected {
                let wrong: Vec<String> = actual
                    .iter()
                    .filter(|(name, value)| expected[*name] != **value)
                    .map(|(name, value)| format!("{name}: {} / {value}", expected[name]))
                    .collect();
                failed.push(format!("#{index}.{at} {call:?}\n  returned {result} / {returned}\n  {}", wrong.join("\n  ")));
                break;
            }
        }
    }
    report(&failed, sessions.len());
}
