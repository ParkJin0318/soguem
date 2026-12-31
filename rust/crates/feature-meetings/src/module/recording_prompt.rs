use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;

use jskit::rt;
use shared_base::t;
use shared_protocol::{MeetingPrompt, MeetingPromptKind};

use crate::call_detector::{CallDetection, CallDetector, same_detection, suggested_title};
use crate::scheduled_meeting::ScheduledMeeting;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TakenPrompt {
    pub call: Option<CallDetection>,
    pub scheduled: Option<ScheduledMeeting>,
}

pub struct RecordingPrompt {
    on_change: Rc<dyn Fn()>,
    call_run: Cell<u64>,
    detected_call: RefCell<Option<CallDetection>>,
    dismissed_call: RefCell<Option<CallDetection>>,
    scheduled_meeting: RefCell<Option<ScheduledMeeting>>,
    dismissed_schedule_ids: RefCell<HashSet<String>>,
}

impl RecordingPrompt {
    pub fn new(on_change: Rc<dyn Fn()>) -> Rc<Self> {
        Rc::new(RecordingPrompt {
            on_change,
            call_run: Cell::default(),
            detected_call: RefCell::default(),
            dismissed_call: RefCell::default(),
            scheduled_meeting: RefCell::default(),
            dismissed_schedule_ids: RefCell::default(),
        })
    }

    pub fn watch(self: &Rc<Self>, detector: &Rc<CallDetector>) {
        let run = self.call_run.get() + 1;
        self.call_run.set(run);
        self.detected_call.replace(None);
        self.dismissed_call.replace(None);
        let detections = detector.detections();
        let own = self.clone();
        rt::spawn(async move {
            while let Some(detection) = detections.next().await {
                if run != own.call_run.get() {
                    detections.r#return();
                    return;
                }
                if detection.is_none() {
                    own.dismissed_call.replace(None);
                }
                own.detected_call.replace(detection);
                (own.on_change)();
            }
        });
    }

    pub fn stop(&self) {
        self.call_run.set(self.call_run.get() + 1);
    }

    pub fn offer_scheduled(&self, meeting: Option<ScheduledMeeting>) {
        if *self.scheduled_meeting.borrow() == meeting {
            return;
        }
        self.scheduled_meeting.replace(meeting);
        (self.on_change)();
    }

    pub fn dismiss(&self) {
        self.dismissed_call.replace(self.detected_call.borrow().clone());
        if let Some(meeting) = &*self.scheduled_meeting.borrow() {
            self.dismissed_schedule_ids.borrow_mut().insert(meeting.id.clone());
        }
        (self.on_change)();
    }

    pub fn take(&self, from_prompt: bool) -> TakenPrompt {
        let taken = if from_prompt { TakenPrompt { call: self.pending_call(), scheduled: self.pending_scheduled() } } else { TakenPrompt::default() };
        if let Some(scheduled) = &taken.scheduled {
            self.dismissed_schedule_ids.borrow_mut().insert(scheduled.id.clone());
        }
        self.detected_call.replace(None);
        taken
    }

    pub fn value(&self, recording: bool) -> Option<MeetingPrompt> {
        if recording {
            return None;
        }
        if let Some(scheduled) = self.pending_scheduled() {
            return Some(MeetingPrompt { kind: MeetingPromptKind::Scheduled, title: scheduled.title, dismiss_label: t!("Ignore this meeting") });
        }
        self.pending_call().map(|call| MeetingPrompt {
            kind: MeetingPromptKind::Call,
            title: suggested_title(&call).to_owned(),
            dismiss_label: t!("Ignore this call"),
        })
    }

    fn pending_call(&self) -> Option<CallDetection> {
        let detected = self.detected_call.borrow();
        if same_detection(detected.as_ref(), self.dismissed_call.borrow().as_ref()) { None } else { detected.clone() }
    }

    fn pending_scheduled(&self) -> Option<ScheduledMeeting> {
        self.scheduled_meeting.borrow().clone().filter(|meeting| !self.dismissed_schedule_ids.borrow().contains(&meeting.id))
    }
}
