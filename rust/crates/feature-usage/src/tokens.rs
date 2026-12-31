use std::cmp::Ordering;

use agent_drivers::temp_cwd;
use indexmap::IndexMap;
use jskit::intl::{DateOptions, Style};
use jskit::time::{from_local, here};
use jskit::{Num, re};
use shared_base::{compare_code_units, date_formatter, last_path_component, local_day_stamp, month_day, t};
use shared_protocol::{UsageBreakdownValue, UsageDayValue, UsageRange, UsageSeriesValue, UsageTokenCount, UsageTokensValue};

use crate::ledger::AgentBucket;

pub const SERIES_SLOTS: usize = 4;
const PROJECT_ROWS: usize = 8;
const OTHER_ID: &str = "(other)";
const TEMP_ID: &str = "(temp)";

pub struct TokenSummaryInput<'a> {
    pub buckets: &'a [AgentBucket],
    pub range: UsageRange,
    pub now: i64,
    pub home: &'a str,
    pub agent_label: &'a dyn Fn(&str) -> String,
}

fn add(count: &mut UsageTokenCount, more: &UsageTokenCount) {
    count.input += more.input;
    count.cache_read += more.cache_read;
    count.cache_write += more.cache_write;
    count.output += more.output;
    count.total += more.total;
    count.responses += more.responses;
}

fn counted(AgentBucket { bucket, .. }: &AgentBucket) -> UsageTokenCount {
    UsageTokenCount {
        input: bucket.input,
        cache_read: bucket.cache_read,
        cache_write: bucket.cache_write,
        output: bucket.output,
        total: bucket.total(),
        responses: bucket.responses,
    }
}

fn model_id(bucket: &AgentBucket) -> String {
    format!("{}:{}", bucket.agent, bucket.bucket.model)
}

fn by_total(left: (&str, i64), right: (&str, i64)) -> Ordering {
    right.1.cmp(&left.1).then_with(|| compare_code_units(left.0, right.0))
}

pub fn range_days(range: UsageRange, now: i64) -> Vec<i64> {
    let today = here(now);
    let (year, month, day) = (i64::from(today.year()), i64::from(today.month()), i64::from(today.day()));
    let count = match range {
        UsageRange::Days7 => 7,
        UsageRange::Days30 => 30,
        UsageRange::Month => day,
    };
    (0..count).filter_map(|index| from_local(year, month, day - (count - 1 - index), 0, 0, 0)).collect()
}

pub fn series_slots(buckets: &[AgentBucket]) -> IndexMap<String, i64> {
    let mut totals: IndexMap<String, i64> = IndexMap::new();
    for bucket in buckets {
        *totals.entry(model_id(bucket)).or_default() += bucket.bucket.total();
    }
    totals.sort_by(|left, left_total, right, right_total| by_total((left, *left_total), (right, *right_total)));
    totals.into_keys().take(SERIES_SLOTS).zip(1..).collect()
}

struct Place {
    id: String,
    label: String,
    detail: String,
}

fn project_of(path: &str, home: &str) -> Place {
    if path.is_empty() {
        return Place { id: String::new(), label: t!("No folder info"), detail: t!("The record doesn't say which folder") };
    }
    if temp_cwd().is_match(path).unwrap_or(false) {
        return Place { id: TEMP_ID.to_owned(), label: t!("Temporary folder"), detail: t!("Evals and temporary runs") };
    }
    let worktree = re!(r"^([^\n\r\x{2028}\x{2029}]+)/\.claude/worktrees/[^/]+(?:/[^\n\r\x{2028}\x{2029}]*)?\z").captures(path).ok().flatten();
    let root = worktree.as_ref().and_then(|found| found.get(1)).map_or(path, |root| root.as_str());
    let detail = match root.strip_prefix(home) {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
        _ => root.to_owned(),
    };
    Place { id: root.to_owned(), label: last_path_component(root).to_owned(), detail }
}

struct Group {
    count: UsageTokenCount,
    label: String,
    detail: String,
}

type Groups = IndexMap<String, Group>;

fn ranked(groups: Groups) -> Vec<(String, Group)> {
    let mut rows: Vec<(String, Group)> = groups.into_iter().collect();
    rows.sort_by(|left, right| by_total((&left.0, left.1.count.total), (&right.0, right.1.count.total)));
    rows
}

