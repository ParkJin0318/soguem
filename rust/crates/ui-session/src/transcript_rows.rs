use std::rc::Rc;

use shared_session::{
    AttachedFile, AttachedFileTarget, AttachedSnippet, CommandCatalog, ConversationContent, ConversationItem, DurationFormat, FRAME_DEFAULT_HEIGHT,
    FileReference, Notice, NoticeKind, StreamingMarkdown, ToolCatalog, ToolDisplayBody, TranscriptRow, TurnProgress, attached_file_label, attached_file_name,
    attached_file_target, file_link_target, file_reference, generated_ui_content, item_duration, link_file_references, row_id, tokens_label,
};
use ui_base::prelude::*;
use ui_kit::icons::{Ban, CircleStop, FileText, Folder, GitFork, Image, Info, Minimize2, Pencil, Power, Quote, Sparkle, Terminal, Timer, TriangleAlert, Undo2};
use ui_kit::ui::{
    ChatBubbleVariant, ChatMessage, ChatMessageBubble, ChatMessageMetadata, ChatMessageSender, ChatSystemMessage, ChatSystemMessageVariant, ChevronPosition,
    Collapsible, Length, Token, TokenSize,
};
use ui_kit::{CodeSource, CopyButton, IconButton, LinkPress, Markdown, Size, Spinner};

use crate::code::CodeBlock;
use crate::command_card_row::{CommandCardRow, CommandText};
use crate::generated_ui::{GeneratedTableRow, GeneratedUIRow};
use crate::links::use_in_app_links;
use crate::local::time_label;
use crate::review_state::use_file_opener;
use crate::session_image::{SessionImages, use_image_session};
use crate::task_chip_row::TaskChipRow;
use crate::text_pacer::{PacedText, use_paced_text};
use crate::tool_rows::{EditSummaryCard, ToolCallRow, ToolGroupRow, render_code, same_edit_summary, same_tool_group};
use crate::worker_chip_row::WorkerChipRow;
use crate::wrap_up_row::WrapUpRow;

const WORKING_FIGURES_AFTER: f64 = 2.0;

#[derive(Clone, Debug)]
pub enum Row {
    Laid(TranscriptRow),
    Working,
}

impl Row {
    pub fn key(&self) -> String {
        match self {
            Row::Laid(row) => row_id(row),
            Row::Working => "working".to_owned(),
        }
    }

    pub(crate) fn item(&self) -> Option<&Rc<ConversationItem>> {
        match self {
            Row::Laid(TranscriptRow::Item { item, .. }) => Some(item),
            _ => None,
        }
    }

    pub(crate) fn is_from_user(&self) -> bool {
        self.item().is_some_and(|item| matches!(item.content, ConversationContent::User { .. }))
    }

    pub(crate) fn is_live_frame(&self) -> bool {
        self.item().and_then(|item| item.call()).is_some_and(|call| ToolCatalog::display(call).body == ToolDisplayBody::GeneratedUi)
    }
}

impl PartialEq for Row {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Row::Working, Row::Working) => true,
            (Row::Laid(TranscriptRow::Item { item, group }), Row::Laid(TranscriptRow::Item { item: other, group: others })) => {
                Rc::ptr_eq(item, other) && group == others
            }
            (Row::Laid(TranscriptRow::ToolGroup { group }), Row::Laid(TranscriptRow::ToolGroup { group: other })) => same_tool_group(group, other),
            (Row::Laid(TranscriptRow::EditSummary { summary }), Row::Laid(TranscriptRow::EditSummary { summary: other })) => same_edit_summary(summary, other),
            _ => false,
        }
    }
}

type ItemHandler = Option<Callback<Rc<ConversationItem>>>;

