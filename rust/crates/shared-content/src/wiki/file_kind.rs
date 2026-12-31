use shared_base::path_extension;

jskit::string_enum! {
    pub enum WikiDocumentFormat { Markdown = "markdown", Html = "html" }

    pub enum WikiFileKind { Image = "image", Text = "text" }
}

pub const WIKI_DOCUMENT_FORMATS: &[WikiDocumentFormat] = WikiDocumentFormat::ALL;
pub const WIKI_FILE_KINDS: &[WikiFileKind] = WikiFileKind::ALL;
pub const WIKI_TREE_FILE_KINDS: &[WikiFileKind] = &[WikiFileKind::Image];

fn extension(path: &str) -> String {
    path_extension(path).to_lowercase()
}

pub fn wiki_document_format(path: &str) -> Option<WikiDocumentFormat> {
    match extension(path).as_str() {
        "md" => Some(WikiDocumentFormat::Markdown),
        "html" | "htm" => Some(WikiDocumentFormat::Html),
        _ => None,
    }
}

pub fn wiki_file_kind(path: &str) -> Option<WikiFileKind> {
    if image_media_type(path).is_some() { Some(WikiFileKind::Image) } else { text_language(path).map(|_| WikiFileKind::Text) }
}

pub fn text_language(path: &str) -> Option<&'static str> {
    Some(match extension(path).as_str() {
        "json" | "jsonl" => "json",
        "py" => "python",
        "sh" | "zsh" => "bash",
        "js" | "mjs" => "javascript",
        "ts" => "typescript",
        "css" => "css",
        "xml" => "xml",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "ini" => "ini",
        "sql" => "sql",
        "csv" | "tsv" | "txt" | "log" => "text",
        _ => return None,
    })
}

pub fn image_media_type(path: &str) -> Option<&'static str> {
    Some(match extension(path).as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        _ => return None,
    })
}
