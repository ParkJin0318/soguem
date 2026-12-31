use std::future::Future;
use std::rc::Rc;

use jskit::text::trim;
use shared_protocol::{
    IDArgs, PromptHistoryItem, PromptHistoryScope, SessionPanelActionArgs, SessionPanelArgs, SessionPromptHistoryArgs, SessionResumeArgs, SessionRewindArgs,
    SessionRewindPreviewArgs, SessionSendArgs, intents,
};
use shared_session::{RewindChange, RewindPoint, RewindPreview, RewindScope, SessionHistoryEntry, SessionPanel, SessionPanelName, SessionPanelResult};
use ui_base::prelude::*;
use wasm_bindgen_futures::JsFuture;

use crate::composer_panels::{PickerContent, PickerRow, RowAction};
use crate::composer_state::{ComposerPicker, ComposerState, filters_by_draft};
use crate::local::{first_line, picker_time};
use crate::use_session::SessionIntents;

const HISTORY_ROWS: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickerKey {
    Submit,
    Escape,
    Tab,
    ShiftTab,
    Up { at_boundary: bool },
    Down { at_boundary: bool },
}

#[derive(Clone)]
pub struct PickerHost {
    pub session_id: String,
    pub composer: Rc<ComposerState>,
    pub picker: Option<ComposerPicker>,
    pub draft: String,
    pub intent: SessionIntents,
    pub report_failure: Rc<dyn Fn(jskit::Error)>,
    pub open_path: Rc<dyn Fn(String)>,
    pub flash: Rc<dyn Fn(String, u32)>,
    pub submit: Callback<()>,
    pub search_sessions: Callback<String>,
}

#[derive(Clone)]
pub struct PickerView {
    pub content: PickerContent,
    pub index: i64,
    selection: Signal<i64>,
    picker: Option<ComposerPicker>,
    composer: Rc<ComposerState>,
    matches: Vec<PromptHistoryItem>,
}

fn point(mut selection: Signal<i64>, index: i64) {
    if *selection.peek() != index {
        selection.set(index);
    }
}

impl PickerView {
    pub fn set_index(&self, index: i64) {
        point(self.selection, index);
    }

    pub fn step_down(&self) {
        let last = self.content.rows.as_ref().map_or(0, |rows| rows.len() as i64 - 1).max(0);
        self.set_index((self.index + 1).min(last));
    }

    /// `None` when no picker is open or the key is not for it.
    pub fn handle_key(&self, key: PickerKey) -> Option<bool> {
        let picker = self.picker.as_ref()?;
        let rows = self.content.rows.as_deref().unwrap_or_default();
        match key {
            PickerKey::Up { .. } => self.set_index(next_enabled(self.index, -1, rows)),
            PickerKey::Down { .. } => self.set_index(next_enabled(self.index, 1, rows)),
            PickerKey::Submit => {
                if let Some(row) = rows.get(self.index as usize).filter(|row| row.enabled) {
                    if filters_by_draft(picker) {
                        self.composer.set_draft("");
                    }
                    row.action.run();
                }
            }
            PickerKey::Escape => self.composer.set_picker(outer_picker(picker)),
            PickerKey::Tab => {
                if *picker == ComposerPicker::HistorySearch {
                    self.composer.set_picker(None);
                    if let Some(entry) = self.matches.get(self.index as usize) {
                        self.composer.load(entry);
                    }
                    self.composer.focus();
                }
            }
            PickerKey::ShiftTab => return None,
        }
        Some(true)
    }
}

fn outer_picker(picker: &ComposerPicker) -> Option<ComposerPicker> {
    match picker {
        ComposerPicker::RewindScope { .. } => Some(ComposerPicker::Rewind),
        ComposerPicker::Panel { panel, row: Some(_), argument } => Some(ComposerPicker::Panel { panel: *panel, row: None, argument: argument.clone() }),
        _ => None,
    }
}

fn next_enabled(index: i64, step: i64, rows: &[PickerRow]) -> i64 {
    let count = rows.len() as i64;
    if count == 0 {
        return 0;
    }
    (1..=count).map(|at| (index + step * at).rem_euclid(count)).find(|at| rows[*at as usize].enabled).unwrap_or(index)
}

