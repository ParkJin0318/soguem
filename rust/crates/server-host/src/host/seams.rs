use std::rc::Rc;

use indexmap::IndexMap;
use jskit::Result;
use jskit::rt::LocalFuture;
use server_data::{DocumentInfo, IndexDocument};
use shared_content::CalendarSchedule;
use shared_protocol::{KnowledgeSearchArgs, KnowledgeSourceName};
use soguem_tools::{AppKnowledgeDocument, AppKnowledgePair, AppKnowledgeSearch, AppKnowledgeSync, KnowledgeFrame, KnowledgePairsArgs, KnowledgeSyncArgs};

use super::module::AppModule;

pub trait SessionsSeam: AppModule {
    fn publish_live(&self);
    fn worktree_open_in(&self, path: &str) -> Option<String>;
}

pub trait CalendarSeam: AppModule {
    fn calendar_schedule(&self) -> Option<Rc<CalendarSchedule>>;
    fn load_calendar(&self, force: bool);
}

pub trait WikiSeam: AppModule {
    fn refresh_wiki(&self) -> LocalFuture<Result<()>>;
}

pub trait MeetingsSeam: AppModule {
    fn is_recording(&self) -> bool;
    fn is_processing(&self) -> bool;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeEntry {
    pub reference: String,
    pub hash: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeTarget {
    pub section: String,
    pub args: Option<IndexMap<String, String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeOutgoingLink {
    pub reference: String,
    pub rel: Option<String>,
    pub missing: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeIncomingLink {
    pub reference: String,
    pub rel: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeLinks {
    pub outgoing: Vec<KnowledgeOutgoingLink>,
    pub incoming: Vec<KnowledgeIncomingLink>,
}

pub trait KnowledgeSource: 'static {
    fn name(&self) -> KnowledgeSourceName;
    fn label(&self) -> String;

    fn section(&self) -> Option<String> {
        None
    }

    fn on_request(&self) -> bool {
        false
    }

    fn entries(&self) -> LocalFuture<Result<Vec<KnowledgeEntry>>>;
    fn load(&self, reference: &str) -> LocalFuture<Result<Option<IndexDocument>>>;

    fn target(&self, _reference: &str) -> Option<KnowledgeTarget> {
        None
    }

    fn describe(&self, _reference: &str, _info: &DocumentInfo) -> Option<String> {
        None
    }

    fn resolve(&self, _text: &str) -> Option<String> {
        None
    }

    fn locate(&self, _reference: &str, _anchor: &str) -> Option<String> {
        None
    }

    fn graph(&self) -> Option<Rc<dyn KnowledgeGraph>> {
        None
    }
}

pub trait KnowledgeGraph: 'static {
    fn links(&self, reference: &str) -> Result<Option<KnowledgeLinks>>;

    fn frame(&self) -> Option<KnowledgeFrame> {
        None
    }

    fn parse(&self, path: &str, text: &str) -> Result<Option<IndexDocument>>;
}

pub trait KnowledgeSeam: AppModule {
    fn register(&self, source: Rc<dyn KnowledgeSource>);
    fn unregister(&self, name: KnowledgeSourceName);
    fn changed(&self, name: KnowledgeSourceName);
    fn documents(&self, name: KnowledgeSourceName) -> Result<i64>;
    fn search(&self, args: KnowledgeSearchArgs) -> LocalFuture<Result<AppKnowledgeSearch>>;
    fn document(&self, id: &str, offset: i64) -> Result<Option<AppKnowledgeDocument>>;
    fn sync_now(&self, args: KnowledgeSyncArgs) -> LocalFuture<Result<AppKnowledgeSync>>;
    fn pairs(&self, args: KnowledgePairsArgs) -> LocalFuture<Result<Vec<AppKnowledgePair>>>;
}
