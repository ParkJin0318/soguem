use shared_protocol::{
    USAGE_INTENTS, USAGE_RANGES, USAGE_TOPIC, UsageActivityValue, UsageBreakdownValue, UsagePlanState, UsagePlanValue, UsageRange, UsageRefreshArgs,
    UsageStateValue, UsageTokensArgs, UsageTokensValue, usage_range_label,
};
use shared_session::CardMeter;
use ui_base::prelude::*;
use ui_kit::chart::use_width;
use ui_kit::icons::RefreshCw;
use ui_kit::ui::{
    Badge, BadgeVariant, ControlSize, Heading, RiseScope, SegmentedControl, SegmentedControlItem, Swap, Table, TableColumn, TableColumnWidth, TableDensity,
    TableDividers, TableIdKey, TableItem, Text, TextColor, TextType, TextWeight, Timestamp, TimestampFormat, use_rise,
};
use ui_kit::{IconButton, ListColumn, PageHeader, ProgressBar, Role, Spinner};

use crate::chart::{DailyChart, Legend};
use crate::fixture_route::usage_fixture_requested;
use crate::format::{amount_label, exact_label};

pub fn percent(share: f64) -> String {
    if share <= 0.0 {
        return "0%".to_owned();
    }
    if share < 0.01 { t!("Under 1%") } else { format!("{}%", jskit::num::to_string(jskit::num::round(share * 100.0))) }
}

#[component]
pub fn UsageView(active: bool) -> Element {
    let core = use_core();
    let intents = use_intent();
    let status = use_connection_status();
    let topic = use_topic::<UsageStateValue>(USAGE_TOPIC);
    let mut range = use_signal(|| UsageRange::Days7);

    use_mount(move || {
        if usage_fixture_requested()
            && let Some(client) = core.daemon_client()
        {
            spawn(async move {
                ui_base::sleep(0).await;
                crate::dev_fixture::install(&client);
            });
        }
    });
    let connected = status() == ConnectionStatus::Open;
    use_layout((active, connected), move || {
        if active && connected {
            intents.send(USAGE_INTENTS.refresh, UsageRefreshArgs { force: None });
        }
    });
    let refresh = move |_| intents.send_keyed(USAGE_INTENTS.refresh, UsageRefreshArgs { force: Some(true) }, USAGE_INTENTS.refresh);

    let state = topic();
    let scanned_at = state.as_ref().and_then(|state| state.scanned_at.clone());
    let query = use_query_with::<UsageTokensValue>(USAGE_INTENTS.tokens, Some(UsageTokensArgs { range: range() }), scanned_at.clone());
    let mut kept = use_hook(|| CopyValue::new(None::<UsageTokensValue>));
    if let Some(data) = query.data() {
        kept.set(Some(data));
    }
    let tokens = kept.cloned();

    let busy = state.as_ref().is_some_and(|state| state.scanning || state.plans.iter().any(|plan| plan.state == UsagePlanState::Loading));

    rsx! {
        ListColumn { class: "usage",
            PageHeader {
                title: rsx! { {t!("Usage")} },
                divider: false,
                subtitle: rsx! { {t!("Your agents' plan limits, and tokens counted from this Mac's history")} },
                IconButton { label: t!("Check limits again and reread the history."), pending: busy, on_click: refresh, RefreshCw { size: 16.0 } }
            }
            div { class: "us-body",
                match state {
                    None => rsx! { div { class: "us-note", Spinner { size: 18.0 } } },
                    Some(state) => rsx! {
                        Plans { plans: state.plans, settled: scanned_at.is_some(), now: jskit::time::now_ms() }
                        Tokens {
                            tokens,
                            range: range(),
                            on_range: move |next| range.set(next),
                            scanning: state.scanning,
                            scanned: scanned_at.is_some(),
                            error: state.scan_error,
                            query_error: query.error(),
                        }
                        if let Some(activity) = state.activity {
                            Activity { activity }
                        }
                    },
                }
            }
        }
    }
}

pub fn meter_role(fraction: f64) -> Role {
    if fraction >= 0.9 {
        Role::Red
    } else if fraction >= 0.75 {
        Role::Yellow
    } else {
        Role::Accent
    }
}

