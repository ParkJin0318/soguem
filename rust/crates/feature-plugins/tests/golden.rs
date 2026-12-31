use std::fs::File;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use agent_drivers::AgentUserScope;
use feature_plugins::{PackSnapshot, byte_count_label, plugin_pack_value, scan_packs, scan_user_scopes};
use indexmap::IndexMap;
use jskit::json;
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
struct Golden {
    files: IndexMap<String, String>,
    packs: Value,
    users: Value,
    labels: Vec<(u64, String)>,
}

fn golden() -> Golden {
    serde_json::from_str(include_str!("golden/plugins.json")).unwrap()
}

fn written(files: &IndexMap<String, String>) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    for (path, content) in files {
        let path = root.path().join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        File::options().write(true).open(&path).unwrap().set_modified(UNIX_EPOCH + Duration::from_millis(1_700_000_000_750)).unwrap();
    }
    root
}

fn values(packs: &[PackSnapshot], root: &Path) -> Value {
    let text = json::stringify(&packs.iter().map(plugin_pack_value).collect::<Vec<_>>());
    json::parse(&text.replace(root.to_str().unwrap(), "$ROOT")).unwrap()
}

#[test]
fn 화면에_싣는_값이_골든과_같다() {
    let golden = golden();
    let root = written(&golden.files);
    let place = |path: &str| root.path().join(path).to_str().unwrap().to_owned();
    assert_eq!(values(&scan_packs(&place("packs")), root.path()), golden.packs);

    let scope = |id: &str, title: &str, path: &str| AgentUserScope { id: id.to_owned(), title: title.to_owned(), root: place(path) };
    let users = scan_user_scopes(&[scope("~/.claude", "Claude", "home/.claude"), scope("~/.none", "None", "home/.none")]);
    assert_eq!(values(&users, root.path()), golden.users);
}

#[test]
fn 크기_글이_골든과_같다() {
    for (size, label) in golden().labels {
        assert_eq!(byte_count_label(size), label, "{size}");
    }
}
