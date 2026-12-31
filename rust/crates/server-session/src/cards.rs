use std::ops::Deref;
use std::rc::Rc;

use agent_drivers::AgentInspectTopic;
use agent_drivers::protocol::i18n::{date_formatter, intl_locale};
use indexmap::{IndexMap, IndexSet};
use jskit::intl::{self, DateOptions, Style};
use jskit::{Num, Result, num, time};
use shared_base::{last_path_component, t, tc};
use shared_session::{
    CardAction, CardHeatmap, CardHeatmapDay, CardMeter, CardRow, CardSection, CommandCard, LiveSessionStatus, LocalTokenUsage, PlanUsage, SessionCardName,
    agent_label, background_state_label, card_text, context_window_label, cost_label, loading_card, mcp_status_label, meter_fraction, model_label,
    permission_mode_label, rate_limit_warning, subscription_label, tokens_label, usage_fraction,
};

use crate::panels::PanelContext;
use crate::prompt_history::PromptActivity;

pub type ReadPromptActivity = Rc<dyn Fn(i64) -> Vec<PromptActivity>>;

#[derive(Clone)]
pub struct CardContext {
    pub panel: PanelContext,
    pub prompt_activity: Option<ReadPromptActivity>,
    pub now: Option<Rc<dyn Fn() -> i64>>,
}

impl CardContext {
    pub fn new(panel: PanelContext) -> Self {
        Self { panel, prompt_activity: None, now: None }
    }

    fn local_tokens(&self) -> Result<Option<LocalTokenUsage>> {
        let read = self.panel.local_usage.as_ref().and_then(|read| read()).transpose()?;
        Ok(read.filter(|local| local.total_tokens > 0))
    }
}

impl Deref for CardContext {
    type Target = PanelContext;

    fn deref(&self) -> &PanelContext {
        &self.panel
    }
}

pub fn card_title(name: SessionCardName) -> String {
    match name {
        SessionCardName::Usage => t!("Usage"),
        SessionCardName::Status => t!("Session info"),
        SessionCardName::Context => t!("Context window"),
        SessionCardName::Stats => t!("Stats"),
    }
}

pub fn pending_card(name: SessionCardName, command: &str) -> CommandCard {
    loading_card(command, card_title(name))
}

pub async fn session_card(context: &CardContext, name: SessionCardName, command: &str) -> Result<CommandCard> {
    match name {
        SessionCardName::Usage => usage_card(context, command).await,
        SessionCardName::Status => status_card(context, command).await,
        SessionCardName::Context => Ok(context_card(context, command)),
        SessionCardName::Stats => stats_card(context, command),
    }
}

fn shown(path: &str, home: &str) -> String {
    if path == home {
        return "~".to_owned();
    }
    match path.strip_prefix(home).and_then(|rest| rest.strip_prefix('/')) {
        Some(rest) => format!("~/{rest}"),
        None => path.to_owned(),
    }
}

fn percent_label(fraction: f64) -> String {
    format!("{}%", num::to_string(num::round(fraction * 100.0)))
}

fn row(label: String, value: impl Into<String>) -> CardRow {
    CardRow { label, value: value.into(), copy: None }
}

fn filled_row(label: String, value: Option<String>) -> Option<CardRow> {
    value.filter(|value| !value.is_empty()).map(|value| row(label, value))
}

fn copyable(row: CardRow) -> CardRow {
    CardRow { copy: Some(true), ..row }
}

fn section(heading: String, rows: Vec<CardRow>) -> CardSection {
    CardSection { heading: Some(heading), rows: Some(rows), ..CardSection::default() }
}

fn with_report(card: CommandCard, label: String, more: Vec<CardAction>) -> CommandCard {
    let filled = card
        .sections
        .iter()
        .any(|section| section.meters.as_ref().is_some_and(|meters| !meters.is_empty()) || section.rows.as_ref().is_some_and(|rows| !rows.is_empty()));
    if !filled {
        return card;
    }
    let mut actions = vec![CardAction::Copy { label, text: card_text(&card) }];
    actions.extend(more);
    CommandCard { actions: Some(actions), ..card }
}

