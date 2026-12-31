use std::cell::OnceCell;
use std::collections::HashSet;
use std::rc::{Rc, Weak};

use agent_drivers::RecordPlace;
use indexmap::IndexSet;
use jskit::rt::{self, LocalFuture, boxed, ready};
use jskit::{Result, bail};
use server_data::NotificationSink;
use server_host::{AppHost, AppModule, BaseServices, KnowledgeSeam, Parts, SessionsSeam};
use server_session::{InterruptedTurn, LiveExtras, LiveSession, LiveSessionRequest, SessionEngine, SessionSource, TranscriptInput, pack_directory};
use shared_base::t;
use shared_protocol::{SessionOpened, SessionRowTarget, SessionsArchiveGroupReply, intents, topics};
use shared_session::{LEGACY_AGENT_KIND, SessionRowAction};

use crate::{
    CloseTab, ExternalRegistryContext, ExternalSessionRegistry, SessionListSource, SessionListSourceInit, SessionRecordStore, SessionSourceOptions,
    SessionTabs, SessionTabsInit, SessionWorkers, SessionWorkersInit, SessionWorktrees, SpawnedTasks, TabRecords, TabRecordsInit, TabWorktrees,
    TabWorktreesInit, live_external_registry_seams, peer_sessions, session_knowledge_source,
};

pub const SESSIONS_MODULE: &str = "sessions";
pub const SESSIONS_PACK: &str = "soguem-sessions";
pub const DEFAULT_PREWARM_MS: u64 = 1_500;

#[derive(Clone, Debug, Default)]
pub struct SessionsModuleOptions {
    pub worktrees_root: Option<String>,
    pub prewarm: Option<u64>,
}

#[derive(Clone, Default)]
struct Late(Rc<OnceCell<Weak<SessionsModule>>>);

impl Late {
    fn get(&self) -> Option<Rc<SessionsModule>> {
        self.0.get()?.upgrade()
    }
}

pub struct SessionsModule {
    host: Weak<AppHost>,
    engine: Rc<SessionEngine>,
    records: Rc<TabRecords>,
    worktrees: Rc<TabWorktrees>,
    list: Rc<SessionListSource>,
    pub tabs: Rc<SessionTabs>,
    pub spawned: Rc<SpawnedTasks>,
    pub workers: Rc<SessionWorkers>,
    registry: Rc<ExternalSessionRegistry>,
}

struct TabSource(Late);

fn saved(result: Result<()>) {
    if let Err(error) = result {
        jskit::console_error!("[sessions] 탭 기록 저장 실패: {error}");
    }
}

impl SessionSource for TabSource {
    fn sessions(&self) -> Vec<Rc<LiveSession>> {
        self.0.get().map(|module| module.tabs.sessions()).unwrap_or_default()
    }

    fn request(&self, session: &Rc<LiveSession>, request: LiveSessionRequest) {
        if let Some(module) = self.0.get() {
            saved(module.tabs.handle_request(request, session));
        }
    }

    fn close(&self, session: &Rc<LiveSession>, discard_worktree: bool) -> Result<()> {
        self.0.get().map_or(Ok(()), |module| module.tabs.close(&session.id, CloseTab { discard_worktree, succeeded: false }))
    }

    fn close_confirmation(&self, session: &Rc<LiveSession>) -> LocalFuture<Result<Option<String>>> {
        let Some(module) = self.0.get() else { return ready(Ok(None)) };
        let session = session.clone();
        boxed(async move { Ok(module.tabs.close_confirmation(&session).await) })
    }

    fn before_shutdown(&self) -> Vec<Rc<LiveSession>> {
        let Some(module) = self.0.get() else { return Vec::new() };
        saved(module.tabs.mark_interrupted());
        module.tabs.hand_over_spare()
    }

    fn interrupted_turns(&self) -> LocalFuture<Result<Vec<InterruptedTurn>>> {
        ready(Ok(self.0.get().map(|module| module.tabs.interrupted_turns()).unwrap_or_default()))
    }

    fn outstanding(&self, session: &Rc<LiveSession>) -> i64 {
        self.0.get().map_or(0, |module| module.workers.outstanding(session))
    }
}

