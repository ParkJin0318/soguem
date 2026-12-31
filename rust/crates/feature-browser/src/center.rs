use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use indexmap::{IndexMap, IndexSet};
use jskit::regex::RegexExt;
use jskit::rt::{self, Deferred, LocalFuture, Timer};
use jskit::{Result, Value, bail, err, json, num, re, text, time};
use serde::Serialize;
use server_data::sys;
use server_host::{StreamPeer, StreamSession};
use shared_base::{error_message, t};
use shared_protocol::{
    BROWSER_DOMAINS_TOPIC, BROWSER_STATUS_TOPIC, BrowserDomainsValue, BrowserInput, BrowserPickedElement, BrowserReadiness, BrowserSessionValue,
    BrowserStatusValue, BrowserTabView, EMPTY_BROWSER_SESSION, browser_open_topic, browser_session_topic, host_of, is_loopback_host, is_trusted_url,
    parse_browser_input,
};

use crate::binary::{AGENT_BROWSER_VERSION, sha1_hex};
use crate::cli::{BrowserEnvelope, BrowserRunning, BrowserUnavailable};
use crate::relay::{BrowserConnect, Relay, default_connect};

pub const HOST_SESSION: &str = "host";
const PICK_TIMEOUT_MS: u64 = 120_000;
const PICK_POLL_MS: u64 = 250;
const VIEWPORT_SETTLE_MS: u64 = 150;

