use std::path::Path;

use jskit::json::parse;
use xtask::graph::Graph;
use xtask::notices::crate_notices;
use xtask::workspace::write;

fn metadata(root: &Path) -> String {
    let package = |id: &str, source: &str, licence: &str| {
        format!(
            r#"{{"id":"{id}","name":"{id}","version":"1.0.0","license":{licence},"license_file":null,"source":{source},"manifest_path":"{}/{id}/Cargo.toml"}}"#,
            root.display()
        )
    };
    let link = |id: &str, kind: &str| format!(r#"{{"pkg":"{id}","dep_kinds":[{{"kind":{kind}}}]}}"#);
    let packages = [
        package("app", "null", "\"MIT\""),
        package("used", "\"registry\"", "\"MIT OR Apache-2.0\""),
        package("deep", "\"registry\"", "null"),
        package("only-tests", "\"registry\"", "\"MIT\""),
        package("only-build", "\"registry\"", "\"MIT\""),
        package("checkout/crates/driver", "\"git+https://example.com/drivers?tag=v1\"", "\"MIT\""),
        package("vendor/patched", "null", "\"MIT\""),
    ];
    format!(
        r#"{{"workspace_root":"{}","packages":[{}],"resolve":{{"nodes":[{{"id":"app","deps":[{},{},{},{},{}]}},{{"id":"used","deps":[{}]}},{{"id":"deep","deps":[{}]}}]}}}}"#,
        root.display(),
        packages.join(","),
        link("used", "null"),
        link("only-tests", "\"dev\""),
        link("only-build", "\"build\""),
        link("checkout/crates/driver", "null"),
        link("vendor/patched", "null"),
        link("deep", "null"),
        link("used", "null"),
    )
}

#[test]
fn 앱에_묶이는_크레이트만_따라간다() {
    let graph = Graph::parse(&parse(&metadata(Path::new("/x"))).unwrap()).unwrap();
    let names: Vec<String> = graph.behind(&["app"]).unwrap().into_iter().map(|package| package.name).collect();
    assert_eq!(names, ["app", "checkout/crates/driver", "deep", "used", "vendor/patched"]);
    assert!(graph.behind(&["used"]).is_err());
}

#[test]
fn 같은_본문은_한_번만_싣는다() {
    let folder = tempfile::tempdir().unwrap();
    let files = [
        ("LICENSE", "이 레포의 글"),
        ("checkout/.cargo-ok", ""),
        ("checkout/LICENSE", "드라이버"),
        ("checkout/crates/driver/src/lib.rs", ""),
        ("used/LICENSE-MIT", "같은 글\n"),
        ("used/LICENSE-APACHE", "아파치"),
        ("used/README.md", "x"),
        ("deep/COPYING", "같은 글"),
        ("vendor/patched/src/lib.rs", ""),
    ];
    for (path, text) in files {
        write(&folder.path().join(path), text).unwrap();
    }
    let graph = Graph::parse(&parse(&metadata(folder.path())).unwrap()).unwrap();
    let packages = graph.behind(&["app"]).unwrap();
    let text = crate_notices(packages.iter().filter(|package| !package.local)).unwrap();
    assert_eq!(
        text,
        "# 앱에 묶인 Rust 크레이트\n\n- checkout/crates/driver 1.0.0 (MIT) — LICENSE → 본문 1\n- deep 1.0.0 (본문 참고) — COPYING → 본문 2\n\
         - used 1.0.0 (MIT OR Apache-2.0) — LICENSE-APACHE → 본문 3, LICENSE-MIT → 본문 2\n- vendor/patched 1.0.0 (MIT)\n\n\
         ## 본문 1\n\n드라이버\n\n## 본문 2\n\n같은 글\n\n## 본문 3\n\n아파치\n"
    );
}