fn live_context(engine: &SessionEngine) -> ExternalRegistryContext {
    let sessions = engine.all_sessions();
    ExternalRegistryContext {
        live_pids: sessions.iter().filter_map(|session| session.pid().map(i64::from)).collect::<IndexSet<_>>(),
        live_session_ids: sessions.iter().filter_map(|session| session.session_id()).collect::<HashSet<_>>(),
    }
}

impl SessionsModule {
    fn new(host: &Rc<AppHost>, engine: &Rc<SessionEngine>, options: SessionsModuleOptions) -> Result<Rc<Self>> {
        let late = Late::default();
        let settings = {
            let host = Rc::downgrade(host);
            Rc::new(move || host.upgrade().map(|host| host.settings()).unwrap_or_default())
        };
        let publish: Rc<dyn Fn()> = {
            let engine = Rc::downgrade(engine);
            Rc::new(move || {
                if let Some(engine) = engine.upgrade() {
                    engine.publish_live();
                }
            })
        };
        let all = SessionWorktrees::new(host.store.clone(), options.worktrees_root)?;
        let records = TabRecords::new(TabRecordsInit {
            store: host.store.clone(),
            directory_label: Box::new({
                let all = all.clone();
                move |cwd| all.target_at(cwd).label
            }),
        })?;
        let worktrees = TabWorktrees::new(TabWorktreesInit {
            all: all.clone(),
            records: records.clone(),
            tabs: Rc::new({
                let late = late.clone();
                move || late.get().map(|module| module.tabs.sessions()).unwrap_or_default()
            }),
            notice: Rc::new({
                let notifier = host.notifier.clone();
                move |text: String| {
                    let noticed = notifier.notice(&text);
                    rt::spawn(noticed);
                }
            }),
            removed: Rc::new({
                let late = late.clone();
                move || {
                    if let Some(module) = late.get() {
                        module.list.forget_facts();
                        module.engine.publish_live();
                    }
                }
            }),
        });
        let registry = ExternalSessionRegistry::new(
            live_external_registry_seams(&engine.home),
            {
                let engine = engine.clone();
                move || live_context(&engine)
            },
            {
                let late = late.clone();
                move || {
                    let Some((module, host)) = late.get().and_then(|module| Some((module.clone(), module.host.upgrade()?))) else { return };
                    host.publish_topic::<topics::SessionsRegistry>(&module.registry.state());
                    host.publish_topic::<topics::SessionsList>(&module.list.state());
                }
            },
        );
        let list = SessionListSource::new(SessionListSourceInit {
            store: host.store.clone(),
            engine: engine.clone(),
            records: records.clone(),
            worktrees: all,
            elsewhere: Rc::new({
                let registry = registry.clone();
                move || registry.external_rows()
            }),
            standing_record: Rc::new({
                let late = late.clone();
                move |live_id| late.get()?.tabs.standing_record(live_id)
            }),
        })?;
        let workers = SessionWorkers::new(SessionWorkersInit {
            engine: engine.clone(),
            clients: host.clients.clone(),
            open: Rc::new({
                let late = late.clone();
                move |input| {
                    let module = late.get();
                    boxed(async move {
                        let Some(module) = module else { bail!("{}", t!("The app is quitting, so no new session will start.")) };
                        module.tabs.open_worker(input).await
                    })
                }
            }),
            limit: Rc::new({
                let settings = settings.clone();
                move || settings().session_worker_limit
            }),
            publish: publish.clone(),
        });
        let peers = peer_sessions(engine.clone(), host.clients.clone(), Some(workers.clone()));
        let spawned = SpawnedTasks::new(peers, Some(Rc::new(workers.clone())));
        let tabs = SessionTabs::new(SessionTabsInit {
            settings,
            engine: engine.clone(),
            records: records.clone(),
            worktrees: worktrees.clone(),
            spawned: spawned.clone(),
            workers: workers.clone(),
            publish,
            prewarm: options.prewarm,
        });
        let module = Rc::new(SessionsModule { host: Rc::downgrade(host), engine: engine.clone(), records, worktrees, list, tabs, spawned, workers, registry });
        let _ = late.0.set(Rc::downgrade(&module));

        engine.attach(Rc::new(TabSource(late.clone())));
        engine.decorate_live(move || late.get().map(|module| module.live_extras()).unwrap_or_default());
        engine.extend(module.spawned.extension());
        module.register_intents(host)?;
        if let Some(knowledge) = host.module::<dyn KnowledgeSeam>("knowledge") {
            let engine = Rc::downgrade(engine);
            knowledge.register(session_knowledge_source(SessionSourceOptions::new(move || {
                engine.upgrade().map(|engine| record_stores(&engine)).unwrap_or_default()
            })));
        }
        Ok(module)
    }

