use std::sync::LazyLock;

use indexmap::IndexMap;
use jskit::json::stringify;
use jskit::re;
use jskit::regex::RegexExt;
use shared_base::t;

const RUNTIME_JS: &str = include_str!("vendor/runtime.js");
const IDIOMORPH_JS: &str = include_str!("vendor/idiomorph.js");
const TRIP_ANIMATOR_SCRIPT: &str = include_str!("vendor/trip_animator.html");

pub const SCRIPT_HOSTS: [&str; 4] = ["https://cdnjs.cloudflare.com", "https://esm.sh", "https://cdn.jsdelivr.net", "https://unpkg.com"];
const IMAGE_HOSTS: [&str; 3] = ["https://basemap.nationalmap.gov", "https://upload.wikimedia.org", "https://thumb.wikimedia.org"];

pub static FRAME_CSP: LazyLock<String> = LazyLock::new(|| {
    let scripts = SCRIPT_HOSTS.join(" ");
    [
        "default-src 'none'",
        &format!("script-src 'unsafe-inline' 'unsafe-eval' {scripts}"),
        "style-src 'unsafe-inline'",
        &format!("img-src data: blob: {}", IMAGE_HOSTS.join(" ")),
        "font-src data:",
        &format!("connect-src {scripts}"),
    ]
    .join("; ")
});

pub const FRAME_IMPORTS: [(&str, &str); 8] = [
    ("three", "https://esm.sh/three@0.170.0"),
    ("three/", "https://esm.sh/three@0.170.0/"),
    ("gsap", "https://esm.sh/gsap@3.12.5"),
    ("gsap/", "https://esm.sh/gsap@3.12.5/"),
    ("d3", "https://esm.sh/d3@7.9.0"),
    ("d3/", "https://esm.sh/d3@7.9.0/"),
    ("chart.js", "https://esm.sh/chart.js@4.4.7"),
    ("chart.js/", "https://esm.sh/chart.js@4.4.7/"),
];

jskit::string_enum! {
    pub enum FrameMessage {
        Loader = "genui:loader",
        Ready = "genui:ready",
        Resize = "genui:resize",
        Call = "genui:call",
        Error = "genui:error",
        Document = "genui:document",
        Preview = "genui:preview",
        Run = "genui:run",
        Reply = "genui:reply",
        Theme = "genui:theme",
    }
}

impl FrameMessage {
    pub fn name(self) -> &'static str {
        self.as_str().trim_start_matches("genui:")
    }
}

jskit::string_enum! {
    pub enum FrameKind { Preview = "preview", Final = "final" }
}

fn inline_script(code: &str) -> String {
    format!("<script>{}</script>", re!(r"</([sS][cC][rR][iI][pP][tT])").replace_all(code, r"<\/$1"))
}

fn style_text(css: &str) -> String {
    re!(r"</([sS][tT][yY][lL][eE])").replace_all(css, r"<\/$1").into_owned()
}

fn inline_style(css: &str) -> String {
    format!("<style>{}</style>", style_text(css))
}

fn named_style(css: &str, id: &str) -> String {
    format!(r#"<style id="{id}">{}</style>"#, style_text(css))
}

fn runtime_source(kind: FrameKind) -> String {
    let messages: IndexMap<&str, FrameMessage> = FrameMessage::ALL.iter().map(|message| (message.name(), *message)).collect();
    RUNTIME_JS.replacen("__GENUI_MESSAGES__", &stringify(&messages), 1).replacen("__GENUI_KIND__", &stringify(&kind), 1)
}

pub fn preview_document(theme_css: &str) -> String {
    [
        r#"<!doctype html><html><head><meta charset="UTF-8">"#,
        &inline_script(&runtime_source(FrameKind::Preview)),
        &inline_script(IDIOMORPH_JS),
        &named_style(theme_css, "genui-theme"),
        &named_style("", "genui-css"),
        "</head><body></body></html>",
    ]
    .concat()
}

fn import_map() -> String {
    let imports: IndexMap<&str, &str> = FRAME_IMPORTS.into_iter().collect();
    format!(r#"<script type="importmap">{}</script>"#, stringify(&IndexMap::from([("imports", imports)])))
}

fn with_head(html: &str, head: &str) -> String {
    let page = if re!(r"(?i)<head[(?-u:\s)>]").test(html) { html.to_owned() } else { format!("<head></head>{html}") };
    match re!(r"(?i)<head[^>]*>").find(&page).ok().flatten() {
        None => format!(r#"<head><meta charset="UTF-8">{head}</head>{page}"#),
        Some(open) => format!(r#"{}<meta charset="UTF-8">{head}{}"#, &page[..open.end()], &page[open.end()..]),
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FinalDocumentInput<'a> {
    pub html: &'a str,
    pub css: &'a str,
    pub theme_css: &'a str,
}

pub fn final_document(input: FinalDocumentInput<'_>) -> String {
    let head = [
        inline_script(&runtime_source(FrameKind::Final)),
        import_map(),
        TRIP_ANIMATOR_SCRIPT.to_owned(),
        named_style(input.theme_css, "genui-theme"),
        if input.css.is_empty() { String::new() } else { named_style(input.css, "genui-css") },
    ]
    .concat();
    format!("<!doctype html>{}", with_head(input.html, &head))
}

pub fn preview_css(css: &str, style_blocks: &str) -> String {
    let blocks = re!(r"<[sS][tT][yY][lL][eE](?-u:\b)[^>]*>((?s:.)*?)</[sS][tT][yY][lL][eE]>").captures_iter(style_blocks).map_while(Result::ok);
    let extracted: Vec<&str> = blocks.filter_map(|block| block.get(1)).map(|inner| inner.as_str()).collect();
    let extracted = extracted.join("\n");
    if extracted.is_empty() { css.to_owned() } else { format!("{css}\n{extracted}") }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ExportDocumentInput<'a> {
    pub html: &'a str,
    pub css: &'a str,
    pub theme_css: &'a str,
    pub js_functions: &'a str,
    pub js_expressions: &'a [String],
}

pub fn export_document(input: ExportDocumentInput<'_>) -> String {
    let refusal = stringify(&t!("An exported document has no conversation."));
    let stub = format!(
        r#"window.Websandbox = {{ connection: {{ remote: {{
  sendPrompt: function () {{ return Promise.reject(new Error({refusal})); }},
  openLink: function (args) {{ window.open(args && args.url, "_blank", "noopener,noreferrer"); return Promise.resolve({{ ok: true }}); }}
}} }} }};"#
    );
    let head = [
        r#"<meta name="viewport" content="width=device-width, initial-scale=1">"#.to_owned(),
        inline_script(&stub),
        import_map(),
        TRIP_ANIMATOR_SCRIPT.to_owned(),
        inline_style(input.theme_css),
        if input.css.is_empty() { String::new() } else { inline_style(input.css) },
    ]
    .concat();
    let functions = if input.js_functions.is_empty() { String::new() } else { inline_script(input.js_functions) };
    let expressions: String = input.js_expressions.iter().map(|expression| inline_script(expression)).collect();
    format!("<!doctype html>{}{functions}{expressions}", with_head(input.html, &head))
}