#[derive(Props, Clone)]
pub struct RowViewProps {
    pub row: Rc<Row>,
    pub started_at: Option<i64>,
    #[props(default)]
    pub expand_all: bool,
    pub progress: Option<TurnProgress>,
    #[props(default)]
    pub turn_active: bool,
    pub active: bool,
    #[props(default)]
    pub toggled: bool,
    pub on_toggle_tool: Callback<String>,
    pub on_toggle_group: Callback<String>,
    pub on_quote: Option<Callback<AttachedSnippet>>,
    pub on_rewind: ItemHandler,
    pub on_fork: ItemHandler,
    pub on_edit: ItemHandler,
    pub cwd: Option<String>,
}

impl PartialEq for RowViewProps {
    fn eq(&self, other: &Self) -> bool {
        (Rc::ptr_eq(&self.row, &other.row) || self.row == other.row)
            && self.started_at == other.started_at
            && self.expand_all == other.expand_all
            && self.progress == other.progress
            && self.turn_active == other.turn_active
            && self.active == other.active
            && self.toggled == other.toggled
            && self.on_toggle_tool == other.on_toggle_tool
            && self.on_toggle_group == other.on_toggle_group
            && self.on_quote == other.on_quote
            && self.on_rewind == other.on_rewind
            && self.on_fork == other.on_fork
            && self.on_edit == other.on_edit
            && self.cwd == other.cwd
    }
}

#[component]
pub fn RowView(props: RowViewProps) -> Element {
    match &*props.row.clone() {
        Row::Working => rsx! {
            div { class: "ss-row-pad", "data-inset": "true",
                if props.turn_active {
                    WorkingIndicator { started_at: props.started_at, active: props.active, progress: props.progress }
                }
            }
        },
        Row::Laid(TranscriptRow::EditSummary { summary }) => rsx! {
            div { class: "ss-row-pad", "data-inset": "true", EditSummaryCard { summary: summary.clone() } }
        },
        Row::Laid(TranscriptRow::ToolGroup { group }) => rsx! {
            div { class: "ss-row-pad", "data-inset": "true", "data-tight": "true",
                ToolGroupRow { group: group.clone(), is_expanded: props.toggled, on_toggle: props.on_toggle_group }
            }
        },
        Row::Laid(TranscriptRow::Item { item, group }) => {
            let inset = match &item.content {
                ConversationContent::Tool { .. } | ConversationContent::Thinking { .. } => true,
                ConversationContent::Notice { notice } => matches!(notice.kind, NoticeKind::Info | NoticeKind::TurnStats),
                _ => false,
            };
            let tight = item.call().is_some_and(|call| !ToolCatalog::is_answer_body(call));
            rsx! {
                div {
                    class: "ss-row-pad", "data-nested": group.is_some().then_some("1"), "data-inset": inset.then_some("true"),
                    "data-tight": tight.then_some("true"),
                    {item_view(&props, item)}
                }
            }
        }
    }
}

fn item_view(props: &RowViewProps, item: &Rc<ConversationItem>) -> Element {
    match &item.content {
        ConversationContent::User { .. } => rsx! {
            UserMessageRow {
                item: item.clone(), on_quote: props.on_quote, on_rewind: props.on_rewind, on_fork: props.on_fork, on_edit: props.on_edit,
                cwd: props.cwd.clone(),
            }
        },
        ConversationContent::Assistant { .. } => rsx! { AssistantMessageRow { item: item.clone(), active: props.active, on_quote: props.on_quote } },
        ConversationContent::Thinking { text, is_streaming } => rsx! {
            ThinkingRow { text: text.clone(), is_streaming: *is_streaming, duration: item_duration(item) }
        },
        ConversationContent::Tool { call } => {
            let display = ToolCatalog::display(call);
            let call = call.clone();
            match display.body {
                ToolDisplayBody::GeneratedUi => rsx! { GeneratedUIRow { call } },
                ToolDisplayBody::Table => rsx! { GeneratedTableRow { call } },
                ToolDisplayBody::WrapUp => rsx! { WrapUpRow { call } },
                ToolDisplayBody::TaskChip => rsx! { TaskChipRow { call } },
                ToolDisplayBody::WorkerChip => rsx! { WorkerChipRow { call } },
                _ => rsx! {
                    ToolCallRow {
                        call, duration: item_duration(item), started_at: item.started_at, active: props.active,
                        is_expanded: props.expand_all || display.expands_by_default != props.toggled, on_toggle: props.on_toggle_tool,
                    }
                },
            }
        }
        ConversationContent::Notice { notice } => notice_row(notice, time_label(item.started_at)),
        ConversationContent::Card { card } => rsx! { CommandCardRow { card: (**card).clone() } },
    }
}

