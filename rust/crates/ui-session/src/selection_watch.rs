use std::cell::Cell;

/// React's `onSelect` for a text field: it looks at the selection on keys and when the mouse is let go, not when text or a script moves the caret.
#[derive(Default)]
pub struct SelectionWatch {
    pressing: Cell<bool>,
    seen: Cell<Option<(i64, i64)>>,
}

impl SelectionWatch {
    pub fn forget(&self) {
        self.seen.set(None);
    }

    pub fn press(&self) {
        self.pressing.set(true);
    }

    pub fn release(&self) {
        self.pressing.set(false);
    }

    pub fn moved(&self, now: (i64, i64)) -> bool {
        !self.pressing.get() && self.seen.replace(Some(now)) != Some(now)
    }
}
