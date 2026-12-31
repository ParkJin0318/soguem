use shared_session::turn_box::UPDATE_PLAN_FULL_NAME;
use shared_session::{SESSION_MODE, ToolKind};
use ui_base::icons::{
    ArrowRightLeft, Bot, Brain, FilePen, FileText, Globe, ListChecks, Map, Puzzle, ShieldCheck, ShieldOff, SquareTerminal, TextSearch, Trash2, WandSparkles,
    Wrench,
};
use ui_base::prelude::*;

#[derive(Clone, Copy, Debug)]
pub struct Glyph(pub LucideIcon);

impl PartialEq for Glyph {
    fn eq(&self, other: &Self) -> bool {
        self.0 as usize == other.0 as usize
    }
}

impl From<LucideIcon> for Glyph {
    fn from(icon: LucideIcon) -> Self {
        Glyph(icon)
    }
}

#[component]
pub fn Icon(#[props(into)] icon: Glyph, #[props(default, into)] class_name: String) -> Element {
    let class = if class_name.is_empty() { "icon".to_owned() } else { format!("icon {class_name}") };
    let attributes = vec![Attribute::new("aria-hidden", "true", None, false), Attribute::new("focusable", "false", None, false)];
    icon.0(ui_base::icons::IconProps { size: 24.0, class, stroke_width: 2.0, color: "currentColor".to_owned(), fill: "none".to_owned(), attributes })
}

pub fn tool_icon(name: &str, kind: Option<ToolKind>, subagent: bool) -> LucideIcon {
    if subagent {
        return Bot;
    }
    if name == UPDATE_PLAN_FULL_NAME {
        return ListChecks;
    }
    match kind {
        Some(ToolKind::Read) => FileText,
        Some(ToolKind::Edit) => FilePen,
        Some(ToolKind::Delete) => Trash2,
        Some(ToolKind::Move) => ArrowRightLeft,
        Some(ToolKind::Search) => TextSearch,
        Some(ToolKind::Execute) => SquareTerminal,
        Some(ToolKind::Think) => Brain,
        Some(ToolKind::Fetch) => Globe,
        Some(ToolKind::SwitchMode) => Map,
        Some(ToolKind::Other) | None if name.starts_with("mcp__") => Puzzle,
        Some(ToolKind::Other) | None if name == "Skill" => WandSparkles,
        Some(ToolKind::Other) | None => Wrench,
    }
}

pub fn mode_icon(mode: &str) -> LucideIcon {
    match mode {
        _ if mode == SESSION_MODE.accept_edits => FilePen,
        _ if mode == SESSION_MODE.plan => Map,
        _ if mode == SESSION_MODE.bypass => ShieldOff,
        _ => ShieldCheck,
    }
}
