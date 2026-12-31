mod support;

use feature_meetings::meeting::{Meeting, new_meeting};
use feature_meetings::store::MEETING_KIND;
use jskit::json;
use support::{at, make_store};

#[test]
fn mutate_is_test_and_set() {
    let made = make_store();
    let meeting = new_meeting("회의");
    made.store.upsert_meeting(&meeting).unwrap();

    let renamed = made.store.mutate_meeting(&meeting.id, |value| {
        value.title = "바뀐 회의".to_owned();
        true
    });
    assert_eq!(renamed.unwrap().unwrap().title, "바뀐 회의");
    assert_eq!(made.store.mutate_meeting(&meeting.id, |_| false).unwrap(), None);
    assert_eq!(made.store.mutate_meeting("없는-id", |_| true).unwrap(), None);
    assert_eq!(made.store.meeting(&meeting.id).unwrap().unwrap().title, "바뀐 회의");
}

#[test]
fn stamps_change_on_every_write_and_delete() {
    let made = make_store();
    let meeting = new_meeting("aaaa");
    let stamp = || made.store.meeting_stamps().unwrap().get(&meeting.id).cloned();
    made.store.upsert_meeting(&meeting).unwrap();
    let first = stamp();
    assert!(first.is_some());
    made.store
        .mutate_meeting(&meeting.id, |value| {
            value.title = "bbbb".to_owned();
            true
        })
        .unwrap();
    assert_ne!(first, stamp());

    made.store.delete_meeting(&meeting.id).unwrap();
    assert_eq!(stamp(), None);
    assert_eq!(made.store.all_meetings().unwrap(), []);
}

#[test]
fn reads_rows_with_verbatim_keys() {
    let made = make_store();
    let meeting = Meeting { scheduled_at: at(1_700_000_000), ..new_meeting("키 확인") };
    made.put(&meeting);
    let object = json::to_value(&meeting);
    assert_eq!(object["id"], *meeting.id);
    assert_eq!(object["title"], "키 확인");
    assert_eq!(object["status"], "scheduled");
    assert_eq!(MEETING_KIND.as_str(), "meeting");
    assert_eq!(object["scheduledAt"], "2023-11-14T22:13:20Z");
    assert_eq!(made.fetch(&meeting.id), Some(meeting));
}