fn run_row(id: impl Into<String>, title: impl Into<String>, action: impl Fn() + 'static) -> PickerRow {
    PickerRow { id: id.into(), title: title.into(), detail: None, trailing: None, enabled: true, action: RowAction::new(action) }
}

fn found<T>(items: Option<Vec<T>>, row: impl Fn(T) -> PickerRow) -> Option<Vec<PickerRow>> {
    items.map(|items| items.into_iter().map(row).collect())
}

/// Runs what a row starts to its end, for its list closes at once and what it changes outlives the view.
#[derive(Clone)]
struct Runner {
    failed: Rc<dyn Fn(jskit::Error)>,
}

impl Runner {
    fn after<T: 'static>(&self, asked: impl Future<Output = Result<T>> + 'static, then: impl FnOnce(T) + 'static) {
        let failed = Rc::clone(&self.failed);
        ScopeHandle::root().run(|| {
            spawn(async move {
                match asked.await {
                    Ok(value) => then(value),
                    Err(error) => failed(error),
                }
            })
        });
    }
}

#[derive(Clone, Copy)]
struct PickerData {
    resume: Signal<Option<Vec<SessionHistoryEntry>>>,
    searched: Signal<Option<Vec<PromptHistoryItem>>>,
    points: Signal<Option<Vec<RewindPoint>>>,
    preview: Signal<Option<RewindPreview>>,
    panel: Signal<Option<SessionPanel>>,
    refreshes: Signal<i64>,
}

pub fn use_picker(host: PickerHost) -> PickerView {
    let selection = use_signal(|| 0i64);
    let data = PickerData {
        resume: use_signal(|| None),
        searched: use_signal(|| None),
        points: use_signal(|| None),
        preview: use_signal(|| None),
        panel: use_signal(|| None),
        refreshes: use_signal(|| 0),
    };
    let runner = Runner { failed: Rc::clone(&host.report_failure) };

    use_layout(host.draft.clone(), move || point(selection, 0));

    let refreshes = match host.picker {
        Some(ComposerPicker::Panel { .. }) => *data.refreshes.read(),
        _ => 0,
    };
    use_layout((host.picker.clone(), refreshes, host.session_id.clone()), {
        let host = host.clone();
        move || {
            point(selection, 0);
            open_picker(&host, data);
        }
    });

    let query = host.draft.to_lowercase();
    let searched = match host.picker {
        Some(ComposerPicker::HistorySearch) => data.searched.read().clone(),
        _ => None,
    };
    let matches =
        searched.map(|entries| entries.into_iter().filter(|entry| query.is_empty() || entry.display.to_lowercase().contains(&query)).collect::<Vec<_>>());
    let content = picker_content(&host, &runner, data, matches.as_deref());
    PickerView { content, index: selection(), selection, picker: host.picker, composer: host.composer, matches: matches.unwrap_or_default() }
}

fn open_picker(host: &PickerHost, data: PickerData) {
    let PickerHost { composer, intent, report_failure, session_id, .. } = host;
    let Some(opened) = composer.picker() else { return };
    let (composer, failed, id) = (Rc::clone(composer), Rc::clone(report_failure), session_id.clone());
    match opened {
        ComposerPicker::Resume => {
            let mut resume = data.resume;
            resume.set(None);
            let asked = intent.call::<intents::SessionHistory>(IDArgs { id });
            spawn(async move {
                let entries = asked.await.unwrap_or_default();
                if composer.picker() == Some(ComposerPicker::Resume) {
                    resume.set(Some(entries));
                }
            });
        }
        ComposerPicker::HistorySearch => {
            let mut searched = data.searched;
            searched.set(None);
            let asked = intent.call::<intents::SessionPromptHistory>(SessionPromptHistoryArgs { id, scope: Some(PromptHistoryScope::Everywhere) });
            spawn(async move {
                let mut entries = asked.await.unwrap_or_else(|_| composer.history_entries().clone());
                if composer.picker() == Some(ComposerPicker::HistorySearch) {
                    entries.reverse();
                    searched.set(Some(entries));
                }
            });
        }
        ComposerPicker::Rewind => {
            let mut points = data.points;
            points.set(None);
            let asked = intent.call::<intents::SessionRewindPoints>(IDArgs { id });
            spawn(async move {
                let found = asked.await.unwrap_or_default();
                if composer.picker() == Some(ComposerPicker::Rewind) {
                    points.set(Some(found));
                }
            });
        }
        ComposerPicker::RewindScope { point } => {
            let mut preview = data.preview;
            preview.set(None);
            let asked = intent.call::<intents::SessionRewindPreview>(SessionRewindPreviewArgs { id, item_id: point.item_id });
            spawn(async move {
                let result = asked.await;
                if matches!(composer.picker(), Some(ComposerPicker::RewindScope { .. })) {
                    shown_or_closed(result, preview, &composer, &*failed);
                }
            });
        }
        ComposerPicker::CompactConfirm => {}
        ComposerPicker::Panel { panel, row, argument } => {
            let mut data = data.panel;
            data.set(None);
            let asked = intent.call::<intents::SessionPanel>(SessionPanelArgs { id, panel, row: row.clone(), argument });
            spawn(async move {
                let result = asked.await;
                let same = |picker: &ComposerPicker| matches!(picker, ComposerPicker::Panel { panel: now, row: at, .. } if *now == panel && *at == row);
                if composer.picker().as_ref().is_some_and(same) {
                    shown_or_closed(result, data, &composer, &*failed);
                }
            });
        }
    }
}

