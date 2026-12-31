use std::fs::{create_dir_all, remove_dir_all};
use std::sync::OnceLock;

use server_data::{find_postgres, process_env, support_directory};

static HOME: OnceLock<String> = OnceLock::new();

extern "C" fn forget() {
    if let Some(home) = HOME.get() {
        let _ = remove_dir_all(home);
    }
}

pub fn own_home() -> &'static str {
    HOME.get_or_init(|| {
        let home = std::env::temp_dir().join(format!("soguem-server-tests-{}", std::process::id())).to_string_lossy().into_owned();
        create_dir_all(&home).unwrap();
        let postgres = find_postgres(&support_directory(), &process_env()).expect("PostgreSQL 빌드가 없습니다").prefix;
        unsafe {
            std::env::set_var("SOGUEM_POSTGRES", postgres);
            std::env::set_var("HOME", &home);
            std::env::set_var("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
            std::env::set_var("SHELL", "/bin/sh");
            std::env::set_var("SOGUEM_HOME", &home);
            std::env::set_var("SOGUEM_CLI_APP_HOME", &home);
            libc::atexit(forget);
        }
        home
    })
}
