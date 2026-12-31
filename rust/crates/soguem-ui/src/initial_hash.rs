thread_local! {
    static INITIAL_HASH: String = web_sys::window().and_then(|window| window.location().hash().ok()).unwrap_or_default();
}

pub fn initial_hash() -> String {
    INITIAL_HASH.with(Clone::clone)
}
