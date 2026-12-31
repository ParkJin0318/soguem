use jskit::{Result, re, regex::RegexExt, text, time};
use shared_base::local_minute_stamp;

use crate::core::command::Ctx;
use crate::core::errors::usage_error;

pub fn short_id(id: &str) -> &str {
    if re!(r"(?i)^[0-9A-F]{8}-").test(id) { text::slice(id, 0, 8) } else { id }
}

pub fn require_id(ctx: &Ctx, usage: &str) -> Result<String> {
    ctx.positional
        .first()
        .filter(|id| !id.is_empty())
        .cloned()
        .ok_or_else(|| usage_error("id 가 필요합니다.", Some(&format!("예: {usage} — id 는 목록 커맨드가 보여 준 앞 여덟 자로 충분합니다."))))
}

pub fn local_time(iso: &str) -> String {
    time::parse(iso).map_or_else(|| iso.to_owned(), local_minute_stamp)
}

pub fn duration_text(seconds: Option<f64>) -> String {
    let Some(seconds) = seconds else { return String::new() };
    let minutes = (seconds / 60.0).trunc() as i64;
    if minutes >= 60 { format!("{}시간 {}분", minutes / 60, minutes % 60) } else { format!("{minutes}분") }
}
