use std::cell::Cell;

use jskit::text;
use ui_base::icons::{ArrowUp, ChevronDown, CircleAlert, Square, TriangleAlert};
use ui_base::prelude::*;
use ui_base::{ElementExt, ListenerOptions, NativeEvent, listen, watch_resize};
use web_sys::{HtmlElement, ScrollBehavior, ScrollToOptions};

use super::form::{is_ime_key, use_live_text, use_undo_steps};
use super::hooks::{emit, merged};
use super::layout::{Length, attribute, is_renderable, prefers_reduced_motion, rendered, styled, taken, use_provided};

jskit::string_enum! {
    pub enum ChatDensity { Compact = "compact", Balanced = "balanced", Spacious = "spacious" }
    pub enum ChatMessageSender { User = "user", Assistant = "assistant", System = "system" }
    pub enum ChatComposerElevation { None = "none", Low = "low" }
    pub enum ChatStatusPosition { Top = "top", Bottom = "bottom" }
    pub enum ChatStatusType { Error = "error", Warning = "warning" }
    pub enum ChatBubbleVariant { Filled = "filled", Ghost = "ghost" }
    pub enum ChatSystemMessageVariant { Default = "default", Divider = "divider" }
    pub enum ChatSendButtonSize { Sm = "sm", Md = "md" }
}

const FOLLOW_GAP: f64 = 10.0;
const BUTTON_GAP: f64 = 100.0;

