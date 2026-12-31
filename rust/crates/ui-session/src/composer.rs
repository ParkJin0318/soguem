use std::cell::Cell;
use std::future::Future;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use jskit::regex::RegexExt;
use jskit::text;
use jskit::{re, time};
use shared_protocol::{
    IDArgs, InputPreferences, SESSIONS_INPUT_TOPIC, SessionAddDirectoryArgs, SessionAddNoticeArgs, SessionEditQueuedArgs, SessionExternalEditorArgs,
    SessionHead, SessionPeerSnippetArgs, SessionPromptHistoryArgs, SessionSetEffortArgs, SessionSetModelArgs, SessionSetOptionArgs, SessionStopBackgroundArgs,
    SessionSubmitArgs, SessionsCloseArgs, intents,
};
use shared_session::{
    AttachedFile, BackgroundTaskState, CHORD_TIMEOUT_MS, KeyContext, KeyLookup, KeyPress, Keymap, LiveSessionChoices, NativeCommand, Notice, NoticeKind,
    PendingInteraction, SESSION_MODE, SessionPanelName, context_fraction, context_label, effort_label, keymap, lookup_keys, model_label, permission_mode_label,
    press_name,
};
use ui_base::NativeEvent;
use ui_base::prelude::*;
use ui_kit::icons::{CornerDownLeft, Plus, X};
use ui_kit::ui::{
    ChatComposer, ChatComposerDrawer, ChatComposerElevation, ChatDensity, ChatSendButton, ChatSendButtonSize, Text, TextColor, TextType, use_live_text,
    use_undo_steps,
};
use ui_kit::{Button, ButtonVariant, IconButton, InlineError, Size};
use wasm_bindgen::JsCast;
use web_sys::{HtmlDocument, HtmlInputElement, HtmlTextAreaElement};

use crate::attachments::{IMAGE_LIMIT, IncomingFile, incoming_files, listed_files, prepared_image, sort_incoming};
use crate::composer_bar::{BarMenuActions, InputNotes, PermissionModeRequest, bar_menu_content, use_permission_mode_request};
use crate::composer_chips::{FileChip, QueuedRow, SnippetChip, chip_entry};
use crate::composer_panels::{BarAlign, BarMenu, BarPopover, ContextPopover, ContextRing, PickerPanel};
use crate::composer_picker::{PickerHost, PickerKey, PickerView, copy_text, use_picker};
use crate::composer_state::{ComposerMenuKind, ComposerPicker, ComposerSnippet, ComposerState, filters_by_draft, use_composer};
use crate::composer_suggestions::{Suggestion, SuggestionPanel, Suggestions, use_suggestions};
use crate::local::{LocalImage, mention_at, wire_images};
use crate::pastes::{MAX_EXPAND_CHARACTERS, expand_pastes, normalize_paste, paste_placeholder, referenced_pastes, should_collapse};
use crate::review_state::{ReviewTab, review_state};
use crate::selection_watch::SelectionWatch;
use crate::session_image::ZoomImage;
use crate::side_chat::side_chat;
use crate::tasks_panel_state::tasks_panel;
use crate::text_size::use_session_text_size;
use crate::use_session::{SessionIntents, use_session_intent};
use crate::vim::{VimBuffer, VimEffect, VimKeyPress, VimMode, VimOptions, VimResult, vim_key, vim_key_name};

const DOUBLE_PRESS_MS: i64 = 800;
const MIN_HEIGHT: i32 = 20;
const MAX_HEIGHT: i32 = 240;

#[derive(Default)]
struct SendOptions {
    now: bool,
    display: Option<String>,
    pastes: IndexMap<i64, String>,
    files: Vec<AttachedFile>,
    snippets: Vec<ComposerSnippet>,
}

fn selection_of(area: &HtmlTextAreaElement) -> (i64, i64) {
    let at = |offset: std::result::Result<Option<u32>, wasm_bindgen::JsValue>| offset.ok().flatten().map_or(0, i64::from);
    (at(area.selection_start()), at(area.selection_end()))
}

fn select(area: &HtmlTextAreaElement, (start, end): (i64, i64)) {
    let _ = area.set_selection_range(start as u32, end as u32);
}

fn at_boundary(area: &HtmlTextAreaElement, up: bool) -> bool {
    let value = area.value();
    let (start, end) = selection_of(area);
    let beside = if up { text::slice(&value, 0, start) } else { text::slice_from(&value, end) };
    value.is_empty() || !beside.contains('\n')
}

fn spliced(text: &str, from: i64, to: i64, inserted: &str) -> String {
    format!("{}{inserted}{}", text::slice(text, 0, from), text::slice_from(text, to))
}

#[derive(Clone)]
struct Desk {
    session_id: String,
    head: Rc<SessionHead>,
    is_running: bool,
    composer: Rc<ComposerState>,
    suggestions: Suggestions,
    keys: Rc<Keymap>,
    remaps: Rc<IndexMap<String, String>>,
    intent: SessionIntents,
    submit_error: Signal<Option<String>>,
    hint: Signal<Option<String>>,
    hint_timer: Timer,
    armed: CopyValue<Option<(&'static str, i64)>>,
    chord: CopyValue<Vec<String>>,
    chord_timer: Timer,
    editor: ElementRef,
    file_input: ElementRef,
    caret: Signal<Option<i64>>,
    pending_selection: CopyValue<Option<(i64, i64)>>,
    vim_cursor: CopyValue<Option<i64>>,
    watch: Rc<SelectionWatch>,
    alive: Rc<Cell<bool>>,
    permission: PermissionModeRequest,
}

impl Desk {
    fn area(&self) -> Option<HtmlTextAreaElement> {
        self.editor.get()?.dyn_into().ok()
    }

    fn ids(&self) -> IDArgs {
        IDArgs { id: self.session_id.clone() }
    }

    fn put_error(&self, message: Option<String>) {
        let mut slot = self.submit_error;
        if self.alive.get() && *slot.peek() != message {
            slot.set(message);
        }
    }

    fn fail(&self, error: &jskit::Error) {
        self.put_error(Some(error_message(error)));
    }

    fn put_hint(&self, text: Option<String>) {
        let mut slot = self.hint;
        if *slot.peek() != text {
            slot.set(text);
        }
    }

    fn flash(&self, text: String, ms: u32) {
        if !self.alive.get() {
            return;
        }
        self.put_hint(Some(text));
        let desk = self.clone();
        self.hint_timer.set(ms, move || desk.put_hint(None));
    }