fn compact_action() -> CardAction {
    CardAction::Command { label: t!("Compact this session"), command: "/compact".to_owned() }
}

fn context_label(status: &LiveSessionStatus) -> Option<String> {
    let usage = status.context_usage.as_ref()?;
    Some(format!("{} / {} · {}", tokens_label(usage.total_tokens as f64), context_window_label(status), percent_label(usage_fraction(usage))))
}

pub fn plan_meters(plan: &PlanUsage) -> Vec<CardMeter> {
    plan.limits
        .iter()
        .map(|limit| CardMeter {
            label: limit.label.clone(),
            fraction: Num(meter_fraction(limit.utilization.0)),
            value: t!("{utilization}% used", utilization = num::round(limit.utilization.0)),
            detail: limit.resets_at.as_ref().map(|resets| t!("Resets {resetsAt}", resetsAt = resets)),
        })
        .collect()
}

pub async fn plan_section(context: &PanelContext) -> Option<CardSection> {
    let read = context.plan_usage.as_ref()?;
    match read().await {
        Ok(None) => None,
        Ok(Some(plan)) => {
            let heading = match subscription_label(plan.subscription.as_deref()) {
                None => t!("Plan limits"),
                Some(subscription) => t!("Plan limits · {subscription}", subscription = subscription),
            };
            let meters = plan_meters(&plan);
            if meters.is_empty() && plan.note.is_none() {
                return None;
            }
            Some(CardSection { heading: Some(heading), meters: Some(meters), rows: None, note: plan.note })
        }
        Err(_) => Some(CardSection {
            heading: Some(t!("Plan limits")),
            note: Some(t!("Couldn't load plan limits. Open this again in a moment.")),
            ..CardSection::default()
        }),
    }
}

async fn usage_card(context: &CardContext, command: &str) -> Result<CommandCard> {
    let status = context.session.controller.status();
    let mut sections = Vec::new();
    match plan_section(context).await {
        Some(plan) => sections.push(plan),
        None => {
            if let Some(warning) = rate_limit_warning(&status, time::now_ms()) {
                sections.push(CardSection { heading: Some(t!("Plan limits")), note: Some(warning.text), ..CardSection::default() });
            }
        }
    }

    let mut session = Vec::new();
    session.extend(cost_label(&status).map(|cost| row(t!("Cost"), cost)));
    session.extend(context_label(&status).map(|used| row(t!("Context"), used)));
    if !session.is_empty() {
        sections.push(section(t!("This session"), session));
    }

    if let Some(local) = context.local_tokens()? {
        let mut rows = vec![
            row(tc!("cards", "Total tokens"), tokens_label(local.total_tokens as f64)),
            row(t!("Input"), tokens_label(local.input_tokens as f64)),
            row(t!("Cache reads"), tokens_label(local.cache_read_tokens as f64)),
            row(t!("Output"), tokens_label(local.output_tokens as f64)),
            row(t!("Responses"), t!("{turns}", turns = local.turns)),
        ];
        if !local.models.is_empty() {
            rows.push(row(t!("Models"), local.models.join(", ")));
        }
        sections.push(CardSection {
            note: Some(t!("Counted from the history kept on this Mac.")),
            ..section(format!("{} · {}", context.definition.label(), local.month_label), rows)
        });
    }
    let card = CommandCard {
        command: command.to_owned(),
        title: card_title(SessionCardName::Usage),
        sections,
        empty: Some(t!("No usage information to show.")),
        ..CommandCard::default()
    };
    let crowded = status.context_usage.as_ref().is_some_and(|usage| usage_fraction(usage) >= 0.5);
    let mut more = Vec::new();
    if crowded {
        more.push(compact_action());
    }
    more.push(CardAction::Command { label: t!("New session"), command: "/clear".to_owned() });
    Ok(with_report(card, t!("Copy report"), more))
}

