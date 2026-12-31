use std::cell::Cell;
use std::collections::HashSet;
use std::ops::Deref;
use std::rc::Rc;

use futures::FutureExt;
use shared_content::wiki::{WIKI_HREF_PREFIX, slug, slugs_for_headings};
use shared_protocol::{Intent, WikiLinkPreview, WikiMetadataRow, WikiPageArgs, WikiPageRef, WikiPageValue, WikiResolveLinkArgs, intents};
use ui_base::prelude::*;
use ui_kit::icons::{ChevronLeft, ChevronRight, FolderOpen, PanelRight, Search, SquarePen};
use ui_kit::ui::{
    Alignment, Badge, BadgeVariant, BreadcrumbItem, Breadcrumbs, ChevronPosition, Collapsible, CollapsibleGroup, CollapsibleGroupType, EntryAnimationPreset,
    InkColor, Item, ItemDensity, Layout, LayoutContent, LayoutHeight, LayoutPanel, Length, MetadataColumns, MetadataLabel, MetadataLabelPosition, MetadataList,
    MetadataListItem, Outline, OutlineDensity, OutlineItem, Placement, Popover, ResizableDirection, ResizableOptions, ResizeHandle, Skeleton, SpacingStep,
    Text, TextColor, TextLook, TextType, Timestamp, TimestampFormat, Toolbar, ToolbarSize, use_animated_layout, use_resizable,
};
use ui_kit::{
    Appear, BackButton, Button, ButtonVariant, FramePreview, FramePreviewReply, HistoryDirection, HtmlFrame, IconButton, ImageSource, LinkPress, Markdown,
    use_html_frame,
};
use web_sys::{HtmlElement, ScrollBehavior, ScrollIntoViewOptions, ScrollLogicalPosition, ScrollToOptions};

use crate::image::{WikiImageView, WikiInlineImage};
use crate::index::open_file;
use crate::link_preview::{LinkPreview, MarkdownLinkPreview};
use crate::text::WikiTextView;

const ASIDE_MIN_WIDTH: f64 = 820.0;
const ASIDE_KEY: &str = "soguem.wiki.aside";
const PROPERTIES_STACK_WIDTH: f64 = 560.0;
const HEADINGS: &str = ".markdown :is(h1, h2, h3, h4, h5, h6)";
const PROPERTY_LINES: usize = 8;
const PROPERTY_FOLD_OVER: usize = PROPERTY_LINES + 2;

const PROPERTIES: &str = "properties";
const BACKLINKS: &str = "backlinks";
const OUTGOING: &str = "outgoing";
const BROKEN: &str = "broken";

fn put<T: PartialEq + 'static>(mut signal: Signal<T>, next: T) {
    if *signal.peek() != next {
        signal.set(next);
    }
}

fn file_name(page_id: &str) -> String {
    let name = page_id.rsplit('/').next().unwrap_or_default();
    jskit::re!(r"(?i)\.(md|html?)$").replace(name, "").into_owned()
}

fn scroll_behavior() -> ScrollBehavior {
    let reduced = window().match_media("(prefers-reduced-motion: reduce)").ok().flatten().is_some_and(|query| query.matches());
    if reduced { ScrollBehavior::Auto } else { ScrollBehavior::Smooth }
}

fn scroll_to_start(heading: &HtmlElement) {
    let options = ScrollIntoViewOptions::new();
    options.set_behavior(scroll_behavior());
    options.set_block(ScrollLogicalPosition::Start);
    heading.scroll_into_view_with_scroll_into_view_options(&options);
}

fn text_of(element: &web_sys::Element) -> String {
    element.text_content().unwrap_or_default()
}

fn heading_slugs(headings: &[HtmlElement]) -> Vec<String> {
    let texts: Vec<String> = headings.iter().map(|heading| text_of(heading)).collect();
    slugs_for_headings(&texts)
}

#[derive(Clone)]
struct LoadedPage {
    value: Rc<WikiPageValue>,
    markdown: Option<Rc<str>>,
    html: Option<Rc<str>>,
}

