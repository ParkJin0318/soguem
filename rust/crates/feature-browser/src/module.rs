use std::rc::Rc;

use agent_drivers::{prompt_asset, render_prompt};
use indexmap::{IndexMap, IndexSet};
use jskit::rt::{self, LocalFuture};
use jskit::{Result, bail};
use serde::{Deserialize, Serialize};
use server_data::{EntityKind, ShellProcessRunner, sys};
use server_host::{AppHost, AppModule, BaseServices};
use server_session::{AutoAllowWhen, SessionContribution, SessionEngine, SessionExtension, SessionExtensionContext};
use shared_base::t;
use shared_protocol::{BROWSER_SCREEN_STREAM, browser_address, intents};
use zodlite::{array, object, shape, string};

use crate::binary::{browser_binary, browser_chrome, browser_home, browser_profile, browser_socket_directory, browser_state_root};
use crate::center::{BrowserCenter, BrowserCenterInit, BrowserDomains, BrowserOpenOptions, BrowserParts, BrowserRunOptions, BrowserTimeouts, Viewport};
use crate::cli::{BrowserCli, BrowserCliInit, BrowserEnvelope, BrowserRunning};
use crate::gate::browser_gate;
use crate::relay::BrowserConnect;
use crate::tools::{BROWSER_MCP_SERVER, browser_auto_allowed, browser_mcp_server};

pub const BROWSER_MODULE: &str = "browser";
const BROWSER_TEXT: &str = include_str!("../prompts/browser.md");
const VERIFY_PROMPT: &str = "After you change something a user would see in a web app that has a dev server, verify it in the built-in browser before you report it done: preview_start, then browser_snapshot or browser_screenshot, and browser_console for errors. Say what you checked.";

const NOT_INSTALLED_PROMPT: &str = "This app has a built-in browser panel, but it is not installed yet. If the user asks you to use or operate a browser, or to open or check a web page, tell them to install it first (Settings, readiness section, the agent-browser row's Install button) instead of driving another browser, unless they ask for their own browser window. A web fetch tool is still fine for reading a page's text.";

const DOMAINS_ROW: &str = "preview-domains";

#[derive(Serialize, Deserialize)]
struct DomainsRow {
    id: String,
    hosts: Vec<String>,
}

#[derive(Clone, Default)]
pub struct BrowserSeams {
    pub cli: Option<Rc<dyn BrowserRunning>>,
    pub readiness: Option<Rc<dyn Fn() -> BrowserParts>>,
    pub connect: Option<BrowserConnect>,
}

pub struct BrowserExtension {
    center: Rc<BrowserCenter>,
    auto_verify: Rc<dyn Fn(&str) -> bool>,
    prompt: String,
}

impl BrowserExtension {
    pub fn new(center: Rc<BrowserCenter>, auto_verify: Rc<dyn Fn(&str) -> bool>) -> Result<Rc<Self>> {
        let prompt = render_prompt(&prompt_asset("browser", BROWSER_TEXT)?, &[])?;
        Ok(Rc::new(Self { center, auto_verify, prompt }))
    }
}

impl SessionExtension for BrowserExtension {
    fn name(&self) -> &str {
        BROWSER_MODULE
    }

    fn contribute(&self, context: &SessionExtensionContext) -> SessionContribution {
        let Some(session_id) = context.session_id.clone() else { return SessionContribution::default() };
        if !self.center.available() {
            return SessionContribution { system_prompt: Some(NOT_INSTALLED_PROMPT.to_owned()), ..SessionContribution::default() };
        }
        let verify = (self.auto_verify)(&session_id);
        let center = self.center.clone();
        let own = session_id.clone();
        let allowed: AutoAllowWhen = Rc::new(move |name, input| browser_auto_allowed(&own, &center, name, input));
        SessionContribution {
            mcp_servers: IndexMap::from([(BROWSER_MCP_SERVER.to_owned(), browser_mcp_server(&session_id, &self.center))]),
            gates: vec![browser_gate(&session_id, &self.center)],
            auto_allow_when: Some(allowed),
            system_prompt: Some(if verify { format!("{} {VERIFY_PROMPT}", self.prompt) } else { self.prompt.clone() }),
            ..SessionContribution::default()
        }
    }

    fn retain(&self, ids: &IndexSet<String>) {
        self.center.retain(ids);
    }
}

struct BrowserModule {
    center: Rc<BrowserCenter>,
    engine: Rc<SessionEngine>,
}

impl BrowserModule {
    fn opener(&self) -> Rc<dyn Fn(&str, &str) -> bool> {
        let center = self.center.clone();
        Rc::new(move |session_id, url| {
            if !center.available() {
                return false;
            }
            drop(center.open(session_id, url, BrowserOpenOptions { reveal: true, ..BrowserOpenOptions::default() }));
            true
        })
    }
}

impl AppModule for BrowserModule {
    fn name(&self) -> &str {
        BROWSER_MODULE
    }

    fn bootstrapped(self: Rc<Self>) -> LocalFuture<Result<()>> {
        let center = self.center.clone();
        rt::spawn(async move {
            let _ = center.sweep().await;
            center.refresh_status();
        });
        rt::ready(Ok(()))
    }