async fn status_card(context: &CardContext, command: &str) -> Result<CommandCard> {
    let session = &context.session;
    let model = session.controller.snapshot();
    let status = &model.status;
    let servers = status.mcp_servers.as_ref().map(|servers| {
        let names = servers.iter().map(|server| format!("{}({})", server.name, mcp_status_label(&server.status))).collect::<Vec<_>>().join(", ");
        if names.is_empty() { t!("None") } else { names }
    });
    let background = model
        .background
        .iter()
        .filter(|task| task.backgrounded)
        .map(|task| format!("{}({})", task.title, background_state_label(task.state)))
        .collect::<Vec<_>>()
        .join(", ");
    let mut sections = vec![
        section(
            t!("Session"),
            [
                filled_row(t!("Agent"), Some(agent_label(session.agent()))),
                filled_row(t!("Model"), model_label(status)),
                filled_row(t!("Effort"), status.effort.clone()),
                filled_row(t!("Permission mode"), permission_mode_label(status)),
                filled_row(t!("Session ID"), session.session_id()).map(copyable),
            ]
            .into_iter()
            .flatten()
            .collect(),
        ),
        section(
            t!("Environment"),
            [
                filled_row(t!("Folder"), Some(shown(&session.cwd(), &context.home))).map(copyable),
                filled_row(t!("MCP servers"), servers),
                filled_row(t!("Background tasks"), Some(background)),
            ]
            .into_iter()
            .flatten()
            .collect(),
        ),
        section(
            t!("Usage"),
            [
                filled_row(t!("Context"), context_label(status)),
                filled_row(t!("Session cost"), cost_label(status)),
                filled_row(t!("Plan limits"), rate_limit_warning(status, time::now_ms()).map(|warning| warning.text)),
            ]
            .into_iter()
            .flatten()
            .collect(),
        ),
    ];
    for inspected in session.controller.inspect(AgentInspectTopic::Status).await? {
        let rows: Vec<CardRow> = inspected.rows.into_iter().filter_map(|line| filled_row(line.title, line.trailing.or(line.detail))).collect();
        sections.push(section(inspected.title, rows));
    }
    sections.retain(|section| section.rows.as_ref().is_some_and(|rows| !rows.is_empty()));
    let card = CommandCard { command: command.to_owned(), title: card_title(SessionCardName::Status), sections, ..CommandCard::default() };
    Ok(with_report(card, t!("Copy session info"), Vec::new()))
}

fn context_card(context: &CardContext, command: &str) -> CommandCard {
    let status = context.session.controller.status();
    let card = CommandCard { command: command.to_owned(), title: card_title(SessionCardName::Context), ..CommandCard::default() };
    let Some(summary) = context_label(&status) else {
        return CommandCard { empty: Some(t!("No context usage yet. Open this again after the first reply.")), ..card };
    };
    CommandCard { context: status.context_usage, summary: Some(summary), actions: Some(vec![compact_action()]), ..card }
}

const WEEKS: i64 = 26;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

fn day_key(at: i64) -> String {
    let at = time::here(at);
    format!("{}-{:02}-{:02}", at.year(), at.month(), at.day())
}

fn day_label(at: i64) -> String {
    date_formatter(&DateOptions { month: Some(Style::Short), day: Some(Style::Numeric), ..DateOptions::default() }, at)
}

fn local_midnight(at: i64, later_days: i64) -> i64 {
    let day = time::here(at);
    time::from_local(i64::from(day.year()), i64::from(day.month()), i64::from(day.day()) + later_days, 0, 0, 0).unwrap_or(at + later_days * DAY_MS)
}