#[component]
fn Note(#[props(default = TextColor::Secondary)] color: TextColor, #[props(into)] text: String) -> Element {
    rsx! { Text { r#as: "p", r#type: TextType::Supporting, color, class: "us-text", "{text}" } }
}

#[component]
fn Plans(plans: Vec<UsagePlanValue>, settled: bool, now: i64) -> Element {
    rsx! {
        section { class: "us-section", "aria-label": t!("Plan limits"),
            div { class: "us-section-head", Heading { level: 3, {t!("Plan limits")} } }
            if !plans.is_empty() {
                div { class: "us-plans",
                    for plan in plans {
                        Plan { key: "{plan.agent}", plan, now }
                    }
                }
            } else if settled {
                Note { text: t!("No agent reports its limits. Check the agent executables in Settings.") }
            }
        }
    }
}

#[component]
fn Plan(plan: UsagePlanValue, now: i64) -> Element {
    let root = use_element();
    let rise = use_rise(None, root);
    let loading = plan.state == UsagePlanState::Loading;
    let waiting = loading && plan.meters.is_empty();
    let note_color = if plan.state == UsagePlanState::Failed { TextColor::Danger } else { TextColor::Secondary };
    rsx! {
        div { class: classes!("us-plan", rise.class), style: rise.style, "aria-busy": "{loading}", onmounted: root.mount(),
            div { class: "us-plan-head",
                Text { r#type: TextType::Label, weight: TextWeight::Semibold, max_lines: 1, "{plan.label}" }
                if let Some(subscription) = plan.subscription {
                    Badge { variant: BadgeVariant::Neutral, label: subscription }
                }
                span { class: "us-spacer" }
                if loading {
                    Spinner { size: 12.0 }
                } else if let Some(fetched_at) = plan.fetched_at {
                    Timestamp { value: fetched_at, format: TimestampFormat::Relative, has_tooltip: true, now }
                }
            }
            for (key, meter) in with_keys(plan.meters, |meter| meter.label.clone()) {
                Meter { key: "{key}", meter }
            }
            if waiting {
                Note { text: t!("Getting plan limits.") }
            }
            if let Some(note) = plan.note {
                Note { color: note_color, text: note }
            }
        }
    }
}

#[component]
fn Meter(meter: CardMeter) -> Element {
    let fraction = meter.fraction.0;
    rsx! {
        div { class: "us-meter",
            div { class: "us-meter-head",
                span { "{meter.label}" }
                span { class: "us-num", "{meter.value}" }
            }
            ProgressBar { value: fraction, height: 6.0, label: format!("{} {}", meter.label, meter.value), role: meter_role(fraction) }
            if let Some(detail) = meter.detail {
                div { class: "us-meter-detail us-num", "{detail}" }
            }
        }
    }
}

#[component]
fn Tokens(
    tokens: Option<UsageTokensValue>,
    range: UsageRange,
    on_range: EventHandler<UsageRange>,
    scanning: bool,
    scanned: bool,
    error: Option<String>,
    query_error: Option<String>,
) -> Element {
    let counting = scanning && !scanned;
    let range_label = tokens.as_ref().map(|tokens| tokens.range_label.clone());
    let pick = move |value: String| {
        if let Some(range) = USAGE_RANGES.iter().find(|range| range.as_str() == value) {
            on_range.call(*range);
        }
    };
    let body = match tokens {
        Some(tokens) if !counting => rsx! {
            if tokens.total.total == 0 {
                Note { text: t!("No tokens counted in this period.") }
            } else {
                Counted { tokens }
            }
        },
        _ => rsx! {
            div { class: "us-note", role: "status",
                Spinner { size: 14.0 }
                if counting {
                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, {t!("Reading history. The first time takes a few seconds.")} }
                }
            }
        },
    };
    rsx! {
        section { class: "us-section", "aria-label": t!("Tokens"),
            div { class: "us-section-head",
                Heading { level: 3, {t!("Tokens")} }
                if let Some(range_label) = range_label {
                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, has_tabular_numbers: true, "{range_label}" }
                }
                span { class: "us-spacer" }
                SegmentedControl { label: t!("Period"), size: ControlSize::Sm, value: range.as_str(), on_change: pick,
                    for range in USAGE_RANGES {
                        SegmentedControlItem { key: "{range.as_str()}", value: range.as_str(), label: usage_range_label(*range) }
                    }
                }
            }
            if let Some(error) = error {
                Note { color: TextColor::Danger, text: error }
            }
            if let Some(error) = query_error {
                Note { color: TextColor::Danger, text: error }
            }
            {body}
        }
    }
}

#[component]
fn Counted(tokens: UsageTokensValue) -> Element {
    let total = tokens.total;
    rsx! {
        Swap { on: tokens.range_label, class: "us-tokens",
            RiseScope {
                dl { class: "us-tiles",
                    Tile { label: t!("Total tokens"), value: total.total, detail: responses_text(total.responses), lead: true }
                    Tile { label: t!("Input"), value: total.input }
                    Tile { label: t!("Output"), value: total.output }
                    Tile { label: t!("Cache read"), value: total.cache_read }
                    Tile { label: t!("Cache write"), value: total.cache_write }
                }
                figure { class: "us-figure",
                    figcaption { class: "us-figure-head",
                        Text { r#type: TextType::Label, weight: TextWeight::Medium, class: "us-figure-title", {t!("Tokens by day")} }
                        Legend { series: tokens.series.clone() }
                    }
                    DailyChart { days: tokens.days, series: tokens.series }
                }
                Breakdown { name: t!("Model"), label: t!("Tokens by model"), rows: tokens.models }
                Breakdown { name: t!("Folder"), label: t!("Tokens by folder"), rows: tokens.projects }
                Note { text: t!("Counted from the history left on this Mac. Usage on other devices isn't included.") }
            }
        }
    }
}

fn responses_text(responses: i64) -> String {
    let text = jskit::intl::number(&intl_locale(), responses as f64);
    t!("{text} {responses, plural, one {response} other {responses}}", text = text, responses = responses)
}

#[component]
fn Tile(label: String, value: i64, detail: Option<String>, #[props(default)] lead: bool) -> Element {
    let root = use_element();
    let rise = use_rise(None, root);
    let value = value as f64;
    rsx! {
        div { class: classes!("us-tile", rise.class), style: rise.style, "data-lead": lead.then_some(""), onmounted: root.mount(),
            dt { "{label}" }
            dd { title: exact_label(value), {amount_label(value)} }
            if let Some(detail) = detail {
                span { class: "us-tile-detail us-num", "{detail}" }
            }
        }
    }
}

#[derive(Clone, PartialEq)]
struct BreakdownRow(UsageBreakdownValue);

impl TableItem for BreakdownRow {
    fn field(&self, key: &str) -> Option<Value> {
        (key == "id").then(|| self.0.id.clone().into())
    }
}

fn number_header(text: String) -> Option<Element> {
    Some(rsx! { span { class: "us-cell-num", "{text}" } })
}

fn count(header: String, value: fn(&UsageBreakdownValue) -> i64) -> TableColumn<BreakdownRow> {
    TableColumn {
        key: header.clone(),
        header: number_header(header),
        width: Some(TableColumnWidth::Pixel { value: 80.0 }),
        render_cell: Some(Callback::new(move |BreakdownRow(row)| {
            let amount = value(&row) as f64;
            rsx! { span { class: "us-cell-num us-num", title: exact_label(amount), {amount_label(amount)} } }
        })),
    }
}

const COMPACT_BELOW: f64 = 660.0;

fn name_cell(BreakdownRow(row): BreakdownRow) -> Element {
    rsx! {
        span { class: "us-name",
            if let Some(slot) = row.slot {
                span { class: "us-swatch", "data-slot": "{slot}", "aria-hidden": "true" }
            }
            span { class: "us-name-text",
                Text { r#type: TextType::Label, max_lines: 1, title: "{row.label}", "{row.label}" }
                if let Some(detail) = row.detail {
                    Text { r#type: TextType::Supporting, color: TextColor::Secondary, max_lines: 1, title: "{detail}", "{detail}" }
                }
            }
        }
    }
}

fn breakdown_columns(name: &str, compact: bool) -> Vec<TableColumn<BreakdownRow>> {
    let mut columns = vec![
        TableColumn {
            key: "label".to_owned(),
            header: Some(rsx! { "{name}" }),
            width: Some(TableColumnWidth::Proportional { value: 1.0, min_width: Some(200.0) }),
            render_cell: Some(Callback::new(name_cell)),
        },
        count(t!("Total"), |row| row.total),
        TableColumn {
            key: "share".to_owned(),
            header: number_header(t!("Share")),
            width: Some(TableColumnWidth::Pixel { value: 64.0 }),
            render_cell: Some(Callback::new(|BreakdownRow(row)| rsx! { span { class: "us-cell-num us-num", {percent(row.share.0)} } })),
        },
    ];
    if !compact {
        columns.extend([
            count(t!("Input"), |row| row.input),
            count(t!("Output"), |row| row.output),
            count(t!("Cache read"), |row| row.cache_read),
            count(t!("Cache write"), |row| row.cache_write),
        ]);
    }
    columns
}

#[component]
fn Breakdown(name: String, label: String, rows: Vec<UsageBreakdownValue>) -> Element {
    let (root, width) = use_width();
    let compact = width > 0.0 && width < COMPACT_BELOW;
    let columns = use_memo(use_reactive((&name, &compact), |(name, compact)| breakdown_columns(&name, compact)));
    if rows.is_empty() {
        return rsx! {};
    }
    rsx! {
        div { class: "us-table", onmounted: root.mount(),
            Table {
                aria_label: label,
                density: TableDensity::Compact,
                dividers: TableDividers::Rows,
                data: rows.into_iter().map(BreakdownRow).collect::<Vec<_>>(),
                columns: columns(),
                id_key: TableIdKey::Field("id".to_owned()),
            }
        }
    }
}

#[component]
fn Activity(activity: UsageActivityValue) -> Element {
    let UsageActivityValue { heatmap, rows } = activity;
    rsx! {
        section { class: "us-section", "aria-label": t!("Activity"),
            div { class: "us-section-head", Heading { level: 3, {t!("Activity")} } }
            div { class: "us-activity",
                figure { class: "us-heatmap",
                    div { class: "us-heatmap-grid", role: "img", "aria-label": "{heatmap.summary}",
                        for index in 0..heatmap.first_weekday {
                            span { key: "pad-{index}", class: "us-heatmap-pad" }
                        }
                        for day in heatmap.days {
                            span { key: "{day.date}", class: "us-heatmap-day", "data-level": "{day.level}", title: day.label }
                        }
                    }
                    figcaption { Text { r#type: TextType::Supporting, color: TextColor::Secondary, "{heatmap.summary}" } }
                }
                if !rows.is_empty() {
                    dl { class: "us-facts",
                        for row in rows {
                            div { key: "{row.label}", class: "us-fact",
                                dt { "{row.label}" }
                                dd { class: "us-num", "{row.value}" }
                            }
                        }
                    }
                }
            }
            Note { text: t!("Counts the days you sent messages, from the terminal and app input history.") }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 비율은_반올림하고_일_퍼센트_아래를_따로_적는다() {
        assert_eq!([-0.1, 0.0, 0.004, 0.01, 0.145, 0.255, 1.0].map(percent), ["0%", "0%", "Under 1%", "1%", "14%", "26%", "100%"]);
    }

    #[test]
    fn 한도에_가까울수록_색이_바뀐다() {
        assert_eq!([0.0, 0.74, 0.75, 0.89, 0.9, 1.2].map(meter_role), [Role::Accent, Role::Accent, Role::Yellow, Role::Yellow, Role::Red, Role::Red]);
    }

    #[test]
    fn 응답_수는_단수와_복수를_가른다() {
        assert_eq!([1, 2, 1234].map(responses_text), ["1 response", "2 responses", "1,234 responses"]);
    }
}
