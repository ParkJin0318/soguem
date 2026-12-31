use std::rc::Rc;

use ui_base::prelude::*;

/// A value kept outside the components, read again when it changes and subscribed anew when `key` does.
pub(crate) fn use_keyed_store<K: PartialEq + 'static, T: Clone + PartialEq + 'static>(
    key: K,
    subscribe: impl FnOnce(Notify) -> Subscription + 'static,
    read: impl Fn() -> T + 'static,
) -> T {
    let version = use_signal(|| 0u64);
    let scope = use_hook(ScopeHandle::current);
    version.read();
    let current = read();
    let seen = current.clone();
    use_layout(key, move || {
        let notify: Notify = Rc::new(move || {
            scope.run(|| {
                let mut version = version;
                version += 1;
            });
        });
        let held = subscribe(Rc::clone(&notify));
        if read() != seen {
            notify();
        }
        held
    });
    current
}