    /// Runs to its end after the view has closed, for the draft it may have to restore outlives the view.
    fn start<T: 'static>(&self, asked: impl Future<Output = Result<T>> + 'static, then: impl FnOnce(&Desk, T) + 'static) {
        let desk = self.clone();
        ScopeHandle::root().run(|| {
            spawn(async move {
                match asked.await {
                    Ok(value) => then(&desk, value),
                    Err(error) => desk.fail(&error),
                }
            })
        });
    }

    fn open_native(&self, command: NativeCommand) {
        let (composer, id) = (&self.composer, self.session_id.as_str());
        match command {
            NativeCommand::ModelPicker | NativeCommand::EffortPicker | NativeCommand::Option { .. } => composer.set_menu(Some(ComposerMenuKind::Model)),
            NativeCommand::ModePicker => composer.set_menu(Some(ComposerMenuKind::Mode)),
            NativeCommand::Resume { query: Some(query) } => self.search_sessions(&query),
            NativeCommand::Resume { query: None } => composer.set_picker(Some(ComposerPicker::Resume)),
            NativeCommand::Rewind => composer.set_picker(Some(ComposerPicker::Rewind)),
            NativeCommand::Settings { page } => navigate("settings", Some(nav_focus([("pageID", page.as_str())])), NavOptions::default()),
            NativeCommand::Panel { panel, argument } => composer.set_picker(Some(ComposerPicker::Panel { panel, row: None, argument })),
            NativeCommand::CompactConfirm => composer.set_picker(Some(ComposerPicker::CompactConfirm)),
            NativeCommand::AddDir { .. } => self.choose_directory(),
            NativeCommand::Diff => review_state(id).set(|review| {
                review.open = !review.open;
                review.tab = ReviewTab::Changes;
            }),
            NativeCommand::Tasks => tasks_panel(id).show(),
            NativeCommand::SideQuestion { .. } => side_chat(id).show(),
            NativeCommand::Copy { text: Some(text), .. } => self.start(async move { copy_text(&text).await }, |desk, ()| {
                let notice = Notice { kind: NoticeKind::Info, text: t!("Copied the last reply to the clipboard.") };
                let args = SessionAddNoticeArgs { id: desk.session_id.clone(), notice };
                desk.start(desk.intent.call::<intents::SessionAddNotice>(args), |_, ()| {});
            }),
            NativeCommand::Keybindings { path: Some(path) } => self.open_path(path),
            _ => {}
        }
    }

    fn search_sessions(&self, query: &str) {
        let mut focus = nav_focus([("search", query)]);
        if let Some(directory) = &self.head.status.cwd {
            let label = directory.split('/').rfind(|part| !part.is_empty()).unwrap_or(directory);
            focus.extend(nav_focus([("directory", directory), ("directoryLabel", label)]));
        }
        navigate("session", Some(focus), NavOptions::default());
    }

    fn choose_directory(&self) {
        let Some(shell) = shell::bridge() else {
            return self.put_error(Some(t!("Include a folder path · `/add-dir <path>`")));
        };
        self.start(async move { shell.choose_directory(None).await }, |desk, picked| {
            if let Some(path) = picked.filter(|path| !path.is_empty()) {
                let args = SessionAddDirectoryArgs { id: desk.session_id.clone(), path };
                desk.start(desk.intent.call::<intents::SessionAddDirectory>(args), |_, _| {});
            }
        });
    }

    fn open_path(&self, path: String) {
        let Some(shell) = shell::bridge() else {
            return self.put_error(Some(t!("Files can't be opened from this screen.")));
        };
        self.start(async move { shell.open_path(&path).await }, |desk, reason| {
            if !reason.is_empty() {
                desk.put_error(Some(reason));
            }
        });
    }

    fn send(&self, text: String, images: Vec<LocalImage>, options: SendOptions) {
        self.put_error(None);
        let SendOptions { now, display, pastes, files, snippets } = options;
        let sent = self.intent.call::<intents::SessionSubmit>(SessionSubmitArgs {
            id: self.session_id.clone(),
            text: text.clone(),
            images: wire_images(&images),
            now: now.then_some(true),
            display: display.clone().filter(|display| *display != text),
            pastes: (!pastes.is_empty()).then(|| pastes.into_iter().map(|(id, body)| (id.to_string(), body)).collect()),
            files: (!files.is_empty()).then(|| files.iter().map(|file| file.path.clone()).collect()),
            snippets: (!snippets.is_empty()).then(|| snippets.iter().map(ComposerSnippet::attached).collect()),
        });
        let desk = self.clone();
        ScopeHandle::root().run(|| {
            spawn(async move {
                let error = match sent.await {
                    Ok(command) => return command.into_iter().for_each(|command| desk.open_native(command)),
                    Err(error) => error,
                };
                desk.fail(&error);
                if !desk.composer.is_empty() {
                    return;
                }
                desk.composer.set_draft(display.unwrap_or(text));
                desk.composer.add_images(images);
                desk.composer.add_files(files);
                for snippet in &snippets {
                    desk.composer.add_snippet(snippet.attached());
                }
            })
        });
    }

    fn submit(&self, now: bool) {
        let composer = &self.composer;
        let state = composer.snapshot();
        if state.is_empty() || !self.is_running {
            return;
        }
        let display = text::trim(&state.draft).to_owned();
        let expanded = expand_pastes(&display, &composer.pastes());
        let expanded = match expanded {
            Ok(expanded) => expanded,
            Err(missing) => {
                return self.put_error(Some(t!(
                    "Not sent: the text for Pasted text #{missing} is gone. Replace the placeholder with that text and send again.",
                    missing = missing
                )));
            }
        };
        let pastes = referenced_pastes(&display, &composer.pastes());
        composer.remember(&display, pastes.clone());
        composer.set_draft("");
        composer.clear_attachments();
        self.suggestions.restore();
        let is_command = display.starts_with('/');
        let options = SendOptions { now, display: Some(display), pastes, files: state.files.clone(), snippets: state.snippets.clone() };
        self.send(expanded, state.images.clone(), options);
        if !is_command && composer.restore_stash() {
            self.flash(t!("Restored the stashed draft"), 2_000);
        }
    }

    fn typed_in_full(&self, item: &Suggestion) -> bool {
        let Suggestion::Command { entry, .. } = item else { return false };
        text::trim(&self.composer.draft()).to_lowercase() == format!("/{}", entry.name).to_lowercase()
    }

