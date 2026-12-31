use ui_base::prelude::*;

pub fn use_debounced<T: Clone + PartialEq + 'static>(value: T, delay: u32) -> T {
    let mut settled = use_signal(|| value.clone());
    let timer = use_timer();
    use_layout((value.clone(), delay), move || {
        timer.set(delay, move || {
            if *settled.peek() != value {
                settled.set(value);
            }
        });
        move || timer.clear()
    });
    settled()
}