#[component]
fn WorkingIndicator(started_at: Option<i64>, active: bool, progress: Option<TurnProgress>) -> Element {
    let now = use_now_while(active && started_at.is_some(), 1000)();
    let elapsed = started_at.map(|started_at| ((now - started_at) as f64 / 1000.0).max(0.0));
    let late = elapsed.is_none_or(|elapsed| elapsed >= WORKING_FIGURES_AFTER);
    let tokens = progress.filter(|progress| late && progress.output_tokens > 0);
    let parts = [
        elapsed.filter(|_| late).map(|elapsed| ("elapsed", DurationFormat::short(elapsed))),
        tokens.map(|progress| ("tokens", t!("↓ {outputTokens} tokens", outputTokens = tokens_label(progress.output_tokens as f64)))),
        progress.filter(|progress| progress.thinking).map(|_| ("thinking", tc!("transcript-rows", "Thinking"))),
    ];
    rsx! {
        div { class: "ss-working", role: "status",
            Spinner { size: 12.0 }
            span { class: "ss-working-text",
                {t!("Working")}
                for (key, text) in parts.into_iter().flatten() {
                    span { key: "{key}", " · {text}" }
                }
            }
            span { class: "ss-working-hint", {t!("esc to stop")} }
        }
    }
}

#[derive(Props, Clone)]
struct UserMessageRowProps {
    item: Rc<ConversationItem>,
    on_quote: Option<Callback<AttachedSnippet>>,
    on_rewind: ItemHandler,
    on_fork: ItemHandler,
    on_edit: ItemHandler,
    cwd: Option<String>,
}

impl PartialEq for UserMessageRowProps {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.item, &other.item)
            && self.on_quote == other.on_quote
            && self.on_rewind == other.on_rewind
            && self.on_fork == other.on_fork
            && self.on_edit == other.on_edit
            && self.cwd == other.cwd
    }
}

#[component]
fn UserMessageRow(props: UserMessageRowProps) -> Element {
    let UserMessageRowProps { item, on_quote, on_rewind, on_fork, on_edit, cwd } = props;
    let has_image_session = use_image_session().is_some();
    let ConversationContent::User { text } = &item.content else { return VNode::empty() };
    let has_text = !text.is_empty();
    let shows_images = has_image_session && item.images.as_ref().is_some_and(|images| !images.is_empty());
    let on_item = |handler: Callback<Rc<ConversationItem>>| {
        let item = item.clone();
        move |_| handler.call(item.clone())
    };
    let tools = (has_text || on_rewind.is_some() || on_fork.is_some()).then(|| rsx! {
        if let Some(edit) = on_edit.filter(|_| has_text) {
            IconButton {
                size: Size::Xs, label: t!("Edit. Rewinds the conversation to before this message and puts the text back in the input"), on_click: on_item(edit),
                Pencil { size: 12.0 }
            }
        }
        if let Some(rewind) = on_rewind {
            IconButton { size: Size::Xs, label: t!("Rewind to just before this message was sent…"), on_click: on_item(rewind), Undo2 { size: 12.0 } }
        }
        if let Some(fork) = on_fork {
            IconButton { size: Size::Xs, label: t!("Fork from here into a new session"), on_click: on_item(fork), GitFork { size: 12.0 } }
        }
        if let Some(on_quote) = on_quote.filter(|_| has_text) {
            QuoteButton { text: text.clone(), label: t!("Sent message"), on_quote }
        }
        if has_text {
            CopyButton { text: text.clone() }
        }
    });
    let metadata = rsx! { MessageMeta { time: time_label(item.started_at), tools, bare: !has_text } };
    let bubble = has_text.then(|| metadata.clone());
    let images = item.image_count;
    rsx! {
        ChatMessage { sender: ChatMessageSender::User, class: "ss-user ss-msg", metadata: (!has_text).then_some(metadata),
            if shows_images {
                SessionImages { images: item.images.clone() }
            } else if images > 0 {
                Token {
                    size: TokenSize::Sm, label: t!("{imageCount, plural, one {# image} other {# images}}", imageCount = images),
                    icon: rsx! { Image { size: 12.0 } },
                }
            }
            if let Some(files) = &item.files {
                div { class: "ss-user-files",
                    for (key, file) in with_keys(files, |file| file.path.clone()) {
                        AttachedFileTile { key: "{key}", file: file.clone(), cwd: cwd.clone() }
                    }
                }
            }
            for (index, snippet) in item.snippets.iter().flatten().enumerate() {
                div { key: "{index}", class: "ss-snippet-card selectable",
                    div { class: "ss-snippet-card-head",
                        Quote { size: 12.0 }
                        {snippet.label.clone().unwrap_or_else(|| t!("Quote"))}
                    }
                    div { class: "ss-snippet-card-text", "{snippet.text}" }
                }
            }
            if let Some(metadata) = bubble {
                ChatMessageBubble { class: "ss-bubble selectable", metadata, {command_lead(text)} }
            }
        }
    }
}

