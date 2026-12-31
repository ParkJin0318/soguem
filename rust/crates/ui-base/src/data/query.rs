use std::cell::Cell;
use std::rc::Rc;

use dioxus::prelude::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use super::host::use_core;
use crate::effect::use_layout;
use crate::scope::ScopeHandle;
use crate::timer::use_timer;

struct QueryState<T> {
    key: Option<String>,
    data: Option<T>,
    version: u64,
    error: Option<String>,
    loading: bool,
}

impl<T> QueryState<T> {
    fn empty(key: Option<String>, loading: bool) -> Self {
        QueryState { key, data: None, version: 0, error: None, loading }
    }
}

pub struct Query<T: 'static> {
    state: Signal<QueryState<T>>,
    key: CopyValue<Option<String>>,
    tick: Signal<u32>,
}

impl<T: 'static> Clone for Query<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for Query<T> {}

impl<T: 'static> PartialEq for Query<T> {
    fn eq(&self, other: &Self) -> bool {
        self.state == other.state
    }
}

impl<T: 'static> Query<T> {
    pub fn with<R>(&self, read: impl FnOnce(Option<&T>) -> R) -> R {
        let state = self.state.read();
        let current = state.key == *self.key.read();
        read(state.data.as_ref().filter(|_| current))
    }

    pub fn data(&self) -> Option<T>
    where
        T: Clone,
    {
        self.with(|data| data.cloned())
    }

    pub fn version(&self) -> u64 {
        let state = self.state.read();
        if state.data.is_some() && state.key == *self.key.read() { state.version } else { 0 }
    }

    pub fn error(&self) -> Option<String> {
        self.state.read().error.clone()
    }

    pub fn loading(&self) -> bool {
        self.state.read().loading
    }

    pub fn refetch(&self) {
        let mut tick = self.tick;
        tick += 1;
    }
}

pub fn use_query<T: DeserializeOwned + 'static>(name: impl AsRef<str>, args: Option<impl Serialize>) -> Query<T> {
    use_query_with(name, args, ())
}

pub fn use_query_with<T: DeserializeOwned + 'static>(name: impl AsRef<str>, args: Option<impl Serialize>, deps: impl PartialEq + 'static) -> Query<T> {
    let core = use_core();
    let key = args.map(|args| jskit::json::stringify(&args));
    let mut state = use_signal(|| QueryState::<T>::empty(None, false));
    let mut current = use_hook(|| CopyValue::new(None::<String>));
    if *current.peek() != key {
        current.set(key.clone());
    }
    let tick = use_signal(|| 0u32);
    let versions = use_hook(|| Rc::new(Cell::new(0u64)));
    let name = name.as_ref().to_owned();
    use_layout((core, name.clone(), key.clone(), tick(), deps), move || {
        let Some(key) = key else {
            state.set(QueryState::empty(None, false));
            return None;
        };
        let cancelled = Rc::new(Cell::new(false));
        if state.peek().key.as_ref() == Some(&key) {
            state.write().loading = true;
        } else {
            state.set(QueryState::empty(Some(key.clone()), true));
        }
        let args: Value = serde_json::from_str(&key).unwrap_or_default();
        let (scope, stopped) = (ScopeHandle::current(), cancelled.clone());
        core.intent(&name, args, None).on_settle(move |result| {
            if stopped.get() {
                return;
            }
            let parsed = result.clone().and_then(|payload| payload.parse::<T>());
            scope.run(|| match parsed {
                Ok(data) => {
                    versions.set(versions.get() + 1);
                    state.set(QueryState { key: Some(key), data: Some(data), version: versions.get(), error: None, loading: false });
                }
                Err(error) => {
                    let mut state = state.write();
                    state.key = Some(key);
                    state.error = Some(error.message());
                    state.loading = false;
                }
            });
        });
        Some(move || cancelled.set(true))
    });
    Query { state, key: current, tick }
}

const SEARCH_QUICK_MS: u32 = 150;
const SEARCH_SETTLED_MS: u32 = 700;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveSearchOptions {
    pub min_length: usize,
    pub enabled: bool,
}

impl Default for LiveSearchOptions {
    fn default() -> Self {
        LiveSearchOptions { min_length: 1, enabled: true }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LiveSearchState<T> {
    pub data: Option<T>,
    pub query: String,
    pub pending: bool,
    pub error: Option<String>,
}

pub fn use_live_search<T: DeserializeOwned + Clone + 'static>(
    name: impl AsRef<str>,
    text: &str,
    args: impl Serialize,
    options: LiveSearchOptions,
    deps: impl PartialEq + Clone + 'static,
) -> LiveSearchState<T> {
    let wanted = jskit::text::trim(text).to_owned();
    let enough = options.enabled && wanted.chars().count() >= options.min_length;
    let mut query = use_signal(String::new);
    let mut settled = use_signal(String::new);
    let (quick_timer, slow_timer) = (use_timer(), use_timer());
    use_layout((wanted.clone(), enough), {
        let wanted = wanted.clone();
        move || {
            if !enough {
                query.set(String::new());
                settled.set(String::new());
                return None;
            }
            let later = wanted.clone();
            quick_timer.set(SEARCH_QUICK_MS, move || query.set(wanted));
            slow_timer.set(SEARCH_SETTLED_MS, move || settled.set(later));
            Some(move || {
                quick_timer.clear();
                slow_timer.clear();
            })
        }
    });
    let (asked, last) = (query(), settled());
    let asking = enough && !asked.is_empty();
    let base = jskit::json::to_value(args);
    let request = |rerank: bool| {
        let mut request = base.as_object().cloned().unwrap_or_default();
        request.insert("query".to_owned(), asked.clone().into());
        request.insert("rerank".to_owned(), rerank.into());
        Value::Object(request)
    };
    let quick = use_query_with::<T>(name.as_ref(), asking.then(|| request(false)), deps.clone());
    let ranked = use_query_with::<T>(name.as_ref(), (asking && last == asked).then(|| request(true)), deps);
    let from_ranked = last == asked && ranked.version() > 0;
    let latest = if from_ranked { ranked } else { quick };
    let mut shown = use_signal(|| None::<(T, String)>);
    use_layout((from_ranked, latest.version()), {
        let asked = asked.clone();
        move || {
            if let Some(data) = latest.data() {
                shown.set(Some((data, asked)));
            }
        }
    });
    use_layout(enough, move || {
        if !enough && shown.peek().is_some() {
            shown.set(None);
        }
    });
    let current = shown().filter(|_| enough);
    let (data, shown_query) = current.map_or((None, String::new()), |(data, query)| (Some(data), query));
    LiveSearchState {
        data,
        query: shown_query,
        pending: enough && (wanted != asked || last != asked || quick.loading() || ranked.loading()),
        error: quick.error().or_else(|| ranked.error()),
    }
}
