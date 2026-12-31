use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use indexmap::IndexMap;
use jskit::intl::{Collator, DateOptions, Style};
use jskit::time;
use server_data::sys::basename;
use server_engine::ClaudeSessionSoguem;
use shared_base::{date_formatter, t};
use shared_protocol::{SessionListGroup, SessionListRow, SessionListState, SessionRowTarget};
use shared_session::{SessionGrouping, SessionListView, SessionRowAction, SessionRowIndicator, SessionSort, SessionStatusFilter, is_default_session_list_view};

jskit::string_enum! {
    pub enum SessionListStateKind { NeedsInput = "needsInput", Review = "review", Working = "working", Done = "done" }
}

fn state_title(state: SessionListStateKind) -> String {
    match state {
        SessionListStateKind::NeedsInput => t!("Needs input"),
        SessionListStateKind::Review => t!("Ready for review"),
        SessionListStateKind::Working => t!("Working"),
        SessionListStateKind::Done => t!("Done"),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ListEntry {
    pub key: String,
    pub target: SessionRowTarget,
    pub session_id: Option<String>,
    pub title: String,
    pub folder: Option<String>,
    pub branch: Option<String>,
    pub worktree: bool,
    pub state: SessionListStateKind,
    pub indicator: SessionRowIndicator,
    pub status_label: String,
    pub badge: i64,
    pub live_id: Option<String>,
    pub archived: bool,
    pub pinned_at: Option<f64>,
    pub created_at: f64,
    pub active_at: f64,
    pub actions: Vec<SessionRowAction>,
    pub directory: Option<String>,
    pub parent_key: Option<String>,
    pub agent_label: Option<String>,
}

pub struct SessionListInput<'a> {
    pub entries: &'a [ListEntry],
    pub view: SessionListView,
    pub home: &'a str,
    pub now: i64,
}

const DAY_MS: f64 = 86_400_000.0;
static NAME_ORDER: LazyLock<Collator> = LazyLock::new(|| Collator::new(Some("ko"), true));

fn by_time(left: f64, right: f64) -> Ordering {
    left.total_cmp(&right)
}

fn by_title(left: &ListEntry, right: &ListEntry) -> Ordering {
    NAME_ORDER.compare(&left.title, &right.title)
}

fn start_of_day(epoch_ms: i64) -> i64 {
    let day = time::here(epoch_ms);
    time::from_local(day.year().into(), day.month().into(), day.day().into(), 0, 0, 0).unwrap_or(epoch_ms)
}

struct Bucket<'a> {
    key: String,
    title: String,
    order: usize,
    directory: Option<String>,
    entries: Vec<&'a ListEntry>,
}

fn bucket<'a>(key: impl Into<String>, title: String, order: usize) -> Bucket<'a> {
    Bucket { key: key.into(), title, order, directory: None, entries: Vec::new() }
}

fn date_bucket<'a>(active_at: f64, now: i64) -> Bucket<'a> {
    let active_at = active_at as i64;
    let days = ((start_of_day(now) - start_of_day(active_at)) as f64 / DAY_MS).round();
    if days <= 0.0 {
        bucket("date:today", t!("Today"), 0)
    } else if days == 1.0 {
        bucket("date:yesterday", t!("Yesterday"), 1)
    } else if days < 7.0 {
        let weekday = date_formatter(&DateOptions { weekday: Some(Style::Long), ..DateOptions::default() }, active_at);
        bucket(format!("date:{days}"), weekday, days as usize)
    } else {
        bucket("date:older", t!("Earlier"), 7)
    }
}

fn folder_titles<'a>(entries: &[&'a ListEntry], home: &str) -> HashMap<&'a str, String> {
    let unique: HashSet<&str> = entries.iter().filter_map(|entry| entry.folder.as_deref()).collect();
    let mut count: HashMap<String, usize> = HashMap::new();
    for folder in &unique {
        *count.entry(basename(folder)).or_default() += 1;
    }
    let title = |folder: &str| {
        let name = basename(folder);
        if folder == home {
            t!("Home")
        } else if count.get(&name).is_some_and(|same| *same > 1) {
            ClaudeSessionSoguem::directory_label(folder, home)
        } else {
            name
        }
    };
    unique.into_iter().map(|folder| (folder, title(folder))).collect()
}

fn compare_entries(sort: SessionSort, left: &ListEntry, right: &ListEntry) -> Ordering {
    match sort {
        SessionSort::Activity => by_time(right.active_at, left.active_at).then_with(|| by_title(left, right)),
        SessionSort::Created => by_time(right.created_at, left.created_at).then_with(|| by_title(left, right)),
        SessionSort::Name => by_title(left, right).then_with(|| by_time(right.active_at, left.active_at)),
    }
}

fn passes(entry: &ListEntry, status: SessionStatusFilter) -> bool {
    match status {
        SessionStatusFilter::Active => !entry.archived,
        SessionStatusFilter::Archived => entry.archived,
        SessionStatusFilter::All => true,
    }
}

struct Listing<'a> {
    titles: HashMap<&'a str, String>,
    by_key: HashMap<&'a str, &'a ListEntry>,
    children: HashMap<&'a str, Vec<&'a ListEntry>>,
}

