use std::rc::Rc;

use indexmap::IndexMap;
use jskit::Result;
use jskit::rt::{LocalFuture, ready};
use server_data::{EntityKind, LocalStore};

use crate::meeting::{Meeting, meeting_schema};
use crate::ports::{MeetingChange, MeetingStoring};

pub const MEETING_KIND: EntityKind = EntityKind::Meeting;

pub struct LocalMeetingStore {
    store: Rc<LocalStore>,
}

impl LocalMeetingStore {
    pub fn new(store: Rc<LocalStore>) -> Rc<Self> {
        Rc::new(LocalMeetingStore { store })
    }

    pub fn meeting(&self, id: &str) -> Result<Option<Meeting>> {
        self.store.fetch(MEETING_KIND, id, &meeting_schema())
    }

    pub fn all_meetings(&self) -> Result<Vec<Meeting>> {
        self.store.fetch_all(MEETING_KIND, &meeting_schema(), None)
    }

    pub fn upsert_meeting(&self, meeting: &Meeting) -> Result<()> {
        self.store.upsert(MEETING_KIND, meeting)
    }

    pub fn mutate_meeting(&self, id: &str, apply: impl FnOnce(&mut Meeting) -> bool) -> Result<Option<Meeting>> {
        self.store.mutate(MEETING_KIND, id, &meeting_schema(), apply)
    }

    pub fn delete_meeting(&self, id: &str) -> Result<()> {
        self.store.delete(MEETING_KIND, id)
    }

    pub fn meeting_stamps(&self) -> Result<IndexMap<String, String>> {
        self.store.stamps(MEETING_KIND)
    }
}

impl MeetingStoring for LocalMeetingStore {
    fn meeting(&self, id: &str) -> LocalFuture<Result<Option<Meeting>>> {
        ready(self.meeting(id))
    }

    fn all_meetings(&self) -> LocalFuture<Result<Vec<Meeting>>> {
        ready(self.all_meetings())
    }

    fn upsert_meeting(&self, meeting: &Meeting) -> LocalFuture<Result<()>> {
        ready(self.upsert_meeting(meeting))
    }

    fn mutate_meeting(&self, id: &str, apply: MeetingChange) -> LocalFuture<Result<Option<Meeting>>> {
        ready(self.mutate_meeting(id, apply))
    }

    fn delete_meeting(&self, id: &str) -> LocalFuture<Result<()>> {
        ready(self.delete_meeting(id))
    }

    fn meeting_stamps(&self) -> LocalFuture<Result<IndexMap<String, String>>> {
        ready(self.meeting_stamps())
    }
}