fn command_lead(text: &str) -> Element {
    let split = CommandCatalog::command_name(text).and_then(|name| {
        let rest = text.strip_prefix('/')?.strip_prefix(name.as_str())?;
        Some((format!("/{name}"), rest.to_owned()))
    });
    match split {
        Some((name, rest)) => rsx! { CommandText { name, rest } },
        None => rsx! { "{text}" },
    }
}

#[component]
fn MessageMeta(time: Option<String>, tools: Option<Element>, #[props(default)] bare: bool) -> Element {
    if time.is_none() && tools.is_none() {
        return VNode::empty();
    }
    let footer = tools.map(|tools| rsx! { span { class: "ss-hover-tools", {tools} } });
    rsx! {
        ChatMessageMetadata { class: "ss-meta", "data-bare": bare.then_some(""), timestamp: time.map(|time| rsx! { "{time}" }), footer }
    }
}

#[component]
fn AttachedFileTile(file: AttachedFile, cwd: Option<String>) -> Element {
    let open_file = use_file_opener();
    let label = attached_file_label(&file);
    let icon = if file.directory {
        rsx! { Folder { size: 14.0 } }
    } else {
        rsx! { FileText { size: 14.0 } }
    };
    let (name, title) = (attached_file_name(&file), file.path.clone());
    rsx! {
        span { class: "ss-file-tile", title,
            Token {
                label: name, icon,
                on_click: move |_| match (attached_file_target(&file, cwd.as_deref()), open_file) {
                    (AttachedFileTarget::Panel { path }, Some(open)) => open.open(path, None, None),
                    _ => {
                        if let Some(shell) = shell::bridge() {
                            let _ = shell.reveal_path(&file.path);
                        }
                    }
                },
                end_content: (!label.is_empty()).then(|| rsx! { span { class: "ss-file-tile-label", "{label}" } }),
            }
        }
    }
}

fn picked_text(button: &web_sys::Element) -> Option<String> {
    let row = button.closest(".ss-user, .ss-assistant").ok().flatten()?;
    let selection = window().get_selection().ok().flatten().filter(|selection| !selection.is_collapsed())?;
    let anchor = selection.anchor_node()?;
    if !row.contains(Some(&anchor)) {
        return None;
    }
    let text = String::from(selection.to_string());
    let picked = jskit::text::trim(&text);
    (jskit::text::len(picked) >= 2).then(|| picked.to_owned())
}