fn shown_or_closed<T: 'static>(result: Result<T>, mut shown: Signal<Option<T>>, composer: &ComposerState, failed: &dyn Fn(jskit::Error)) {
    match result {
        Ok(value) => shown.set(Some(value)),
        Err(error) => {
            composer.set_picker(None);
            failed(error);
        }
    }
}

fn picker_content(host: &PickerHost, runner: &Runner, data: PickerData, history: Option<&[PromptHistoryItem]>) -> PickerContent {
    let typed = trim(&host.draft).to_owned();
    let query = typed.to_lowercase();
    let matches = |text: &str| query.is_empty() || text.to_lowercase().contains(&query);
    let now = jskit::time::now_ms();
    match &host.picker {
        None => PickerContent { rows: Some(Vec::new()), ..PickerContent::default() },
        Some(ComposerPicker::Resume) => {
            let entries = data.resume.read().as_ref().map(|entries| entries.iter().filter(|entry| matches(&entry.title)).cloned().collect::<Vec<_>>());
            let rows = found(entries, |entry| {
                let (composer, runner, intent, id) = (Rc::clone(&host.composer), runner.clone(), host.intent, host.session_id.clone());
                PickerRow {
                    trailing: Some(picker_time(updated_at(&entry), now)),
                    ..run_row(entry.session_id.clone(), entry.title.clone(), move || {
                        composer.set_picker(None);
                        runner.after(intent.call::<intents::SessionResume>(SessionResumeArgs { id: id.clone(), entry: entry.clone() }), drop);
                    })
                }
            });
            let title = if typed.is_empty() { t!("Search all folders…") } else { t!("Search all folders for “{draft}”…", draft = &typed) };
            let (composer, search) = (Rc::clone(&host.composer), host.search_sessions);
            let everywhere = PickerRow {
                detail: Some(t!("Search by title and conversation, preview, then resume")),
                ..run_row("search-everywhere", title, move || {
                    composer.set_picker(None);
                    search.call(typed.clone());
                })
            };
            let rows = rows.map(|mut rows| {
                rows.push(everywhere);
                rows
            });
            PickerContent { title: t!("Resume a past session · this folder"), rows, ..PickerContent::default() }
        }
        Some(ComposerPicker::HistorySearch) => {
            let rows = history.map(|entries| {
                let row = |(index, entry): (usize, &PromptHistoryItem)| {
                    let (composer, submit, entry) = (Rc::clone(&host.composer), host.submit, entry.clone());
                    run_row(format!("{index}:{}", entry.display), first_line(&entry.display), move || {
                        composer.set_picker(None);
                        composer.load(&entry);
                        submit.call(());
                    })
                };
                entries.iter().take(HISTORY_ROWS).enumerate().map(row).collect()
            });
            let empty = if host.draft.is_empty() { t!("No input history.") } else { t!("No matching input.") };
            PickerContent { title: t!("Search history · all folders · ⏎ send · ⇥ put in input"), rows, empty, note: None }
        }
        Some(ComposerPicker::Rewind) => {
            let points = data.points.read().as_ref().map(|points| points.iter().filter(|point| matches(&point.text)).cloned().collect::<Vec<_>>());
            let rows = found(points, |point| {
                let composer = Rc::clone(&host.composer);
                let parts = [if point.code { t!("Code checkpoint") } else { String::new() }, picker_time(point.at, now)];
                PickerRow {
                    trailing: Some(parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ")),
                    ..run_row(point.item_id.clone(), point.text.clone(), move || {
                        composer.set_picker(Some(ComposerPicker::RewindScope { point: point.clone() }))
                    })
                }
            });
            let empty = if query.is_empty() { t!("No messages to rewind to.") } else { t!("No matching messages.") };
            PickerContent { title: t!("Rewind point · goes back to just before that message was sent"), rows, empty, note: None }
        }
        Some(ComposerPicker::RewindScope { point }) => {
            let rows = data.preview.read().as_ref().map(|preview| rewind_rows(host, runner, point, preview));
            PickerContent { title: t!("Rewind · {text}", text = &point.text), rows, ..PickerContent::default() }
        }
        Some(ComposerPicker::CompactConfirm) => compact_content(host, runner, typed),
        Some(ComposerPicker::Panel { panel, row, argument }) => {
            let shown = data.panel.read();
            let some_match = |text: &Option<String>| text.as_deref().is_some_and(matches);
            let rows = shown.as_ref().map(|shown| {
                let listed = shown.rows.iter().filter(|line| row.is_some() || matches(&line.title) || some_match(&line.detail) || some_match(&line.trailing));
                let line = |line: &shared_session::SessionPanelRow| {
                    let (enabled, intent, runner) = (line.enabled, host.intent, runner.clone());
                    let args = SessionPanelActionArgs { id: host.session_id.clone(), panel: *panel, row_id: line.id.clone() };
                    let follow = PanelFollow {
                        host: host.clone(),
                        runner: runner.clone(),
                        panel: *panel,
                        row: row.clone(),
                        argument: argument.clone(),
                        refreshes: data.refreshes,
                    };
                    let action = RowAction::new(move || {
                        if enabled {
                            let follow = follow.clone();
                            runner.after(intent.call::<intents::SessionPanelAction>(args.clone()), move |result| follow.apply(result));
                        }
                    });
                    PickerRow { id: line.id.clone(), title: line.title.clone(), detail: line.detail.clone(), trailing: line.trailing.clone(), enabled, action }
                };
                listed.map(line).collect()
            });
            let empty = match shown.as_ref() {
                None => String::new(),
                Some(shown) if query.is_empty() => shown.empty.clone(),
                Some(_) => t!("No matching items."),
            };
            let title = shown.as_ref().map_or_else(|| format!("/{panel}"), |shown| shown.title.clone());
            PickerContent { title, note: shown.as_ref().and_then(|shown| shown.note.clone()), rows, empty }
        }
    }
}

#[derive(Clone)]
struct PanelFollow {
    host: PickerHost,
    runner: Runner,
    panel: SessionPanelName,
    row: Option<String>,
    argument: Option<String>,
    refreshes: Signal<i64>,
}

impl PanelFollow {
    fn open(&self, row: Option<String>) {
        self.host.composer.set_picker(Some(ComposerPicker::Panel { panel: self.panel, row, argument: self.argument.clone() }));
    }

    fn apply(mut self, result: SessionPanelResult) {
        let composer = Rc::clone(&self.host.composer);
        match result {
            SessionPanelResult::Refresh => {
                if self.row.is_some() {
                    self.open(None);
                }
                if let Ok(mut refreshes) = self.refreshes.try_write() {
                    *refreshes += 1;
                }
                return;
            }
            SessionPanelResult::Sub { row } => return self.open(Some(row)),
            _ => composer.set_picker(None),
        }
        match result {
            SessionPanelResult::OpenPath { path } => (self.host.open_path)(path),
            SessionPanelResult::OpenUrl { url } => {
                if url.get(..8).is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://")) {
                    open_external(&url);
                }
            }
            SessionPanelResult::Copy { text } => {
                let flash = Rc::clone(&self.host.flash);
                self.runner.after(async move { copy_text(&text).await }, move |()| flash(t!("Copied to the clipboard"), 2_000));
            }
            SessionPanelResult::Insert { text } => {
                composer.edit(text);
                composer.focus();
            }
            _ => {}
        }
    }
}

