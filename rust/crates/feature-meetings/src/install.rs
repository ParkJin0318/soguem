use std::rc::{Rc, Weak};

use jskit::rt::{LocalFuture, boxed, ready};
use jskit::{Result, Value};
use server_host::{AppHost, AppModule, BaseServices, CalendarSeam, KnowledgeSeam, MeetingsSeam, Parts};
use server_session::{SESSION_ENGINE, SessionEngine, attach_pack};
use shared_protocol::{KnowledgeSearchArgs, KnowledgeSourceName};
use zodlite::unknown;

use crate::app::meeting_prompt_window::scheduled_prompt_window;
use crate::app::prompt_scheduler::{Clock, MeetingPromptScheduler, PromptSchedulerInit};
use crate::knowledge_source::meeting_knowledge_source;
use crate::meeting_assembly::MeetingServices;
use crate::module::cli_operations::OperationHandler;
use crate::module::meetings_module::{MEETINGS_LIST_TOPIC, MeetingModuleHost, MeetingsModule as MeetingPackageModule};
use crate::module::search::MeetingHit;

pub const MEETING_PACK: &str = "soguem-meeting";

const NAME: &str = "meetings";

const KNOWLEDGE_ID_PREFIX: &str = "meeting:";

#[derive(Clone, Default)]
pub struct MeetingsModuleOptions {
    pub now: Option<Clock>,
}

struct HostPort(Weak<AppHost>);

impl HostPort {
    fn knowledge(&self) -> Option<Rc<dyn KnowledgeSeam>> {
        self.0.upgrade()?.module::<dyn KnowledgeSeam>("knowledge")
    }

    fn calendar(&self) -> Option<Rc<dyn CalendarSeam>> {
        self.0.upgrade()?.module::<dyn CalendarSeam>("calendar")
    }

    fn engine(&self) -> Option<Rc<SessionEngine>> {
        self.0.upgrade()?.module::<SessionEngine>(SESSION_ENGINE)
    }
}

impl MeetingModuleHost for HostPort {
    fn publish(&self, topic: &str, value: Value) {
        let Some(host) = self.0.upgrade() else { return };
        host.publish(topic, &value);
        if topic == MEETINGS_LIST_TOPIC
            && let Some(knowledge) = self.knowledge()
        {
            knowledge.changed(KnowledgeSourceName::Meeting);
        }
    }

    fn emit(&self, topic: &str, value: Value) {
        if let Some(host) = self.0.upgrade() {
            host.emit(topic, &value);
        }
    }

    fn intent(&self, name: &str, handler: OperationHandler) -> Result<()> {
        let Some(host) = self.0.upgrade() else { return Ok(()) };
        host.intent(name, unknown(), async move |args: Option<Value>| handler(args).await)
    }

    fn cli(&self, name: &str, handler: OperationHandler) -> Result<()> {
        let Some(host) = self.0.upgrade() else { return Ok(()) };
        host.cli(name, unknown(), async move |args: Option<Value>, _| handler(args).await)
    }

    fn reload(&self) -> LocalFuture<()> {
        match self.0.upgrade() {
            Some(host) => boxed(host.reload().wait()),
            None => ready(()),
        }
    }

    fn notices(&self) -> Vec<String> {
        self.0.upgrade().and_then(|host| host.services()).map(|services| services.meeting_notices.clone()).unwrap_or_default()
    }

    fn rank(&self, query: &str, limit: i64, rerank: Option<bool>) -> LocalFuture<Result<Option<Vec<MeetingHit>>>> {
        let Some(knowledge) = self.knowledge() else { return ready(Ok(None)) };
        let found = knowledge.search(KnowledgeSearchArgs {
            query: query.to_owned(),
            sources: Some(vec![KnowledgeSourceName::Meeting]),
            k: Some(limit),
            rerank: rerank.filter(|rerank| !rerank),
            ..KnowledgeSearchArgs::default()
        });
        boxed(async move {
            let hits = found.await?.hits.into_iter();
            Ok(Some(hits.map(|hit| MeetingHit { id: hit.id.chars().skip(KNOWLEDGE_ID_PREFIX.len()).collect(), snippet: hit.snippet }).collect()))
        })
    }
}

pub struct MeetingsModule {
    host: Rc<HostPort>,
    inner: Rc<MeetingPackageModule>,
    prompts: Rc<MeetingPromptScheduler>,
}

impl MeetingsModule {
    fn new(host: &Rc<AppHost>, options: MeetingsModuleOptions) -> Result<Rc<Self>> {
        let port = Rc::new(HostPort(Rc::downgrade(host)));
        let inner = MeetingPackageModule::new(port.clone())?;
        if let Some(knowledge) = port.knowledge() {
            let own = inner.clone();
            knowledge.register(meeting_knowledge_source(Rc::new(move || {
                let own = own.clone();
                boxed(async move { own.all_meetings().await })
            })));
        }
        let (scheduling, windowing, refreshing, offering) = (port.clone(), port.clone(), port.clone(), inner.clone());
        let prompts = MeetingPromptScheduler::new(PromptSchedulerInit {
            schedule: Rc::new(move || scheduling.calendar()?.calendar_schedule()),
            window: Some(Rc::new(move || scheduled_prompt_window(&windowing.0.upgrade()?.settings()))),
            refresh: Rc::new(move || {
                if let Some(calendar) = refreshing.calendar() {
                    calendar.load_calendar(false);
                }
            }),
            offer: Rc::new(move |meeting| offering.offer_scheduled(meeting)),
            now: options.now,
            set_timer: None,
        });
        let recording = inner.clone();
        host.block_reassembly(move || recording.is_recording());
        Ok(Rc::new(MeetingsModule { host: port, inner, prompts }))
    }

    pub async fn settled(&self) {
        self.inner.settled().await;
    }
}

impl MeetingsSeam for MeetingsModule {
    fn is_recording(&self) -> bool {
        self.inner.is_recording()
    }

    fn is_processing(&self) -> bool {
        self.inner.is_processing()
    }
}

impl AppModule for MeetingsModule {
    fn name(&self) -> &str {
        NAME
    }

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new().with::<dyn MeetingsSeam>(self)
    }

    fn assembled(self: Rc<Self>, services: Rc<BaseServices>) -> LocalFuture<Result<()>> {
        if let Some(meetings) = services.part::<MeetingServices>() {
            self.inner.install(meetings);
        }
        attach_pack(self.host.engine().as_deref(), NAME, Some(&services.packs_root), MEETING_PACK);
        ready(Ok(()))
    }

    fn bootstrapped(self: Rc<Self>) -> LocalFuture<Result<()>> {
        boxed(async move {
            self.inner.bootstrapped().await?;
            self.prompts.start();
            Ok(())
        })
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        boxed(async move {
            self.inner.reload().await?;
            self.prompts.inputs_may_have_changed();
            Ok(())
        })
    }

    fn client_quitting(self: Rc<Self>) -> LocalFuture<Result<()>> {
        boxed(async move { self.inner.client_quitting().await })
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        if let Some(engine) = self.host.engine() {
            engine.unextend(NAME);
        }
        self.prompts.stop();
        self.inner.shutdown();
        ready(Ok(()))
    }
}

pub fn install(host: &Rc<AppHost>, options: MeetingsModuleOptions) -> Result<Rc<MeetingsModule>> {
    MeetingsModule::new(host, options)
}
