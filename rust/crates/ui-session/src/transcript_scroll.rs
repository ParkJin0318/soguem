use std::cell::RefCell;
use std::collections::HashMap;

use indexmap::IndexMap;

pub const BOTTOM_SLACK: f64 = 80.0;

const MEMORY_LIMIT: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollBox {
    pub top: f64,
    pub height: f64,
    pub viewport: f64,
}

pub fn follows_bottom(following: bool, previous_top: f64, scroll: ScrollBox) -> bool {
    if scroll.height - scroll.top - scroll.viewport <= BOTTOM_SLACK {
        return true;
    }
    scroll.top >= previous_top && following
}

#[derive(Clone, Debug, PartialEq)]
pub struct ScrollAnchor {
    pub key: String,
    pub offset: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MeasuredRow {
    pub key: String,
    pub size: f64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TranscriptScroll {
    pub pinned: bool,
    pub top: f64,
    pub anchor: Option<ScrollAnchor>,
    pub measured: Vec<MeasuredRow>,
}

thread_local!(static MEMORY: RefCell<IndexMap<String, TranscriptScroll>> = RefCell::default());

pub fn remember_scroll(key: &str, scroll: TranscriptScroll) {
    MEMORY.with_borrow_mut(|memory| {
        memory.shift_remove(key);
        memory.insert(key.to_owned(), scroll);
        while memory.len() > MEMORY_LIMIT {
            memory.shift_remove_index(0);
        }
    });
}

pub fn recall_scroll(key: &str) -> Option<TranscriptScroll> {
    MEMORY.with_borrow(|memory| memory.get(key).cloned())
}

pub fn restored_top(scroll: &TranscriptScroll, count: usize, key_at: impl Fn(usize) -> String, estimate_at: impl Fn(usize) -> f64, margin: f64) -> f64 {
    let Some(anchor) = &scroll.anchor else { return scroll.top };
    let measured: HashMap<&str, f64> = scroll.measured.iter().map(|row| (row.key.as_str(), row.size)).collect();
    let mut start = margin;
    for index in 0..count {
        let key = key_at(index);
        let size = measured.get(key.as_str()).copied().unwrap_or_else(|| estimate_at(index));
        if key == anchor.key {
            return (start + anchor.offset.min(size)).max(0.0);
        }
        start += size;
    }
    scroll.top
}
