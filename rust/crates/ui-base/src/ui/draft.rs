use serde::Serialize;
use serde_json::Value;

#[derive(Clone, Debug, PartialEq)]
pub struct Draft<T> {
    pub base: T,
    pub draft: T,
}

pub fn deep_equal(left: &Value, right: &Value) -> bool {
    jskit::json::equals(left, right)
}

pub fn is_dirty<T: Serialize>(state: &Draft<T>) -> bool {
    !deep_equal(&jskit::json::to_value(&state.draft), &jskit::json::to_value(&state.base))
}

pub fn adopt_saved<T: Serialize + Clone>(state: Option<&Draft<T>>, saved: T) -> Draft<T> {
    match state {
        Some(state) if is_dirty(state) => Draft { base: saved, draft: state.draft.clone() },
        _ => Draft { base: saved.clone(), draft: saved },
    }
}

pub fn edit<T: Clone>(state: &Draft<T>, change: impl FnOnce(&T) -> T) -> Draft<T> {
    Draft { base: state.base.clone(), draft: change(&state.draft) }
}