    fn accept(&self, item: &Suggestion) {
        let composer = &self.composer;
        let current = composer.draft();
        let mention = || {
            let caret = self.area().map(|area| selection_of(&area).0).or(*self.caret.peek()).unwrap_or_else(|| text::len(&current) as i64);
            mention_at(&current, caret)
        };
        let mut pending = self.pending_selection;
        match item {
            Suggestion::Command { entry, .. } => composer.edit(format!("/{} ", entry.name)),
            Suggestion::Session { session } => {
                if let Some(range) = mention() {
                    pending.set(Some((range.start, range.start)));
                    composer.edit(spliced(&current, range.start, range.end, ""));
                }
                let args = SessionPeerSnippetArgs { id: self.session_id.clone(), peer_id: session.id.clone() };
                self.start(self.intent.call::<intents::SessionPeerSnippet>(args), |desk, snippet| desk.composer.add_snippet(snippet));
            }
            Suggestion::File { path } => {
                if let Some(range) = mention() {
                    let inserted = format!("@{path}{}", if path.ends_with('/') { "" } else { " " });
                    let caret = range.start + text::len(&inserted) as i64;
                    pending.set(Some((caret, caret)));
                    composer.edit(spliced(&current, range.start, range.end, &inserted));
                }
            }
        }
        composer.focus();
    }

    fn insert_at_caret(&self, inserted: &str) {
        let current = self.composer.draft();
        let end = text::len(&current) as i64;
        let (from, to) = self.area().map_or((end, end), |area| selection_of(&area));
        let caret = from + text::len(inserted) as i64;
        let mut pending = self.pending_selection;
        pending.set(Some((caret, caret)));
        self.composer.edit(spliced(&current, from, to, inserted));
    }

    fn pressed_twice(&self, action: &'static str) -> bool {
        let now = time::now_ms();
        let mut armed = self.armed;
        let twice = armed.peek().is_some_and(|(known, at)| known == action && now - at <= DOUBLE_PRESS_MS);
        armed.set((!twice).then_some((action, now)));
        twice
    }

    fn interrupt(&self) {
        let asked = self.intent.call_keyed::<intents::SessionInterrupt>(self.ids(), &format!("session.interrupt:{}", self.session_id));
        self.start(asked, |_, ()| {});
    }

    fn cancel(&self) -> bool {
        let state = self.composer.snapshot();
        if self.head.status.is_turn_active {
            if matches!(self.head.pending.first().map(Rc::as_ref), Some(PendingInteraction::Permission(_))) {
                return false;
            }
            let Some(last) = self.head.queued.last() else {
                self.interrupt();
                return true;
            };
            let args = SessionEditQueuedArgs { id: self.session_id.clone(), message_id: last.id.clone() };
            self.start(self.intent.call_keyed::<intents::SessionEditQueued>(args, &format!("session.editQueued:{}", last.id)), |_, _| {});
            return true;
        }
        let draft = text::trim(&state.draft);
        if !draft.is_empty() {
            if !self.pressed_twice("clear") {
                self.flash(t!("Press esc again to clear"), 1_000);
                return true;
            }
            let pastes = referenced_pastes(draft, &self.composer.pastes());
            self.composer.remember(draft, pastes);
            self.composer.edit("");
            self.put_hint(None);
            return true;
        }
        if !self.is_running || !state.is_empty() {
            return false;
        }
        if !self.pressed_twice("rewind") {
            self.flash(t!("Press esc again to choose a point to rewind to"), 1_000);
            return true;
        }
        self.put_hint(None);
        self.composer.set_picker(Some(ComposerPicker::Rewind));
        true
    }

    fn submit_keys(&self, action: &str, area: &HtmlTextAreaElement) -> bool {
        if let Some(selected) = self.suggestions.selected().filter(|selected| !self.typed_in_full(selected)) {
            self.accept(selected);
            return true;
        }
        let (value, (at, end)) = (area.value(), selection_of(area));
        if at == end && at > 0 && text::slice(&value, at - 1, at) == "\\" {
            let mut pending = self.pending_selection;
            pending.set(Some((at, at)));
            self.composer.edit(spliced(&value, at - 1, at, "\n"));
            return true;
        }
        let queues = action == "chat:queueSubmit";
        if queues && self.composer.is_empty() {
            return false;
        }
        self.submit(!queues && (action == "chat:sendNow" || self.head.status.is_turn_active));
        true
    }

    fn toggle_fast_mode(&self) {
        let fast = self.head.extra_options.iter().find(|option| re!("(?i)fast").test(&option.id) || re!("(?i)fast|빠른").test(&option.label));
        let Some(fast) = fast.filter(|fast| fast.choices.len() >= 2) else {
            return self.flash(t!("This agent or model doesn't support fast mode"), 2_000);
        };
        let next = fast.choices.iter().find(|choice| choice.value != fast.current).unwrap_or(&fast.choices[0]);
        let args = SessionSetOptionArgs { id: self.session_id.clone(), config_id: fast.id.clone(), value: next.value.clone() };
        let label = next.label.clone();
        self.start(self.intent.call::<intents::SessionSetOption>(args), move |desk, ()| desk.flash(t!("Fast mode · {label}", label = label), 2_000));
    }

    fn stop_background_tasks(&self) {
        let running: Vec<_> = self.head.background.iter().filter(|task| task.state == BackgroundTaskState::Running).collect();
        if running.is_empty() {
            return self.flash(t!("No background tasks are running"), 2_000);
        }
        for task in &running {
            let args = SessionStopBackgroundArgs { id: self.session_id.clone(), task_id: task.id.clone() };
            self.start(self.intent.call::<intents::SessionStopBackground>(args), |_, _| {});
        }
        let asked = t!("Asked {runningCount, plural, one {# background task} other {# background tasks}} to stop", runningCount = running.len());
        self.flash(asked, 2_000);
    }

