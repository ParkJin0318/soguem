use std::cell::{Cell, Ref, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use shared_protocol::{ComposerCarry, ComposerInjection, PromptHistoryItem, WireImage, session_composer_topic};
use shared_session::{AttachedFile, AttachedSnippet, RewindPoint, SessionPanelName};
use ui_base::prelude::*;

use crate::attachments::IMAGE_LIMIT;
use crate::keyed_store::use_keyed_store;
use crate::local::{LocalImage, bytes_from_base64};
use crate::pastes::{RenumberedPastes, renumber_pastes};
use crate::vim::{VimMode, VimState, new_vim_state};

#[derive(Clone, Debug, PartialEq)]
pub enum ComposerPicker {
    Resume,
    HistorySearch,
    Rewind,
    RewindScope { point: RewindPoint },
    Panel { panel: SessionPanelName, row: Option<String>, argument: Option<String> },
    CompactConfirm,
}

impl ComposerPicker {
    pub fn kind(&self) -> &'static str {
        match self {
            ComposerPicker::Resume => "resume",
            ComposerPicker::HistorySearch => "historySearch",
            ComposerPicker::Rewind => "rewind",
            ComposerPicker::RewindScope { .. } => "rewindScope",
            ComposerPicker::Panel { .. } => "panel",
            ComposerPicker::CompactConfirm => "compactConfirm",
        }
    }
}

pub fn filters_by_draft(picker: &ComposerPicker) -> bool {
    match picker {
        ComposerPicker::Resume | ComposerPicker::HistorySearch | ComposerPicker::Rewind => true,
        ComposerPicker::Panel { row, .. } => row.is_none(),
        ComposerPicker::RewindScope { .. } | ComposerPicker::CompactConfirm => false,
    }
}

