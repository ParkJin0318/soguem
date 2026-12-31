use jskit::regex::Regex;

pub fn may_match(regex: &Regex, text: &str) -> bool {
    regex.is_match(text).unwrap_or(true)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub words: Vec<String>,
    pub expanded: Vec<bool>,
    pub end: Option<char>,
}

impl Segment {
    pub fn opens_subshell(&self) -> bool {
        matches!(self.end, Some('(' | '`'))
    }

    pub fn head(&self) -> Option<usize> {
        self.words.iter().position(|word| is_command_word(word))
    }
}

pub const TRANSPARENT_PREFIXES: &[&str] = &["!", "{", "if", "elif", "then", "else", "while", "until", "do", "time", "nohup", "env", "command"];

pub fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        name.starts_with(|first: char| first.is_ascii_alphabetic() || first == '_') && name.chars().all(|char| char.is_ascii_alphanumeric() || char == '_')
    })
}

pub fn is_command_word(word: &str) -> bool {
    !is_assignment(word) && !TRANSPARENT_PREFIXES.contains(&word)
}

pub fn base_name(word: &str) -> String {
    word.rsplit('/').next().unwrap_or_default().to_lowercase()
}

#[derive(Default)]
struct Reader {
    segments: Vec<Segment>,
    words: Vec<String>,
    expanded: Vec<bool>,
    word: Option<String>,
    word_expanded: bool,
}

impl Reader {
    fn append(&mut self, char: char) {
        self.word.get_or_insert_default().push(char);
    }

    fn append_expanding(&mut self, char: char, next: Option<char>) {
        self.word_expanded |= expands(char, next);
        self.append(char);
    }

    fn end_word(&mut self) {
        let expanded = std::mem::take(&mut self.word_expanded);
        if let Some(word) = self.word.take() {
            self.words.push(word);
            self.expanded.push(expanded);
        }
    }

    fn end_segment(&mut self, end: Option<char>) {
        self.end_word();
        let (words, expanded) = (std::mem::take(&mut self.words), std::mem::take(&mut self.expanded));
        if !words.is_empty() {
            self.segments.push(Segment { words, expanded, end });
        }
    }
}

fn expands(char: char, next: Option<char>) -> bool {
    let named = |next: char| next.is_ascii_alphanumeric() || "_{(@*#?!$-".contains(next);
    char == '`' || (char == '$' && next.is_some_and(named))
}

pub fn shell_segments(command: &str) -> Option<Vec<Segment>> {
    let mut reader = Reader::default();
    let mut quote = None;
    let mut chars = command.chars().peekable();
    while let Some(char) = chars.next() {
        let next = chars.peek().copied();
        match (quote, char) {
            (Some(open), char) if char == open => quote = None,
            (Some('\''), char) => reader.append(char),
            (Some(_), '\\') if next.is_some_and(|next| "\\\"$`\n".contains(next)) => {
                chars.next();
                next.filter(|next| *next != '\n').into_iter().for_each(|next| reader.append(next));
            }
            (Some(_), char) => reader.append_expanding(char, next),
            (None, '\'' | '"') => {
                quote = Some(char);
                reader.word.get_or_insert_default();
            }
            (None, '\\') => {
                chars.next();
                next.filter(|next| *next != '\n').into_iter().for_each(|next| reader.append(next));
            }
            (None, ' ' | '\t' | '<' | '>') => reader.end_word(),
            (None, ';' | '&' | '|' | '(' | ')' | '`' | '\n') => reader.end_segment(Some(char)),
            (None, char) => reader.append_expanding(char, next),
        }
    }
    if quote.is_some() {
        return None;
    }
    reader.end_segment(None);
    Some(reader.segments)
}