fn breakdown(id: String, group: Group, slot: Option<i64>, total: i64) -> UsageBreakdownValue {
    let Group { count, label, detail } = group;
    let share = if total == 0 { 0.0 } else { count.total as f64 / total as f64 };
    UsageBreakdownValue {
        input: count.input,
        cache_read: count.cache_read,
        cache_write: count.cache_write,
        output: count.output,
        total: count.total,
        responses: count.responses,
        id,
        label,
        detail: Some(detail),
        slot,
        share: Num::from(share),
    }
}

pub fn token_summary(input: &TokenSummaryInput) -> UsageTokensValue {
    let days = range_days(input.range, input.now);
    let stamps: Vec<String> = days.iter().map(|day| local_day_stamp(*day)).collect();
    let in_range: Vec<&AgentBucket> = input.buckets.iter().filter(|bucket| stamps.contains(&bucket.bucket.day)).collect();
    let slots = series_slots(input.buckets);

    let mut total = UsageTokenCount::default();
    let (mut models, mut projects) = (Groups::new(), Groups::new());
    for bucket in &in_range {
        let count = counted(bucket);
        add(&mut total, &count);
        let model = models.entry(model_id(bucket)).or_insert_with(|| Group {
            count: UsageTokenCount::default(),
            label: bucket.bucket.model.clone(),
            detail: (input.agent_label)(&bucket.agent),
        });
        add(&mut model.count, &count);
        let Place { id, label, detail } = project_of(&bucket.bucket.project, input.home);
        let project = projects.entry(id).or_insert_with(|| Group { count: UsageTokenCount::default(), label, detail });
        add(&mut project.count, &count);
    }

    let slotted = models.iter().filter_map(|(id, model)| Some(UsageSeriesValue { id: id.clone(), label: model.label.clone(), slot: *slots.get(id)? }));
    let mut series: Vec<UsageSeriesValue> = slotted.collect();
    series.sort_by_key(|entry| entry.slot);
    if models.keys().any(|id| !slots.contains_key(id)) {
        series.push(UsageSeriesValue { id: OTHER_ID.to_owned(), label: t!("Other"), slot: 0 });
    }
    let mut per_day: IndexMap<&str, Vec<i64>> = stamps.iter().map(|stamp| (stamp.as_str(), vec![0; series.len()])).collect();
    for bucket in &in_range {
        let id = model_id(bucket);
        let id = if slots.contains_key(&id) { id.as_str() } else { OTHER_ID };
        let column = series.iter().position(|entry| entry.id == id);
        if let (Some(column), Some(values)) = (column, per_day.get_mut(bucket.bucket.day.as_str())) {
            values[column] += bucket.bucket.total();
        }
    }
    let weekday = DateOptions { weekday: Some(Style::Short), ..DateOptions::default() };
    let day_value = |(day, stamp): (&i64, &String)| {
        let values = per_day[stamp.as_str()].clone();
        let label = format!("{} ({})", month_day(*day), date_formatter(&weekday, *day));
        UsageDayValue { date: stamp.clone(), label, total: values.iter().sum(), values }
    };
    let day_values = days.iter().zip(&stamps).map(day_value).collect();

    let model_rows = ranked(models).into_iter().map(|(id, model)| {
        let slot = slots.get(&id).copied().unwrap_or(0);
        breakdown(id, model, Some(slot), total.total)
    });
    let model_rows = model_rows.collect();

    let mut shown = ranked(projects);
    let folded = if shown.len() > PROJECT_ROWS + 1 { shown.split_off(PROJECT_ROWS) } else { Vec::new() };
    let mut project_rows: Vec<UsageBreakdownValue> = shown.into_iter().map(|(id, project)| breakdown(id, project, None, total.total)).collect();
    if !folded.is_empty() {
        let mut count = UsageTokenCount::default();
        for (_, project) in &folded {
            add(&mut count, &project.count);
        }
        let label = t!("Other ({foldedCount, plural, one {# folder} other {# folders}})", foldedCount = folded.len());
        let rest = breakdown(OTHER_ID.to_owned(), Group { count, label, detail: String::new() }, None, total.total);
        project_rows.push(UsageBreakdownValue { detail: None, ..rest });
    }

    let (first, last) = (days.first().map_or_else(String::new, |day| month_day(*day)), days.last().map_or_else(String::new, |day| month_day(*day)));
    let range_label = if days.len() == 1 { first } else { t!("{days} – {daysCount}", days = first, daysCount = last) };
    UsageTokensValue { range: input.range, range_label, total, series, days: day_values, models: model_rows, projects: project_rows }
}