jskit::string_enum! {
    pub enum ComposerMenuKind { Attach = "attach", Mode = "mode", Model = "model", Effort = "effort" }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ComposerSnippet {
    pub id: String,
    pub label: Option<String>,
    pub text: String,
}

impl ComposerSnippet {
    fn new(snippet: AttachedSnippet) -> Self {
        ComposerSnippet { id: shared_base::new_id().to_lowercase(), label: snippet.label, text: snippet.text }
    }

    pub fn attached(&self) -> AttachedSnippet {
        AttachedSnippet { label: self.label.clone(), text: self.text.clone() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComposerSnapshot {
    pub draft: String,
    pub images: Vec<LocalImage>,
    pub files: Vec<AttachedFile>,
    pub snippets: Vec<ComposerSnippet>,
    pub focus_request: u64,
    pub picker: Option<ComposerPicker>,
    pub menu: Option<ComposerMenuKind>,
    pub shows_context: bool,
    pub stashed: bool,
    pub expand_all: bool,
    pub shows_tasks: bool,
    pub vim: Option<Rc<VimState>>,
}

impl ComposerSnapshot {
    pub fn is_empty(&self) -> bool {
        jskit::text::trim(&self.draft).is_empty() && self.images.is_empty() && self.files.is_empty() && self.snippets.is_empty()
    }
}

struct Stash {
    draft: String,
    images: Vec<LocalImage>,
    files: Vec<AttachedFile>,
    snippets: Vec<ComposerSnippet>,
}

const HISTORY_LIMIT: usize = 100;

#[derive(Default)]
pub struct ComposerState {
    state: RefCell<Rc<ComposerSnapshot>>,
    listeners: Rc<Listeners<()>>,
    history: RefCell<Vec<PromptHistoryItem>>,
    history_cursor: Cell<Option<usize>>,
    unsent: RefCell<Option<String>>,
    history_seeded: Cell<bool>,
    pastes: RefCell<IndexMap<i64, String>>,
    paste_counter: Cell<i64>,
    stash: RefCell<Option<Stash>>,
}

fn sorted(mut pastes: IndexMap<i64, String>) -> Option<IndexMap<i64, String>> {
    pastes.sort_unstable_keys();
    (!pastes.is_empty()).then_some(pastes)
}

fn some_of<T>(items: Vec<T>) -> Option<Vec<T>> {
    (!items.is_empty()).then_some(items)
}

impl ComposerState {
    pub fn new() -> Rc<Self> {
        Rc::new(ComposerState::default())
    }

    pub fn snapshot(&self) -> Rc<ComposerSnapshot> {
        self.state.borrow().clone()
    }

    pub fn subscribe(&self, listener: impl Fn() + 'static) -> Subscription {
        self.listeners.add(move |()| listener())
    }

    fn update(&self, patch: impl FnOnce(&mut ComposerSnapshot)) {
        let mut next = self.snapshot();
        patch(Rc::make_mut(&mut next));
        self.state.replace(next);
        self.listeners.emit(&());
    }

    pub fn draft(&self) -> String {
        self.state.borrow().draft.clone()
    }

    pub fn picker(&self) -> Option<ComposerPicker> {
        self.state.borrow().picker.clone()
    }

    pub fn set_draft(&self, draft: impl Into<String>) {
        let draft = draft.into();
        if draft != self.state.borrow().draft {
            self.update(|next| next.draft = draft);
        }
    }

    pub fn edit(&self, draft: impl Into<String>) {
        self.history_cursor.set(None);
        self.unsent.replace(None);
        self.set_draft(draft);
    }

    pub fn add_images(&self, images: Vec<LocalImage>) {
        if images.is_empty() {
            return;
        }
        self.update(|next| {
            next.images.extend(images);
            next.images.truncate(IMAGE_LIMIT);
        });
    }

    pub fn remove_image(&self, id: &str) {
        self.update(|next| next.images.retain(|image| image.id != id));
    }

    pub fn add_files(&self, files: Vec<AttachedFile>) {
        let snapshot = self.snapshot();
        let mut known: IndexSet<&str> = snapshot.files.iter().map(|file| file.path.as_str()).collect();
        let added: Vec<AttachedFile> = files.iter().filter(|file| known.insert(&file.path)).cloned().collect();
        if !added.is_empty() {
            self.update(|next| next.files.extend(added));
        }
    }

    pub fn remove_file(&self, path: &str) {
        self.update(|next| next.files.retain(|file| file.path != path));
    }

    pub fn add_snippet(&self, snippet: AttachedSnippet) {
        if jskit::text::trim(&snippet.text).is_empty() {
            return;
        }
        self.update(|next| {
            next.snippets.push(ComposerSnippet::new(snippet));
            next.focus_request += 1;
        });
    }

    pub fn remove_snippet(&self, id: &str) {
        self.update(|next| next.snippets.retain(|snippet| snippet.id != id));
    }

    pub fn is_empty(&self) -> bool {
        self.state.borrow().is_empty()
    }

    pub fn clear_attachments(&self) {
        self.update(|next| {
            next.images.clear();
            next.files.clear();
            next.snippets.clear();
        });
    }

    pub fn focus(&self) {
        self.update(|next| next.focus_request += 1);
    }

    pub fn set_picker(&self, picker: Option<ComposerPicker>) {
        self.update(|next| {
            next.picker = picker;
            next.menu = None;
        });
    }

    pub fn set_menu(&self, menu: Option<ComposerMenuKind>) {
        self.update(|next| next.menu = menu);
    }

    pub fn set_shows_context(&self, shows_context: bool) {
        self.update(|next| next.shows_context = shows_context);
    }

    pub fn toggle_expand_all(&self) {
        self.update(|next| next.expand_all = !next.expand_all);
    }

    pub fn set_shows_tasks(&self, shows_tasks: bool) {
        if shows_tasks != self.state.borrow().shows_tasks {
            self.update(|next| next.shows_tasks = shows_tasks);
        }
    }

    pub fn set_vim_enabled(&self, enabled: bool) {
        if enabled != self.state.borrow().vim.is_some() {
            self.update(|next| next.vim = enabled.then(|| Rc::new(new_vim_state(VimMode::Insert))));
        }
    }

    pub fn set_vim(&self, vim: VimState) {
        if self.state.borrow().vim.is_some() {
            self.update(|next| next.vim = Some(Rc::new(vim)));
        }
    }

    pub fn pastes(&self) -> Ref<'_, IndexMap<i64, String>> {
        self.pastes.borrow()
    }

    pub fn set_paste(&self, id: i64, body: impl Into<String>) {
        self.pastes.borrow_mut().insert(id, body.into());
    }

    pub fn next_paste_id(&self) -> i64 {
        let highest = self.pastes.borrow().keys().copied().max().unwrap_or(0);
        self.paste_counter.set(self.paste_counter.get().max(highest) + 1);
        self.paste_counter.get()
    }

    pub fn toggle_stash(&self) -> bool {
        if self.is_empty() {
            self.restore_stash();
            return false;
        }
        self.history_cursor.set(None);
        self.update(|next| {
            let stash = Stash {
                draft: std::mem::take(&mut next.draft),
                images: std::mem::take(&mut next.images),
                files: std::mem::take(&mut next.files),
                snippets: std::mem::take(&mut next.snippets),
            };
            self.stash.replace(Some(stash));
            next.stashed = true;
        });
        true
    }

    pub fn restore_stash(&self) -> bool {
        let Some(stash) = self.stash.take() else { return false };
        self.update(|next| {
            next.draft = stash.draft;
            next.images = stash.images;
            next.files = stash.files;
            next.snippets = stash.snippets;
            next.stashed = false;
            next.focus_request += 1;
        });
        true
    }

    pub fn seed_history(&self, entries: Vec<PromptHistoryItem>) {
        if self.history_seeded.replace(true) || entries.is_empty() {
            return;
        }
        let mut history = self.history.borrow_mut();
        history.splice(..0, entries);
        let extra = history.len().saturating_sub(HISTORY_LIMIT);
        history.drain(..extra);
        self.history_cursor.set(None);
    }

    pub fn remember(&self, display: &str, pastes: IndexMap<i64, String>) {
        if display.is_empty() {
            return;
        }
        let mut history = self.history.borrow_mut();
        history.push(PromptHistoryItem { display: display.to_owned(), pastes: sorted(pastes) });
        if history.len() > HISTORY_LIMIT {
            history.remove(0);
        }
        self.history_cursor.set(None);
        self.unsent.replace(None);
    }

    pub fn history_entries(&self) -> Ref<'_, Vec<PromptHistoryItem>> {
        self.history.borrow()
    }

    pub fn recall(&self, older: bool) -> bool {
        let length = self.history.borrow().len();
        let draft = self.draft();
        if length == 0 || !(draft.is_empty() || self.history_cursor.get().is_some()) {
            return false;
        }
        if self.history_cursor.get().is_none() {
            self.unsent.replace(Some(draft));
        }
        let from = self.history_cursor.get().unwrap_or(length);
        let Some(cursor) = (if older { from.checked_sub(1) } else { Some(from + 1) }) else { return true };
        let entry = self.history.borrow().get(cursor).cloned();
        match entry {
            Some(entry) => {
                self.history_cursor.set(Some(cursor));
                self.load(&entry);
            }
            None => {
                self.history_cursor.set(None);
                let unsent = self.unsent.take().unwrap_or_default();
                self.set_draft(unsent);
            }
        }
        true
    }

    pub fn load(&self, entry: &PromptHistoryItem) {
        let draft = match &entry.pastes {
            Some(pastes) => self.adopt_pastes(&entry.display, pastes),
            None => entry.display.clone(),
        };
        self.set_draft(draft);
    }

    fn adopt_pastes(&self, display: &str, bodies: &IndexMap<i64, String>) -> String {
        let RenumberedPastes { display, pastes } = renumber_pastes(display, bodies, || self.next_paste_id());
        self.pastes.borrow_mut().extend(pastes);
        display
    }

    pub fn carry(&self) -> ComposerCarry {
        let state = self.snapshot();
        let pastes = self.pastes.borrow();
        let used = pastes.iter().filter(|(id, _)| state.draft.contains(&format!("[Pasted text #{id}")));
        ComposerCarry {
            pastes: sorted(used.map(|(id, body)| (*id, body.clone())).collect()),
            draft: state.draft.clone(),
            files: some_of(state.files.clone()),
            snippets: some_of(state.snippets.iter().map(ComposerSnippet::attached).collect()),
        }
    }

    pub fn inject(&self, injection: ComposerInjection) {
        if injection.if_empty == Some(true) && !self.is_empty() {
            return;
        }
        let injected = match &injection.pastes {
            Some(pastes) => self.adopt_pastes(&injection.draft, pastes),
            None => injection.draft,
        };
        let prepend = injection.prepend == Some(true);
        let images: Vec<LocalImage> = injection.images.unwrap_or_default().into_iter().filter_map(local_image_from_wire).collect();
        let mut files = injection.files.unwrap_or_default();
        let snippets: Vec<ComposerSnippet> = injection.snippets.unwrap_or_default().into_iter().map(ComposerSnippet::new).collect();
        self.history_cursor.set(None);
        self.update(|next| {
            next.draft = if prepend && !next.draft.is_empty() { format!("{injected}\n{}", next.draft) } else { injected };
            if prepend {
                files.retain(|file| next.files.iter().all(|known| known.path != file.path));
            }
            merge(&mut next.images, images, prepend);
            merge(&mut next.files, files, prepend);
            merge(&mut next.snippets, snippets, prepend);
            next.focus_request += 1;
        });
    }
}

fn merge<T>(current: &mut Vec<T>, incoming: Vec<T>, prepend: bool) {
    if prepend {
        current.extend(incoming);
    } else if !incoming.is_empty() {
        *current = incoming;
    }
}

fn local_image_from_wire(image: WireImage) -> Option<LocalImage> {
    let data = bytes_from_base64(&image.data).ok()?;
    Some(LocalImage::new(image.id, image.media_type, data))
}

thread_local! {
    static STATES: RefCell<HashMap<String, Rc<ComposerState>>> = RefCell::default();
    static INJECTIONS: RefCell<Vec<Injections>> = RefCell::default();
}

struct Injections {
    core: Core,
    session_id: String,
    count: usize,
    held: Subscription,
}

pub fn composer_state(session_id: &str) -> Rc<ComposerState> {
    STATES.with_borrow_mut(|states| match states.get(session_id) {
        Some(state) => Rc::clone(state),
        None => Rc::clone(states.entry(session_id.to_owned()).or_default()),
    })
}

pub fn use_composer(session_id: &str) -> (Rc<ComposerState>, Rc<ComposerSnapshot>) {
    let state = composer_state(session_id);
    let (watched, read) = (Rc::clone(&state), Rc::clone(&state));
    let snapshot = use_keyed_store(session_id.to_owned(), move |changed| watched.subscribe(move || changed()), move || read.snapshot());
    (state, snapshot)
}

/// Text the server puts into this session's composer. Many views may ask; it arrives once.
pub fn retain_composer_injections(core: Core, session_id: &str) -> Subscription {
    let known = INJECTIONS.with_borrow_mut(|all| {
        let entry = all.iter_mut().find(|entry| entry.core == core && entry.session_id == session_id);
        entry.map(|entry| entry.count += 1).is_some()
    });
    if !known {
        let id = session_id.to_owned();
        let held = core.on_event(session_composer_topic(session_id), move |injection: ComposerInjection| composer_state(&id).inject(injection));
        INJECTIONS.with_borrow_mut(|all| all.push(Injections { core, session_id: session_id.to_owned(), count: 1, held }));
    }
    let id = session_id.to_owned();
    Subscription::new(move || {
        let released = INJECTIONS.with_borrow_mut(|all| {
            let at = all.iter().position(|entry| entry.core == core && entry.session_id == id)?;
            all[at].count -= 1;
            (all[at].count == 0).then(|| all.swap_remove(at).held)
        });
        drop(released);
    })
}