#[component]
fn QuoteButton(text: String, label: String, on_quote: Callback<AttachedSnippet>) -> Element {
    rsx! {
        IconButton {
            size: Size::Xs, label: t!("Attach as context. Only the selected text, if any"), on_mouse_down: |event: MouseEvent| event.prevent_default(),
            on_click: move |event: MouseEvent| {
                let picked = event.native_target().and_then(|button| picked_text(&button));
                on_quote.call(AttachedSnippet { label: Some(label.clone()), text: picked.unwrap_or_else(|| text.clone()) });
            },
            Quote { size: 12.0 }
        }
    }
}

#[derive(Props, Clone)]
struct AssistantMessageRowProps {
    item: Rc<ConversationItem>,
    active: bool,
    on_quote: Option<Callback<AttachedSnippet>>,
}

impl PartialEq for AssistantMessageRowProps {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.item, &other.item) && self.active == other.active && self.on_quote == other.on_quote
    }
}

#[component]
fn AssistantMessageRow(props: AssistantMessageRowProps) -> Element {
    let AssistantMessageRowProps { item, active, on_quote } = props;
    let (text, is_streaming) = match &item.content {
        ConversationContent::Assistant { text, is_streaming } => (text.as_str(), *is_streaming),
        _ => ("", false),
    };
    let PacedText { text, streaming } = use_paced_text(text, is_streaming, active);
    let chunks = StreamingMarkdown::split(&text);
    let tools = (!streaming).then(|| {
        rsx! {
            if let Some(on_quote) = on_quote {
                QuoteButton { text: text.to_string(), label: t!("Reply"), on_quote }
            }
            CopyButton { text: text.to_string() }
        }
    });
    let count = chunks.done.len();
    let tail = (!chunks.tail.is_empty()).then(|| if streaming { StreamingMarkdown::auto_close(&chunks.tail) } else { chunks.tail });
    rsx! {
        ChatMessage { sender: ChatMessageSender::Assistant, class: "ss-assistant ss-msg", "data-streaming": streaming.then_some("true"),
            ChatMessageBubble {
                variant: ChatBubbleVariant::Ghost, width: Length::Css("100%".to_owned()), class: "ss-assistant-body",
                metadata: rsx! { MessageMeta { tools } },
                for (index, block) in chunks.done.into_iter().enumerate() {
                    MarkdownBlock { key: "{index}", text: block }
                }
                for text in tail {
                    div { key: "{count}", MarkdownBlock { text, fade_in: streaming } }
                }
            }
        }
    }
}

#[component]
fn MarkdownBlock(text: String, #[props(default)] fade_in: bool) -> Element {
    let open = use_file_opener();
    let in_app = use_in_app_links();
    let code = use_callback(|source: CodeSource| render_code(source.code, source.language));
    let on_link = use_callback(move |press: LinkPress| {
        if let Some((open, FileReference { path, line, line_end })) = open.zip(file_link_target(&press.href)) {
            open.open(path, line, line_end);
            return true;
        }
        in_app.open(&press.href, press.event.modifiers().alt())
    });
    let inline_code = use_callback(move |text: String| {
        let open = open?;
        let FileReference { path, line, line_end } = file_reference(&text)?;
        Some(rsx! {
            button {
                r#type: "button", class: "ss-file-ref", title: t!("Open file"), onclick: move |_| open.open(path.clone(), line, line_end),
                code { class: "md-inline-code", "{text}" }
            }
        })
    });
    if let Some(fenced) = StreamingMarkdown::fenced_code(&text) {
        return rsx! { CodeBlock { code: fenced.code, language: fenced.language } };
    }
    if open.is_none() {
        return rsx! { Markdown { source: text, render_code: code, fade_in, on_link } };
    }
    rsx! { Markdown { source: link_file_references(&text), render_code: code, fade_in, on_link, render_inline_code: inline_code } }
}

