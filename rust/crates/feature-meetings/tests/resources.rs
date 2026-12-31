use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use feature_meetings::resources::resources_directory;

const SOURCES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/resources");

#[test]
fn 바이너리에_든_스크립트를_캐시에_원본_그대로_풀고_다시_쓰며_깨진_것은_고친다() {
    let cache = tempfile::tempdir().unwrap();
    unsafe {
        std::env::remove_var("MEETING_RESOURCES");
        std::env::set_var("SOGUEM_CLI_CACHE_DIR", cache.path());
    }
    let folder = resources_directory().unwrap();
    assert!(Path::new(&folder).starts_with(cache.path()));
    let sources = fs::read_dir(SOURCES).unwrap().map(Result::unwrap).filter(|entry| entry.file_type().unwrap().is_file());
    let names: Vec<_> = sources.map(|entry| entry.file_name()).collect();
    assert_eq!(names.len(), fs::read_dir(&folder).unwrap().count());
    for name in names {
        let unpacked = Path::new(&folder).join(&name);
        assert_eq!(fs::read(&unpacked).unwrap(), fs::read(Path::new(SOURCES).join(&name)).unwrap(), "{name:?}");
        assert_eq!(fs::metadata(&unpacked).unwrap().permissions().mode() & 0o111, 0o111, "{name:?}");
    }

    let script = Path::new(&folder).join("diarize.py");
    let written = fs::metadata(&script).unwrap().modified().unwrap();
    assert_eq!(resources_directory().unwrap(), folder);
    assert_eq!(fs::metadata(&script).unwrap().modified().unwrap(), written);

    let whole = fs::read(&script).unwrap();
    fs::write(&script, &whole[..whole.len() / 2]).unwrap();
    fs::remove_file(Path::new(&folder).join("setup-diarization.sh")).unwrap();
    assert_eq!(resources_directory().unwrap(), folder);
    assert_eq!(fs::read(&script).unwrap(), whole);
    assert_eq!(fs::metadata(&script).unwrap().permissions().mode() & 0o111, 0o111);
    assert_eq!(fs::read(Path::new(&folder).join("setup-diarization.sh")).unwrap(), fs::read(Path::new(SOURCES).join("setup-diarization.sh")).unwrap());
    assert_eq!(fs::read_dir(Path::new(&folder).parent().unwrap()).unwrap().count(), 1);
}
