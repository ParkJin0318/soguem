use std::rc::Rc;

use ui_base::prelude::*;

use crate::panels::{PanelSnapshot, PanelState, PerSession, use_panel_state};

jskit::string_enum! {
    pub enum ReviewTab { Changes = "changes", File = "file" }
    pub enum DiffLayout { Unified = "unified", Split = "split" }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ReviewSnapshot {
    pub open: bool,
    pub tab: ReviewTab,
    pub selected_path: Option<String>,
    pub file_path: Option<String>,
    pub file_line: Option<i64>,
    pub file_line_end: Option<i64>,
    pub open_files: Option<Vec<String>>,
    pub show_tree: bool,
    pub file_nonce: i64,
    pub layout: DiffLayout,
}

impl Default for ReviewSnapshot {
    fn default() -> Self {
        ReviewSnapshot {
            open: false,
            tab: ReviewTab::Changes,
            selected_path: None,
            file_path: None,
            file_line: None,
            file_line_end: None,
            open_files: None,
            show_tree: false,
            file_nonce: 0,
            layout: DiffLayout::Unified,
        }
    }
}

impl PanelSnapshot for ReviewSnapshot {
    fn is_open(&self) -> bool {
        self.open
    }

    fn set_open(&mut self, open: bool) {
        self.open = open;
    }
}

pub type ReviewState = PanelState<ReviewSnapshot>;

impl PanelState<ReviewSnapshot> {
    pub fn open_file(&self, path: &str, line: Option<i64>, line_end: Option<i64>) {
        self.set(|review| {
            let open_files = review.open_files.get_or_insert_default();
            if !open_files.iter().any(|open| open == path) {
                open_files.push(path.to_owned());
            }
            review.open = true;
            review.tab = ReviewTab::File;
            review.file_path = Some(path.to_owned());
            review.show_tree = false;
            review.file_line = line;
            review.file_line_end = line_end.filter(|end| line.is_some_and(|line| *end > line));
            review.file_nonce += 1;
        });
    }

    pub fn close_file(&self, path: &str) {
        self.set(|review| {
            let open_files = review.open_files.get_or_insert_default();
            open_files.retain(|open| open != path);
            if review.file_path.as_deref() != Some(path) {
                return;
            }
            review.file_path = open_files.last().cloned();
            review.show_tree |= review.file_path.is_none();
            review.file_line = None;
            review.file_line_end = None;
        });
    }
}

thread_local! {
    static REVIEW_STATES: PerSession<Rc<ReviewState>> = PerSession::new(|session_id| PanelState::new(session_id, "review", ReviewSnapshot::default()));
}

pub fn review_state(session_id: &str) -> Rc<ReviewState> {
    REVIEW_STATES.with(|states| states.get(session_id))
}

pub fn use_review_state(session_id: &str) -> ReviewSnapshot {
    use_panel_state(&review_state(session_id))
}

#[derive(Clone, Copy, PartialEq)]
pub struct FileOpener(Callback<(String, Option<i64>, Option<i64>)>);

impl FileOpener {
    pub fn open(&self, path: impl Into<String>, line: Option<i64>, line_end: Option<i64>) {
        self.0.call((path.into(), line, line_end));
    }
}

pub fn use_file_opener_provider(open: impl FnMut((String, Option<i64>, Option<i64>)) + 'static) {
    let open = use_callback(open);
    use_context_provider(|| FileOpener(open));
}

pub fn use_file_opener() -> Option<FileOpener> {
    use_hook(try_consume_context::<FileOpener>)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 파일을_열고_닫으면_탭이_따라간다() {
        let state = PanelState::new("review-files", "review", ReviewSnapshot::default());
        state.open_file("a.ts", Some(3), Some(3));
        state.open_file("b.ts", Some(3), Some(9));
        state.open_file("a.ts", None, Some(4));
        let review = state.get();
        assert_eq!((review.open, review.tab, review.file_nonce), (true, ReviewTab::File, 3));
        assert_eq!((review.file_path.as_deref(), review.file_line, review.file_line_end), (Some("a.ts"), None, None));
        assert_eq!(review.open_files, Some(vec!["a.ts".to_owned(), "b.ts".to_owned()]));
        state.open_file("b.ts", Some(3), Some(9));
        assert_eq!((state.get().file_line, state.get().file_line_end), (Some(3), Some(9)));
        state.close_file("a.ts");
        assert_eq!((state.get().file_path.as_deref(), state.get().file_line), (Some("b.ts"), Some(3)));
        state.close_file("b.ts");
        assert_eq!((state.get().file_path, state.get().show_tree, state.get().open_files), (None, true, Some(Vec::new())));
    }
}
