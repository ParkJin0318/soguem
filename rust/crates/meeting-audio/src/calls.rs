use unicode_normalization::UnicodeNormalization;
use unicode_segmentation::UnicodeSegmentation;

pub struct ConferencingApp {
    pub key: &'static str,
    pub name: &'static str,
    pub title_hints: &'static [&'static str],
}

pub const CONFERENCING_APPS: [ConferencingApp; 5] = [
    ConferencingApp { key: "com.google.Chrome", name: "Google Chrome", title_hints: &["Meet", "미트"] },
    ConferencingApp { key: "com.apple.Safari", name: "Safari", title_hints: &["Meet", "미트"] },
    ConferencingApp { key: "com.tinyspeck.slackmacgap", name: "Slack", title_hints: &["Huddle", "허들"] },
    ConferencingApp { key: "us.zoom.xos", name: "Zoom", title_hints: &["Zoom Meeting", "Zoom 회의"] },
    ConferencingApp { key: "com.microsoft.teams2", name: "Microsoft Teams", title_hints: &["Meeting", "회의"] },
];

const SOUNDING_MARK: &str = "\u{1F50A}";
const TITLE_MARKS: [&str; 4] = [" ", "*", SOUNDING_MARK, "\u{1F3E0}"];

fn belongs_to(bundle_id: &str, owner: &str) -> bool {
    bundle_id.strip_prefix(owner).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

pub fn conferencing_key(bundle_id: &str) -> Option<&'static str> {
    CONFERENCING_APPS.iter().find(|app| belongs_to(bundle_id, app.key)).map(|app| app.key)
}

fn is_self(bundle_id: &str, self_bundle_id: &str) -> bool {
    !self_bundle_id.is_empty() && belongs_to(bundle_id, self_bundle_id)
}

pub fn microphone_app<P: Copy>(
    processes: &[P],
    self_bundle_id: &str,
    is_running_input: impl Fn(P) -> bool,
    bundle_id: impl Fn(P) -> Option<String>,
) -> Option<&'static str> {
    processes
        .iter()
        .copied()
        .filter(|process| is_running_input(*process))
        .filter_map(bundle_id)
        .filter(|bundle_id| !is_self(bundle_id, self_bundle_id))
        .find_map(|bundle_id| conferencing_key(&bundle_id))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub bundle_id: String,
    pub app_name: String,
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConferencingWindow {
    pub app_name: String,
    pub title: String,
}

pub fn conferencing_window(
    bundle_id: &str,
    windows: impl IntoIterator<Item = WindowInfo>,
    title_has_hint: impl Fn(&str, &str) -> bool,
) -> Option<ConferencingWindow> {
    let hints = CONFERENCING_APPS.iter().find(|app| app.key == bundle_id).map_or(&[][..], |app| app.title_hints);
    let mut app_name = None;
    let mut sounding = None;
    for window in windows {
        if conferencing_key(&window.bundle_id) != Some(bundle_id) {
            continue;
        }
        let title = window.title.unwrap_or_default();
        if !title.is_empty() {
            let cleaned = clean_title(&title, &window.app_name);
            if hints.iter().any(|hint| title_has_hint(&title, hint)) {
                return Some(ConferencingWindow { app_name: window.app_name, title: cleaned });
            }
            if sounding.is_none() && find(&title, SOUNDING_MARK).is_some() {
                sounding = Some(cleaned);
            }
        }
        app_name = Some(window.app_name);
    }
    Some(ConferencingWindow { app_name: app_name?, title: sounding.unwrap_or_default() })
}

pub fn clean_title(title: &str, app_name: &str) -> String {
    let end = find(title, &format!(" - {app_name}")).unwrap_or(title.len());
    let mut graphemes: &[&str] = &title[..end].graphemes(true).collect::<Vec<_>>();
    while let [rest @ .., last] = graphemes
        && is_title_mark(last)
    {
        graphemes = rest;
    }
    while let [first, rest @ ..] = graphemes
        && is_title_mark(first)
    {
        graphemes = rest;
    }
    graphemes.concat()
}

fn is_title_mark(grapheme: &str) -> bool {
    TITLE_MARKS.iter().any(|mark| same_text(grapheme, mark))
}

fn same_text(a: &str, b: &str) -> bool {
    a == b || a.nfc().eq(b.nfc())
}

fn find(text: &str, wanted: &str) -> Option<usize> {
    let graphemes: Vec<(usize, &str)> = text.grapheme_indices(true).collect();
    let wanted: Vec<&str> = wanted.graphemes(true).collect();
    graphemes
        .windows(wanted.len())
        .find(|window| window.iter().zip(&wanted).all(|((_, grapheme), wanted)| same_text(grapheme, wanted)))
        .map(|window| window[0].0)
}
