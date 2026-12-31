use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use indexmap::{IndexMap, IndexSet};
use jskit::{json, num, text};
use serde::{Deserialize, Serialize};
use shared_base::{format_fixed, last_path_component, nfc, t};

use crate::ToolKind;
use crate::command_card::card_text;
use crate::conversation_model::{ConversationContent, ConversationItem, Notice, NoticeKind, ToolCall, ToolCallState};
use crate::tool_catalog::ToolCatalog;
use crate::turn_box::UPDATE_PLAN_FULL_NAME;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TranscriptRow {
    Item {
        item: Rc<ConversationItem>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
    },
    ToolGroup {
        group: ToolGroup,
    },
    EditSummary {
        summary: EditSummary,
    },
}

pub fn row_id(row: &TranscriptRow) -> String {
    match row {
        TranscriptRow::Item { item, .. } => item.id.clone(),
        TranscriptRow::ToolGroup { group } => format!("group:{}", group.id),
        TranscriptRow::EditSummary { summary } => format!("edits:{}", summary.id),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolGroup {
    pub id: String,
    pub items: Vec<Rc<ConversationItem>>,
    pub summary: String,
    pub is_running: bool,
    pub has_failure: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<jskit::Num>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EditSummaryFile {
    pub path: String,
    pub added: i64,
    pub removed: i64,
    pub calls: Vec<Rc<ToolCall>>,
}

pub fn file_name(file: &EditSummaryFile) -> String {
    last_path_component(&file.path).to_owned()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EditSummary {
    pub id: String,
    pub files: Vec<EditSummaryFile>,
}

pub fn edit_summary_added(summary: &EditSummary) -> i64 {
    summary.files.iter().map(|file| file.added).sum()
}

pub fn edit_summary_removed(summary: &EditSummary) -> i64 {
    summary.files.iter().map(|file| file.removed).sum()
}

const MINIMUM_GROUP_SIZE: usize = 2;

pub fn subagent_group_id(tool_use_id: &str) -> String {
    format!("sub:{tool_use_id}")
}

fn is_tool(item: &Rc<ConversationItem>) -> bool {
    item.call().is_some()
}

fn make_subagent_group(parent_id: &str, children: &[Rc<ConversationItem>]) -> ToolGroup {
    let group = make_group(subagent_group_id(parent_id), children);
    let streaming = children.iter().any(|item| {
        matches!(item.content, ConversationContent::Assistant { is_streaming: true, .. } | ConversationContent::Thinking { is_streaming: true, .. })
    });
    let summary = if children.iter().any(is_tool) { t!("Subagent · {summary}", summary = group.summary) } else { t!("Subagent's reply") };
    ToolGroup { summary, is_running: group.is_running || streaming, ..group }
}

struct Layout<'a> {
    rows: Vec<TranscriptRow>,
    children: HashMap<&'a str, Vec<Rc<ConversationItem>>>,
    expanded: &'a IndexSet<String>,
    run: Vec<&'a Rc<ConversationItem>>,
    turn_start: Option<&'a str>,
    turn_edits: Vec<&'a Rc<ToolCall>>,
}

impl<'a> Layout<'a> {
    fn push(&mut self, item: &Rc<ConversationItem>) {
        self.rows.push(TranscriptRow::Item { item: Rc::clone(item), group: None });
    }

    fn push_group(&mut self, group: ToolGroup) {
        let inner = if self.expanded.contains(&group.id) { group.items.clone() } else { Vec::new() };
        let id = group.id.clone();
        self.rows.push(TranscriptRow::ToolGroup { group });
        self.rows.extend(inner.into_iter().map(|item| TranscriptRow::Item { item, group: Some(id.clone()) }));
    }

    fn push_item(&mut self, item: &Rc<ConversationItem>) {
        self.push(item);
        if let Some(group) = self.children.get(item.id.as_str()).map(|inner| make_subagent_group(&item.id, inner)) {
            self.push_group(group);
        }
    }

    fn flush_run(&mut self) {
        let run = std::mem::take(&mut self.run);
        if run.iter().filter(|item| is_tool(item)).count() < MINIMUM_GROUP_SIZE {
            for item in run {
                self.push_item(item);
            }
            return;
        }
        let items: Vec<_> = run.into_iter().cloned().collect();
        self.push_group(make_group(items[0].id.clone(), &items));
    }

    fn flush_turn(&mut self, shown: bool) {
        let edits = std::mem::take(&mut self.turn_edits);
        if let Some(summary) = self.turn_start.filter(|_| shown).and_then(|start| make_edit_summary(start, &edits)) {
            self.rows.push(TranscriptRow::EditSummary { summary });
        }
    }

    fn end_turn(&mut self, item: &'a Rc<ConversationItem>, next: Option<&'a str>) {
        self.flush_run();
        self.flush_turn(true);
        self.turn_start = next;
        self.push(item);
    }
}

fn is_groupable(item: &ConversationItem) -> bool {
    match &item.content {
        ConversationContent::Thinking { .. } => true,
        ConversationContent::Tool { call } => {
            call.state != ToolCallState::AwaitingDecision && call.kind != Some(ToolKind::SwitchMode) && !ToolCatalog::is_answer_body(call)
        }
        _ => false,
    }
}

fn is_edit(call: &ToolCall) -> bool {
    call.state == ToolCallState::Succeeded && ToolCatalog::edited_path(call).is_some()
}

fn make_group(id: String, items: &[Rc<ConversationItem>]) -> ToolGroup {
    let mut reads = HashSet::new();
    let mut edits = HashSet::new();
    let (mut searches, mut commands, mut web, mut tasks, mut other) = (0, 0, 0, 0, 0);
    let mut running = None;
    let mut has_failure = false;
    for call in items.iter().filter_map(|item| item.call()) {
        match call.state {
            ToolCallState::Running | ToolCallState::Composing => running = Some(call),
            ToolCallState::Failed => has_failure = true,
            _ => {}
        }
        let path = || ToolCatalog::call_path(call).unwrap_or_else(|| call.tool_use_id.clone());
        match call.kind {
            Some(ToolKind::Read) => {
                reads.insert(path());
            }
            Some(ToolKind::Edit | ToolKind::Delete | ToolKind::Move) => {
                edits.insert(path());
            }
            Some(ToolKind::Search) => searches += 1,
            Some(ToolKind::Execute) => commands += 1,
            Some(ToolKind::Fetch) => web += 1,
            _ if call.name == UPDATE_PLAN_FULL_NAME => tasks += 1,
            _ => other += 1,
        }
    }
    let mut parts = Vec::new();
    if !reads.is_empty() {
        parts.push(t!("Read {readsCount, plural, one {# file} other {# files}}", readsCount = reads.len()));
    }
    if searches > 0 {
        parts.push(t!("{searches, plural, one {# search} other {# searches}}", searches = searches));
    }
    if !edits.is_empty() {
        parts.push(t!("Edited {editsCount, plural, one {# file} other {# files}}", editsCount = edits.len()));
    }
    if commands > 0 {
        parts.push(t!("Ran {commands, plural, one {# command} other {# commands}}", commands = commands));
    }
    if web > 0 {
        parts.push(t!("{web, plural, one {# web request} other {# web requests}}", web = web));
    }
    if tasks > 0 {
        parts.push(t!("{tasks, plural, one {# task update} other {# task updates}}", tasks = tasks));
    }
    if other > 0 {
        parts.push(t!("{other, plural, one {# tool use} other {# tool uses}}", other = other));
    }
    if parts.is_empty() {
        let count = items.iter().filter(|item| is_tool(item)).count();
        parts.push(t!("{count, plural, one {# tool use} other {# tool uses}}", count = count));
    }
    let start = items.iter().filter_map(|item| item.started_at).min();
    let end = items.iter().filter_map(|item| item.finished_at).max();
    let duration = start.zip(end).filter(|_| running.is_none()).map(|(start, end)| jskit::Num(((end - start) as f64 / 1000.0).max(0.0)));
    let activity = running.map(|call| {
        let shown = ToolCatalog::display(call);
        shown.target.map_or_else(|| shown.verb.clone(), |target| format!("{} {target}", shown.verb))
    });
    ToolGroup { id, items: items.to_vec(), summary: parts.join(" · "), is_running: running.is_some(), has_failure, duration, activity }
}

fn make_edit_summary(id: &str, calls: &[&Rc<ToolCall>]) -> Option<EditSummary> {
    let mut by_path: IndexMap<String, EditSummaryFile> = IndexMap::new();
    for call in calls {
        let Some(path) = ToolCatalog::edited_path(call) else { continue };
        let stats = ToolCatalog::diff_stats(call).unwrap_or_default();
        let file = by_path.entry(path.clone()).or_insert_with(|| EditSummaryFile { path, added: 0, removed: 0, calls: Vec::new() });
        file.added += stats.added;
        file.removed += stats.removed;
        file.calls.push(Rc::clone(call));
    }
    (!by_path.is_empty()).then(|| EditSummary { id: id.to_owned(), files: by_path.into_values().collect() })
}

fn folded(text: &str) -> String {
    nfc(text).to_lowercase()
}

fn item_text(item: &ConversationItem) -> String {
    match &item.content {
        ConversationContent::User { text } | ConversationContent::Assistant { text, .. } | ConversationContent::Thinking { text, .. } => text.clone(),
        ConversationContent::Tool { call } => {
            let display = ToolCatalog::display(call);
            format!("{} {} {}", display.verb, display.target.unwrap_or_default(), json::stringify(&call.input))
        }
        ConversationContent::Notice { notice } => notice.text.clone(),
        ConversationContent::Card { card } => card_text(card),
    }
}

fn row_text(row: &TranscriptRow) -> String {
    match row {
        TranscriptRow::Item { item, .. } => item_text(item),
        TranscriptRow::ToolGroup { group } => {
            let items: Vec<String> = group.items.iter().map(|item| item_text(item)).collect();
            format!("{} {}", group.summary, items.join(" "))
        }
        TranscriptRow::EditSummary { summary } => summary.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>().join(" "),
    }
}

pub struct TranscriptLayout;

impl TranscriptLayout {
    pub fn rows(all: &[Rc<ConversationItem>], expanded_groups: &IndexSet<String>, turn_in_progress: bool) -> Vec<TranscriptRow> {
        let ids: HashSet<&str> = all.iter().map(|item| item.id.as_str()).collect();
        let mut children: HashMap<&str, Vec<Rc<ConversationItem>>> = HashMap::new();
        let mut items = Vec::with_capacity(all.len());
        for item in all {
            match item.parent_tool_use_id.as_deref().filter(|parent| ids.contains(parent)) {
                Some(parent) => children.entry(parent).or_default().push(Rc::clone(item)),
                None => items.push(item),
            }
        }
        let mut layout =
            Layout { rows: Vec::with_capacity(items.len()), children, expanded: expanded_groups, run: Vec::new(), turn_start: None, turn_edits: Vec::new() };
        for item in items {
            match &item.content {
                ConversationContent::User { .. } => {
                    layout.end_turn(item, Some(&item.id));
                    continue;
                }
                ConversationContent::Notice { notice: Notice { kind: NoticeKind::TurnStats, .. } } => {
                    layout.end_turn(item, None);
                    continue;
                }
                _ => {}
            }
            layout.turn_start.get_or_insert(&item.id);
            if let Some(call) = item.call().filter(|call| is_edit(call)) {
                layout.turn_edits.push(call);
            }
            if is_groupable(item) && !layout.children.contains_key(item.id.as_str()) {
                layout.run.push(item);
            } else {
                layout.flush_run();
                layout.push_item(item);
            }
        }
        layout.flush_run();
        layout.flush_turn(!turn_in_progress);
        layout.rows
    }

    pub fn find_rows(rows: &[TranscriptRow], query: &str, human_only: bool) -> Vec<usize> {
        let needle = folded(text::trim(query));
        if needle.is_empty() && !human_only {
            return Vec::new();
        }
        let hit = |row: &TranscriptRow| {
            let shown = !human_only || matches!(row, TranscriptRow::Item { item, .. } if item.is_user());
            shown && (needle.is_empty() || folded(&row_text(row)).contains(&needle))
        };
        rows.iter().enumerate().filter(|(_, row)| hit(row)).map(|(index, _)| index).collect()
    }
}

pub struct DurationFormat;

impl DurationFormat {
    pub fn short(seconds: f64) -> String {
        if seconds < 10.0 {
            return t!("{seconds}s", seconds = format_fixed(seconds, 1));
        }
        let total = num::round(seconds) as i64;
        if total < 60 { t!("{total}s", total = total) } else { t!("{total}m {total2}s", total = total / 60, total2 = total % 60) }
    }
}
