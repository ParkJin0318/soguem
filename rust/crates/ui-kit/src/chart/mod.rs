use ui_base::prelude::*;

pub fn use_width() -> (ElementRef, f64) {
    let element = use_element();
    let mut width = use_signal(|| 0.0);
    use_resize(element, move |wide, _| {
        if *width.peek() != wide {
            width.set(wide);
        }
    });
    (element, width())
}
