use crate::sys::{env, exists, join};

pub fn native_helper_path() -> Option<String> {
    let beside = std::env::current_exe().ok().and_then(|path| Some(join(&[&path.parent()?.to_string_lossy(), "meeting-audio"])));
    let built = cfg!(debug_assertions).then(|| join(&[env!("CARGO_MANIFEST_DIR"), "../../target/release/meeting-audio"]));
    [env("MEETING_AUDIO_HELPER"), beside, built].into_iter().flatten().find(|path| !path.is_empty() && exists(path))
}