impl<'a> Listing<'a> {
    fn new(visible: &[&'a ListEntry], home: &str) -> Self {
        let by_key = visible.iter().map(|entry| (entry.key.as_str(), *entry)).collect();
        let mut listing = Listing { titles: folder_titles(visible, home), by_key, children: HashMap::new() };
        for entry in visible {
            if let Some(parent) = listing.nested_under(entry) {
                listing.children.entry(parent).or_default().push(entry);
            }
        }
        for siblings in listing.children.values_mut() {
            siblings.sort_by(|left, right| by_time(left.created_at, right.created_at).then_with(|| by_title(left, right)));
        }
        listing
    }

    fn nested_under(&self, entry: &'a ListEntry) -> Option<&'a str> {
        let parent = self.by_key.get(entry.parent_key.as_deref().filter(|_| entry.pinned_at.is_none())?)?;
        (parent.key != entry.key && parent.parent_key.is_none()).then_some(parent.key.as_str())
    }

    fn children_of(&self, entry: &ListEntry) -> &[&'a ListEntry] {
        self.children.get(entry.key.as_str()).map_or(&[], Vec::as_slice)
    }

    fn row(&self, entry: &ListEntry, with_folder: bool, parent_key: Option<&str>) -> SessionListRow {
        let agent = entry.agent_label.as_deref().filter(|_| parent_key.is_some());
        let place = entry.branch.as_deref().or(entry.worktree.then_some("worktree"));
        let folder = entry.folder.as_deref().filter(|_| with_folder).and_then(|folder| self.titles.get(folder)).map(String::as_str);
        let meta = [agent, place, folder].into_iter().flatten().collect::<Vec<_>>().join(" · ");
        SessionListRow {
            key: entry.key.clone(),
            target: entry.target.clone(),
            title: entry.title.clone(),
            session_id: entry.session_id.clone(),
            meta: (!meta.is_empty()).then_some(meta),
            branch: entry.branch.clone(),
            worktree: entry.worktree.then_some(true),
            indicator: entry.indicator,
            status_label: entry.status_label.clone(),
            badge: entry.badge,
            live_id: entry.live_id.clone(),
            archived: entry.archived.then_some(true),
            actions: entry.actions.clone(),
            directory: entry.directory.clone(),
            parent_key: parent_key.map(str::to_owned),
        }
    }

    fn rows(&self, entry: &ListEntry, with_folder: bool) -> Vec<SessionListRow> {
        let children = self.children_of(entry).iter().map(|child| self.row(child, with_folder, Some(&entry.key)));
        [self.row(entry, with_folder, None)].into_iter().chain(children).collect()
    }

    fn bucket_of(&self, entry: &ListEntry, index: usize, grouping: SessionGrouping, now: i64) -> Bucket<'a> {
        match grouping {
            SessionGrouping::Folder => match entry.folder.as_deref() {
                None => bucket("folder:", t!("No folder"), usize::MAX),
                Some(folder) => {
                    let title = self.titles.get(folder).cloned().unwrap_or_default();
                    Bucket { directory: Some(folder.to_owned()), ..bucket(format!("folder:{folder}"), title, index) }
                }
            },
            SessionGrouping::Date => date_bucket(entry.active_at, now),
            SessionGrouping::State => bucket(format!("state:{}", entry.state), state_title(entry.state), entry.state as usize),
            SessionGrouping::None => bucket("all", String::new(), 0),
        }
    }

    fn group(&self, bucket: Bucket<'a>, with_folder: bool) -> SessionListGroup {
        let archivable = bucket
            .entries
            .iter()
            .flat_map(|entry| [*entry].into_iter().chain(self.children_of(entry).iter().copied()))
            .filter(|entry| entry.actions.contains(&SessionRowAction::Archive))
            .count();
        SessionListGroup {
            key: bucket.key,
            title: bucket.title,
            directory: bucket.directory,
            rows: bucket.entries.iter().flat_map(|entry| self.rows(entry, with_folder)).collect(),
            archivable: archivable as i64,
        }
    }
}

pub fn build_session_list(input: SessionListInput) -> SessionListState {
    let SessionListInput { entries, view, home, now } = input;
    let visible: Vec<&ListEntry> = entries.iter().filter(|entry| passes(entry, view.status)).collect();
    let listing = Listing::new(&visible, home);

    let mut pinned: Vec<(f64, &ListEntry)> = visible.iter().filter_map(|entry| Some((entry.pinned_at?, *entry))).collect();
    pinned.sort_by(|left, right| by_time(left.0, right.0));
    let mut recent: Vec<&ListEntry> = visible.iter().copied().filter(|entry| entry.pinned_at.is_none() && listing.nested_under(entry).is_none()).collect();
    recent.sort_by(|left, right| compare_entries(view.sort_by, left, right));

    let mut buckets: IndexMap<String, Bucket> = IndexMap::new();
    for (index, entry) in recent.into_iter().enumerate() {
        let bucket = listing.bucket_of(entry, index, view.group_by, now);
        buckets.entry(bucket.key.clone()).or_insert(bucket).entries.push(entry);
    }
    let by_name = view.group_by == SessionGrouping::Folder && view.sort_by == SessionSort::Name;
    let mut buckets: Vec<Bucket> = buckets.into_values().collect();
    buckets.sort_by(|left, right| match by_name && left.directory.is_some() && right.directory.is_some() {
        true => NAME_ORDER.compare(&left.title, &right.title),
        false => left.order.cmp(&right.order),
    });

    SessionListState {
        view,
        filtered: !is_default_session_list_view(&view),
        pinned: pinned.iter().flat_map(|(_, entry)| listing.rows(entry, true)).collect(),
        groups: buckets.into_iter().map(|bucket| listing.group(bucket, view.group_by != SessionGrouping::Folder)).collect(),
        elsewhere: None,
    }
}