fn put(mut signal: Signal<bool>, value: bool) {
    if *signal.peek() != value {
        signal.set(value);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ScrollRead {
    follows: Option<bool>,
    is_away: bool,
    is_read: bool,
}

fn read_scroll(gap: f64, top: f64, before: f64, is_gliding: bool) -> ScrollRead {
    let at_end = gap <= FOLLOW_GAP;
    let follows = if at_end {
        Some(true)
    } else if !is_gliding && top < before - 1.0 {
        Some(false)
    } else {
        None
    };
    ScrollRead { follows, is_away: gap > BUTTON_GAP, is_read: at_end }
}

#[derive(Clone, Copy)]
struct ChatLayoutScope {
    root: ElementRef,
    following: CopyValue<bool>,
    gliding: CopyValue<bool>,
    lists: CopyValue<i64>,
    away: Signal<bool>,
    unread: Signal<bool>,
}

impl ChatLayoutScope {
    fn jump(self) {
        if let Some(element) = self.root.get() {
            element.set_scroll_y(f64::from(element.scroll_height()));
        }
    }

    fn scrolled(mut self, element: &HtmlElement, before: &Cell<f64>) {
        let top = element.scroll_y();
        let gap = f64::from(element.scroll_height()) - top - f64::from(element.client_height());
        let read = read_scroll(gap, top, before.replace(top), *self.gliding.peek());
        if let Some(follows) = read.follows {
            self.following.set(follows);
        }
        put(self.away, read.is_away);
        if read.is_read {
            put(self.unread, false);
        }
    }

    fn attach(mut self) {
        *self.lists.write() += 1;
        if *self.following.peek() {
            self.jump();
        }
    }

    fn detach(mut self) {
        if let Ok(mut lists) = self.lists.try_write() {
            *lists -= 1;
        }
    }

    fn resized(self, grew: bool) {
        if *self.following.peek() {
            self.jump();
        } else if grew {
            put(self.unread, true);
        }
    }

    fn glide(mut self) {
        let Some(element) = self.root.get() else { return };
        self.following.set(true);
        put(self.unread, false);
        if prefers_reduced_motion() {
            self.jump();
            return;
        }
        self.gliding.set(true);
        let options = ScrollToOptions::new();
        options.set_top(f64::from(element.scroll_height()));
        options.set_behavior(ScrollBehavior::Smooth);
        element.scroll_to_with_scroll_to_options(&options);
    }
}

fn dock_pad(density: ChatDensity) -> &'static str {
    match density {
        ChatDensity::Compact => "px-2 pb-2",
        ChatDensity::Balanced => "px-3 pb-3",
        ChatDensity::Spacious => "px-4 pb-3",
    }
}

#[component]
pub fn ChatLayout(
    composer: Element,
    empty_state: Option<Element>,
    scroll_button: Option<Element>,
    #[props(default = ChatDensity::Balanced)] density: ChatDensity,
    class: Option<String>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let own = use_element();
    let root = reference.unwrap_or(own);
    let away = use_signal(|| false);
    let unread = use_signal(|| false);
    let scope = use_context_provider(|| ChatLayoutScope {
        root,
        following: CopyValue::new(true),
        gliding: CopyValue::new(false),
        lists: CopyValue::new(0),
        away,
        unread,
    });

    use_mount(move || {
        let element = root.get()?;
        let before = std::rc::Rc::new(Cell::new(element.scroll_y()));
        let passive = ListenerOptions { capture: false, passive: Some(true) };
        let scroll = listen(&element, "scroll", passive, {
            let (element, before) = (element.clone(), before.clone());
            move |_| scope.scrolled(&element, &before)
        });
        let ended = listen(&element, "scrollend", ListenerOptions::default(), {
            let element = element.clone();
            move |_| {
                let mut gliding = scope.gliding;
                gliding.set(false);
                scope.scrolled(&element, &before);
            }
        });
        let viewport = watch_resize(&[&element], move || {
            if *scope.lists.peek() > 0 && *scope.following.peek() {
                scope.jump();
            }
        });
        Some(move || drop((scroll, ended, viewport)))
    });

    let mut attributes = attributes;
    let landing_prop = taken(&mut attributes, "data-landing");
    let empty_state = rendered(empty_state).filter(|_| !is_renderable(&children));
    let landing = landing_prop.is_some() || empty_state.is_some();
    let button = match scroll_button {
        Some(button) => rendered(Some(button)),
        None => {
            let is_unread = unread.cloned();
            Some(rsx! {
                ChatLayoutScrollButton {
                    is_visible: away.cloned() || is_unread,
                    label: is_unread.then(|| t!("New messages")),
                    on_click: move |()| scope.glide(),
                }
            })
        }
    };

    rsx! {
        div {
            "data-landing": landing.then(|| landing_prop.unwrap_or_default()),
            class: classes!("relative flex min-h-0 flex-1 flex-col overflow-x-hidden overflow-y-auto", landing.then_some("justify-center"), class),
            onmounted: root.mount(),
            ..attributes,
            div {
                class: classes!(
                    "mx-auto flex w-full flex-col pb-6",
                    if landing { "flex-none" } else { "shrink-0 grow" },
                    if density == ChatDensity::Spacious { "max-w-[calc(var(--chat-column-max)+2rem)] px-4" } else { "max-w-(--chat-column-max)" },
                ),
                if let Some(empty_state) = empty_state {
                    div { class: "flex flex-col items-center justify-center", {empty_state} }
                } else {
                    {children}
                }
            }
            div { class: "pointer-events-none sticky bottom-0 z-10 shrink-0",
                if let Some(button) = button {
                    div { class: "absolute inset-x-0 bottom-full", {button} }
                }
                div { class: classes!("pointer-events-auto relative", dock_pad(density)),
                    div { "aria-hidden": "true", class: "pointer-events-none absolute inset-x-0 top-1/2 bottom-0 bg-app" }
                    div { class: "relative mx-auto w-full max-w-(--chat-column-max)", {composer} }
                }
            }
        }
    }
}

#[component]
pub fn ChatLayoutScrollButton(
    is_visible: bool,
    label: Option<String>,
    on_click: EventHandler<()>,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let name = label.clone().unwrap_or_else(|| t!("Jump to bottom"));
    rsx! {
        div { class: classes!("pointer-events-none flex justify-center pb-3", class), ..attributes,
            button {
                r#type: "button",
                "data-chat-scroll-button": "",
                "aria-label": "{name}",
                title: label.is_none().then(|| name.clone()),
                "inert": (!is_visible).then_some(""),
                onclick: move |_| on_click.call(()),
                class: classes!(
                    "popover-surface inline-flex h-8 items-center justify-center gap-1 rounded-full text-body font-medium text-ink",
                    "hover:bg-[color-mix(in_srgb,var(--color-composer),var(--color-ink)_7%)]",
                    "transition-[opacity,scale,visibility,background-color] duration-(--duration-hover) ease-out motion-reduce:transition-none",
                    if label.is_none() { "w-8" } else { "ps-2 pe-3" },
                    if is_visible { "pointer-events-auto visible scale-100 opacity-100" } else { "invisible scale-96 opacity-0" },
                ),
                ChevronDown { size: 16 }
                if let Some(label) = label.clone() {
                    span { class: "whitespace-nowrap", "{label}" }
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct ChatListScope(Signal<ChatDensity>);

#[derive(Clone, Copy)]
struct ChatMessageScope(Signal<ChatMessageSender>);

fn list_density(density: ChatDensity) -> &'static str {
    match density {
        ChatDensity::Compact => "gap-2 px-3 py-2",
        ChatDensity::Balanced => "gap-4 p-4",
        ChatDensity::Spacious => "gap-6 p-6",
    }
}

#[component]
pub fn ChatMessageList(
    #[props(default = false)] is_streaming: bool,
    #[props(default = ChatDensity::Balanced)] density: ChatDensity,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let layout = use_hook(try_consume_context::<ChatLayoutScope>);
    let inner = use_element();
    use_provided(density, ChatListScope);

    use_mount(move || {
        let layout = layout?;
        layout.attach();
        let watch = inner.get().and_then(|element| {
            let height = Cell::new(element.offset_height());
            let watched = element.clone();
            watch_resize(&[&element], move || {
                let next = watched.offset_height();
                let grew = next > height.replace(next);
                layout.resized(grew);
            })
        });
        Some(move || {
            drop(watch);
            layout.detach();
        })
    });

    rsx! {
        div {
            role: "log",
            "aria-live": "polite",
            "aria-busy": is_streaming.then_some("true"),
            tabindex: "0",
            class: classes!("flex min-h-0 flex-1 flex-col focus-visible:outline-offset-[-2px]", class),
            ..attributes,
            div { onmounted: inner.mount(), class: classes!("flex min-h-0 flex-1 flex-col", list_density(density)),
                div { "aria-hidden": "true", class: "min-h-0 flex-1" }
                {children}
            }
        }
    }
}

fn sender_label(sender: ChatMessageSender) -> String {
    match sender {
        ChatMessageSender::User => t!("Sent message"),
        ChatMessageSender::Assistant => t!("Received message"),
        ChatMessageSender::System => t!("Notification"),
    }
}

fn use_sender() -> ChatMessageSender {
    use_hook(try_consume_context::<ChatMessageScope>).map_or(ChatMessageSender::Assistant, |scope| scope.0.cloned())
}

#[component]
pub fn ChatMessage(
    sender: ChatMessageSender,
    avatar: Option<Element>,
    metadata: Option<Element>,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let list = use_hook(try_consume_context::<ChatListScope>);
    let density = list.map_or(ChatDensity::Balanced, |scope| scope.0.cloned());
    use_provided(sender, ChatMessageScope);
    let mut attributes = attributes;
    let label = taken(&mut attributes, "aria-label").unwrap_or_else(|| sender_label(sender));
    let avatar = rendered(avatar).filter(|_| sender != ChatMessageSender::System);
    let metadata = rendered(metadata).filter(|_| sender != ChatMessageSender::System);
    let avatar_gap = match density {
        ChatDensity::Compact => "gap-1.5",
        ChatDensity::Balanced => "gap-2",
        ChatDensity::Spacious => "gap-3",
    };
    rsx! {
        article {
            "aria-label": "{label}",
            "data-sender": sender.as_str(),
            class: classes!(
                "flex max-w-full items-start",
                match sender {
                    ChatMessageSender::User => "flex-row-reverse",
                    ChatMessageSender::System => "justify-center",
                    ChatMessageSender::Assistant => "flex-row",
                },
                avatar.is_some().then_some(avatar_gap),
                class,
            ),
            ..attributes,
            if let Some(avatar) = avatar.clone() {
                div { class: "shrink-0 empty:hidden", {avatar} }
            }
            div {
                class: classes!(
                    "flex min-w-0 flex-1 flex-col",
                    match sender {
                        ChatMessageSender::User => "items-end",
                        ChatMessageSender::System => "max-w-[90%] items-center",
                        ChatMessageSender::Assistant => "items-start",
                    },
                ),
                div {
                    class: classes!(
                        "flex w-full min-w-0 flex-col",
                        match sender {
                            ChatMessageSender::User => "items-end",
                            ChatMessageSender::System => "items-center",
                            ChatMessageSender::Assistant => "items-start",
                        },
                        match density {
                            ChatDensity::Compact => "gap-0.5",
                            ChatDensity::Balanced => "gap-1",
                            ChatDensity::Spacious => "gap-1.5",
                        },
                    ),
                    {children}
                }
                if let Some(metadata) = metadata {
                    div { class: "empty:hidden", {metadata} }
                }
            }
        }
    }
}

#[component]
pub fn ChatMessageBubble(
    #[props(default = ChatBubbleVariant::Filled)] variant: ChatBubbleVariant,
    width: Option<Length>,
    metadata: Option<Element>,
    class: Option<String>,
    style: Option<String>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let user = use_sender() == ChatMessageSender::User;
    let sized = width.is_some();
    let rules = [("width", width.map(|width| width.css())), ("max-width", sized.then(|| "100%".to_owned()))];
    let mut own = styled(rules, style.as_deref());
    own.extend(reference.map(|reference| onmounted(reference.mount())));
    let all = merged(attributes, own);
    let class = if variant == ChatBubbleVariant::Ghost {
        classes!("flex min-w-0 flex-col px-4 text-chat wrap-break-word", "text-ink", (!sized).then_some("max-w-full"), class)
    } else {
        classes!(
            "flex min-w-0 flex-col px-4 text-chat wrap-break-word",
            "min-w-9 rounded-4xl py-2",
            (!sized).then_some("max-w-[min(var(--chat-bubble-max),80%)]"),
            if user { "bg-bubble-user text-bubble-user-ink" } else { "bg-card text-ink" },
            class,
        )
    };
    rsx! {
        div { dir: "auto", "data-variant": variant.as_str(), class, ..all, {children} }
        if let Some(metadata) = rendered(metadata) {
            div { class: classes!("px-4", user.then_some("text-end")), {metadata} }
        }
    }
}

#[component]
pub fn ChatMessageMetadata(
    timestamp: Option<Element>,
    footer: Option<Element>,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let sender = use_sender();
    let timestamp = rendered(timestamp);
    let footer = rendered(footer);
    if timestamp.is_none() && footer.is_none() && !is_renderable(&children) {
        return rsx! {};
    }
    let has_both = timestamp.is_some() && footer.is_some();
    rsx! {
        div {
            class: classes!(
                "mt-1 flex items-center gap-1 text-meta text-ink-tertiary",
                (sender == ChatMessageSender::User).then_some("flex-row-reverse"),
                class,
            ),
            ..attributes,
            if let Some(timestamp) = timestamp {
                span { class: "font-medium tabular-nums", {timestamp} }
            }
            if has_both {
                span { "aria-hidden": "true", "·" }
            }
            {footer}
            {children}
        }
    }
}

#[component]
pub fn ChatSystemMessage(
    #[props(default = ChatSystemMessageVariant::Default)] variant: ChatSystemMessageVariant,
    icon: Option<Element>,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    let icon = rendered(icon);
    if variant == ChatSystemMessageVariant::Divider {
        return rsx! {
            div {
                "data-variant": "divider",
                class: classes!("flex w-full items-center gap-3 text-meta text-ink-tertiary", class),
                ..attributes,
                span { "aria-hidden": "true", class: "h-px min-w-4 flex-1 bg-line" }
                span { class: "flex min-w-0 items-center gap-1.5 text-center",
                    if let Some(icon) = icon {
                        span { class: "inline-flex shrink-0 items-center", {icon} }
                    }
                    {children}
                }
                span { "aria-hidden": "true", class: "h-px min-w-4 flex-1 bg-line" }
            }
        };
    }
    rsx! {
        div { class: classes!("flex items-center justify-center gap-2 py-1 text-center text-meta text-ink-tertiary", class), ..attributes,
            span { class: "inline-flex min-w-0 items-center gap-1.5",
                if let Some(icon) = icon {
                    span { class: "inline-flex shrink-0 items-center", {icon} }
                }
                {children}
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChatComposerStatus {
    pub r#type: ChatStatusType,
    pub message: Option<String>,
}

#[derive(Clone, PartialEq)]
struct ComposerState {
    can_send: bool,
    is_stop_shown: bool,
    submit: EventHandler<()>,
    on_stop: Option<EventHandler<()>>,
}

#[derive(Clone, Copy)]
struct ComposerScope(Signal<ComposerState>);

fn composer_density(density: ChatDensity) -> &'static str {
    match density {
        ChatDensity::Compact => "gap-1 p-2",
        ChatDensity::Balanced | ChatDensity::Spacious => "gap-2 p-3",
    }
}

const INTERACTIVE: &str = "button, a, input, select, textarea, [role=\"button\"], [contenteditable=\"true\"]";

#[component]
fn ComposerStatusLine(status: ChatComposerStatus, position: ChatStatusPosition) -> Element {
    let is_error = status.r#type == ChatStatusType::Error;
    rsx! {
        div {
            role: if is_error { "alert" } else { "status" },
            class: classes!(
                "relative z-0 flex items-center gap-2 px-4 text-meta",
                if is_error { "bg-danger-muted text-danger" } else { "bg-warning-muted text-warning" },
                if position == ChatStatusPosition::Top {
                    "mb-[calc(-1*var(--ui-composer-radius))] rounded-t-[var(--ui-composer-radius)] pt-2 pb-[calc(var(--spacing-2)+var(--ui-composer-radius))]"
                } else {
                    "mt-[calc(-1*var(--ui-composer-radius))] rounded-b-[var(--ui-composer-radius)] pt-[calc(var(--spacing-2)+var(--ui-composer-radius))] pb-2"
                },
            ),
            if is_error {
                CircleAlert { size: 14, class: "shrink-0" }
            } else {
                TriangleAlert { size: 14, class: "shrink-0" }
            }
            if let Some(message) = status.message {
                span { class: "min-w-0", "{message}" }
            }
        }
    }
}

#[component]
pub fn ChatComposer(
    value: Option<String>,
    on_change: Option<EventHandler<String>>,
    on_submit: EventHandler<String>,
    on_stop: Option<EventHandler<()>>,
    #[props(default = false)] is_stop_shown: bool,
    #[props(default = false)] is_disabled: bool,
    placeholder: Option<String>,
    #[props(default = ChatDensity::Balanced)] density: ChatDensity,
    #[props(default = ChatComposerElevation::Low)] elevation: ChatComposerElevation,
    drawer: Option<Element>,
    input: Option<Element>,
    footer_actions: Option<Element>,
    send_actions: Option<Element>,
    send_button: Option<Element>,
    status: Option<ChatComposerStatus>,
    #[props(default = ChatStatusPosition::Bottom)] status_position: ChatStatusPosition,
    on_drag_over: Option<EventHandler<DragEvent>>,
    on_drop: Option<EventHandler<DragEvent>>,
    class: Option<String>,
    style: Option<String>,
    reference: Option<ElementRef>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let mut own = use_signal(String::new);
    let is_controlled = value.is_some();
    let current = value.unwrap_or_else(|| own.cloned());
    let live = use_live_text();
    let area = use_element();
    let field = use_element();
    use_undo_steps(field, &current);

    let update = use_callback(move |next: String| {
        if !is_controlled {
            own.set(next.clone());
        }
        emit(on_change, next);
    });
    let submit = use_callback({
        let current = current.clone();
        move |()| {
            let trimmed = text::trim(&current);
            if trimmed.is_empty() || is_disabled {
                return;
            }
            on_submit.call(trimmed.to_owned());
            update.call(String::new());
        }
    });
    let can_send = !text::trim(&current).is_empty() && !is_disabled;
    use_provided(ComposerState { can_send, is_stop_shown, submit, on_stop }, ComposerScope);

    let focus_field = move |event: MouseEvent| {
        if event.native_target().is_some_and(|target| target.closest(INTERACTIVE).ok().flatten().is_some()) {
            return;
        }
        if let Some(field) = area.get().and_then(|area| area.query_html("textarea, [contenteditable=\"true\"]")) {
            let _ = field.focus();
        }
    };
    let on_key_down = move |event: KeyboardEvent| {
        if event.key() != Key::Enter || event.modifiers().shift() || is_ime_key(&event) {
            return;
        }
        event.prevent_default();
        submit.call(());
    };

    let mut root = styled([("--ui-composer-radius", Some("var(--radius-composer)".to_owned()))], style.as_deref());
    root.push(attribute("aria-disabled", is_disabled.then(|| "true".to_owned())));
    root.extend(on_drag_over.map(ondragover));
    root.extend(on_drop.map(ondrop));
    root.extend(reference.map(|reference| onmounted(reference.mount())));
    let all = merged(attributes, root);
    let top_status = status.clone().filter(|_| status_position == ChatStatusPosition::Top);
    let bottom_status = status.filter(|_| status_position == ChatStatusPosition::Bottom);

    rsx! {
        div { class: classes!("relative isolate flex flex-col", class), ..all,
            if let Some(status) = top_status {
                ComposerStatusLine { status, position: ChatStatusPosition::Top }
            }
            {drawer}
            div {
                onclick: focus_field,
                class: classes!(
                    "relative z-[2] flex cursor-text flex-col rounded-[var(--ui-composer-radius)] bg-composer",
                    "[transition:box-shadow_var(--duration-hover)_ease] motion-reduce:transition-none",
                    if elevation == ChatComposerElevation::Low {
                        "shadow-composer ring-[0.5px] ring-composer-ring hover:ring-hairline focus-within:ring-hairline"
                    } else {
                        "ring-1 ring-line focus-within:ring-hairline"
                    },
                    composer_density(density),
                    is_disabled.then_some("pointer-events-none cursor-default opacity-50"),
                ),
                div { onmounted: area.mount(), class: "flex flex-col",
                    if let Some(input) = input {
                        {input}
                    } else {
                        textarea {
                            onmounted: field.mount(),
                            rows: "1",
                            dir: "auto",
                            value: live.shown(&current),
                            placeholder: placeholder.unwrap_or_else(|| t!("Type a message")),
                            "aria-label": t!("Message"),
                            disabled: is_disabled,
                            oncompositionstart: move |event| live.start(&event),
                            oncompositionend: move |_| live.end(),
                            oninput: move |event| {
                                live.typed(&event.value());
                                update.call(event.value());
                            },
                            onkeydown: on_key_down,
                            class: "field-sizing-content block max-h-44 min-h-[1lh] w-full resize-none overflow-y-auto bg-transparent px-1 py-0.5 text-chat text-ink caret-accent outline-none placeholder:text-ink-tertiary",
                        }
                    }
                }
                div { class: "flex min-h-8 items-center justify-between gap-2",
                    div { class: "flex min-w-0 flex-wrap items-center gap-1", {footer_actions} }
                    div { class: classes!("flex shrink-0 items-center gap-1", (is_disabled && is_stop_shown).then_some("pointer-events-auto")),
                        {send_actions}
                        if let Some(send_button) = send_button {
                            {send_button}
                        } else {
                            ChatSendButton {}
                        }
                    }
                }
            }
            if let Some(status) = bottom_status {
                ComposerStatusLine { status, position: ChatStatusPosition::Bottom }
            }
        }
    }
}

#[component]
pub fn ChatComposerDrawer(
    label: Option<String>,
    class: Option<String>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
    children: Element,
) -> Element {
    rsx! {
        div {
            role: "group",
            "aria-label": label.unwrap_or_else(|| t!("Attachments")),
            class: classes!(
                "relative z-[1] flex flex-wrap items-start gap-1 bg-card px-4 pt-3",
                "mb-[calc(-1*var(--ui-composer-radius,var(--radius-composer)))] rounded-t-[var(--ui-composer-radius,var(--radius-composer))]",
                "pb-[calc(var(--spacing-3)+var(--ui-composer-radius,var(--radius-composer)))]",
                class,
            ),
            ..attributes,
            {children}
        }
    }
}

#[component]
pub fn ChatSendButton(
    #[props(default = ChatSendButtonSize::Md)] size: ChatSendButtonSize,
    is_stop_shown: Option<bool>,
    is_disabled: Option<bool>,
    send_icon: Option<Element>,
    stop_icon: Option<Element>,
    on_send: Option<EventHandler<()>>,
    on_stop: Option<EventHandler<()>>,
    class: Option<String>,
) -> Element {
    let composer = use_hook(try_consume_context::<ComposerScope>).map(|scope| scope.0.cloned());
    let stop = is_stop_shown.or(composer.as_ref().map(|composer| composer.is_stop_shown)).unwrap_or(false);
    let disabled = is_disabled.unwrap_or_else(|| !composer.as_ref().is_some_and(|composer| composer.can_send));
    let on_send = on_send.or(composer.as_ref().map(|composer| composer.submit));
    let on_stop = on_stop.or(composer.and_then(|composer| composer.on_stop));
    let small = size == ChatSendButtonSize::Sm;
    rsx! {
        button {
            r#type: "button",
            "aria-label": if stop { t!("Stop") } else { tc!("chat", "Send") },
            disabled: !stop && disabled,
            onclick: move |_| emit(if stop { on_stop } else { on_send }, ()),
            "data-size": small.then_some("md"),
            class: classes!(
                "ui-icon-button bg-ink text-app enabled:hover:bg-[color-mix(in_srgb,var(--color-ink)_88.5%,var(--color-app))] enabled:hover:text-app enabled:active:bg-ink disabled:opacity-50",
                class,
            ),
            if stop {
                if let Some(icon) = stop_icon {
                    {icon}
                } else {
                    Square { size: if small { 10 } else { 12 }, class: "fill-current" }
                }
            } else {
                if let Some(icon) = send_icon {
                    {icon}
                } else {
                    ArrowUp { size: 16 }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 바닥_가까이면_따라가고_위로_올리면_놓는다() {
        assert_eq!(read_scroll(10.0, 500.0, 500.0, false), ScrollRead { follows: Some(true), is_away: false, is_read: true });
        assert_eq!(read_scroll(60.0, 440.0, 500.0, false), ScrollRead { follows: Some(false), is_away: false, is_read: false });
        assert_eq!(read_scroll(60.0, 499.5, 500.0, false), ScrollRead { follows: None, is_away: false, is_read: false });
        assert_eq!(read_scroll(160.0, 340.0, 500.0, true), ScrollRead { follows: None, is_away: true, is_read: false });
    }
}