fn counted(count: usize) -> String {
    tc!("count", "{count}", count = intl::number(&intl_locale(), count as f64))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActivityStats {
    pub heatmap: CardHeatmap,
    pub rows: Vec<CardRow>,
}

pub fn activity_stats(entries: &[PromptActivity], now: i64) -> ActivityStats {
    let today = local_midnight(now, 0);
    let weekday = i64::from(time::here(today).weekday().to_sunday_zero_offset());
    let start = today - (weekday + (WEEKS - 1) * 7) * DAY_MS;
    let mut counts: IndexMap<String, i64> = IndexMap::new();
    let mut projects: IndexSet<&str> = IndexSet::new();
    let mut sessions: IndexSet<&str> = IndexSet::new();
    let mut total = 0;
    for entry in entries.iter().filter(|entry| entry.timestamp >= start && entry.timestamp <= now) {
        *counts.entry(day_key(entry.timestamp)).or_default() += 1;
        projects.extend(entry.project.as_deref());
        sessions.extend(entry.session_id.as_deref());
        total += 1;
    }
    let peak = counts.values().copied().max().unwrap_or(0);
    let mut days = Vec::new();
    let mut busiest: Option<(i64, i64)> = None;
    let mut at = start;
    while at <= today {
        let date = day_key(at);
        let count = counts.get(&date).copied().unwrap_or(0);
        if count > 0 && busiest.is_none_or(|(_, most)| count > most) {
            busiest = Some((at, count));
        }
        days.push(CardHeatmapDay {
            date,
            level: if count == 0 { 0 } else { ((count as f64 / peak as f64 * 4.0).ceil() as i64).min(4) },
            label: if count == 0 {
                t!("{at} · No activity", at = day_label(at))
            } else {
                t!("{at} · {count, plural, one {# message} other {# messages}} sent", at = day_label(at), count = count)
            },
        });
        at = local_midnight(at, 1);
    }
    let active = counts.len();
    let summary = match busiest {
        _ if active == 0 => t!("No activity in the last {WEEKS} weeks.", WEEKS = WEEKS),
        None => t!("Last {WEEKS} weeks · {active, plural, one {# active day} other {# active days}}", WEEKS = WEEKS, active = active),
        Some((busiest, _)) => t!(
            "Last {WEEKS} weeks · {active, plural, one {# active day} other {# active days}} · Busiest day {at}",
            WEEKS = WEEKS,
            active = active,
            at = day_label(busiest)
        ),
    };
    let mut rows = Vec::new();
    if active > 0 {
        rows.push(row(t!("Messages sent"), counted(total)));
        rows.push(row(t!("Active days"), t!("{active} / {daysCount} days", active = active, daysCount = days.len())));
        if let Some((at, count)) = busiest {
            rows.push(row(t!("Busiest day"), t!("{at} · {count, plural, one {# message} other {# messages}}", at = day_label(at), count = count)));
        }
        if !sessions.is_empty() {
            rows.push(row(t!("Sessions"), counted(sessions.len())));
        }
        if projects.iter().any(|project| !last_path_component(project).is_empty()) {
            rows.push(row(t!("Folders"), t!("{projectsCount}", projectsCount = projects.len())));
        }
    }
    ActivityStats { heatmap: CardHeatmap { summary, days, first_weekday: 0 }, rows }
}

fn stats_card(context: &CardContext, command: &str) -> Result<CommandCard> {
    let now = context.now.as_ref().map_or_else(time::now_ms, |now| now());
    let since = now - (WEEKS * 7 + 7) * DAY_MS;
    let entries = context.prompt_activity.as_ref().map_or_else(Vec::new, |read| read(since));
    let stats = activity_stats(&entries, now);
    let mut sections = Vec::new();
    if !stats.rows.is_empty() {
        sections.push(CardSection { note: Some(t!("Counted from the input history on this Mac.")), ..section(t!("Activity"), stats.rows) });
    }
    if let Some(local) = context.local_tokens()? {
        sections.push(section(
            t!("Tokens · {monthLabel}", monthLabel = local.month_label),
            vec![
                row(t!("Input"), tokens_label(local.input_tokens as f64)),
                row(t!("Output"), tokens_label(local.output_tokens as f64)),
                row(t!("Cache reads"), tokens_label(local.cache_read_tokens as f64)),
                row(tc!("cards", "Total"), tokens_label(local.total_tokens as f64)),
            ],
        ));
    }
    let card = CommandCard {
        command: command.to_owned(),
        title: card_title(SessionCardName::Stats),
        sections,
        heatmap: Some(stats.heatmap),
        ..CommandCard::default()
    };
    Ok(with_report(card, t!("Copy report"), Vec::new()))
}