    fn live_extras(&self) -> LiveExtras {
        saved(self.tabs.save_records());
        if let Some(host) = self.host.upgrade() {
            host.publish_topic::<topics::SessionsList>(&self.list.state());
        }
        let places = self.tabs.places();
        LiveExtras {
            focused_session_id: self.tabs.focused(),
            launch_targets: Some(places.targets),
            launch_targets_title: Some(places.title),
            dormant: Some(self.records.dormant_hits()),
            archived: Some(self.records.archived_hits()),
        }
    }

    fn archive_group(&self, group_key: &str) -> Result<i64> {
        let Some(group) = self.list.state().groups.into_iter().find(|candidate| candidate.key == group_key) else {
            bail!("{}", t!("Couldn't find the group. The list may have changed."));
        };
        let mut archived = 0;
        for row in group.rows.iter().filter(|row| row.actions.contains(&SessionRowAction::Archive)) {
            match &row.target {
                SessionRowTarget::Live { id } => self.tabs.archive(Some(id), None, false)?,
                SessionRowTarget::Past { hit, .. } => self.tabs.archive(None, Some(&hit.session_id), false)?,
                SessionRowTarget::Registry { .. } => continue,
            }
            archived += 1;
        }
        Ok(archived)
    }

    fn register_intents(self: &Rc<Self>, host: &Rc<AppHost>) -> Result<()> {
        let module = self.clone();
        host.handle::<intents::SessionsOpen>(async move |args| {
            let opened = module.tabs.open_in(&args.directory, args.worktree == Some(true)).await?;
            Ok(SessionOpened { id: opened.id.clone() })
        })?;
        let module = self.clone();
        host.handle::<intents::SessionsContinue>(async move |args| {
            let opened = module.tabs.continue_in(&args.directory).await?;
            Ok(SessionOpened { id: opened.id.clone() })
        })?;
        let module = self.clone();
        host.handle::<intents::SessionsSearch>(async move |args| Ok(module.engine.search_sessions(&args.query, args.directory.as_deref(), None).await))?;
        let module = self.clone();
        host.handle::<intents::SessionsResumePast>(async move |args| {
            let opened = module.tabs.resume_past(&args.session_id, &args.cwd, args.title.as_deref(), None, args.agent).await?;
            Ok(SessionOpened { id: opened.id.clone() })
        })?;
        let module = self.clone();
        host.handle::<intents::SessionsTranscript>(async move |args| {
            let record = module.records.dormant_of(&args.session_id);
            let earlier = module.records.earlier_of(&args.session_id);
            let known = record.as_ref().and_then(|record| record.agent);
            let input = TranscriptInput {
                session_id: args.session_id,
                cwd: args.cwd,
                agent: args.agent.or(known).unwrap_or(LEGACY_AGENT_KIND),
                title: record.and_then(|record| record.title),
                earlier: earlier.unwrap_or_default(),
            };
            module.engine.read_transcript(input).await
        })?;
        let module = self.clone();
        host.handle::<intents::SessionsSpawnTask>(async move |args| {
            let opened = module.tabs.open_spawned(args).await?;
            Ok(SessionOpened { id: opened.id.clone() })
        })?;

        let module = self.clone();
        host.handle::<intents::SessionsArchive>(async move |args| module.tabs.request_archive(args).await)?;
        let module = self.clone();
        host.handle::<intents::SessionsArchiveGroup>(async move |args| Ok(SessionsArchiveGroupReply { archived: module.archive_group(&args.group_key)? }))?;
        let module = self.clone();
        host.handle::<intents::SessionsUnarchive>(async move |args| {
            if module.records.unarchive(&args.session_id)? {
                module.engine.publish_live();
            }
            Ok(())
        })?;
        let module = self.clone();
        host.handle::<intents::SessionsDormantDismiss>(async move |args| {
            module.tabs.dismiss_dormant(&args.session_id, args.discard_worktree == Some(true)).await
        })?;
        let module = self.clone();
        host.handle::<intents::SessionsMarkUnread>(async move |args| {
            module.engine.need(&args.id)?;
            module.engine.attention.mark_unread(&args.id);
            Ok(())
        })?;
        let module = self.clone();
        host.handle::<intents::SessionsPin>(async move |args| {
            module.records.pin(&args.session_id, args.pinned)?;
            module.engine.publish_live();
            Ok(())
        })?;
        let module = self.clone();
        host.handle::<intents::SessionsListView>(async move |args| {
            module.list.set_view(args.view, args.reset == Some(true))?;
            module.engine.publish_live();
            Ok(())
        })?;

        let module = self.clone();
        host.handle::<intents::SessionsWorktrees>(async move |_| Ok(module.worktrees.list().await))?;
        let module = self.clone();
        host.handle::<intents::SessionsWorktreeRemove>(async move |args| module.worktrees.remove(&args.path, args.discard == Some(true)).await)?;
        let module = self.clone();
        host.handle::<intents::SessionsWorktreesCleanup>(async move |args| Ok(module.worktrees.cleanup(args.include_dirty).await))?;

        let module = self.clone();
        host.handle::<intents::SessionsRegistryWatch>(async move |args| {
            module.registry.watch(args.viewer, args.on);
            Ok(())
        })?;
        let module = self.clone();
        host.handle::<intents::SessionsRegistryHandoff>(async move |args| {
            let tabs = &module.tabs;
            let opener = async |row: shared_protocol::ExternalSessionRow| {
                let opened = tabs.resume_past(&row.session_id, &row.cwd, Some(&row.display_name), None, Some(row.agent)).await?;
                Ok(opened.id.clone())
            };
            Ok(SessionOpened { id: module.registry.handoff(&args.key, opener).await? })
        })?;
        let module = self.clone();
        host.handle::<intents::SessionsRegistryClose>(async move |args| module.registry.close(&args.key).await)?;
        let module = self.clone();
        host.handle::<intents::SessionsRegistryDismissError>(async move |_| {
            module.registry.dismiss_error();
            Ok(())
        })?;
        Ok(())
    }
}

