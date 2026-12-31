use std::cell::{Cell, RefCell};
use std::rc::Rc;

use indexmap::IndexMap;

const THEME_CSS: &str = include_str!("vendor/theme.css");
const SVG_CLASSES_CSS: &str = include_str!("vendor/svg_classes.css");
const FORM_STYLES_WITH_STAGGER_CSS: &str = include_str!("vendor/form_styles.css");

pub const THEME_TOKENS: [(&str, &str); 21] = [
    ("--color-background-primary", "--color-card"),
    ("--color-background-secondary", "--color-control"),
    ("--color-background-tertiary", "--color-raised"),
    ("--color-background-info", "--color-info-muted"),
    ("--color-background-danger", "--color-danger-muted"),
    ("--color-background-success", "--color-success-muted"),
    ("--color-background-warning", "--color-warning-muted"),
    ("--color-text-primary", "--color-ink"),
    ("--color-text-secondary", "--color-ink-secondary"),
    ("--color-text-tertiary", "--color-ink-tertiary"),
    ("--color-text-info", "--color-info"),
    ("--color-text-danger", "--color-danger"),
    ("--color-text-success", "--color-success"),
    ("--color-text-warning", "--color-warning"),
    ("--color-border-primary", "--color-ink-secondary"),
    ("--color-border-secondary", "--color-hairline"),
    ("--color-border-tertiary", "--color-line"),
    ("--color-border-info", "--color-info"),
    ("--color-border-danger", "--color-danger"),
    ("--color-border-success", "--color-success"),
    ("--color-border-warning", "--color-warning"),
];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThemeValues {
    pub dark: bool,
    pub colors: IndexMap<String, String>,
}

const DARK_QUERY: &str = "@media (prefers-color-scheme: dark)";

fn is_color(value: &str) -> bool {
    !value.is_empty() && value.chars().all(|c| c.is_ascii_alphanumeric() || "#(),.%/-".contains(c) || jskit::text::is_space(c))
}

pub fn compose_theme_css(values: &ThemeValues) -> String {
    let media = if values.dark { "@media all" } else { "@media not all" };
    let base = [THEME_CSS, SVG_CLASSES_CSS, FORM_STYLES_WITH_STAGGER_CSS].join("\n").replace(DARK_QUERY, media);
    let known = |name: &str| THEME_TOKENS.iter().any(|(token, _)| *token == name);
    let overrides: Vec<String> =
        values.colors.iter().filter(|(name, value)| known(name) && is_color(value)).map(|(name, value)| format!("  {name}: {value};")).collect();
    format!("{base}\n:root {{\n  color-scheme: {};\n{}\n}}\n", if values.dark { "dark" } else { "light" }, overrides.join("\n"))
}

pub mod frame_theme {
    use ui_base::{Cleanup, ListenerOptions, Listeners, Subscription, document, document_element, listen, window};
    use wasm_bindgen::JsCast;
    use wasm_bindgen::closure::Closure;
    use web_sys::{HtmlElement, MutationObserver, MutationObserverInit};

    use super::*;

    struct FrameTheme {
        current: RefCell<Option<Rc<str>>>,
        listeners: Rc<Listeners<()>>,
        count: Cell<usize>,
        watching: RefCell<Option<Cleanup>>,
    }

    thread_local! {
        static THEME: FrameTheme = FrameTheme { current: RefCell::default(), listeners: Rc::default(), count: Cell::new(0), watching: RefCell::default() };
    }

    fn probed(probe: &HtmlElement, color: &str) -> String {
        let _ = probe.style().set_property("color", color);
        let style = window().get_computed_style(probe).ok().flatten();
        style.and_then(|style| style.get_property_value("color").ok()).unwrap_or_default()
    }

    fn read_theme_values() -> ThemeValues {
        let probe = document().create_element("span").ok().and_then(|probe| probe.dyn_into::<HtmlElement>().ok());
        let Some(probe) = probe else { return ThemeValues::default() };
        let _ = probe.style().set_property("display", "none");
        let _ = document_element().append_child(&probe);
        let dark = probed(&probe, "light-dark(rgb(0, 0, 1), rgb(0, 0, 2))").replace(' ', "") == "rgb(0,0,2)";
        let colors = THEME_TOKENS.iter().map(|(name, token)| ((*name).to_owned(), probed(&probe, &format!("var({token})")))).collect();
        probe.remove();
        ThemeValues { dark, colors }
    }

    fn recompute() {
        let next: Rc<str> = compose_theme_css(&read_theme_values()).into();
        let changed = THEME.with(|theme| theme.current.replace(Some(next.clone())).as_ref() != Some(&next));
        if changed {
            THEME.with(|theme| theme.listeners.clone()).emit(&());
        }
    }

    fn watch() -> Cleanup {
        let changed = Closure::<dyn Fn()>::new(recompute);
        let observer = MutationObserver::new(changed.as_ref().unchecked_ref()).ok();
        if let Some(observer) = &observer {
            let watched = MutationObserverInit::new();
            watched.set_attributes(true);
            watched.set_attribute_filter(&js_sys::Array::of2(&"style".into(), &"data-skin".into()));
            let _ = observer.observe_with_options(&document_element(), &watched);
        }
        let media = window().match_media("(prefers-color-scheme: dark)").ok().flatten();
        let media = media.map(|media| listen(&media, "change", ListenerOptions::default(), |_| recompute()));
        Box::new(move || {
            if let Some(observer) = observer {
                observer.disconnect();
            }
            drop((changed, media));
        })
    }

    pub fn subscribe(listener: impl Fn() + 'static) -> Subscription {
        let held = THEME.with(|theme| {
            theme.count.set(theme.count.get() + 1);
            theme.listeners.add(move |()| listener())
        });
        if THEME.with(|theme| theme.watching.borrow().is_none()) {
            let watching = watch();
            THEME.with(|theme| theme.watching.replace(Some(watching)));
        }
        Subscription::new(move || {
            held.stop();
            let stopped = THEME.with(|theme| {
                theme.count.set(theme.count.get() - 1);
                (theme.count.get() == 0).then(|| {
                    theme.current.take();
                    theme.watching.take()
                })
            });
            if let Some(stop) = stopped.flatten() {
                stop();
            }
        })
    }

    pub fn snapshot() -> Rc<str> {
        if let Some(current) = THEME.with(|theme| theme.current.borrow().clone()) {
            return current;
        }
        let current: Rc<str> = compose_theme_css(&read_theme_values()).into();
        THEME.with(|theme| theme.current.replace(Some(current.clone())));
        current
    }
}
