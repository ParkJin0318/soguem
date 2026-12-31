use jiff::civil::DateTime;
use jskit::{json, num, re, text};
use serde::{Deserialize, Serialize};
use shared_base::{format_fixed, hour_minute, month_day, prefix_characters, split_omitting_empty, t, trim_whitespaces};

use crate::conversation_model::{ConversationContent, ConversationItem, ConversationModel, LiveSessionStatus, ToolCall, ToolCallState};
use crate::session_changes::{ReviewComment, ReviewSide};
use crate::transcript_layout::DurationFormat;
use crate::{RateLimitStatus, SESSION_MODE, ToolProgress, config_by_category, tokens_label, usage_fraction};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LiveSessionPhase {
    Ready,
    Working,
    AwaitingDecision,
    Exited { code: i64 },
}

pub fn phase_display_name(phase: LiveSessionPhase) -> String {
    match phase {
        LiveSessionPhase::Ready => t!("Idle"),
        LiveSessionPhase::Working => t!("Running"),
        LiveSessionPhase::AwaitingDecision => t!("Waiting for response"),
        LiveSessionPhase::Exited { .. } => t!("Ended"),
    }
}

pub fn phase(model: &ConversationModel) -> LiveSessionPhase {
    if let Some(code) = model.status.exit_code {
        return LiveSessionPhase::Exited { code };
    }
    if !model.pending.is_empty() {
        return LiveSessionPhase::AwaitingDecision;
    }
    if model.status.is_turn_active { LiveSessionPhase::Working } else { LiveSessionPhase::Ready }
}

pub fn display_title(model: &ConversationModel, fallback: &str) -> String {
    let session = model.status.session_title.as_deref().map(trim_whitespaces).filter(|title| !title.is_empty());
    let asked = || {
        model.items.iter().find_map(|item| match &item.content {
            ConversationContent::User { text } => split_omitting_empty(text, "\n").first().map(|line| trim_whitespaces(line)).filter(|line| !line.is_empty()),
            _ => None,
        })
    };
    session.or_else(asked).map_or(fallback, |title| prefix_characters(title, 48)).to_owned()
}

pub fn display_items(model: &ConversationModel) -> Vec<std::rc::Rc<ConversationItem>> {
    let shown = |item: &&std::rc::Rc<ConversationItem>| match &item.content {
        ConversationContent::Thinking { text, is_streaming } => *is_streaming || !text.is_empty(),
        _ => true,
    };
    model.items.iter().filter(shown).cloned().collect()
}

pub fn context_window_label(status: &LiveSessionStatus) -> String {
    let window = status.context_usage.as_ref().map_or(200_000, |usage| usage.max_tokens);
    t!("{tokens} tokens", tokens = tokens_label(window as f64))
}