impl PartialEq for LoadedPage {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.value, &other.value)
    }
}

impl Deref for LoadedPage {
    type Target = WikiPageValue;

    fn deref(&self) -> &WikiPageValue {
        &self.value
    }
}

fn use_loaded_page(page: Query<WikiPageValue>) -> Option<LoadedPage> {
    let mut held = use_hook(|| CopyValue::new((0, None::<LoadedPage>)));
    let version = page.version();
    if held.peek().0 != version {
        let loaded = page.data().map(|value| LoadedPage {
            markdown: value.markdown.as_deref().map(Rc::from),
            html: value.html.as_deref().map(Rc::from),
            value: Rc::new(value),
        });
        held.set((version, loaded));
    }
    held.peek().1.clone()
}

#[derive(Clone, Copy)]
struct DrawnOutline {
    items: Signal<Vec<OutlineItem>>,
    active: Signal<Option<String>>,
    title_hidden: Signal<bool>,
    headings: CopyValue<Vec<HtmlElement>>,
}

impl DrawnOutline {
    fn reveal(&self, id: &str) {
        let index = self.items.peek().iter().position(|item| item.id == id);
        if let Some(heading) = index.and_then(|index| self.headings.peek().get(index).cloned()) {
            scroll_to_start(&heading);
        }
    }
}

fn reached(container: &HtmlElement, headings: &[HtmlElement]) -> usize {
    let scrolled = container.scroll_y();
    let bottom = scrolled + f64::from(container.client_height()) >= f64::from(container.scroll_height()) - 2.0;
    if bottom && scrolled > 0.0 {
        return headings.len().saturating_sub(1);
    }
    let top = container.rect().top + 24.0;
    headings.iter().rposition(|heading| heading.rect().top <= top).unwrap_or(0)
}

fn use_markdown_outline(scroll: ElementRef, markdown: Option<Rc<str>>, title: Option<String>) -> DrawnOutline {
    let items = use_signal(Vec::new);
    let active = use_signal(|| None);
    let title_hidden = use_signal(|| false);
    let mut headings = use_hook(|| CopyValue::new(Vec::new()));
    use_layout((markdown.clone(), title.clone()), move || {
        let Some(container) = scroll.get().filter(|_| markdown.is_some()) else {
            headings.set(Vec::new());
            put(items, Vec::new());
            put(active, None);
            put(title_hidden, false);
            return None;
        };
        let mut found = container.query_all_html(HEADINGS);
        let mut slugs = heading_slugs(&found);
        let first = container.query_html(".markdown").and_then(|body| body.first_element_child());
        let hidden = first.is_some_and(|first| {
            first.tag_name() == "H1"
                && found.first().is_some_and(|heading| **heading == first)
                && jskit::text::trim(&text_of(&first)) == jskit::text::trim(title.as_deref().unwrap_or_default())
        });
        if hidden {
            found.remove(0);
            slugs.remove(0);
        }
        put(title_hidden, hidden);
        let level = |heading: &HtmlElement| heading.tag_name()[1..].parse().unwrap_or(1);
        put(items, found.iter().zip(&slugs).map(|(heading, id)| OutlineItem { id: id.clone(), label: text_of(heading), level: level(heading) }).collect());
        headings.set(found);

        let update = {
            let container = container.clone();
            move || put(active, slugs.get(reached(&container, &headings.peek())).cloned())
        };
        update();
        let (update, waiting) = (Rc::new(update), Rc::new(Cell::new(None::<Frame>)));
        let listener = listen(&container, "scroll", ListenerOptions { passive: Some(true), ..ListenerOptions::default() }, {
            let waiting = Rc::clone(&waiting);
            move |_| {
                if waiting.get().is_none() {
                    let (update, done) = (Rc::clone(&update), Rc::clone(&waiting));
                    waiting.set(Some(frame(move || {
                        done.set(None);
                        update();
                    })));
                }
            }
        });
        Some(move || {
            drop(listener);
            if let Some(frame) = waiting.take() {
                frame.cancel();
            }
        })
    });
    DrawnOutline { items, active, title_hidden, headings }
}

