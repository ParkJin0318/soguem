use std::panic;

pub fn report_panics() {
    panic::set_hook(Box::new(|info| {
        let stack = js_sys::Reflect::get(&js_sys::Error::new(""), &"stack".into()).ok().and_then(|stack| stack.as_string());
        web_sys::console::error_1(&format!("{info}\n{}", stack.unwrap_or_default()).into());
    }));
}
