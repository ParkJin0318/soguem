use std::rc::Rc;

use agent_drivers::{prompt_asset, render_prompt};
use indexmap::IndexMap;
use jskit::Result;
use jskit::rt::{self, LocalFuture};
use server_data::ShellProcessRunner;
use server_host::{AppHost, AppModule, BaseServices};
use server_session::{AutoAllowWhen, SessionContribution, SessionEngine, SessionExtension, SessionExtensionContext};
use shared_protocol::intents;
use shared_protocol::protocol::devices::{DEVICE_SCREEN_STREAM, DeviceRecordAction};

use crate::adb::find_adb;
use crate::android::{AndroidDevices, AndroidSeams, android_sdk};
use crate::android_physical::{AndroidPhysical, AndroidPhysicalSeams};
use crate::backend::DeviceBackend;
use crate::device_center::{DeviceCenter, DeviceCenterInit, DevicePublish};
use crate::ios::{IosDevices, IosSeams};
use crate::tools::{DEVICE_MCP_SERVER, device_auto_allowed, device_mcp_server};

const DEVICES_MODULE: &str = "devices";
const DEVICES_TEXT: &str = include_str!("../prompts/devices.md");

struct DevicesExtension {
    center: Rc<DeviceCenter>,
    prompt: String,
}

impl SessionExtension for DevicesExtension {
    fn name(&self) -> &str {
        DEVICES_MODULE
    }

    fn contribute(&self, context: &SessionExtensionContext) -> SessionContribution {
        let Some(session_id) = context.session_id.clone() else { return SessionContribution::default() };
        let server = device_mcp_server(&session_id, &self.center);
        let center = self.center.clone();
        let allowed: AutoAllowWhen = Rc::new(move |name, input| device_auto_allowed(&session_id, &center, name, input));
        SessionContribution {
            mcp_servers: IndexMap::from([(DEVICE_MCP_SERVER.to_owned(), server)]),
            auto_allow_when: Some(allowed),
            system_prompt: Some(self.prompt.clone()),
            environment: self.center.environment(),
            ..SessionContribution::default()
        }
    }
}

struct DevicesModule {
    center: Rc<DeviceCenter>,
    engine: Rc<SessionEngine>,
    prompt: String,
}

impl AppModule for DevicesModule {
    fn name(&self) -> &str {
        DEVICES_MODULE
    }

    fn bootstrapped(self: Rc<Self>) -> LocalFuture<Result<()>> {
        drop(self.center.refresh());
        self.center.watch();
        rt::ready(Ok(()))
    }

    fn assembled(self: Rc<Self>, _services: Rc<BaseServices>) -> LocalFuture<Result<()>> {
        self.engine.extend(Rc::new(DevicesExtension { center: self.center.clone(), prompt: self.prompt.clone() }));
        rt::ready(Ok(()))
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.engine.unextend(DEVICES_MODULE);
        self.center.close();
        rt::ready(Ok(()))
    }
}

fn default_backends() -> Vec<Rc<dyn DeviceBackend>> {
    let adb = Rc::new(|| find_adb(android_sdk().as_deref()));
    vec![
        IosDevices::new(IosSeams::new(Rc::new(ShellProcessRunner))),
        AndroidDevices::new(AndroidSeams::new(Rc::new(ShellProcessRunner))),
        AndroidPhysical::new(AndroidPhysicalSeams::new(Rc::new(ShellProcessRunner), adb)),
    ]
}

pub fn install(host: &Rc<AppHost>, engine: &Rc<SessionEngine>, backends: Option<Vec<Rc<dyn DeviceBackend>>>) -> Result<Rc<dyn AppModule>> {
    let prompt = render_prompt(&prompt_asset("devices", DEVICES_TEXT)?, &[])?;
    let (publisher, emitter) = (Rc::downgrade(host), Rc::downgrade(host));
    let publish: DevicePublish = Rc::new(move |topic, value| {
        if let Some(host) = publisher.upgrade() {
            host.publish(topic, value);
        }
    });
    let emit: DevicePublish = Rc::new(move |topic, value| {
        if let Some(host) = emitter.upgrade() {
            host.emit(topic, value);
        }
    });
    let backends = backends.unwrap_or_else(default_backends);
    let center = DeviceCenter::new(DeviceCenterInit { backends, publish, emit, downloads: None, now: None });
    let own = center.clone();
    host.handle::<intents::DevicesRefresh>(async move |_| {
        own.refresh().await;
        Ok(())
    })?;
    let own = center.clone();
    host.handle::<intents::DevicesAttach>(async move |args| own.attach(&args.id, Some(&args.device)).await)?;
    let own = center.clone();
    host.handle::<intents::DevicesDetach>(async move |args| {
        own.detach(&args.id);
        Ok(())
    })?;
    let own = center.clone();
    host.handle::<intents::DevicesShutdown>(async move |args| own.shutdown(&args.device).await)?;
    let own = center.clone();
    host.handle::<intents::DevicesRecord>(async move |args| {
        if args.action == DeviceRecordAction::Start {
            return own.start_recording(&args.id).await;
        }
        own.stop_recording(&args.id, args.closing == Some(true)).await.map(drop)
    })?;
    let own = center.clone();
    host.handle::<intents::DevicesScreenshot>(async move |args| own.save_screenshot(&args.id).await.map(drop))?;
    let own = center.clone();
    host.handle::<intents::DevicesDismiss>(async move |args| {
        own.dismiss_saved(&args.id, &args.notice);
        Ok(())
    })?;
    let own = center.clone();
    host.stream(DEVICE_SCREEN_STREAM, Rc::new(move |params, peer| own.open_screen(&params, peer)))?;
    Ok(Rc::new(DevicesModule { center, engine: engine.clone(), prompt }))
}