    fn assembled(self: Rc<Self>, _services: Rc<BaseServices>) -> LocalFuture<Result<()>> {
        let previews = self.engine.previews.clone();
        let extension = match BrowserExtension::new(self.center.clone(), Rc::new(move |id| previews.auto_verify(id))) {
            Ok(extension) => extension,
            Err(error) => return rt::ready(Err(error)),
        };
        self.engine.extend(extension);
        self.engine.previews.set_opener(Some(self.opener()));
        self.center.refresh_status();
        rt::ready(Ok(()))
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.engine.unextend(BROWSER_MODULE);
        self.engine.previews.set_opener(None);
        self.center.close()
    }
}

pub fn browser_center(host: &Rc<AppHost>, seams: BrowserSeams) -> Result<Rc<BrowserCenter>> {
    let data = host.data_directory.clone();
    let placed = |place: fn(&str) -> String| data.as_deref().map(place).unwrap_or_default();
    let found = |find: fn(&str) -> Option<String>| {
        let data = data.clone();
        move || data.as_deref().and_then(find)
    };
    let (binary, chrome) = (found(browser_binary), found(browser_chrome));
    let state = placed(browser_state_root);
    let socket_directory = placed(browser_socket_directory);
    let cli = seams.cli.unwrap_or_else(|| {
        BrowserCli::new(BrowserCliInit {
            binary: Rc::new(binary.clone()),
            chrome: Rc::new(chrome.clone()),
            home: placed(browser_home),
            cwd: state.clone(),
            socket_directory: socket_directory.clone(),
            runner: Rc::new(ShellProcessRunner),
        })
    });
    let (publisher, emitter) = (Rc::downgrade(host), Rc::downgrade(host));
    let (loading, saving) = (host.store.clone(), host.store.clone());
    BrowserCenter::new(BrowserCenterInit {
        cli,
        readiness: seams.readiness.unwrap_or_else(|| Rc::new(move || BrowserParts { binary: binary().is_some(), chrome: chrome().is_some() })),
        publish: Rc::new(move |topic, value| {
            if let Some(host) = publisher.upgrade() {
                host.publish(topic, value);
            }
        }),
        emit: Rc::new(move |topic, value| {
            if let Some(host) = emitter.upgrade() {
                host.emit(topic, value);
            }
        }),
        profile: placed(browser_profile),
        shots: sys::join(&[&state, "shots"]),
        socket_directory,
        domains: BrowserDomains {
            load: Rc::new(move || {
                let schema = object(shape! { "id": string(), "hosts": array(string()) });
                Ok(loading.fetch::<DomainsRow>(EntityKind::Setting, DOMAINS_ROW, &schema)?.map(|row| row.hosts).unwrap_or_default())
            }),
            save: Rc::new(move |hosts| saving.upsert(EntityKind::Setting, &DomainsRow { id: DOMAINS_ROW.to_owned(), hosts: hosts.to_vec() })),
        },
        connect: seams.connect,
        timeouts: BrowserTimeouts::default(),
    })
}

fn address(url: &str) -> Result<String> {
    let Some(target) = browser_address(url) else { bail!("{}", t!("Can't open this address: {url}", url = url)) };
    Ok(target)
}

fn succeed(reply: BrowserEnvelope) -> Result<()> {
    if !reply.success {
        bail!("{}", reply.error.unwrap_or_else(|| t!("The browser didn't respond.")));
    }
    Ok(())
}

pub fn browser_intents(host: &Rc<AppHost>, center: &Rc<BrowserCenter>) -> Result<()> {
    let own = center.clone();
    host.handle::<intents::BrowserRefresh>(async move |_| Ok(own.refresh_status()))?;
    let own = center.clone();
    host.handle::<intents::BrowserNavigate>(async move |args| succeed(own.open(&args.id, &address(&args.url)?, BrowserOpenOptions::default()).await?))?;
    let own = center.clone();
    host.handle::<intents::BrowserHistory>(async move |args| {
        succeed(own.run(&args.id, vec![args.action.as_str().to_owned()], BrowserRunOptions::default()).await?)
    })?;
    let own = center.clone();
    host.handle::<intents::BrowserTabNew>(async move |args| {
        let target = args.url.as_deref().map_or_else(|| Ok("about:blank".to_owned()), address)?;
        succeed(own.open(&args.id, &target, BrowserOpenOptions { new_tab: true, ..BrowserOpenOptions::default() }).await?)
    })?;
    let own = center.clone();
    host.handle::<intents::BrowserTabSelect>(async move |args| succeed(own.select(&args.id, &args.tab).await?))?;
    let own = center.clone();
    host.handle::<intents::BrowserTabClose>(async move |args| succeed(own.close_tab(&args.id, &args.tab).await?))?;
    let own = center.clone();
    host.handle::<intents::BrowserViewport>(async move |args| {
        own.set_viewport(&args.id, Viewport { width: args.width as f64, height: args.height as f64, scale: args.scale.0 }, false)
    })?;
    let own = center.clone();
    host.handle::<intents::BrowserPick>(async move |args| own.pick(&args.id).await)?;
    let own = center.clone();
    host.handle::<intents::BrowserAllowDomain>(async move |args| own.allow_domain(&args.host, args.allow))?;
    let own = center.clone();
    host.stream(BROWSER_SCREEN_STREAM, Rc::new(move |params, peer| rt::ready(own.open_screen(&params, peer))))
}

pub fn install(host: &Rc<AppHost>, engine: &Rc<SessionEngine>, seams: BrowserSeams) -> Result<Rc<dyn AppModule>> {
    let center = browser_center(host, seams)?;
    browser_intents(host, &center)?;
    Ok(Rc::new(BrowserModule { center, engine: engine.clone() }))
}