fn rewind_rows(host: &PickerHost, runner: &Runner, point: &RewindPoint, preview: &RewindPreview) -> Vec<PickerRow> {
    let rewind = |scope: RewindScope| {
        let (composer, runner, intent) = (Rc::clone(&host.composer), runner.clone(), host.intent);
        let args = SessionRewindArgs { id: host.session_id.clone(), item_id: point.item_id.clone(), scope };
        RowAction::new(move || {
            composer.set_picker(None);
            runner.after(intent.call::<intents::SessionRewind>(args.clone()), drop);
        })
    };
    let files = preview.changes.as_deref();
    let stat = preview.stat.as_ref().map(|stat| format!(" · +{} −{}", stat.insertions, stat.deletions)).unwrap_or_default();
    let code = match files {
        None => t!("No code state to restore at this point"),
        Some([]) => t!("The code matches that point"),
        Some(files) => {
            t!("Restores {filesCount, plural, one {# file} other {# files}}{stat} · {files}", filesCount = files.len(), stat = stat, files = file_sample(files))
        }
    };
    let turns = preview.turns;
    let conversation = if preview.native {
        t!("Removes {turns, plural, one {# message} other {# messages}} from the conversation", turns = turns)
    } else {
        t!(
            "Removes {turns, plural, one {# message} other {# messages}} from the conversation · the earlier conversation becomes a new session that receives it as text",
            turns = turns
        )
    };
    let row = |id: &str, title: String, detail: String, enabled: bool, scope: RewindScope| PickerRow {
        id: id.to_owned(),
        title,
        detail: Some(detail),
        trailing: None,
        enabled,
        action: rewind(scope),
    };
    vec![
        row("both", t!("Conversation and code"), format!("{conversation} · {code}"), files.is_some(), RewindScope::Both),
        row("conversation", t!("Conversation only"), conversation, true, RewindScope::Conversation),
        row("code", t!("Code only"), code, files.is_some_and(|files| !files.is_empty()), RewindScope::Code),
    ]
}