pub fn context_fraction(status: &LiveSessionStatus) -> Option<f64> {
    status.context_usage.as_ref().map(usage_fraction)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusWarning {
    pub text: String,
    pub urgent: bool,
}

pub fn auto_compact_warning(status: &LiveSessionStatus) -> Option<StatusWarning> {
    let fraction = context_fraction(status)?;
    if fraction < 0.9 {
        return None;
    }
    let percent = num::round(fraction * 100.0);
    Some(StatusWarning { text: t!("Context is {percent}% full · Run /compact to compact it", percent = percent), urgent: fraction >= 0.97 })
}

fn rate_limit_window(window: &str) -> String {
    match window {
        "five_hour" => t!("5-hour"),
        "seven_day" => t!("weekly"),
        "seven_day_opus" => t!("weekly Opus"),
        "seven_day_sonnet" => t!("weekly Sonnet"),
        "overage" => t!("extra usage"),
        other => other.to_owned(),
    }
}

fn reset_label(resets_at: f64, now: i64) -> String {
    let ms = (resets_at * 1000.0) as i64;
    let at: DateTime = jskit::time::here(ms);
    let time = hour_minute(at.hour(), at.minute());
    if at.date() == jskit::time::here(now).date() { time } else { t!("{at}, {time}", at = month_day(ms), time = time) }
}

pub fn rate_limit_warning(status: &LiveSessionStatus, now: i64) -> Option<StatusWarning> {
    let limit = status.rate_limit.as_ref()?;
    let over = limit.using_overage == Some(true);
    if limit.status == RateLimitStatus::Allowed {
        return over.then(|| StatusWarning { text: t!("Using extra usage"), urgent: false });
    }
    let window = limit.window.as_deref().map_or_else(|| t!("plan"), rate_limit_window);
    let tail = limit.resets_at.map(|at| t!(" · Resets at {reset}", reset = reset_label(at.0, now))).unwrap_or_default();
    if limit.status == RateLimitStatus::Rejected {
        return Some(StatusWarning { text: t!("Reached the {window} limit{tail}", window = window, tail = tail), urgent: true });
    }
    let overage = if over { t!(" · Using extra usage") } else { String::new() };
    let text = match limit.utilization {
        None => t!("Used most of the {window} limit{tail}{overage}", window = window, tail = tail, overage = overage),
        Some(used) => {
            let used = format!("{}%", num::to_string(num::round(used.0 * 100.0)));
            t!("Used {used} of the {window} limit{tail}{overage}", used = used, window = window, tail = tail, overage = overage)
        }
    };
    Some(StatusWarning { text, urgent: false })
}

pub fn cost_label(status: &LiveSessionStatus) -> Option<String> {
    let cost = status.cost.as_ref().filter(|cost| cost.amount.0 > 0.0)?;
    let amount = if cost.amount.0 < 0.01 { t!("<0.01") } else { format_fixed(cost.amount.0, 2) };
    Some(if cost.currency == "USD" { format!("${amount}") } else { format!("{amount} {}", cost.currency) })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnProgress {
    pub output_tokens: i64,
    pub thinking: bool,
}

pub fn turn_progress<T: AsRef<ConversationItem>>(items: &[T], turn_started_at: Option<i64>) -> TurnProgress {
    let Some(started) = turn_started_at else { return TurnProgress::default() };
    let mut characters = 0;
    let mut thinking = false;
    for item in items.iter().rev().map(AsRef::as_ref).take_while(|item| item.started_at.is_none_or(|at| at >= started)) {
        match &item.content {
            ConversationContent::Assistant { text, .. } => characters += text::len(text),
            ConversationContent::Thinking { text, is_streaming } => {
                characters += text::len(text);
                thinking |= is_streaming;
            }
            ConversationContent::Tool { call } if call.partial_input.is_empty() => characters += text::len(&json::stringify(&call.input)),
            ConversationContent::Tool { call } => characters += text::len(&call.partial_input),
            _ => {}
        }
    }
    TurnProgress { output_tokens: num::round(characters as f64 / 4.0) as i64, thinking }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TurnStats {
    pub duration_ms: Option<i64>,
    pub input_tokens: Option<i64>,
    pub cached_read_tokens: Option<i64>,
    pub output_tokens: Option<i64>,
}

pub fn turn_stats_label(stats: &TurnStats) -> Option<String> {
    let positive = |value: Option<i64>| value.filter(|value| *value > 0).map(|value| value as f64);
    let count = |value| positive(value).map(tokens_label);
    let tokens: Vec<String> = [
        count(stats.input_tokens).map(|input| t!("input {input}", input = input)),
        count(stats.cached_read_tokens).map(|cached| t!("cached {cached}", cached = cached)),
        count(stats.output_tokens).map(|output| t!("output {output}", output = output)),
    ]
    .into_iter()
    .flatten()
    .collect();
    let duration = positive(stats.duration_ms).map(|ms| DurationFormat::short(ms / 1000.0));
    let tokens = (!tokens.is_empty()).then(|| t!("{tokens} tokens", tokens = tokens.join(" · ")));
    joined([duration, tokens])
}

fn joined(parts: impl IntoIterator<Item = Option<String>>) -> Option<String> {
    let parts: Vec<String> = parts.into_iter().flatten().collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

pub fn review_message(comments: &[ReviewComment]) -> String {
    let blocks: Vec<String> = comments
        .iter()
        .map(|comment| {
            let place = match comment.line {
                None => comment.path.clone(),
                Some(line) if comment.side == Some(ReviewSide::Old) => format!("{}:{line} (지운 줄)", comment.path),
                Some(line) => format!("{}:{line}", comment.path),
            };
            let quoted = trim_whitespaces(&comment.line_text);
            let quote = if quoted.is_empty() { String::new() } else { format!(" `{}`", prefix_characters(quoted, 120)) };
            format!("- {place}{quote}\n  {}", comment.text.replace('\n', "\n  "))
        })
        .collect();
    format!("변경 사항에 대한 리뷰 코멘트입니다. 하나씩 반영해 주십시오.\n\n{}", blocks.join("\n\n"))
}

pub fn context_label(status: &LiveSessionStatus) -> Option<String> {
    status.context_usage.as_ref().map(|usage| t!("{tokens} tokens", tokens = tokens_label(usage.total_tokens as f64)))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

fn config_choices(status: &LiveSessionStatus, category: &str, label: impl Fn(&str, &str) -> String) -> Vec<Choice> {
    let options = config_by_category(Some(&status.config_options), category).map(|option| option.options.as_slice()).unwrap_or_default();
    options.iter().map(|option| Choice { value: option.value.clone(), label: label(&option.value, &option.name), detail: option.description.clone() }).collect()
}

pub fn model_choices(status: &LiveSessionStatus) -> Vec<Choice> {
    config_choices(status, "model", |_, name| name.to_owned())
}

pub fn effort_choices(status: &LiveSessionStatus) -> Vec<Choice> {
    config_choices(status, "thought_level", |value, name| LiveSessionChoices::effort_label(value, Some(name)))
}

pub fn mode_choices(status: &LiveSessionStatus) -> Vec<Choice> {
    let choice = |mode: &crate::SessionMode| {
        let own = Some(LiveSessionChoices::permission_mode_detail(&mode.id)).filter(|detail| !detail.is_empty());
        Choice {
            value: mode.id.clone(),
            label: LiveSessionChoices::permission_mode_label(&mode.id, Some(&mode.name)),
            detail: own.or_else(|| mode.description.clone()).filter(|detail| !detail.is_empty()),
        }
    };
    status.modes.iter().map(choice).collect()
}

fn label_of(choices: Vec<Choice>, value: &str) -> Option<String> {
    choices.into_iter().find(|choice| choice.value == value).map(|choice| choice.label)
}

pub fn model_label(status: &LiveSessionStatus) -> Option<String> {
    let model = status.model.as_deref()?;
    Some(label_of(model_choices(status), model).unwrap_or_else(|| LiveSessionChoices::model_label(model)))
}

pub fn effort_levels(status: &LiveSessionStatus) -> Vec<String> {
    effort_choices(status).into_iter().map(|choice| choice.value).collect()
}

pub fn effort_label(status: &LiveSessionStatus) -> Option<String> {
    let effort = status.effort.as_deref()?;
    Some(label_of(effort_choices(status), effort).unwrap_or_else(|| LiveSessionChoices::effort_label(effort, None)))
}

pub fn permission_mode_label(status: &LiveSessionStatus) -> Option<String> {
    let current = status.permission_mode.as_deref()?;
    let mode = status.modes.iter().find(|mode| mode.id == current);
    Some(LiveSessionChoices::permission_mode_label(current, mode.map(|mode| mode.name.as_str())))
}

pub struct LiveSessionChoices;

impl LiveSessionChoices {
    pub fn permission_mode_detail(mode: &str) -> String {
        match mode {
            _ if mode == SESSION_MODE.default => t!("Asks every time before using a tool"),
            _ if mode == SESSION_MODE.accept_edits => t!("Edits files without asking"),
            _ if mode == SESSION_MODE.plan => t!("Makes a plan without changing code"),
            _ if mode == SESSION_MODE.auto => t!("The agent decides when to ask, but asks before sending anything out"),
            _ if mode == SESSION_MODE.bypass => t!("Goes ahead without asking, even before sending anything out"),
            _ => String::new(),
        }
    }

    pub fn next_permission_mode(status: &LiveSessionStatus) -> Option<String> {
        let modes = &status.modes;
        let current = status.permission_mode.as_deref().and_then(|current| modes.iter().position(|mode| mode.id == current));
        let next = current.map_or(0, |index| index + 1);
        modes.get(next).or_else(|| modes.first()).map(|mode| mode.id.clone())
    }

    pub fn effort_label(level: &str, fallback: Option<&str>) -> String {
        match level {
            "minimal" => t!("Minimal"),
            "low" => t!("Low"),
            "medium" => t!("Medium"),
            "high" => t!("High"),
            "xhigh" => t!("Extra high"),
            "max" => t!("Max"),
            _ => fallback.unwrap_or(level).to_owned(),
        }
    }

    pub fn permission_mode_label(mode: &str, fallback: Option<&str>) -> String {
        match mode {
            _ if mode == SESSION_MODE.default => t!("Ask permission"),
            _ if mode == SESSION_MODE.accept_edits => t!("Auto-accept edits"),
            _ if mode == SESSION_MODE.plan => t!("Plan mode"),
            _ if mode == SESSION_MODE.auto => t!("Auto"),
            _ if mode == SESSION_MODE.bypass => t!("Bypass permissions"),
            _ => fallback.unwrap_or(mode).to_owned(),
        }
    }

    pub fn model_label(model: &str) -> String {
        let lowered = model.split('[').find(|part| !part.is_empty()).unwrap_or(model).to_lowercase();
        let families = [("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku"), ("fable", "Fable")];
        let Some((family, name)) = families.into_iter().find(|(family, _)| lowered.contains(family)) else { return model.to_owned() };
        let after = lowered.rsplit(family).next().unwrap_or_default();
        let numbers: Vec<&str> =
            split_omitting_empty(after, "-").into_iter().filter(|part| re!(r"^\p{N}{1,2}$").is_match(part).unwrap_or(false)).take(2).collect();
        if numbers.is_empty() { name.to_owned() } else { format!("{name} {}", numbers.join(".")) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ToolRunState {
    Composing,
    Running {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    Waiting,
    Done,
    Failed,
}

pub fn tool_progress_label(progress: &ToolProgress) -> Option<String> {
    let activity = progress.activity.as_deref().and_then(|activity| text::trim(activity).split('\n').next()).filter(|line| !line.is_empty());
    let clipped = activity.map(|line| if text::len(line) > 60 { format!("{}…", text::slice(line, 0, 59)) } else { line.to_owned() });
    let uses = progress.tool_uses.filter(|uses| *uses > 0);
    let tokens = progress.tokens.filter(|tokens| *tokens > 0);
    joined([
        clipped,
        uses.map(|uses| t!("{toolUses, plural, one {# tool use} other {# tool uses}}", toolUses = uses)),
        tokens.map(|tokens| t!("{tokens} tokens", tokens = tokens_label(tokens as f64))),
    ])
}

pub fn tool_run_state(call: &ToolCall) -> ToolRunState {
    match call.state {
        ToolCallState::Composing => ToolRunState::Composing,
        ToolCallState::Running => ToolRunState::Running { detail: call.progress.as_ref().and_then(tool_progress_label) },
        ToolCallState::AwaitingDecision => ToolRunState::Waiting,
        ToolCallState::Succeeded => ToolRunState::Done,
        ToolCallState::Failed => ToolRunState::Failed,
    }
}