#[component]
fn ThinkingRow(text: String, is_streaming: bool, duration: Option<f64>) -> Element {
    let label = match duration {
        _ if is_streaming => t!("Thinking…"),
        Some(duration) if duration >= 1.0 => t!("Thought for {short}", short = DurationFormat::short(duration)),
        _ => t!("Thought"),
    };
    let head = rsx! {
        span { class: "ss-thinking-head",
            if is_streaming {
                Spinner { size: 12.0 }
            } else {
                Sparkle { size: 12.0 }
            }
            span { "{label}" }
        }
    };
    if text.is_empty() {
        return head;
    }
    rsx! {
        Collapsible { chevron_position: ChevronPosition::End, trigger: head,
            div { class: "ss-thinking-body selectable", "{text}" }
        }
    }
}

fn notice_icon(kind: NoticeKind) -> LucideIcon {
    match kind {
        NoticeKind::Interrupted => CircleStop,
        NoticeKind::Compacted => Minimize2,
        NoticeKind::Info => Info,
        NoticeKind::Warning | NoticeKind::Error => TriangleAlert,
        NoticeKind::Denied => Ban,
        NoticeKind::TurnStats => Timer,
        NoticeKind::Ended => Power,
    }
}

#[allow(non_snake_case)]
fn notice_row(notice: &Notice, time: Option<String>) -> Element {
    let (kind, text) = (notice.kind.as_str(), notice.text.clone());
    let Icon = notice_icon(notice.kind);
    match notice.kind {
        NoticeKind::Info => rsx! {
            div { class: "ss-notice-info",
                Terminal { size: 12.0 }
                span { class: "selectable", "{text}" }
            }
        },
        NoticeKind::TurnStats => rsx! {
            ChatMessageMetadata {
                class: "ss-turn-meta", footer: rsx! { span { class: "ss-digits", "{text}" } }, timestamp: time.map(|time| rsx! { "{time}" }),
            }
        },
        NoticeKind::Error | NoticeKind::Denied | NoticeKind::Warning => rsx! {
            ChatSystemMessage { class: "ss-notice", "data-kind": kind, icon: rsx! { Icon { size: 12.0 } },
                span { class: "selectable", "{text}" }
            }
        },
        NoticeKind::Interrupted | NoticeKind::Compacted | NoticeKind::Ended => rsx! {
            ChatSystemMessage { variant: ChatSystemMessageVariant::Divider, class: "ss-notice", "data-kind": kind,
                span { class: "ss-notice-label",
                    Icon { size: 12.0 }
                    "{text}"
                }
            }
        },
    }
}

pub fn estimated_row_height(row: &Row) -> f64 {
    let item = match row {
        Row::Working => return 40.0,
        Row::Laid(TranscriptRow::ToolGroup { .. }) => return 24.0,
        Row::Laid(TranscriptRow::EditSummary { summary }) => return 52.0 + 36.0 * summary.files.len().min(3) as f64,
        Row::Laid(TranscriptRow::Item { item, .. }) => item,
    };
    match &item.content {
        ConversationContent::User { text } => 70.0 + 20.0 * text.split('\n').count().min(8) as f64,
        ConversationContent::Assistant { text, .. } => 34.0 + 22.0 * (jskit::text::len(text) as f64 / 70.0).ceil().min(60.0),
        ConversationContent::Thinking { .. } | ConversationContent::Notice { .. } => 40.0,
        ConversationContent::Tool { call } => match ToolCatalog::display(call).body {
            ToolDisplayBody::GeneratedUi => (generated_ui_content(call).initial_height.unwrap_or(FRAME_DEFAULT_HEIGHT) + 40) as f64,
            ToolDisplayBody::Table | ToolDisplayBody::WrapUp => 120.0,
            ToolDisplayBody::TaskChip | ToolDisplayBody::WorkerChip => 64.0,
            _ => 24.0,
        },
        ConversationContent::Card { card } => {
            let sized = |rows: usize, meters: usize| 1 + rows + 2 * meters;
            let lines: usize = card.sections.iter().map(|section| sized(section.rows.iter().flatten().count(), section.meters.iter().flatten().count())).sum();
            let context = card.context.as_ref().map_or(0, |context| 24 * (context.categories.len() + 2));
            (126 + 24 * lines + context + if card.heatmap.is_some() { 130 } else { 0 }) as f64
        }
    }
}
