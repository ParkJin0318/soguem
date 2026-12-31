pub const FIXTURE_MEETING_ID: &str = "fixture-meeting";

pub fn fixture_requested() -> bool {
    ui_base::window().location().hash().is_ok_and(|hash| hash.starts_with(&format!("#/meetings/{FIXTURE_MEETING_ID}")))
}