    /// Whether the action used the key.
    fn perform(&self, action: &str, area: &HtmlTextAreaElement) -> bool {
        let (composer, state, running) = (&self.composer, self.composer.snapshot(), self.is_running);
        if let Some(command) = action.strip_prefix("command:") {
            if running {
                self.send(format!("/{command}"), Vec::new(), SendOptions::default());
            }
            return running;
        }
        let suggesting = !self.suggestions.items.is_empty();
        match action {
            "autocomplete:accept" => {
                let Some(selected) = self.suggestions.selected() else { return false };
                self.accept(selected);
            }
            "autocomplete:dismiss" if suggesting => self.suggestions.dismiss(),
            "autocomplete:previous" if suggesting => self.suggestions.step(-1),
            "autocomplete:next" if suggesting => self.suggestions.step(1),
            "chat:submit" | "chat:queueSubmit" | "chat:sendNow" => return self.submit_keys(action, area),
            "chat:newline" => self.insert_at_caret("\n"),
            "chat:cancel" => return self.cancel(),
            "chat:clearInput" => composer.edit(""),
            "chat:cycleMode" if running => {
                let Some(next) = LiveSessionChoices::next_permission_mode(&self.head.status) else { return false };
                self.permission.request.call(next);
            }
            "chat:modelPicker" | "chat:effortMenu" => self.toggle_menu(ComposerMenuKind::Model),
            "chat:modeMenu" => self.toggle_menu(ComposerMenuKind::Mode),
            "chat:attachFiles" if running => self.pick_files(),
            "chat:fastMode" if running => self.toggle_fast_mode(),
            "chat:killAgents" if running => self.stop_background_tasks(),
            "task:background" => self.flash(t!("Running tools can't be moved to the background in this session"), 2_500),
            "chat:undo" => {
                if let Some(document) = document().dyn_ref::<HtmlDocument>() {
                    let _ = document.exec_command("undo");
                }
            }
            "chat:externalEditor" if running => {
                let args = SessionExternalEditorArgs { id: self.session_id.clone(), text: state.draft.clone() };
                let asked = self.intent.call::<intents::SessionExternalEditor>(args);
                self.start(asked, |desk, ()| desk.flash(t!("Save in the editor to bring the text into the input"), 3_000));
            }
            "chat:stash" => {
                let hint = if composer.toggle_stash() {
                    t!("Stashed · ctrl+s to bring it back")
                } else if state.stashed {
                    tc!("composer", "Restored the stashed draft")
                } else {
                    t!("Nothing to stash")
                };
                self.flash(hint, 2_000);
            }
            "history:previous" | "history:next" => {
                let older = action == "history:previous";
                return !suggesting && at_boundary(area, older) && composer.recall(older);
            }
            "history:search" => {
                composer.set_draft("");
                composer.set_picker(Some(ComposerPicker::HistorySearch));
            }
            "app:interrupt" if self.head.status.is_turn_active => self.interrupt(),
            "app:exit" if state.draft.is_empty() => {
                if self.pressed_twice("exit") {
                    let args = SessionsCloseArgs { id: self.session_id.clone(), discard_worktree: None };
                    self.start(self.intent.call::<intents::SessionsClose>(args), |_, _| {});
                } else {
                    self.flash(t!("Press ctrl+d again to close the session"), DOUBLE_PRESS_MS as u32);
                }
            }
            "app:toggleTodos" => composer.set_shows_tasks(!state.shows_tasks),
            "app:toggleTranscript" => {
                composer.toggle_expand_all();
                let hint = if state.expand_all { t!("Collapsed tool rows") } else { t!("Expanded all tool rows · ctrl+o to collapse") };
                self.flash(hint, 2_000);
            }
            _ => return false,
        }
        true
    }

    fn apply_vim(&self, result: VimResult) {
        let composer = &self.composer;
        composer.set_vim(result.state);
        if let Some(buffer) = result.buffer {
            let range = result.selection.unwrap_or((buffer.cursor, buffer.cursor));
            let (mut cursor, mut pending) = (self.vim_cursor, self.pending_selection);
            cursor.set(Some(buffer.cursor));
            if buffer.text != composer.draft() {
                pending.set(Some(range));
                composer.edit(buffer.text);
            } else if let Some(area) = self.area() {
                pending.set(None);
                select(&area, range);
            }
        }
        match result.effect {
            Some(VimEffect::Submit) => self.submit(false),
            Some(VimEffect::HistoryPrevious) => drop(composer.recall(true)),
            Some(VimEffect::HistoryNext) => drop(composer.recall(false)),
            Some(VimEffect::HistorySearch) => {
                composer.set_draft("");
                composer.set_picker(Some(ComposerPicker::HistorySearch));
            }
            Some(VimEffect::Help) => composer.set_picker(Some(ComposerPicker::Panel { panel: SessionPanelName::Help, row: None, argument: None })),
            None => {}
        }
    }

    /// Whether vim used the key, or kept it from the text.
    fn vim_press(&self, press: &KeyPress, area: &HtmlTextAreaElement) -> bool {
        let Some(vim) = self.composer.snapshot().vim.clone() else { return false };
        let keys = VimKeyPress { key: &press.key, ctrl_key: press.ctrl_key, meta_key: press.meta_key, alt_key: press.alt_key, shift_key: press.shift_key };
        let Some(name) = vim_key_name(&keys) else { return false };
        let inserting = vim.mode == VimMode::Insert;
        if inserting && (name == "enter" || (name == "escape" && !self.suggestions.items.is_empty())) {
            return false;
        }
        let start = selection_of(area).0;
        let cursor = if inserting { start } else { self.vim_cursor.peek().unwrap_or(start) };
        let result = vim_key(&vim, &VimBuffer { text: area.value(), cursor }, &name, VimOptions { remaps: Some(&self.remaps), now: None });
        if result.handled {
            self.apply_vim(result);
            return true;
        }
        self.composer.set_vim(result.state);
        !inserting
    }

    fn contexts(&self) -> Vec<KeyContext> {
        let autocomplete = (!self.suggestions.items.is_empty()).then_some(KeyContext::Autocomplete);
        let task = self.head.status.is_turn_active.then_some(KeyContext::Task);
        autocomplete.into_iter().chain(task).chain([KeyContext::Chat, KeyContext::Global]).collect()
    }