pub fn session_name(session_id: &str) -> String {
    format!("s{}", &sha1_hex(session_id)[..10])
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabRecord {
    pub target_id: String,
    pub tab_id: String,
    pub title: String,
    pub url: String,
    pub active: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BrowserParts {
    pub binary: bool,
    pub chrome: bool,
}

#[derive(Clone)]
pub struct BrowserDomains {
    pub load: Rc<dyn Fn() -> Result<Vec<String>>>,
    pub save: Rc<dyn Fn(&[String]) -> Result<()>>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BrowserTimeouts {
    pub pick_ms: Option<u64>,
    pub poll_ms: Option<u64>,
    pub viewport_ms: Option<u64>,
}

pub type Announce = Rc<dyn Fn(&str, &Value)>;

pub struct BrowserCenterInit {
    pub cli: Rc<dyn BrowserRunning>,
    pub publish: Announce,
    pub emit: Announce,
    pub readiness: Rc<dyn Fn() -> BrowserParts>,
    pub profile: String,
    pub shots: String,
    pub socket_directory: String,
    pub domains: BrowserDomains,
    pub connect: Option<BrowserConnect>,
    pub timeouts: BrowserTimeouts,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub width: f64,
    pub height: f64,
    pub scale: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct BrowserRunOptions {
    pub timeout: Option<f64>,
    pub needs_tab: bool,
    pub refresh: bool,
}

impl Default for BrowserRunOptions {
    fn default() -> Self {
        Self { timeout: None, needs_tab: true, refresh: true }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BrowserOpenOptions {
    pub new_tab: bool,
    pub reveal: bool,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct BrowserScreenshotOptions {
    pub full: bool,
    pub annotate: bool,
}

#[derive(Clone, Debug)]
pub struct BrowserScreenshot {
    pub reply: BrowserEnvelope,
    pub image: Option<String>,
}

pub(crate) struct SessionState {
    id: String,
    name: String,
    owned: RefCell<IndexSet<String>>,
    tabs: RefCell<Vec<TabRecord>>,
    starting: Cell<bool>,
    error: RefCell<Option<String>>,
    viewport: Cell<Option<Viewport>>,
    viewport_timer: RefCell<Option<Timer>>,
    live: RefCell<Option<String>>,
    queue: RefCell<Deferred<()>>,
    relay: RefCell<Option<Rc<Relay>>>,
    pick_generation: Cell<u64>,
    disposed: Cell<bool>,
}

impl SessionState {
    pub(crate) fn disposed(&self) -> bool {
        self.disposed.get()
    }

    fn active(&self) -> Option<TabRecord> {
        self.tabs.borrow().iter().find(|tab| tab.active).cloned()
    }

    fn homeless(&self) -> bool {
        self.owned.borrow().is_empty()
    }

    fn clear_viewport_timer(&self) {
        if let Some(timer) = self.viewport_timer.take() {
            timer.clear();
        }
    }
}

#[derive(Clone, Debug)]
struct Host {
    cdp: String,
    target_id: Option<String>,
}

const PICK_INSTALL: &str = r##"(() => {
  const previous = window.__soguemPickStop; if (previous) previous();
  const box = document.createElement('div');
  box.style.cssText = 'position:fixed;pointer-events:none;z-index:2147483647;border:2px solid #d97757;background:rgba(217,119,87,.12);border-radius:3px;transition:all .05s;left:-9999px';
  document.documentElement.appendChild(box);
  const selectorOf = (element) => {
    if (element.id) return '#' + CSS.escape(element.id);
    const parts = [];
    let node = element;
    while (node && node.nodeType === 1 && parts.length < 5) {
      let part = node.tagName.toLowerCase();
      if (node.getAttribute('data-testid')) { parts.unshift(part + '[data-testid="' + node.getAttribute('data-testid') + '"]'); break; }
      const parent = node.parentElement;
      if (parent) { const same = [...parent.children].filter((child) => child.tagName === node.tagName); if (same.length > 1) part += ':nth-of-type(' + (same.indexOf(node) + 1) + ')'; }
      parts.unshift(part);
      node = parent;
    }
    return parts.join(' > ');
  };
  const move = (event) => { const r = event.target.getBoundingClientRect(); Object.assign(box.style, { left: r.left + 'px', top: r.top + 'px', width: r.width + 'px', height: r.height + 'px' }); };
  const stop = (result) => { document.removeEventListener('mousemove', move, true); document.removeEventListener('click', click, true); document.removeEventListener('mousedown', swallow, true); document.removeEventListener('keydown', key, true); box.remove(); window.__soguemPickStop = undefined; window.__soguemPick = result; };
  const swallow = (event) => { event.preventDefault(); event.stopPropagation(); };
  const click = (event) => { swallow(event); const element = event.target; stop({ state: 'done', value: { selector: selectorOf(element), html: element.outerHTML.slice(0, 2000), text: (element.innerText || '').slice(0, 400) } }); };
  const key = (event) => { if (event.key === 'Escape') { swallow(event); stop({ state: 'cancel' }); } };
  document.addEventListener('mousemove', move, true);
  document.addEventListener('mousedown', swallow, true);
  document.addEventListener('click', click, true);
  document.addEventListener('keydown', key, true);
  window.__soguemPick = { state: 'picking' };
  window.__soguemPickStop = () => stop({ state: 'cancel' });
  return true;
})()"##;

const PICK_POLL: &str = r##"(() => { const pick = window.__soguemPick; if (!pick) return { state: 'gone' }; if (pick.state !== 'picking') delete window.__soguemPick; return pick; })()"##;
const PICK_STOP: &str = r##"(() => { if (window.__soguemPickStop) window.__soguemPickStop(); delete window.__soguemPick; return true; })()"##;

fn host_gone(reply: &BrowserEnvelope) -> bool {
    !reply.success
        && re!(r"(?i)CDP connection failed|CDP WebSocket connect failed|Connection refused|Browser not launched|browser has disconnected")
            .test(reply.error.as_deref().unwrap_or(""))
}

fn tab_gone(reply: &BrowserEnvelope) -> bool {
    !reply.success && (reply.code.as_deref() == Some("tab_gone") || re!(r"^tab_gone(?![0-9A-Za-z_])").test(reply.error.as_deref().unwrap_or("")))
}

fn read_tabs(value: Option<&Value>) -> Vec<TabRecord> {
    let written = |entry: &Value, name: &str| entry.get(name).and_then(Value::as_str).map(str::to_owned);
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let target_id = written(entry, "targetId")?;
            let tab_id = written(entry, "tabId")?;
            if entry.get("type").is_some_and(|kind| kind != "page") {
                return None;
            }
            Some(TabRecord {
                target_id,
                tab_id,
                title: written(entry, "title").unwrap_or_default(),
                url: written(entry, "url").unwrap_or_default(),
                active: entry.get("active") == Some(&Value::Bool(true)),
            })
        })
        .collect()
}

fn tab_number(tab: &TabRecord) -> f64 {
    num::parse_int(tab.tab_id.trim_start_matches(|c: char| !c.is_ascii_digit())).unwrap_or(0.0)
}

fn owned_args(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

fn session_args(state: &SessionState, host: &Host, args: &[String]) -> Vec<String> {
    let mut all = owned_args(&["--session", &state.name, "--cdp", &host.cdp, "--pin-tab"]);
    all.extend_from_slice(args);
    all
}

fn viewport_args(viewport: Viewport) -> Vec<String> {
    let side = |length: f64| num::to_string(num::round(length));
    owned_args(&["set", "viewport", &side(viewport.width), &side(viewport.height), &num::to_string(viewport.scale)])
}

pub struct BrowserCenter {
    me: Weak<BrowserCenter>,
    init: BrowserCenterInit,
    connect: BrowserConnect,
    host: RefCell<Option<Host>>,
    host_launch: RefCell<Option<Deferred<Result<Host>>>>,
    failure: RefCell<Option<String>>,
    sessions: RefCell<IndexMap<String, Rc<SessionState>>>,
    domain_list: RefCell<Vec<String>>,
    closed: Cell<bool>,
}

impl BrowserCenter {
    pub fn new(init: BrowserCenterInit) -> Result<Rc<Self>> {
        let domains = (init.domains.load)()?;
        let connect = init.connect.clone().unwrap_or_else(|| Rc::new(default_connect));
        Ok(Rc::new_cyclic(|me| Self {
            me: me.clone(),
            init,
            connect,
            host: RefCell::default(),
            host_launch: RefCell::default(),
            failure: RefCell::default(),
            sessions: RefCell::default(),
            domain_list: RefCell::new(domains),
            closed: Cell::new(false),
        }))
    }

    fn me(&self) -> Rc<Self> {
        self.me.upgrade().expect("a center in use is alive")
    }

    fn announce<T: Serialize>(&self, topic: &str, value: &T) {
        (self.init.publish)(topic, &json::to_value(value));
    }

    pub fn status(&self) -> BrowserStatusValue {
        let ready = (self.init.readiness)();
        let missing = |title: String| BrowserStatusValue {
            state: BrowserReadiness::Missing,
            title: Some(title),
            detail: Some(t!("Install the built-in browser from the setup status in Settings.")),
            version: None,
        };
        if !ready.binary {
            return missing(t!("agent-browser isn't installed"));
        }
        if !ready.chrome {
            return missing(t!("Chrome for Testing isn't installed"));
        }
        let version = Some(AGENT_BROWSER_VERSION.to_owned());
        match self.failure.borrow().clone() {
            Some(failure) => {
                BrowserStatusValue { state: BrowserReadiness::Failed, title: Some(t!("Couldn't start the browser")), detail: Some(failure), version }
            }
            None => BrowserStatusValue { state: BrowserReadiness::Ready, title: None, detail: None, version },
        }
    }

    pub fn available(&self) -> bool {
        self.status().state != BrowserReadiness::Missing
    }

    pub fn refresh_status(&self) -> BrowserStatusValue {
        self.failure.replace(None);
        let status = self.status();
        self.announce(BROWSER_STATUS_TOPIC, &status);
        self.announce(BROWSER_DOMAINS_TOPIC, &BrowserDomainsValue { hosts: self.domains() });
        status
    }

    pub fn domains(&self) -> Vec<String> {
        self.domain_list.borrow().clone()
    }

    pub fn allow_domain(&self, host: &str, allow: bool) -> Result<()> {
        let normalized = text::trim(host).to_lowercase();
        if normalized.is_empty() || is_loopback_host(&normalized) {
            return Ok(());
        }
        let mut hosts: IndexSet<String> = self.domains().into_iter().collect();
        if allow {
            hosts.insert(normalized);
        } else {
            hosts.shift_remove(&normalized);
        }
        let mut hosts: Vec<String> = hosts.into_iter().collect();
        hosts.sort_by(|a, b| text::compare(a, b));
        self.domain_list.replace(hosts.clone());
        (self.init.domains.save)(&hosts)?;
        self.announce(BROWSER_DOMAINS_TOPIC, &BrowserDomainsValue { hosts });
        for state in self.states() {
            self.publish(&state);
        }
        Ok(())
    }

    fn states(&self) -> Vec<Rc<SessionState>> {
        self.sessions.borrow().values().cloned().collect()
    }

    fn known(&self, session_id: &str) -> Option<Rc<SessionState>> {
        self.sessions.borrow().get(session_id).cloned()
    }

    pub fn trusted(&self, session_id: &str) -> bool {
        self.active_tab(session_id).is_none_or(|active| self.trusted_url(&active.url))
    }

    pub fn trusted_url(&self, url: &str) -> bool {
        is_trusted_url(url, &self.domain_list.borrow())
    }

    pub fn tabs(&self, session_id: &str) -> Vec<TabRecord> {
        self.known(session_id).map(|state| state.tabs.borrow().clone()).unwrap_or_default()
    }

    pub fn active_tab(&self, session_id: &str) -> Option<TabRecord> {
        let tabs = self.tabs(session_id);
        tabs.iter().find(|tab| tab.active).or(tabs.last()).cloned()
    }

    pub fn session(&self, session_id: &str) -> BrowserSessionValue {
        self.known(session_id).map_or_else(|| EMPTY_BROWSER_SESSION.clone(), |state| self.view(&state))
    }

    pub fn retain(&self, ids: &IndexSet<String>) {
        let gone: Vec<Rc<SessionState>> = self.states().into_iter().filter(|state| !ids.contains(&state.id)).collect();
        for state in gone {
            self.sessions.borrow_mut().shift_remove(&state.id);
            self.dispose(&state);
        }
    }

    pub fn sweep(&self) -> LocalFuture<Result<()>> {
        let me = self.me();
        rt::boxed(async move {
            if (me.init.readiness)().binary {
                let _ = me.init.cli.run(owned_args(&["close", "--all"]), Some(30.0)).await;
            }
            if !me.init.socket_directory.is_empty() {
                sys::remove(&me.init.socket_directory)?;
            }
            Ok(())
        })
    }

    pub fn close(&self) -> LocalFuture<Result<()>> {
        self.closed.set(true);
        for state in self.states() {
            state.disposed.set(true);
            let relay = state.relay.borrow().clone();
            if let Some(relay) = relay {
                relay.stop();
            }
            state.clear_viewport_timer();
        }
        self.sessions.borrow_mut().clear();
        self.host.replace(None);
        self.sweep()
    }

    pub fn run(&self, session_id: &str, args: Vec<String>, options: BrowserRunOptions) -> LocalFuture<Result<BrowserEnvelope>> {
        self.queued(session_id, move |me, state| async move {
            let reply = me.attempt(&state, &args, options.timeout, options.needs_tab).await?;
            if options.refresh {
                let _ = me.refresh_tabs(&state).await;
            }
            Ok(reply)
        })
    }

    pub fn open(&self, session_id: &str, url: &str, options: BrowserOpenOptions) -> LocalFuture<Result<BrowserEnvelope>> {
        let url = url.to_owned();
        let opened = self.queued(session_id, move |me, state| async move {
            let result = if options.new_tab || state.homeless() {
                me.new_tab(&state, &url).await?
            } else {
                me.attempt(&state, &owned_args(&["open", "--", &url]), None, true).await?
            };
            let _ = me.refresh_tabs(&state).await;
            Ok(result)
        });
        let (me, topic) = (self.me(), browser_open_topic(session_id));
        let done = rt::start(async move {
            let reply = opened.await?;
            if reply.success && options.reveal {
                (me.init.emit)(&topic, &Value::Null);
            }
            Ok(reply)
        });
        rt::boxed(async move { done.wait().await })
    }

    pub fn select(&self, session_id: &str, tab: &str) -> LocalFuture<Result<BrowserEnvelope>> {
        let tab = tab.to_owned();
        self.queued(session_id, move |me, state| async move {
            let record = me.owned_tab(&state, &tab)?;
            let reply = me.attempt(&state, &owned_args(&["tab", &record.tab_id]), None, false).await?;
            let _ = me.refresh_tabs(&state).await;
            Ok(reply)
        })
    }

    pub fn close_tab(&self, session_id: &str, tab: &str) -> LocalFuture<Result<BrowserEnvelope>> {
        let tab = tab.to_owned();
        self.queued(session_id, move |me, state| async move {
            let record = me.owned_tab(&state, &tab)?;
            let reply = me.attempt(&state, &owned_args(&["tab", "close", &record.tab_id]), None, false).await?;
            if reply.success {
                state.owned.borrow_mut().shift_remove(&record.target_id);
                state.tabs.borrow_mut().retain(|each| each.target_id != record.target_id);
                let next = state.tabs.borrow().last().cloned();
                if let Some(next) = next.filter(|_| record.active) {
                    me.attempt(&state, &owned_args(&["tab", &next.tab_id]), None, false).await?;
                }
            }
            let _ = me.refresh_tabs(&state).await;
            Ok(reply)
        })
    }

    pub fn set_viewport(&self, session_id: &str, viewport: Viewport, settle: bool) -> Result<()> {
        let state = self.state(session_id)?;
        state.viewport.set(Some(viewport));
        state.clear_viewport_timer();
        let (me, target) = (self.me(), state.clone());
        let apply = move || {
            target.viewport_timer.replace(None);
            if target.disposed() || target.homeless() {
                return;
            }
            let (center, state) = (me.clone(), target.clone());
            me.lock(&target, async move { center.attempt(&state, &viewport_args(viewport), None, false).await });
        };
        if settle {
            let timer = rt::set_timeout(self.init.timeouts.viewport_ms.unwrap_or(VIEWPORT_SETTLE_MS), apply);
            state.viewport_timer.replace(Some(timer));
        } else {
            apply();
        }
        Ok(())
    }

    pub fn pick(&self, session_id: &str) -> LocalFuture<Result<Option<BrowserPickedElement>>> {
        let state = match self.state(session_id) {
            Ok(state) => state,
            Err(error) => return rt::ready(Err(error)),
        };
        let generation = state.pick_generation.get() + 1;
        state.pick_generation.set(generation);
        let quiet = BrowserRunOptions { refresh: false, ..BrowserRunOptions::default() };
        let install = self.run(session_id, owned_args(&["eval", PICK_INSTALL]), quiet);
        let (me, session_id) = (self.me(), session_id.to_owned());
        let done = rt::start(async move {
            let installed = install.await?;
            if !installed.success {
                return Err(err!("{}", installed.error.unwrap_or_else(|| t!("Couldn't start picking an element."))));
            }
            let timeouts = me.init.timeouts;
            let deadline = time::now_ms() + timeouts.pick_ms.unwrap_or(PICK_TIMEOUT_MS) as i64;
            while time::now_ms() < deadline && generation == state.pick_generation.get() && !state.disposed() {
                rt::sleep(timeouts.poll_ms.unwrap_or(PICK_POLL_MS)).await;
                let polled = me.run(&session_id, owned_args(&["eval", PICK_POLL]), quiet).await?;
                let result = polled.field("result").filter(|result| polled.success && (result.is_object() || result.is_array()));
                let Some(result) = result else { return Ok(None) };
                match result.get("state").and_then(Value::as_str) {
                    Some("gone" | "cancel") => return Ok(None),
                    Some("done") => {
                        let written = |name: &str| result.get("value").and_then(|value| value.get(name)).and_then(Value::as_str).unwrap_or_default().to_owned();
                        return Ok(Some(BrowserPickedElement {
                            url: me.active_tab(&session_id).map(|tab| tab.url).unwrap_or_default(),
                            selector: written("selector"),
                            html: written("html"),
                            text: written("text"),
                        }));
                    }
                    _ => {}
                }
            }
            let _ = me.run(&session_id, owned_args(&["eval", PICK_STOP]), quiet).await;
            Ok(None)
        });
        rt::boxed(async move { done.wait().await })
    }

    pub fn screenshot(&self, session_id: &str, options: BrowserScreenshotOptions) -> LocalFuture<Result<BrowserScreenshot>> {
        if let Err(error) = sys::mkdir_all(&self.init.shots) {
            return rt::ready(Err(error));
        }
        let path = sys::join(&[&self.init.shots, &format!("{}.png", uuid::Uuid::new_v4())]);
        let mut args = owned_args(&["screenshot", &path]);
        if options.full {
            args.push("--full".to_owned());
        }
        if options.annotate {
            args.push("--annotate".to_owned());
        }
        let taken = self.run(session_id, args, BrowserRunOptions { refresh: false, ..BrowserRunOptions::default() });
        let done = rt::start(async move {
            let shot = match taken.await {
                Ok(reply) if reply.success => sys::read_bytes(&path).map(|bytes| BrowserScreenshot { reply, image: Some(BASE64_STANDARD.encode(bytes)) }),
                Ok(reply) => Ok(BrowserScreenshot { reply, image: None }),
                Err(error) => Err(error),
            };
            sys::remove_file(&path)?;
            shot
        });
        rt::boxed(async move { done.wait().await })
    }

    pub fn open_screen(&self, params: &IndexMap<String, String>, peer: Rc<dyn StreamPeer>) -> Result<Rc<dyn StreamSession>> {
        let state = params.get("session").and_then(|id| self.known(id)).filter(|state| !state.disposed());
        let Some(state) = state else { bail!("{}", t!("This session has no browser.")) };
        let relay = state.relay.borrow_mut().get_or_insert_with(|| Relay::new(self.me.clone(), Rc::downgrade(&state), self.connect.clone())).clone();
        relay.add(peer.clone());
        Ok(Rc::new(ScreenSession { center: self.me(), state, relay, peer }))
    }

    pub(crate) async fn stream_port(&self, state: &Rc<SessionState>) -> Result<Option<f64>> {
        let ask = |verb: &'static str| {
            let (me, target) = (self.me(), state.clone());
            self.lock(state, async move { me.attempt(&target, &owned_args(&["stream", verb]), None, true).await }).wait()
        };
        let reply = ask("status").await?;
        if reply.success
            && reply.field("enabled") == Some(&Value::Bool(true))
            && let Some(port) = reply.number("port")
        {
            return Ok(Some(port));
        }
        let enabled = ask("enable").await?;
        Ok(enabled.number("port").filter(|_| enabled.success))
    }

    pub(crate) fn apply_tabs(&self, state: &Rc<SessionState>, raw: Option<&Value>) {
        self.adopt(state, &read_tabs(raw));
        self.publish(state);
        let host = self.host.borrow().clone();
        let Some((host, active)) = host.zip(state.active()) else { return };
        if state.live.borrow().as_ref() != Some(&active.target_id) {
            let (me, target) = (self.me(), state.clone());
            self.lock(state, async move { me.keep_live(&target, &host).await });
        }
    }

    pub(crate) fn apply_url(&self, state: &Rc<SessionState>, url: &str) {
        {
            let mut tabs = state.tabs.borrow_mut();
            let Some(active) = tabs.iter_mut().find(|tab| tab.active && tab.url != url) else { return };
            active.url = url.to_owned();
        }
        self.publish(state);
    }

    fn input(&self, state: &Rc<SessionState>, input: BrowserInput) {
        if let BrowserInput::Viewport { width, height, scale } = input {
            let _ = self.set_viewport(&state.id, Viewport { width: width as f64, height: height as f64, scale: scale.0 }, true);
            return;
        }
        let relay = state.relay.borrow().clone();
        if let Some(relay) = relay {
            relay.forward(&input);
        }
    }

    fn state(&self, session_id: &str) -> Result<Rc<SessionState>> {
        if self.closed.get() {
            bail!("{}", t!("The browser has shut down."));
        }
        let mut sessions = self.sessions.borrow_mut();
        let state = sessions.entry(session_id.to_owned()).or_insert_with(|| {
            Rc::new(SessionState {
                id: session_id.to_owned(),
                name: session_name(session_id),
                owned: RefCell::default(),
                tabs: RefCell::default(),
                starting: Cell::new(false),
                error: RefCell::default(),
                viewport: Cell::new(None),
                viewport_timer: RefCell::default(),
                live: RefCell::default(),
                queue: RefCell::new(Deferred::resolved(())),
                relay: RefCell::default(),
                pick_generation: Cell::new(0),
                disposed: Cell::new(false),
            })
        });
        Ok(state.clone())
    }

    fn lock<T: Clone + 'static>(&self, state: &Rc<SessionState>, work: impl Future<Output = Result<T>> + 'static) -> Deferred<Result<T>> {
        let done = Deferred::new();
        let before = state.queue.replace(done.clone());
        rt::start(async move {
            before.wait().await;
            let result = rt::caught(work).await.and_then(|result| result);
            done.resolve(());
            result
        })
    }

    fn queued<F, W>(&self, session_id: &str, work: F) -> LocalFuture<Result<BrowserEnvelope>>
    where
        F: FnOnce(Rc<Self>, Rc<SessionState>) -> W,
        W: Future<Output = Result<BrowserEnvelope>> + 'static,
    {
        match self.state(session_id) {
            Ok(state) => {
                let done = self.lock(&state, work(self.me(), state.clone()));
                rt::boxed(async move { done.wait().await })
            }
            Err(error) => rt::ready(Err(error)),
        }
    }

    fn owned_tab(&self, state: &SessionState, tab: &str) -> Result<TabRecord> {
        let record = state.tabs.borrow().iter().find(|each| each.target_id == tab || each.tab_id == tab).cloned();
        record.ok_or_else(|| err!("이 세션의 탭이 아닙니다: {tab}. browser_tabs 로 탭을 다시 읽어 주십시오."))
    }

    async fn ask(&self, state: &SessionState, host: &Host, args: &[&str]) -> Result<BrowserEnvelope> {
        self.init.cli.run(session_args(state, host, &owned_args(args)), None).await
    }

    async fn attempt(&self, state: &Rc<SessionState>, args: &[String], timeout: Option<f64>, needs_tab: bool) -> Result<BrowserEnvelope> {
        let mut retried = false;
        loop {
            let host = self.host_for(state).await?;
            if needs_tab && state.homeless() {
                let opened = self.new_tab_with(state, &host, "about:blank").await?;
                if !opened.success && !retried && host_gone(&opened) {
                    self.drop_host();
                    retried = true;
                    continue;
                }
                if !opened.success {
                    return Ok(opened);
                }
            }
            let reply = self.init.cli.run(session_args(state, &host, args), timeout).await?;
            if reply.success || retried {
                return Ok(reply);
            }
            if host_gone(&reply) {
                self.drop_host();
            } else if tab_gone(&reply) {
                self.rebind(state, &host).await?;
                if !needs_tab && state.homeless() {
                    return Ok(reply);
                }
            } else {
                return Ok(reply);
            }
            retried = true;
        }
    }

    async fn new_tab(&self, state: &Rc<SessionState>, url: &str) -> Result<BrowserEnvelope> {
        let host = self.host_for(state).await?;
        let reply = self.new_tab_with(state, &host, url).await?;
        if !host_gone(&reply) {
            return Ok(reply);
        }
        self.drop_host();
        let host = self.host_for(state).await?;
        self.new_tab_with(state, &host, url).await
    }

    async fn new_tab_with(&self, state: &Rc<SessionState>, host: &Host, url: &str) -> Result<BrowserEnvelope> {
        let reply = self.ask(state, host, &["tab", "new", "--", url]).await?;
        if let Some(target_id) = reply.text("targetId").filter(|_| reply.success) {
            state.owned.borrow_mut().insert(target_id.to_owned());
            {
                let mut tabs = state.tabs.borrow_mut();
                tabs.iter_mut().for_each(|tab| tab.active = false);
                tabs.push(TabRecord {
                    target_id: target_id.to_owned(),
                    tab_id: reply.text("tabId").unwrap_or_default().to_owned(),
                    title: String::new(),
                    url: reply.text("url").unwrap_or(url).to_owned(),
                    active: true,
                });
            }
            if let Some(viewport) = state.viewport.get() {
                let _ = self.init.cli.run(session_args(state, host, &viewport_args(viewport)), None).await;
            }
            self.publish(state);
        }
        Ok(reply)
    }

    async fn rebind(&self, state: &Rc<SessionState>, host: &Host) -> Result<()> {
        let listed = self.ask(state, host, &["tab", "list"]).await?;
        let mut alive = read_tabs(listed.field("tabs").filter(|_| listed.success));
        alive.retain(|tab| state.owned.borrow().contains(&tab.target_id));
        state.owned.replace(alive.iter().map(|tab| tab.target_id.clone()).collect());
        state.tabs.replace(alive.clone());
        if let Some(next) = alive.last() {
            self.ask(state, host, &["tab", &next.tab_id]).await?;
        }
        self.publish(state);
        Ok(())
    }

    async fn refresh_tabs(&self, state: &Rc<SessionState>) -> Result<()> {
        let host = self.host.borrow().clone();
        let Some(host) = host.filter(|_| !state.homeless()) else {
            self.publish(state);
            return Ok(());
        };
        let listed = self.ask(state, &host, &["tab", "list"]).await?;
        if listed.success {
            self.adopt(state, &read_tabs(listed.field("tabs")));
        }
        self.publish(state);
        self.keep_live(state, &host).await
    }

    async fn keep_live(&self, state: &Rc<SessionState>, host: &Host) -> Result<()> {
        let live = state.live.borrow().clone();
        let Some(active) = state.active().filter(|active| live.as_ref() != Some(&active.target_id)) else { return Ok(()) };
        let previous = state.tabs.borrow().iter().find(|tab| live.as_ref() == Some(&tab.target_id)).cloned();
        let reply = self.ask(state, host, &["tab", "keep", "live", &active.tab_id]).await?;
        if !reply.success {
            return Ok(());
        }
        state.live.replace(Some(active.target_id));
        if let Some(previous) = previous {
            let _ = self.ask(state, host, &["tab", "keep", "throttled", &previous.tab_id]).await;
        }
        Ok(())
    }

    fn adopt(&self, state: &Rc<SessionState>, listed: &[TabRecord]) {
        let others: IndexSet<String> =
            self.states().iter().filter(|other| !Rc::ptr_eq(other, state)).flat_map(|other| other.owned.borrow().iter().cloned().collect::<Vec<_>>()).collect();
        let hosted = self.host.borrow().as_ref().and_then(|host| host.target_id.clone());
        let mut owned = state.owned.borrow_mut();
        for tab in listed {
            if tab.active && !others.contains(&tab.target_id) && hosted.as_ref() != Some(&tab.target_id) {
                owned.insert(tab.target_id.clone());
            }
        }
        owned.retain(|id| listed.iter().any(|tab| &tab.target_id == id));
        let mut tabs: Vec<TabRecord> = listed.iter().filter(|tab| owned.contains(&tab.target_id)).cloned().collect();
        tabs.sort_by(|a, b| tab_number(a).total_cmp(&tab_number(b)));
        state.tabs.replace(tabs);
    }

    async fn host_for(&self, state: &Rc<SessionState>) -> Result<Host> {
        let host = self.host.borrow().clone();
        if let Some(host) = host {
            return Ok(host);
        }
        state.starting.set(true);
        self.publish(state);
        let host = self.ensure_host().await;
        state.error.replace(host.as_ref().err().map(error_message));
        state.starting.set(false);
        self.publish(state);
        host
    }

    async fn ensure_host(&self) -> Result<Host> {
        let launch = {
            let mut launch = self.host_launch.borrow_mut();
            launch
                .get_or_insert_with(|| {
                    let me = self.me();
                    rt::start(async move { rt::caught(me.launch_host()).await.flatten() })
                })
                .clone()
        };
        let host = launch.wait().await;
        match &host {
            Ok(host) => {
                self.host.replace(Some(host.clone()));
                if self.failure.take().is_some() {
                    self.announce(BROWSER_STATUS_TOPIC, &self.status());
                }
            }
            Err(error) if !error.is::<BrowserUnavailable>() => {
                self.failure.replace(Some(error_message(error)));
                self.announce(BROWSER_STATUS_TOPIC, &self.status());
            }
            Err(_) => {}
        }
        self.host_launch.replace(None);
        host
    }

    async fn launch_host(&self) -> Result<Host> {
        sys::mkdir_all(&self.init.profile)?;
        sys::mkdir_all_with_mode(&self.init.socket_directory, 0o700)?;
        let args =
            ["--session", HOST_SESSION, "--profile", &self.init.profile, "--idle-timeout", "0", "--hide-scrollbars", "false", "open", "--", "about:blank"];
        let opened = self.init.cli.run(owned_args(&args), Some(90.0)).await?;
        if !opened.success {
            bail!("{}", opened.error.unwrap_or_else(|| t!("Couldn't start the browser.")));
        }
        let address = self.init.cli.run(owned_args(&["--session", HOST_SESSION, "get", "cdp-url"]), None).await?;
        let Some(cdp) = address.text("cdpUrl").filter(|_| address.success) else {
            bail!("{}", address.error.unwrap_or_else(|| t!("Couldn't read the browser's CDP address.")));
        };
        Ok(Host { cdp: cdp.to_owned(), target_id: opened.text("targetId").map(str::to_owned) })
    }

    fn drop_host(&self) {
        self.host.replace(None);
        for state in self.states() {
            state.owned.borrow_mut().clear();
            state.tabs.borrow_mut().clear();
            state.live.replace(None);
            let relay = state.relay.borrow().clone();
            if let Some(relay) = relay {
                relay.reconnect();
            }
            self.publish(&state);
        }
    }

    fn dispose(&self, state: &Rc<SessionState>) {
        state.disposed.set(true);
        state.pick_generation.set(state.pick_generation.get() + 1);
        let relay = state.relay.borrow().clone();
        if let Some(relay) = relay {
            relay.stop();
        }
        state.clear_viewport_timer();
        let (me, target) = (self.me(), state.clone());
        self.lock(state, async move {
            let host = me.host.borrow().clone();
            if let Some(host) = host {
                let tabs = target.tabs.borrow().clone();
                for tab in tabs.iter().rev() {
                    let _ = me.ask(&target, &host, &["tab", "close", &tab.tab_id]).await;
                }
            }
            let _ = me.init.cli.run(owned_args(&["--session", &target.name, "close"]), None).await;
            me.clear_sockets(&target.name);
            Ok(())
        });
    }

    fn clear_sockets(&self, name: &str) {
        let prefix = format!("{name}.");
        for file in sys::read_dir(&self.init.socket_directory).into_iter().flatten().filter(|file| file.starts_with(&prefix)) {
            if sys::remove_file(&sys::join(&[&self.init.socket_directory, &file])).is_err() {
                return;
            }
        }
    }

    fn view(&self, state: &SessionState) -> BrowserSessionValue {
        let tabs = state.tabs.borrow();
        let active = tabs.iter().position(|tab| tab.active).or(tabs.len().checked_sub(1));
        let url = active.map(|at| tabs[at].url.as_str());
        BrowserSessionValue {
            tabs: tabs
                .iter()
                .enumerate()
                .map(|(at, tab)| BrowserTabView { id: tab.target_id.clone(), title: tab.title.clone(), url: tab.url.clone(), active: Some(at) == active })
                .collect(),
            starting: state.starting.get(),
            trusted: url.is_none_or(|url| self.trusted_url(url)),
            host: url.and_then(host_of).filter(|host| !is_loopback_host(host)),
            error: state.error.borrow().clone(),
        }
    }

    fn publish(&self, state: &SessionState) {
        if state.disposed() {
            return;
        }
        self.announce(&browser_session_topic(&state.id), &self.view(state));
    }
}

struct ScreenSession {
    center: Rc<BrowserCenter>,
    state: Rc<SessionState>,
    relay: Rc<Relay>,
    peer: Rc<dyn StreamPeer>,
}

impl StreamSession for ScreenSession {
    fn message(&self, text: &str) {
        if let Some(input) = parse_browser_input(text) {
            self.center.input(&self.state, input);
        }
    }

    fn close(&self) {
        self.relay.remove(&self.peer);
    }
}
