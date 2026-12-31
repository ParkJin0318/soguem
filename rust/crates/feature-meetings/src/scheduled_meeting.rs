use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScheduledMeeting {
    pub id: String,
    pub title: String,
}