    /// Whether the key is used up.
    fn key_down(&self, press: &KeyPress, area: &HtmlTextAreaElement, picking: &PickerView) -> bool {
        let state = self.composer.snapshot();
        let panel_key = if press.ctrl_key || press.meta_key || press.alt_key {
            None
        } else {
            match (press.key.as_str(), press.shift_key) {
                ("Enter", false) => Some(PickerKey::Submit),
                ("Escape", _) => Some(PickerKey::Escape),
                ("Tab", true) => Some(PickerKey::ShiftTab),
                ("Tab", false) => Some(PickerKey::Tab),
                ("ArrowUp", false) => Some(PickerKey::Up { at_boundary: at_boundary(area, true) }),
                ("ArrowDown", false) => Some(PickerKey::Down { at_boundary: at_boundary(area, false) }),
                _ => None,
            }
        };
        if panel_key.and_then(|key| picking.handle_key(key)) == Some(true) {
            return true;
        }
        let status = &self.head.status;
        if panel_key == Some(PickerKey::Tab)
            && state.picker.is_none()
            && area.value().is_empty()
            && self.suggestions.items.is_empty()
            && !status.is_turn_active
            && state.vim.as_ref().is_none_or(|vim| vim.mode == VimMode::Insert)
            && let Some(suggested) = &status.prompt_suggestion
        {
            self.composer.edit(suggested.as_str());
            return true;
        }
        if state.picker == Some(ComposerPicker::HistorySearch) && press.ctrl_key && press.key.eq_ignore_ascii_case("r") {
            picking.step_down();
            return true;
        }
        if state.picker.is_none() && self.vim_press(press, area) {
            return true;
        }
        let Some(name) = press_name(press) else { return false };
        let mut chord = self.chord;
        let mut presses = chord.replace(Vec::new());
        self.chord_timer.clear();
        presses.push(name);
        match lookup_keys(&self.keys, &self.contexts(), &presses) {
            KeyLookup::Pending => {
                let typed = presses.join(" ");
                let shown = format!("{typed} …");
                chord.set(presses);
                let desk = self.clone();
                self.chord_timer.set(CHORD_TIMEOUT_MS as u32, move || {
                    chord.set(Vec::new());
                    desk.flash(t!("{presses} … no next key, cancelled", presses = typed), 1_500);
                });
                self.flash(shown, CHORD_TIMEOUT_MS as u32);
                true
            }
            KeyLookup::Action { action } => self.perform(&action, area),
            KeyLookup::None => {
                let newline = press.key == "Enter" && press.alt_key && !press.meta_key && !press.ctrl_key;
                if newline {
                    self.insert_at_caret("\n");
                }
                newline
            }
        }
    }

    fn attach(&self, incoming: Vec<IncomingFile>) -> bool {
        if incoming.is_empty() {
            return false;
        }
        let shell = shell::bridge();
        let sorted = sort_incoming(incoming, |file| shell.as_ref().and_then(|shell| shell.path_for_file(file)).unwrap_or_default());
        let room = IMAGE_LIMIT.saturating_sub(self.composer.snapshot().images.len());
        let (mut pictures, mut failures) = (sorted.images, sorted.failures);
        let skipped = pictures.len().saturating_sub(room);
        pictures.truncate(room);
        if skipped > 0 {
            failures.push(t!(
                "A message can hold up to {IMAGE_LIMIT, plural, one {# image} other {# images}}, so {skipped, plural, one {1 image wasn't} other {{skipped} images weren't}} attached.",
                IMAGE_LIMIT = IMAGE_LIMIT,
                skipped = skipped
            ));
        }
        if !pictures.is_empty() {
            let prepared = futures::future::try_join_all(pictures.into_iter().map(prepared_image));
            self.start(prepared, |desk, images| desk.composer.add_images(images));
        }
        self.composer.add_files(sorted.files);
        if !failures.is_empty() {
            self.put_error(Some(failures.join("\n")));
        }
        self.composer.focus();
        true
    }

    /// Whether the paste is taken over from the browser.
    fn paste(&self, data: &web_sys::DataTransfer) -> bool {
        if self.attach(incoming_files(data)) {
            return true;
        }
        let raw = data.get_data("text/plain").unwrap_or_default();
        if raw.is_empty() {
            return false;
        }
        let pasted = normalize_paste(&raw);
        let again = text::len(&pasted) <= MAX_EXPAND_CHARACTERS && self.composer.pastes().values().any(|known| *known == pasted);
        if again {
            self.insert_at_caret(&pasted);
            return true;
        }
        if !should_collapse(&pasted) {
            return false;
        }
        let id = self.composer.next_paste_id();
        let placeholder = paste_placeholder(id, &pasted);
        self.composer.set_paste(id, pasted);
        self.insert_at_caret(&placeholder);
        self.flash(t!("Paste the same text again to insert it in full"), 8_000);
        true
    }

    fn insert_trigger(&self, trigger: &str) {
        let current = self.composer.draft();
        let space = if current.is_empty() || current.ends_with([' ', '\n']) { "" } else { " " };
        self.composer.edit(format!("{current}{space}{trigger}"));
        self.composer.focus();
    }

    fn toggle_menu(&self, kind: ComposerMenuKind) {
        if self.is_running {
            let open = self.composer.snapshot().menu == Some(kind);
            self.composer.set_menu((!open).then_some(kind));
        }
    }

    fn pick_files(&self) {
        if let Some(input) = self.file_input.get() {
            input.click();
        }
    }

    fn put_caret(&self, at: i64) {
        let mut caret = self.caret;
        if *caret.peek() != Some(at) {
            caret.set(Some(at));
        }
    }

    fn vim_mode(&self) -> Option<VimMode> {
        self.composer.snapshot().vim.as_ref().map(|vim| vim.mode)
    }

    /// `mode` is the vim mode of the moment the event came.
    fn selected(&self, area: &HtmlTextAreaElement, mode: Option<VimMode>) {
        let start = selection_of(area).0;
        self.put_caret(start);
        if mode.is_some_and(|mode| !matches!(mode, VimMode::Visual | VimMode::VisualLine)) {
            let mut cursor = self.vim_cursor;
            cursor.set(Some(start));
        }
    }

    fn look_at_selection(&self) {
        let Some(area) = self.area() else { return };
        if active_element().is_some_and(|active| active.is_same_node(Some(&area))) && self.watch.moved(selection_of(&area)) {
            self.selected(&area, self.vim_mode());
        }
    }

    fn placeholder(&self) -> String {
        let (state, status) = (self.composer.snapshot(), &self.head.status);
        if !self.is_running {
            t!("The session has ended.")
        } else if state.picker.as_ref().is_some_and(filters_by_draft) {
            t!("Type to filter")
        } else if state.picker.is_some() {
            t!("Choose with ↑↓")
        } else if status.is_turn_active {
            t!("⏎ sends now, ⌘⏎ queues it for after the reply")
        } else if state.vim.as_ref().is_some_and(|vim| vim.mode != VimMode::Insert) {
            t!("Press i to type")
        } else if let Some(suggested) = &status.prompt_suggestion {
            t!("{suggested}  ·  ⇥ to fill", suggested = suggested)
        } else {
            t!("Type a message  ·  / commands  ·  @ files and sessions  ·  ! shell")
        }
    }
}

