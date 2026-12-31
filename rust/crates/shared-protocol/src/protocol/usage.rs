use jskit::Num;
use serde::{Deserialize, Serialize};
use shared_base::t;
use shared_session::{CardHeatmap, CardMeter, CardRow};

use crate::wire::names;

pub const USAGE_TOPIC: &str = "usage";

names! {
    pub const USAGE_INTENTS: UsageIntentNames {
        refresh: "usage.refresh",
        tokens: "usage.tokens",
    }
}

jskit::string_enum! {
    pub enum UsagePlanState { Loading = "loading", Ready = "ready", Failed = "failed" }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsagePlanValue {
    pub agent: String,
    pub label: String,
    pub state: UsagePlanState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subscription: Option<String>,
    pub meters: Vec<CardMeter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageActivityValue {
    pub heatmap: CardHeatmap,
    pub rows: Vec<CardRow>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageStateValue {
    pub plans: Vec<UsagePlanValue>,
    pub scanning: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scanned_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scan_error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<UsageActivityValue>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageRefreshArgs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub force: Option<bool>,
}

jskit::string_enum! {
    pub enum UsageRange { Days7 = "7d", Days30 = "30d", Month = "month" }
}

pub const USAGE_RANGES: &[UsageRange] = UsageRange::ALL;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UsageTokensArgs {
    pub range: UsageRange,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageTokenCount {
    pub input: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub output: i64,
    pub total: i64,
    pub responses: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageSeriesValue {
    pub id: String,
    pub label: String,
    pub slot: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageDayValue {
    pub date: String,
    pub label: String,
    pub total: i64,
    pub values: Vec<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageBreakdownValue {
    pub input: i64,
    pub cache_read: i64,
    pub cache_write: i64,
    pub output: i64,
    pub total: i64,
    pub responses: i64,
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<i64>,
    pub share: Num,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageTokensValue {
    pub range: UsageRange,
    pub range_label: String,
    pub total: UsageTokenCount,
    pub series: Vec<UsageSeriesValue>,
    pub days: Vec<UsageDayValue>,
    pub models: Vec<UsageBreakdownValue>,
    pub projects: Vec<UsageBreakdownValue>,
}

pub fn usage_range_label(range: UsageRange) -> String {
    match range {
        UsageRange::Days7 => t!("7 days"),
        UsageRange::Days30 => t!("30 days"),
        UsageRange::Month => t!("This month"),
    }
}
