use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures::FutureExt;
use futures::future::{LocalBoxFuture, Shared};
use indexmap::IndexMap;

pub type CachedCopy<T> = Shared<LocalBoxFuture<'static, jskit::Result<T>>>;

struct Entry<T> {
    ticket: u64,
    stamp: String,
    data: CachedCopy<T>,
}

pub struct LatestCopyCache<T: Clone> {
    limit: usize,
    tickets: Cell<u64>,
    entries: Rc<RefCell<IndexMap<String, Entry<T>>>>,
}

impl<T: Clone + 'static> LatestCopyCache<T> {
    pub fn new(limit: usize) -> Self {
        LatestCopyCache { limit, tickets: Cell::new(0), entries: Rc::default() }
    }

    pub fn get(&self, key: &str, stamp: &str, load: impl FnOnce() -> LocalBoxFuture<'static, jskit::Result<T>>) -> CachedCopy<T> {
        {
            let mut entries = self.entries.borrow_mut();
            if let Some(index) = entries.get_full(key).filter(|(_, _, hit)| hit.stamp == stamp).map(|(index, _, _)| index) {
                let last = entries.len() - 1;
                entries.move_index(index, last);
                return entries[last].data.clone();
            }
        }
        let ticket = self.tickets.get();
        self.tickets.set(ticket + 1);
        let loading = load();
        let entries = Rc::downgrade(&self.entries);
        let own = key.to_owned();
        let data = async move {
            let result = loading.await;
            if let (Err(_), Some(entries)) = (&result, entries.upgrade()) {
                let mut entries = entries.borrow_mut();
                if entries.get(&own).is_some_and(|entry| entry.ticket == ticket) {
                    entries.shift_remove(&own);
                }
            }
            result
        }
        .boxed_local()
        .shared();
        let mut entries = self.entries.borrow_mut();
        entries.shift_remove(key);
        entries.insert(key.to_owned(), Entry { ticket, stamp: stamp.to_owned(), data: data.clone() });
        while entries.len() > self.limit {
            entries.shift_remove_index(0);
        }
        data
    }

    pub fn drop(&self, key: &str) {
        self.entries.borrow_mut().shift_remove(key);
    }
}
