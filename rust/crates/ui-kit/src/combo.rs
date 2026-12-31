#[derive(Clone, Debug, Default, PartialEq)]
pub struct ComboOption {
    pub value: String,
    pub detail: Option<String>,
    pub group: Option<String>,
    pub recommended: bool,
}

impl ComboOption {
    pub fn new(value: impl Into<String>) -> Self {
        ComboOption { value: value.into(), ..ComboOption::default() }
    }
}

fn canonical(text: &str) -> String {
    jskit::text::nfc(text).to_lowercase()
}

pub fn filter_combo_options(options: &[ComboOption], text: &str) -> Vec<ComboOption> {
    let query = canonical(jskit::text::trim(text));
    let matches = |text: &str| canonical(text).contains(&query);
    options.iter().filter(|option| query.is_empty() || matches(&option.value) || option.detail.as_deref().is_some_and(matches)).cloned().collect()
}

pub fn stepped_index(current: i64, count: i64, step: i64) -> i64 {
    match (current, count) {
        (_, 0) => -1,
        (current, count) if current < 0 => {
            if step == 1 {
                0
            } else {
                count - 1
            }
        }
        (current, count) => (current + step + count) % count,
    }
}
