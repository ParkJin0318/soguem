mod support;

use std::os::unix::fs::PermissionsExt;

use soguem_tools::core::paths::{cache_dir, spool_dir};
use support::sandbox;

fn mode_of(dir: &str) -> u32 {
    std::fs::metadata(dir).unwrap().permissions().mode() & 0o777
}

#[test]
fn 캐시와_그_아래_스풀_폴더를_부를_때_0700_으로_만든다() {
    let sandbox = sandbox();
    let out = format!("{}/out", sandbox.cache_dir);
    assert_eq!([cache_dir().unwrap(), spool_dir().unwrap()], [sandbox.cache_dir.clone(), out.clone()]);
    for dir in [&sandbox.cache_dir, &out] {
        assert_eq!(mode_of(dir), 0o700);
    }
}