fn compact_content(host: &PickerHost, runner: &Runner, instruction: String) -> PickerContent {
    let bare = instruction.is_empty();
    let command = if bare { "/compact".to_owned() } else { format!("/compact {instruction}") };
    let title = if bare { t!("Compact the conversation now") } else { t!("Compact with instructions · {instruction}", instruction = instruction) };
    let (composer, runner, intent, id) = (Rc::clone(&host.composer), runner.clone(), host.intent, host.session_id.clone());
    let confirm = PickerRow {
        detail: Some(t!("The conversation keeps its language after compacting")),
        ..run_row("confirm", title, move || {
            composer.set_picker(None);
            composer.set_draft("");
            runner.after(intent.call::<intents::SessionSend>(SessionSendArgs { id: id.clone(), text: command.clone(), images: Vec::new() }), drop);
        })
    };
    let composer = Rc::clone(&host.composer);
    PickerContent {
        title: t!("Summarize and compact the conversation?"),
        note: Some(t!("Optionally type instructions in the input, then press ⏎ to compact the conversation now.")),
        rows: Some(vec![confirm, run_row("cancel", t!("Cancel"), move || composer.set_picker(None))]),
        empty: String::new(),
    }
}

pub(crate) fn copy_text(text: &str) -> impl Future<Output = Result<()>> + 'static + use<> {
    let navigator = window().navigator();
    let has_clipboard = js_sys::Reflect::get(&navigator, &"clipboard".into()).is_ok_and(|clipboard| clipboard.is_object());
    let written = has_clipboard.then(|| JsFuture::from(navigator.clipboard().write_text(text)));
    async move {
        let Some(written) = written else { bail!("navigator.clipboard is undefined") };
        written.await.map(drop).map_err(|error| jskit::Error::msg(shell::js_message(&error)))
    }
}

fn file_sample(files: &[RewindChange]) -> String {
    let names: Vec<&str> = files.iter().take(2).map(|file| file.path.rsplit('/').next().unwrap_or(&file.path)).collect();
    let more = files.len() - names.len();
    let names = names.join(", ");
    if more > 0 { t!("{names} and {filesCount} more", names = names, filesCount = more) } else { names }
}

fn updated_at(entry: &SessionHistoryEntry) -> Option<i64> {
    jskit::time::parse(entry.updated_at.as_deref()?)
}
