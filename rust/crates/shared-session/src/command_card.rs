use jskit::Num;
use serde::{Deserialize, Serialize};

use crate::ContextUsage;

jskit::string_enum! {
    pub enum SessionCardName { Usage = "usage", Status = "status", Context = "context", Stats = "stats" }
}

pub const SESSION_CARDS: &[SessionCardName] = SessionCardName::ALL;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CardMeter {
    pub label: String,
    pub fraction: Num,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardRow {
    pub label: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CardSection {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meters: Option<Vec<CardMeter>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rows: Option<Vec<CardRow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardHeatmapDay {
    pub date: String,
    pub level: i64,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CardHeatmap {
    pub summary: String,
    pub days: Vec<CardHeatmapDay>,
    pub first_weekday: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum CardAction {
    Copy { label: String, text: String },
    Command { label: String, command: String },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CommandCard {
    pub command: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loading: Option<bool>,
    pub sections: Vec<CardSection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextUsage>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heatmap: Option<CardHeatmap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<CardAction>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub empty: Option<String>,
}

pub fn loading_card(command: impl Into<String>, title: impl Into<String>) -> CommandCard {
    CommandCard { command: command.into(), title: title.into(), loading: Some(true), ..CommandCard::default() }
}

pub fn card_text(card: &CommandCard) -> String {
    let mut lines = vec![match &card.summary {
        None => card.title.clone(),
        Some(summary) => format!("{} · {summary}", card.title),
    }];
    for section in &card.sections {
        if let Some(heading) = &section.heading {
            lines.extend([String::new(), heading.clone()]);
        }
        for meter in section.meters.iter().flatten() {
            let detail = meter.detail.as_ref().map_or(String::new(), |detail| format!(" ({detail})"));
            lines.push(format!("{}: {}{detail}", meter.label, meter.value));
        }
        for row in section.rows.iter().flatten() {
            lines.push(format!("{}: {}", row.label, row.value));
        }
        lines.extend(section.note.clone());
    }
    if let Some(heatmap) = &card.heatmap {
        lines.extend([String::new(), heatmap.summary.clone()]);
    }
    lines.join("\n")
}

pub fn meter_fraction(percent: f64) -> f64 {
    if percent.is_finite() { (percent / 100.0).clamp(0.0, 1.0) } else { 0.0 }
}
