use shared_base::nfc;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WikiHistory {
    pub current: Option<String>,
    pub back: Vec<String>,
    pub forward: Vec<String>,
}

pub fn new_wiki_history() -> WikiHistory {
    WikiHistory::default()
}

pub fn can_go_back(history: &WikiHistory) -> bool {
    !history.back.is_empty()
}

pub fn can_go_forward(history: &WikiHistory) -> bool {
    !history.forward.is_empty()
}

pub fn open_page(history: &mut WikiHistory, page_id: &str) {
    if history.current.as_deref().is_some_and(|current| nfc(page_id) == nfc(current)) {
        return;
    }
    history.back.extend(history.current.replace(page_id.to_owned()));
    history.forward.clear();
}

pub fn go_back(history: &mut WikiHistory) {
    if let Some(previous) = history.back.pop() {
        history.forward.extend(history.current.replace(previous));
    }
}

pub fn go_forward(history: &mut WikiHistory) {
    if let Some(next) = history.forward.pop() {
        history.back.extend(history.current.replace(next));
    }
}