fn record_stores(engine: &SessionEngine) -> Vec<SessionRecordStore> {
    let place = RecordPlace { home: engine.home.clone(), root: None };
    let agents = engine.agents.all();
    let stores = agents.iter().filter_map(|definition| {
        let records = definition.history()?.records(&place)?;
        Some(SessionRecordStore { agent: definition.kind(), records })
    });
    stores.collect()
}

impl SessionsSeam for SessionsModule {
    fn publish_live(&self) {
        self.engine.publish_live();
    }

    fn worktree_open_in(&self, path: &str) -> Option<String> {
        self.worktrees.open_in(path)
    }
}

impl AppModule for SessionsModule {
    fn name(&self) -> &str {
        SESSIONS_MODULE
    }

    fn offers(self: Rc<Self>) -> Parts {
        Parts::new().with::<dyn SessionsSeam>(self)
    }

    fn assembled(self: Rc<Self>, services: Rc<BaseServices>) -> LocalFuture<Result<()>> {
        self.spawned.set_pack_directory(pack_directory(&services.packs_root, SESSIONS_PACK));
        self.tabs.refresh_places();
        self.engine.publish_live();
        self.worktrees.sweep_once();
        ready(Ok(()))
    }

    fn reload(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.tabs.refresh_places();
        self.engine.publish_live();
        ready(Ok(()))
    }

    fn shutdown(self: Rc<Self>) -> LocalFuture<Result<()>> {
        self.registry.stop();
        ready(Ok(()))
    }
}

pub fn install(host: &Rc<AppHost>, engine: &Rc<SessionEngine>, options: SessionsModuleOptions) -> Result<Rc<SessionsModule>> {
    SessionsModule::new(host, engine, options)
}