fn key_press(event: &KeyboardEvent) -> Option<KeyPress> {
    let native = event.native()?.dyn_into::<web_sys::KeyboardEvent>().ok()?;
    if native.is_composing() || native.key_code() == 229 {
        return None;
    }
    let code = Some(native.code()).filter(|code| !code.is_empty());
    let (ctrl_key, shift_key, alt_key, meta_key) = (native.ctrl_key(), native.shift_key(), native.alt_key(), native.meta_key());
    Some(KeyPress { key: native.key(), code, ctrl_key, shift_key, alt_key, meta_key })
}

#[component]
pub fn Composer(session_id: String, head: Rc<SessionHead>, is_running: bool, active: bool) -> Element {
    let intent = use_session_intent();
    let (composer, state) = use_composer(&session_id);
    let restored = use_hook(|| {
        let images = state.images.iter().map(|image| format!("image:{}", image.id));
        let files = state.files.iter().map(|file| format!("file:{}", file.path));
        let snippets = state.snippets.iter().map(|snippet| format!("snippet:{}", snippet.id));
        Rc::new(images.chain(files).chain(snippets).collect::<IndexSet<String>>())
    });
    let entry = |key: &str| chip_entry(restored.contains(key));

    let submit_error = use_signal(|| None::<String>);
    let report_failure = use_callback(move |error: jskit::Error| {
        let mut slot = submit_error;
        slot.set(Some(error_message(&error)));
    });
    let permission = use_permission_mode_request(&session_id, head.status.permission_mode.as_deref(), report_failure);
    let preferences = use_topic::<InputPreferences>(SESSIONS_INPUT_TOPIC);
    let keys = use_memo(move || Rc::new(keymap(preferences.read().as_ref().map_or(&[], |known| known.keybindings.as_slice()))));
    let remaps = use_memo(move || Rc::new(preferences.read().as_ref().map(|known| known.vim_insert_remaps.clone()).unwrap_or_default()));
    let wants_vim = preferences.read().as_ref().is_some_and(|known| known.vim);
    use_layout((wants_vim, session_id.clone()), {
        let composer = Rc::clone(&composer);
        move || composer.set_vim_enabled(wants_vim)
    });
    let text_size = use_session_text_size();

    let caret = use_signal(|| None::<i64>);
    let suggestions = use_suggestions(&session_id, &state.draft, *caret.read(), state.picker.is_some(), &head.commands);
    let alive = use_hook(|| Rc::new(Cell::new(true)));
    use_drop({
        let alive = Rc::clone(&alive);
        move || alive.set(false)
    });
    let desk = Desk {
        session_id: session_id.clone(),
        head: Rc::clone(&head),
        is_running,
        composer: Rc::clone(&composer),
        suggestions: suggestions.clone(),
        keys: keys.cloned(),
        remaps: remaps.cloned(),
        intent,
        submit_error,
        hint: use_signal(|| None),
        hint_timer: use_timer(),
        armed: use_hook(|| CopyValue::new(None)),
        chord: use_hook(|| CopyValue::new(Vec::new())),
        chord_timer: use_timer(),
        editor: use_element(),
        file_input: use_element(),
        caret,
        pending_selection: use_hook(|| CopyValue::new(Some((0, 0)))),
        vim_cursor: use_hook(|| CopyValue::new(None)),
        watch: use_hook(|| Rc::new(SelectionWatch::default())),
        alive,
        permission,
    };

    use_layout(session_id.clone(), {
        let composer = Rc::clone(&composer);
        let id = session_id.clone();
        move || {
            let asked = intent.call::<intents::SessionPromptHistory>(SessionPromptHistoryArgs { id, scope: None });
            spawn(async move {
                if let Ok(entries) = asked.await {
                    composer.seed_history(entries);
                }
            });
        }
    });
    use_undo_steps(desk.editor, &state.draft);
    use_layout((state.draft.clone(), active, text_size), {
        let desk = desk.clone();
        move || {
            let Some(area) = desk.area() else { return };
            let seen = area.closest_html(".ss-transcript").map(|scroller| (scroller.scroll_y(), scroller));
            area.set_style("height", "auto");
            area.set_style("height", &format!("{}px", area.scroll_height().clamp(MIN_HEIGHT, MAX_HEIGHT)));
            if let Some((top, scroller)) = seen.filter(|(top, scroller)| scroller.scroll_y() < *top) {
                scroller.set_scroll_y(top);
            }
        }
    });
    use_layout((state.draft.clone(), state.vim.clone()), {
        let desk = desk.clone();
        move || {
            let Some(area) = desk.area() else { return };
            let mut pending = desk.pending_selection;
            if let Some(range) = pending.replace(None) {
                select(&area, range);
            }
            desk.put_caret(selection_of(&area).0);
        }
    });
    use_layout((state.focus_request, active, is_running, session_id.clone()), {
        let editor = desk.editor;
        move || {
            if active && is_running {
                editor.focus();
            }
        }
    });
    use_listener(Target::Document, "mousedown", true, {
        let watch = Rc::clone(&desk.watch);
        move |_| watch.press()
    });
    for released in ["mouseup", "contextmenu", "dragend"] {
        let desk = desk.clone();
        use_listener(Target::Document, released, true, move |_| {
            desk.watch.release();
            desk.look_at_selection();
        });
    }

    let submit = use_callback({
        let desk = desk.clone();
        move |()| desk.submit(false)
    });
    let search_sessions = use_callback({
        let desk = desk.clone();
        move |query: String| desk.search_sessions(&query)
    });
    let picking = use_picker(PickerHost {
        session_id: session_id.clone(),
        composer: Rc::clone(&composer),
        picker: state.picker.clone(),
        draft: state.draft.clone(),
        intent,
        report_failure: Rc::new({
            let desk = desk.clone();
            move |error| desk.fail(&error)
        }),
        open_path: Rc::new({
            let desk = desk.clone();
            move |path| desk.open_path(path)
        }),
        flash: Rc::new({
            let desk = desk.clone();
            move |text, ms| desk.flash(text, ms)
        }),
        submit,
        search_sessions,
    });

    let actions = BarMenuActions {
        pick_files: use_callback({
            let desk = desk.clone();
            move |()| desk.pick_files()
        }),
        insert_trigger: use_callback({
            let desk = desk.clone();
            move |trigger: &'static str| desk.insert_trigger(trigger)
        }),
        set_permission_mode: permission.request,
        set_model: use_callback({
            let desk = desk.clone();
            move |value: String| {
                let args = SessionSetModelArgs { id: desk.session_id.clone(), value, carry: Some(desk.composer.carry()) };
                desk.start(desk.intent.call::<intents::SessionSetModel>(args), |_, ()| {});
            }
        }),
        set_effort: use_callback({
            let desk = desk.clone();
            move |value: String| {
                let args = SessionSetEffortArgs { id: desk.session_id.clone(), value };
                desk.start(desk.intent.call::<intents::SessionSetEffort>(args), |_, ()| {});
            }
        }),
        set_option: use_callback({
            let desk = desk.clone();
            move |(config_id, value): (String, String)| {
                let args = SessionSetOptionArgs { id: desk.session_id.clone(), config_id, value };
                desk.start(desk.intent.call::<intents::SessionSetOption>(args), |_, ()| {});
            }
        }),
        open_rules: use_callback({
            let composer = Rc::clone(&composer);
            move |()| composer.set_picker(Some(ComposerPicker::Panel { panel: SessionPanelName::Permissions, row: None, argument: None }))
        }),
        add_directory: use_callback({
            let desk = desk.clone();
            move |()| desk.choose_directory()
        }),
    };
    let close_menu = use_callback({
        let composer = Rc::clone(&composer);
        move |()| {
            composer.set_menu(None);
            composer.focus();
        }
    });
    let toggle_menu = use_callback({
        let desk = desk.clone();
        move |kind: ComposerMenuKind| desk.toggle_menu(kind)
    });
    let accept = use_callback({
        let desk = desk.clone();
        move |item: Suggestion| desk.accept(&item)
    });
    let on_drop = use_callback({
        let desk = desk.clone();
        move |event: DragEvent| {
            let data = event.native().and_then(|native| native.dyn_into::<web_sys::DragEvent>().ok()).and_then(|native| native.data_transfer());
            if desk.is_running && data.is_some_and(|data| desk.attach(incoming_files(&data))) {
                event.prevent_default();
            }
        }
    });
    let live = use_live_text();

    let status = &head.status;
    let menu = state.menu;
    let model_open = matches!(menu, Some(ComposerMenuKind::Model | ComposerMenuKind::Effort));
    let draft_is_empty = state.is_empty();
    let has_attachments = !state.images.is_empty() || !state.files.is_empty() || !state.snippets.is_empty();
    let shake = (permission.shakes > 0).then_some(if permission.shakes % 2 == 1 { "a" } else { "b" });
    let plan_class = (status.permission_mode.as_deref() == Some(SESSION_MODE.plan)).then(|| "ss-bar-accent".to_owned());
    let context_title = context_label(status).map_or_else(|| t!("Context"), |title| t!("Context {contextTitle}", contextTitle = title));
    let send_title = match (status.is_turn_active, draft_is_empty) {
        (true, true) => t!("Stop (ESC)"),
        (true, false) => t!("Send now (⏎) · Send after the reply (⌘⏎)"),
        (false, _) => t!("Send (⏎) · New line (⇧⏎)"),
    };

    let drawer = has_attachments.then(|| {
        rsx! {
            ChatComposerDrawer { label: t!("Attachments"),
                for image in &state.images {
                    ComposerImage {
                        key: "image:{image.id}",
                        image: image.clone(),
                        entry: entry(&format!("image:{}", image.id)),
                        on_remove: {
                            let (composer, id) = (Rc::clone(&composer), image.id.clone());
                            move |()| composer.remove_image(&id)
                        },
                    }
                }
                for file in &state.files {
                    FileChip {
                        key: "file:{file.path}",
                        file: file.clone(),
                        entry: entry(&format!("file:{}", file.path)),
                        on_remove: {
                            let (composer, path) = (Rc::clone(&composer), file.path.clone());
                            move |()| composer.remove_file(&path)
                        },
                    }
                }
                for snippet in &state.snippets {
                    SnippetChip {
                        key: "snippet:{snippet.id}",
                        snippet: snippet.clone(),
                        entry: entry(&format!("snippet:{}", snippet.id)),
                        on_remove: {
                            let (composer, id) = (Rc::clone(&composer), snippet.id.clone());
                            move |()| composer.remove_snippet(&id)
                        },
                    }
                }
            }
        }
    });

    let on_input = {
        let desk = desk.clone();
        move |event: FormEvent| {
            let value = event.value();
            live.typed(&value);
            desk.composer.edit(value);
            if let Some(area) = desk.area() {
                desk.put_caret(selection_of(&area).0);
            }
        }
    };
    let on_key_down = {
        let (desk, picking) = (desk.clone(), picking.clone());
        move |event: KeyboardEvent| {
            let Some(area) = desk.area() else { return };
            let (moved, mode) = (desk.watch.moved(selection_of(&area)), desk.vim_mode());
            if key_press(&event).is_some_and(|press| desk.key_down(&press, &area, &picking)) {
                event.prevent_default();
            }
            if moved {
                desk.selected(&area, mode);
            }
        }
    };
    let on_key_up = {
        let desk = desk.clone();
        move |_| desk.look_at_selection()
    };
    let on_focus = {
        let watch = Rc::clone(&desk.watch);
        move |_| watch.forget()
    };
    let on_paste = {
        let desk = desk.clone();
        move |event: ClipboardEvent| {
            let data = event.native().and_then(|native| native.dyn_into::<web_sys::ClipboardEvent>().ok()).and_then(|native| native.clipboard_data());
            if data.is_some_and(|data| desk.paste(&data)) {
                event.prevent_default();
            }
        }
    };
    let input = rsx! {
        textarea {
            onmounted: desk.editor.mount(),
            class: "ss-editor",
            rows: "1",
            spellcheck: "false",
            value: live.shown(&state.draft),
            placeholder: desk.placeholder(),
            disabled: !is_running,
            "aria-label": t!("Message"),
            "data-shell": state.draft.starts_with('!').then_some("true"),
            oncompositionstart: move |event| live.start(&event),
            oncompositionend: move |_| live.end(),
            oninput: on_input,
            onfocusin: on_focus,
            onkeydown: on_key_down,
            onkeyup: on_key_up,
            onpaste: on_paste,
        }
    };

    let footer_actions = rsx! {
        BarPopover {
            open: menu == Some(ComposerMenuKind::Attach),
            on_toggle: move |()| toggle_menu.call(ComposerMenuKind::Attach),
            on_close: close_menu,
            align: BarAlign::Left,
            label: t!("Attach or mention"),
            trigger: rsx! { IconButton { label: t!("Attach or mention"), disabled: !is_running, Plus { size: 16 } } },
            if menu == Some(ComposerMenuKind::Attach) {
                BarMenu { content: bar_menu_content(ComposerMenuKind::Attach, &head, actions), on_close: close_menu }
            }
        }
        BarPopover {
            open: menu == Some(ComposerMenuKind::Mode),
            on_toggle: move |()| toggle_menu.call(ComposerMenuKind::Mode),
            on_close: close_menu,
            align: BarAlign::Left,
            label: t!("Permission mode"),
            shake,
            trigger: rsx! {
                Button {
                    variant: ButtonVariant::Ghost,
                    size: Size::Sm,
                    title: t!("Permission mode (⇧⇥ · ⇧⌘M)"),
                    disabled: !is_running || status.modes.is_empty(),
                    class: plan_class,
                    {permission_mode_label(status).unwrap_or_else(|| t!("Permission mode"))}
                }
            },
            if menu == Some(ComposerMenuKind::Mode) {
                BarMenu { content: bar_menu_content(ComposerMenuKind::Mode, &head, actions), on_close: close_menu }
            }
        }
    };
    let send_actions = rsx! {
        BarPopover {
            open: model_open,
            on_toggle: move |()| toggle_menu.call(ComposerMenuKind::Model),
            on_close: close_menu,
            align: BarAlign::Right,
            label: t!("Model and effort"),
            trigger: rsx! {
                Button { variant: ButtonVariant::Ghost, size: Size::Sm, title: t!("Model and effort (/model · ⇧⌘I)"), disabled: !is_running,
                    {model_label(status).unwrap_or_else(|| t!("Model"))}
                    if let Some(effort) = effort_label(status) {
                        span { class: "ss-bar-effort", "{effort}" }
                    }
                }
            },
            if model_open {
                BarMenu { content: bar_menu_content(ComposerMenuKind::Model, &head, actions), on_close: close_menu }
            }
        }
        BarPopover {
            open: state.shows_context,
            on_toggle: {
                let composer = Rc::clone(&composer);
                move |()| composer.set_shows_context(!composer.snapshot().shows_context)
            },
            on_close: {
                let composer = Rc::clone(&composer);
                move |()| composer.set_shows_context(false)
            },
            align: BarAlign::Right,
            label: t!("Context window"),
            optional: 2,
            trigger: rsx! {
                IconButton { label: context_title, disabled: !is_running, ContextRing { fraction: context_fraction(status).unwrap_or(0.0) } }
            },
            if state.shows_context {
                ContextPopover {
                    session_id: session_id.clone(),
                    status: status.clone(),
                    on_close: {
                        let composer = Rc::clone(&composer);
                        move |()| composer.set_shows_context(false)
                    },
                }
            }
        }
    };
    let turn_active = status.is_turn_active;
    let on_send = {
        let (desk, picking) = (desk.clone(), picking.clone());
        move |()| {
            if picking.handle_key(PickerKey::Submit).is_none() {
                desk.submit(turn_active);
            }
        }
    };
    let on_stop = {
        let desk = desk.clone();
        move |()| desk.interrupt()
    };
    let send_button = rsx! {
        span { class: "ss-send", title: send_title,
            ChatSendButton {
                size: ChatSendButtonSize::Md,
                is_stop_shown: turn_active && draft_is_empty,
                is_disabled: draft_is_empty || !is_running,
                send_icon: rsx! { CornerDownLeft { size: 16 } },
                on_send,
                on_stop,
            }
        }
    };
    let on_files_chosen = {
        let desk = desk.clone();
        move |_: FormEvent| {
            let Some(input) = desk.file_input.get().and_then(|input| input.dyn_into::<HtmlInputElement>().ok()) else { return };
            if let Some(files) = input.files() {
                desk.attach(listed_files(&files));
            }
            input.set_value("");
            desk.composer.focus();
        }
    };
    let hover = {
        let picking = picking.clone();
        move |index: i64| picking.set_index(index)
    };
    let hint = desk.hint.cloned();
    let error = submit_error.cloned();

    rsx! {
        div { class: "ss-composer",
            if let Some(picker) = &state.picker {
                for kind in [picker.kind()] {
                    PickerPanel { key: "picker:{kind}", content: picking.content.clone(), selection: picking.index, on_hover: hover.clone() }
                }
            } else if !suggestions.items.is_empty() {
                SuggestionPanel { suggestions: suggestions.clone(), on_accept: accept }
            }

            if !head.queued.is_empty() {
                div { class: "ss-queued",
                    for message in &head.queued {
                        QueuedRow { key: "{message.id}", session_id: session_id.clone(), message: message.clone() }
                    }
                    Text { r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1,
                        {t!("Sends after the reply finishes · esc puts the last message back in the input")}
                    }
                }
            }

            if let Some(message) = error {
                div { class: "ss-composer-error",
                    InlineError { message, on_dismiss: {
                        let desk = desk.clone();
                        move |()| desk.put_error(None)
                    } }
                }
            }

            ChatComposer {
                class: "ss-composer-box",
                density: ChatDensity::Compact,
                elevation: ChatComposerElevation::Low,
                is_disabled: !is_running,
                value: state.draft.clone(),
                on_submit: |_| {},
                on_drag_over: move |event: DragEvent| {
                    if is_running && carries_files(&event) {
                        event.prevent_default();
                    }
                },
                on_drop,
                drawer,
                input,
                footer_actions,
                send_actions,
                send_button,
            }

            InputNotes {
                status: status.clone(),
                capabilities: head.capabilities,
                draft: state.draft.clone(),
                vim: state.vim.clone(),
                stashed: state.stashed,
                hint,
            }

            input { onmounted: desk.file_input.mount(), r#type: "file", multiple: true, hidden: true, onchange: on_files_chosen }
        }
    }
}

fn carries_files(event: &DragEvent) -> bool {
    let transfer = event.native().and_then(|native| native.dyn_into::<web_sys::DragEvent>().ok()).and_then(|native| native.data_transfer());
    transfer.is_some_and(|transfer| transfer.types().includes(&"Files".into(), 0))
}

#[component]
fn ComposerImage(image: LocalImage, entry: Option<&'static str>, on_remove: EventHandler<()>) -> Element {
    rsx! {
        div { class: classes!("ss-attachment", entry),
            ZoomImage { class: "ss-attachment-zoom", source: image.preview_url.to_string() }
            span { class: "ss-attachment-remove",
                IconButton { size: Size::Xs, label: t!("Remove attachment"), on_click: move |_| on_remove.call(()), X { size: 12 } }
            }
        }
    }
}