#[derive(Clone, Debug, PartialEq)]
struct AsideGroups {
    open: Vec<String>,
    seen: HashSet<String>,
}

#[component]
pub fn WikiDocument(
    page_id: String,
    revision: ReadSignal<i64>,
    can_go_back: bool,
    can_go_forward: bool,
    on_history: EventHandler<HistoryDirection>,
    pending_fragment: Option<String>,
    on_fragment_consumed: EventHandler<()>,
    pending_scroll: Option<f64>,
    on_scroll_consumed: EventHandler<()>,
    on_scroll_position: EventHandler<(String, f64)>,
    find_request: u32,
    on_open: EventHandler<String>,
    on_link: Callback<String, bool>,
    on_frame_link: EventHandler<String>,
    on_reveal_folder: EventHandler<String>,
) -> Element {
    let intents = use_core().intents();
    let page = use_query_with::<WikiPageValue>(intents::WikiPage::NAME, Some(WikiPageArgs { id: page_id.clone() }), revision());
    let data = use_loaded_page(page);
    let scroll = use_element();

    let markdown = data.as_ref().and_then(|data| data.markdown.clone());
    let html = data.as_ref().and_then(|data| data.html.clone());
    let is_html = html.is_some();
    let drawn = use_markdown_outline(scroll, markdown.clone(), data.as_ref().map(|data| data.title.clone()));

    use_layout((pending_fragment.clone(), markdown.clone()), {
        let fragment = pending_fragment.clone().filter(|_| markdown.is_some());
        move || {
            let Some(fragment) = fragment else { return };
            let headings = scroll.get().map(|scroll| scroll.query_all_html(HEADINGS)).unwrap_or_default();
            let slugs = heading_slugs(&headings);
            let index = slugs.iter().position(|slug| *slug == fragment).or_else(|| {
                let fragment = slug(&fragment);
                slugs.iter().position(|slug| *slug == fragment)
            });
            if let Some(target) = index.map(|index| &headings[index]) {
                if target.offset_parent().is_some() {
                    scroll_to_start(target);
                } else if let Some(scroll) = scroll.get() {
                    let options = ScrollToOptions::new();
                    options.set_top(0.0);
                    options.set_behavior(scroll_behavior());
                    scroll.scroll_to_with_scroll_to_options(&options);
                }
            }
            on_fragment_consumed.call(());
        }
    });
    use_layout((pending_fragment.clone(), pending_scroll, is_html), {
        let has_fragment = pending_fragment.is_some();
        move || {
            if is_html && has_fragment {
                on_fragment_consumed.call(());
            }
            if is_html && pending_scroll.is_some() {
                on_scroll_consumed.call(());
            }
        }
    });
    let loaded = data.is_some() && !is_html;
    use_layout((pending_scroll, pending_fragment.clone(), loaded), {
        let has_fragment = pending_fragment.is_some();
        move || {
            let Some(top) = pending_scroll.filter(|_| loaded) else { return };
            if !has_fragment && let Some(scroll) = scroll.get() {
                scroll.set_scroll_y(top);
            }
            on_scroll_consumed.call(());
        }
    });

    let frame = use_html_frame();
    let mut seen_find = use_hook(|| CopyValue::new(find_request));
    use_layout(find_request, move || {
        if seen_find.replace(find_request) != find_request {
            frame.open_find();
        }
    });

    let preview_of = use_callback({
        let page_id = page_id.clone();
        move |href: String| -> FramePreviewReply {
            if !href.starts_with(WIKI_HREF_PREFIX) {
                return async { Ok(None) }.boxed_local();
            }
            let args = WikiResolveLinkArgs { from: page_id.clone(), href };
            async move {
                let value = intents.call::<WikiLinkPreview>(intents::WikiPreview::NAME, args).await?;
                Ok(Some(FramePreview { title: value.title, path: Some(value.id), summary: value.summary }))
            }
            .boxed_local()
        }
    });
    let section = use_signal(|| None::<String>);
    let on_frame_scroll = use_callback({
        let page_id = page_id.clone();
        move |y: f64| on_scroll_position.call((page_id.clone(), y))
    });
    let render_image = use_callback({
        let page_id = page_id.clone();
        move |ImageSource { src, alt, title }: ImageSource| {
            src.starts_with(WIKI_HREF_PREFIX).then(|| rsx! { WikiInlineImage { from: page_id.clone(), href: src, alt, title, revision } })
        }
    });
    let follow = use_callback(move |press: LinkPress| on_link.call(press.href));
    let open_link = use_callback(move |href: String| {
        on_link.call(href);
    });

    let root = use_element();
    let (narrow, cramped) = (use_signal(|| false), use_signal(|| false));
    use_resize(root, move |width, _| {
        put(narrow, width < ASIDE_MIN_WIDTH);
        put(cramped, width < PROPERTIES_STACK_WIDTH);
    });
    let mut popover = use_signal(|| false);
    let aside_button = use_element();
    use_layout((narrow(), page_id.clone()), move || put(popover, false));
    let region = use_resizable(ResizableOptions {
        default_size: 280.0,
        min_size: 220.0,
        max_size: 420.0,
        collapsible: true,
        default_is_collapsed: Some(!read_stored_flag(ASIDE_KEY, true)),
        auto_save_id: Some(ASIDE_KEY.to_owned()),
        ..ResizableOptions::default()
    });
    let aside_open = !region.is_collapsed;
    let (collapse, expand) = (region.collapse, region.expand);
    let toggle_aside = move |_| {
        if narrow() {
            popover.toggle();
        } else if aside_open {
            collapse.call(());
        } else {
            expand.call(());
        }
    };

    let outline: Vec<OutlineItem> = if is_html {
        let items = data.iter().filter_map(|data| data.outline.as_ref()).flatten();
        items.map(|item| OutlineItem { id: item.anchor.clone(), label: item.text.clone(), level: item.level }).collect()
    } else {
        drawn.items.cloned()
    };
    let aside_page = data.clone().filter(|data| {
        outline.len() > 1 || !data.backlinks.is_empty() || !data.outgoing.is_empty() || !data.broken.is_empty() || (is_html && !data.metadata.is_empty())
    });
    let has_aside = aside_page.is_some();
    let mut held_aside = use_hook(|| CopyValue::new(false));
    if data.is_some() {
        held_aside.set(has_aside);
    }
    let aside_available = *held_aside.peek();
    let groups = use_signal(|| AsideGroups { open: vec![BACKLINKS.to_owned()], seen: HashSet::from([BACKLINKS.to_owned()]) });
    let aside_scroll = use_element();
    let on_section = use_callback(move |id: String| {
        if is_html {
            frame.reveal(id);
        } else {
            drawn.reveal(&id);
        }
        put(popover, false);
    });
    let on_aside_open = use_callback(move |page_id: String| {
        put(popover, false);
        on_open.call(page_id);
    });
    let shown_section: ReadSignal<Option<String>> = if is_html { section.into() } else { drawn.active.into() };
    let aside = |scroll: Option<ElementRef>| {
        let page = aside_page.clone()?;
        let outline = outline.clone();
        Some(rsx! {
            DocumentAside { page, outline, section: shown_section, shows_properties: is_html, preview_of, scroll, groups, on_section, on_open: on_aside_open }
        })
    };

    let title = data.as_ref().map_or_else(|| file_name(&page_id), |data| data.title.clone());
    let modified_at = data.as_ref().and_then(|data| data.modified_at.clone()).filter(|at| !at.is_empty());
    let file_path = data.as_ref().and_then(|data| data.file_path.clone()).filter(|path| !path.is_empty()).zip(shell::bridge());
    let start_content = rsx! {
        BackButton {}
        IconButton { label: t!("Back (⌘[)"), disabled: !can_go_back, on_click: move |_| on_history.call(HistoryDirection::Back), ChevronLeft { size: 16.0 } }
        IconButton { label: t!("Forward (⌘])"), disabled: !can_go_forward, on_click: move |_| on_history.call(HistoryDirection::Forward), ChevronRight { size: 16.0 } }
        Crumbs { page_id: page_id.clone(), title: title.clone(), on_reveal_folder }
    };
    let end_content = rsx! {
        if let Some(modified_at) = modified_at.clone().filter(|_| is_html) {
            Timestamp { value: modified_at, format: TimestampFormat::DateTime, r#type: TextLook::Supporting, color: InkColor::Secondary, class: "wiki-toolbar-time" }
        }
        if is_html {
            IconButton { label: t!("Find in document (⌘F)"), on_click: move |_| frame.open_find(), Search { size: 16.0 } }
        }
        if let Some((path, shell)) = file_path {
            IconButton {
                label: t!("Open in editor"),
                on_click: {
                    let path = path.clone();
                    move |_| open_file(path.clone())
                },
                SquarePen { size: 16.0 }
            }
            IconButton {
                label: t!("Show in Finder"),
                on_click: move |_| {
                    let _ = shell.reveal_path(&path);
                },
                FolderOpen { size: 16.0 }
            }
        }
        if aside_available {
            IconButton {
                reference: aside_button,
                label: t!("Contents and links"),
                aria_pressed: if narrow() { popover() } else { aside_open },
                on_click: toggle_aside,
                PanelRight { size: 16.0 }
            }
        }
    };

    let body = if let Some((data, html)) = data.clone().zip(html) {
        rsx! {
            for page_id in [page_id.clone()] {
                HtmlFrame {
                    key: "{page_id}",
                    handle: frame,
                    html: html.clone(),
                    title: data.title.clone(),
                    plain: data.html_plain == Some(true),
                    fragment: pending_fragment.clone(),
                    scroll_y: pending_scroll,
                    preview: preview_of,
                    on_navigate: on_frame_link,
                    on_history,
                    on_scroll: on_frame_scroll,
                    on_section: move |id| put(section, id),
                }
            }
        }
    } else {
        rsx! {
            for page_id in [page_id.clone()] {
                div {
                    key: "{page_id}",
                    class: "wiki-doc-scroll",
                    onmounted: scroll.mount(),
                    onscroll: {
                        let page_id = page_id.clone();
                        move |_| {
                            if let Some(container) = scroll.get() {
                                on_scroll_position.call((page_id.clone(), container.scroll_y()));
                            }
                        }
                    },
                    if let Some(data) = data.clone() {
                        Article {
                            page: data,
                            title: title.clone(),
                            title_hidden: drawn.title_hidden,
                            cramped,
                            on_link: follow,
                            render_image,
                        }
                    } else if let Some(error) = page.error() {
                        div { class: "wiki-article",
                            Text { color: TextColor::Secondary, class: "selectable", "{error}" }
                        }
                    } else {
                        ArticleSkeleton {}
                    }
                    if markdown.is_some() {
                        MarkdownLinkPreview { container: scroll, page_id: page_id.clone(), preview_of, on_open: open_link }
                    }
                }
            }
        }
    };

    let end = (aside_available && !narrow()).then(|| {
        let docked = aside(Some(aside_scroll)).unwrap_or_else(|| rsx! { AsideSkeleton {} });
        rsx! {
            ResizeHandle { direction: ResizableDirection::Horizontal, resizable: region.props, label: t!("Resize side panel"), is_always_visible: false }
            LayoutPanel {
                resizable: region.props,
                padding: SpacingStep::S0,
                is_scrollable: false,
                has_divider: false,
                label: t!("Contents and links"),
                role: "complementary",
                class: "wiki-aside",
                div { class: "wiki-aside-scroll", onmounted: aside_scroll.mount(), {docked} }
            }
        }
    });
    let floating = if narrow() && popover() { aside(None) } else { None };
    rsx! {
        div { class: "wiki-doc", onmounted: root.mount(),
            Toolbar { label: t!("Document"), size: ToolbarSize::Sm, gap: SpacingStep::S1, class: "wiki-toolbar", start_content, end_content }
            Layout {
                height: LayoutHeight::Fill,
                class: "wiki-doc-main",
                content: rsx! {
                    LayoutContent { padding: SpacingStep::S0, is_scrollable: false, class: "wiki-doc-content", {body} }
                },
                end,
            }
            if let Some(floating) = floating {
                Popover {
                    anchor_ref: aside_button,
                    is_open: true,
                    on_open_change: move |open| put(popover, open),
                    placement: Placement::Below,
                    alignment: Alignment::End,
                    width: Length::Px(300.0),
                    padding: SpacingStep::S0,
                    label: t!("Contents and links"),
                    content: rsx! {
                        div { class: "wiki-aside-scroll wiki-aside-floating", {floating} }
                    },
                }
            }
        }
    }
}

#[component]
fn Article(
    page: LoadedPage,
    title: String,
    title_hidden: ReadSignal<bool>,
    cramped: ReadSignal<bool>,
    on_link: Callback<LinkPress, bool>,
    render_image: Callback<ImageSource, Option<Element>>,
) -> Element {
    let wide = page.image.is_some() || page.text.is_some();
    let content = if let Some(image) = &page.image {
        rsx! { WikiImageView { src: image.src.clone(), title: page.title.clone() } }
    } else if let Some(text) = &page.text {
        rsx! { WikiTextView { content: text.content.clone(), language: text.language.clone() } }
    } else if let Some(markdown) = &page.markdown {
        rsx! { Markdown { source: markdown.to_string(), on_link, render_image } }
    } else {
        let reason = page.unreadable_reason.clone().unwrap_or_else(|| t!("Can't read this document."));
        rsx! { Text { color: TextColor::Secondary, class: "selectable", "{reason}" } }
    };
    rsx! {
        Appear {
            preset: EntryAnimationPreset::SlideUp,
            class: if wide { "wiki-article wiki-article-wide" } else { "wiki-article" },
            "data-title-hidden": title_hidden().then_some(""),
            header { class: "wiki-article-head",
                Text { r#as: "h1", r#type: TextType::Display2, class: "wiki-article-title selectable", "{title}" }
                if let Some(modified_at) = page.modified_at.clone().filter(|at| !at.is_empty()) {
                    div { class: "wiki-article-meta",
                        Text { r#type: TextType::Supporting, color: TextColor::Secondary, {t!("Last modified")} }
                        Timestamp { value: modified_at, format: TimestampFormat::DateTime, r#type: TextLook::Supporting, color: InkColor::Secondary }
                    }
                }
            }
            if !page.metadata.is_empty() {
                Properties { metadata: page.metadata.clone(), stacked: cramped(), in_article: true }
            }
            {content}
        }
    }
}

#[component]
fn ArticleSkeleton() -> Element {
    rsx! {
        div { class: "wiki-article wiki-article-skeleton", role: "status", "aria-label": t!("Loading the document…"),
            Skeleton { width: "55%", height: 36, index: 0 }
            Skeleton { width: 180, height: 12, index: 1 }
            div { class: "wiki-article-skeleton-lines",
                for (index , width) in [100, 96, 88, 92, 64].into_iter().enumerate() {
                    Skeleton { key: "{index}", width: "{width}%", height: 12, index: index as i64 + 2 }
                }
            }
        }
    }
}

#[component]
fn AsideSkeleton() -> Element {
    rsx! {
        div { class: "wiki-aside-body", role: "status", "aria-label": t!("Loading contents and links…"),
            div { class: "wiki-aside-outline",
                Skeleton { width: 72, height: 10, index: 0 }
                for (index , width) in [70, 52, 64, 44].into_iter().enumerate() {
                    Skeleton { key: "{index}", width: "{width}%", height: 12, index: index as i64 + 1 }
                }
            }
        }
    }
}

#[component]
fn DocumentAside(
    page: LoadedPage,
    outline: Vec<OutlineItem>,
    section: ReadSignal<Option<String>>,
    shows_properties: bool,
    preview_of: Callback<String, FramePreviewReply>,
    scroll: Option<ElementRef>,
    groups: Signal<AsideGroups>,
    on_section: EventHandler<String>,
    on_open: EventHandler<String>,
) -> Element {
    let own_scroll = use_element();
    let animated_layout = use_animated_layout(scroll.unwrap_or(own_scroll));
    let mut groups = groups;
    let on_groups = use_callback(move |open: Vec<String>| {
        let mut groups = groups.write();
        groups.seen.extend(open.iter().cloned());
        groups.open = open;
    });
    let AsideGroups { open, seen } = groups();
    let group = |id: &'static str, title: String, count: usize, content: &dyn Fn() -> Element| {
        (count > 0).then(|| {
            let trigger = rsx! {
                span { class: "wiki-aside-group-head",
                    Text { r#type: TextType::Label, color: TextColor::Inherit, "{title}" }
                    Badge { variant: BadgeVariant::Neutral, label: count as i64 }
                }
            };
            let content = seen.contains(id).then(content);
            rsx! {
                Collapsible { key: "{id}", value: id, animated_layout, class: "wiki-aside-group", trigger,
                    div { class: "wiki-aside-group-body", {content} }
                }
            }
        })
    };
    let links = |pages: &[WikiPageRef]| {
        let pages = pages.to_vec();
        rsx! { PageLinks { pages, on_open, preview_of } }
    };
    let shown: Vec<Element> = [
        group(PROPERTIES, t!("Properties"), if shows_properties { page.metadata.len() } else { 0 }, &|| {
            rsx! { Properties { metadata: page.metadata.clone(), stacked: true } }
        }),
        group(BACKLINKS, t!("Backlinks"), page.backlinks.len(), &|| links(&page.backlinks)),
        group(OUTGOING, t!("Outgoing links"), page.outgoing.len(), &|| links(&page.outgoing)),
        group(BROKEN, t!("Broken links"), page.broken.len(), &|| {
            rsx! {
                div { class: "wiki-aside-broken",
                    for target in &page.broken {
                        Text { key: "{target}", r#as: "div", r#type: TextType::Supporting, color: TextColor::Secondary, class: "wiki-aside-path selectable", "{target}" }
                    }
                }
            }
        }),
    ]
    .into_iter()
    .flatten()
    .collect();
    rsx! {
        div { class: "wiki-aside-body", onmounted: own_scroll.mount(),
            if outline.len() > 1 {
                AsideOutline { items: outline, section, on_section }
            }
            if !shown.is_empty() {
                CollapsibleGroup {
                    r#type: CollapsibleGroupType::Multiple,
                    value: open,
                    on_change: on_groups,
                    has_dividers: true,
                    density: ItemDensity::Balanced,
                    chevron_position: ChevronPosition::End,
                    class: "wiki-aside-groups",
                    {shown.into_iter()}
                }
            }
        }
    }
}

#[component]
fn AsideOutline(items: Vec<OutlineItem>, section: ReadSignal<Option<String>>, on_section: EventHandler<String>) -> Element {
    let root = use_element();
    use_listener_with(Target::Element(root), "click", ListenerOptions { capture: true, ..ListenerOptions::default() }, move |event| {
        let Some(link) = event.target_element().and_then(|target| target.closest_html("a[href^='#']")) else { return };
        event.prevent_default();
        on_section.call(link.get_attribute("href").unwrap_or_default().chars().skip(1).collect());
    });
    rsx! {
        section { class: "wiki-aside-outline", onmounted: root.mount(), "aria-label": t!("Contents"),
            Text { r#as: "h2", r#type: TextType::Supporting, color: TextColor::Secondary, class: "wiki-aside-title", {t!("In this document")} }
            Outline {
                items,
                active_id: section().unwrap_or_default(),
                label: t!("Contents"),
                density: OutlineDensity::Compact,
                has_scroll_on_click: false,
            }
        }
    }
}

#[component]
fn Properties(metadata: Vec<WikiMetadataRow>, stacked: bool, #[props(default = false)] in_article: bool) -> Element {
    let label = if stacked {
        MetadataLabel { position: Some(MetadataLabelPosition::Top), width: None }
    } else {
        MetadataLabel { position: Some(MetadataLabelPosition::Start), width: Some(Length::Px(120.0)) }
    };
    rsx! {
        MetadataList {
            columns: MetadataColumns::Single,
            label,
            class: if in_article { "wiki-props wiki-props-article selectable" } else { "wiki-props selectable" },
            for (index , field) in metadata.into_iter().enumerate() {
                Property { key: "{index}:{field.key}", field }
            }
        }
    }
}

#[component]
fn Property(field: WikiMetadataRow) -> Element {
    let mut expanded = use_signal(|| false);
    let WikiMetadataRow { key, values } = field;
    let folds = values.len() > PROPERTY_FOLD_OVER;
    let shown = if folds && !expanded() { &values[..PROPERTY_LINES] } else { &values[..] };
    let hidden = values.len().saturating_sub(PROPERTY_LINES);
    rsx! {
        MetadataListItem { label: rsx! { "{key}" },
            div { class: "wiki-prop-value",
                for (index , value) in shown.iter().enumerate() {
                    div { key: "{index}", "{value}" }
                }
                if folds {
                    Button { variant: ButtonVariant::Link, on_click: move |_| expanded.toggle(),
                        {if expanded() { t!("Show less") } else { t!("Show {valuesCount} more", valuesCount = hidden) }}
                    }
                }
            }
        }
    }
}

#[component]
fn PageLinks(pages: Vec<WikiPageRef>, on_open: EventHandler<String>, preview_of: Callback<String, FramePreviewReply>) -> Element {
    rsx! {
        div { class: "wiki-aside-links",
            for page in pages {
                PageLink { key: "{page.id}", page, on_open, preview_of }
            }
        }
    }
}

#[component]
fn PageLink(page: WikiPageRef, on_open: EventHandler<String>, preview_of: Callback<String, FramePreviewReply>) -> Element {
    let WikiPageRef { id, title } = page.clone();
    rsx! {
        LinkPreview { page, preview_of,
            Item {
                density: ItemDensity::Compact,
                class: "wiki-aside-link",
                label: rsx! { "{title}" },
                label_lines: 1,
                description: rsx! { span { class: "wiki-aside-path", "{id}" } },
                description_lines: 1,
                on_click: {
                    let id = id.clone();
                    move |_| on_open.call(id.clone())
                },
            }
        }
    }
}

fn crumb_folders(page_id: &str) -> Vec<(String, String)> {
    let parts: Vec<&str> = page_id.split('/').filter(|part| !part.is_empty()).collect();
    let folders = &parts[..parts.len().saturating_sub(1)];
    folders.iter().enumerate().map(|(index, part)| ((*part).to_owned(), folders[..=index].join("/"))).collect()
}

#[component]
fn Crumbs(page_id: String, title: String, on_reveal_folder: EventHandler<String>) -> Element {
    rsx! {
        Breadcrumbs { label: t!("Document path"), class: "wiki-crumbs",
            for (part , path) in crumb_folders(&page_id) {
                BreadcrumbItem { key: "{path}", on_click: move |_| on_reveal_folder.call(path.clone()), "{part}" }
            }
            BreadcrumbItem { is_current: true,
                span { title: "{page_id}", "{title}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 파일_이름은_문서_확장자만_뗀다() {
        assert_eq!(file_name("wiki/a/tokens.md"), "tokens");
        assert_eq!(file_name("wiki/a/Overview.HTML"), "Overview");
        assert_eq!(file_name("a.htm"), "a");
        assert_eq!(file_name("wiki/a.md.png"), "a.md.png");
    }

    #[test]
    fn 경로의_폴더마다_펼칠_자리를_준다() {
        let folder = |name: &str, path: &str| (name.to_owned(), path.to_owned());
        assert_eq!(crumb_folders("wiki/concepts/a.md"), [folder("wiki", "wiki"), folder("concepts", "wiki/concepts")]);
        assert_eq!(crumb_folders("//wiki//a.md"), [folder("wiki", "wiki")]);
        assert_eq!(crumb_folders("a.md"), []);
        assert_eq!(crumb_folders(""), []);
    }
}
