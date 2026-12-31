use web_sys::Storage;

fn local() -> Option<Storage> {
    web_sys::window()?.local_storage().ok().flatten()
}

pub fn get(key: &str) -> Option<String> {
    local()?.get_item(key).ok().flatten()
}

pub fn set(key: &str, value: &str) -> bool {
    local().is_some_and(|storage| storage.set_item(key, value).is_ok())
}

pub fn remove(key: &str) {
    if let Some(storage) = local() {
        let _ = storage.remove_item(key);
    }
}

pub mod session {
    use web_sys::Storage;

    fn store() -> Option<Storage> {
        web_sys::window()?.session_storage().ok().flatten()
    }

    pub fn get(key: &str) -> Option<String> {
        store()?.get_item(key).ok().flatten()
    }

    pub fn set(key: &str, value: &str) -> bool {
        store().is_some_and(|storage| storage.set_item(key, value).is_ok())
    }

    pub fn remove(key: &str) {
        if let Some(storage) = store() {
            let _ = storage.remove_item(key);
        }
    }
}
