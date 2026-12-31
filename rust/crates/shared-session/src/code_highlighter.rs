use jskit::regex::RegexExt;
use jskit::text::{is_space, len, trim_start};
use serde::{Deserialize, Serialize};
use shared_base::trim_whitespaces;
use unicode_normalization::char::is_combining_mark;

jskit::string_enum! {
    pub enum TokenKind {
        Comment = "comment", String = "string", Number = "number", Keyword = "keyword", Type = "type", Function = "function",
        Attribute = "attribute",
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenRange {
    pub location: i64,
    pub length: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Token {
    pub range: TokenRange,
    pub kind: TokenKind,
}

enum Scan {
    Block(&'static [&'static str], &'static str),
    ToLineEnd(&'static str),
    LineStart(&'static str),
    HashComment,
    Quoted(u8),
    Directive,
    YamlKey,
    ShellVariable,
    ShellOption,
    Annotation,
    Keywords(&'static str),
    SqlKeywords(&'static str),
    Number,
    TypeName,
    FunctionCall,
}

struct Rule(Scan, TokenKind);

type Grammar = &'static [&'static [Rule]];

const BLOCK_COMMENT: Rule = Rule(Scan::Block(&["/*"], "*/"), TokenKind::Comment);
const HASH_COMMENT: Rule = Rule(Scan::HashComment, TokenKind::Comment);
const DOUBLE_STRING: Rule = Rule(Scan::Quoted(b'"'), TokenKind::String);
const SINGLE_STRING: Rule = Rule(Scan::Quoted(b'\''), TokenKind::String);
const NUMBER: Rule = Rule(Scan::Number, TokenKind::Number);
const TYPE_NAME: Rule = Rule(Scan::TypeName, TokenKind::Type);
const FUNCTION_CALL: Rule = Rule(Scan::FunctionCall, TokenKind::Function);

const C_SPANS: &[Rule] = &[
    BLOCK_COMMENT,
    Rule(Scan::ToLineEnd("//"), TokenKind::Comment),
    Rule(Scan::Block(&["\"\"\""], "\"\"\""), TokenKind::String),
    DOUBLE_STRING,
    SINGLE_STRING,
];
const BACKTICK_SPAN: &[Rule] = &[Rule(Scan::Quoted(b'`'), TokenKind::String)];
const HASH_SPANS: &[Rule] = &[HASH_COMMENT, DOUBLE_STRING, SINGLE_STRING];

macro_rules! words {
    ($keywords:expr) => {
        &[Rule(Scan::Annotation, TokenKind::Attribute), Rule(Scan::Keywords($keywords), TokenKind::Keyword), NUMBER, TYPE_NAME, FUNCTION_CALL]
    };
}

const SWIFT: Grammar = &[
    C_SPANS,
    words!(
        "let var func return if else guard switch case default for in while repeat break continue struct class enum protocol extension import public private internal fileprivate open static final init deinit self Self super nil true false throws throw try catch do async await actor some any where as is inout override mutating nonisolated weak unowned lazy typealias associatedtype defer subscript get set"
    ),
];
const KOTLIN: Grammar = &[
    C_SPANS,
    words!(
        "val var fun return if else when for in while do break continue class interface object data sealed enum companion import package public private protected internal open override abstract final suspend inline null true false this super is as try catch finally throw typealias lateinit by init constructor new void static extends implements"
    ),
];
const JAVASCRIPT: Grammar = &[
    C_SPANS,
    BACKTICK_SPAN,
    words!(
        "const let var function return if else switch case default for of in while do break continue class extends new this super import export from as async await try catch finally throw typeof instanceof null undefined true false interface type enum implements public private protected readonly"
    ),
];
const PYTHON: Grammar = &[
    &[Rule(Scan::Block(&["'''", "\"\"\""], ""), TokenKind::String)],
    HASH_SPANS,
    words!(
        "def class return if elif else for in while break continue import from as with try except finally raise lambda yield pass None True False and or not is global nonlocal async await self"
    ),
];
const SHELL: Grammar = &[
    HASH_SPANS,
    &[
        Rule(
            Scan::Keywords("if then else elif fi for in do done while case esac function return export local echo cd exit set unset source"),
            TokenKind::Keyword,
        ),
        Rule(Scan::ShellVariable, TokenKind::Type),
        Rule(Scan::ShellOption, TokenKind::Attribute),
        NUMBER,
    ],
];
const RUBY: Grammar =
    &[HASH_SPANS, words!("def class module end return if elsif else unless case when for in while do begin rescue ensure yield nil true false self require")];
const GO: Grammar = &[
    C_SPANS,
    BACKTICK_SPAN,
    words!(
        "func package import return if else switch case default for range go defer chan map struct interface type var const nil true false break continue select"
    ),
];
const RUST: Grammar = &[
    C_SPANS,
    words!(
        "fn let mut pub use mod struct enum impl trait return if else match for in while loop break continue self Self crate super as where async await move ref const static true false unsafe dyn"
    ),
];
const C_FAMILY: Grammar = &[
    C_SPANS,
    &[Rule(Scan::Directive, TokenKind::Attribute)],
    words!(
        "int char float double void long short unsigned signed struct union enum typedef const static extern return if else switch case default for while do break continue sizeof NULL nullptr true false class public private protected virtual namespace using template typename auto new delete self nil YES NO"
    ),
];
const YAML: Grammar = &[HASH_SPANS, &[Rule(Scan::YamlKey, TokenKind::Keyword), Rule(Scan::Keywords("true false null yes no"), TokenKind::Number), NUMBER]];
const SQL: Grammar = &[&[
    Rule(Scan::ToLineEnd("--"), TokenKind::Comment),
    SINGLE_STRING,
    Rule(
        Scan::SqlKeywords(
            "select from where insert into values update set delete create table index join left right inner outer on group by order limit and or not null as distinct having union primary key",
        ),
        TokenKind::Keyword,
    ),
    NUMBER,
]];
const DIFF: Grammar =
    &[&[Rule(Scan::LineStart("+"), TokenKind::String), Rule(Scan::LineStart("-"), TokenKind::Keyword), Rule(Scan::LineStart("@@"), TokenKind::Attribute)]];
const GENERIC: Grammar = &[C_SPANS, &[HASH_COMMENT, NUMBER, TYPE_NAME, FUNCTION_CALL]];

fn grammar_for(language: Option<&str>) -> Grammar {
    match CodeHighlighter::normalized(language).as_str() {
        "swift" => SWIFT,
        "kotlin" | "java" | "groovy" | "scala" => KOTLIN,
        "typescript" | "javascript" | "tsx" | "jsx" | "json" => JAVASCRIPT,
        "python" => PYTHON,
        "bash" | "shell" | "sh" | "zsh" | "console" => SHELL,
        "ruby" => RUBY,
        "go" => GO,
        "rust" => RUST,
        "c" | "cpp" | "objectivec" | "objc" | "csharp" | "cs" => C_FAMILY,
        "yaml" | "toml" | "ini" => YAML,
        "sql" => SQL,
        "diff" => DIFF,
        _ => GENERIC,
    }
}

fn is_word(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || c == '_';
    }
    c.is_alphabetic() || is_combining_mark(c) || is_connector(c) || is_decimal(c)
}

fn is_connector(c: char) -> bool {
    matches!(c, '\u{200c}' | '\u{200d}' | '\u{203f}' | '\u{2040}' | '\u{2054}' | '\u{fe33}' | '\u{fe34}' | '\u{fe4d}'..='\u{fe4f}' | '\u{ff3f}')
}

fn is_decimal(c: char) -> bool {
    c.is_ascii_digit() || (!c.is_ascii() && c.is_numeric() && jskit::re!(r"^\p{Nd}$").test(c.encode_utf8(&mut [0; 4])))
}

fn is_identifier(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn is_identifier_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_line_end(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

struct Source<'a> {
    code: &'a str,
    words: Vec<(usize, usize)>,
}

impl<'a> Source<'a> {
    fn new(code: &'a str) -> Self {
        let mut words = Vec::new();
        let mut start = None;
        for (at, c) in code.char_indices() {
            match (is_word(c), start) {
                (true, None) => start = Some(at),
                (false, Some(from)) => {
                    words.push((from, at));
                    start = None;
                }
                _ => {}
            }
        }
        words.extend(start.map(|from| (from, code.len())));
        Source { code, words }
    }

    fn byte(&self, at: usize) -> Option<u8> {
        self.code.as_bytes().get(at).copied()
    }

    fn end_where(&self, from: usize, keep: impl Fn(char) -> bool) -> usize {
        self.code[from..].find(|c| !keep(c)).map_or(self.code.len(), |length| from + length)
    }

    fn identifier_end(&self, from: usize) -> usize {
        from + self.code.as_bytes()[from..].iter().take_while(|byte| is_identifier(**byte)).count()
    }

    fn find(&self, from: usize, text: &str) -> Option<usize> {
        self.code[from..].find(text).map(|at| from + at)
    }

    fn space_end(&self, from: usize) -> usize {
        self.code.len() - trim_start(&self.code[from..]).len()
    }

    fn line_end(&self, from: usize) -> usize {
        self.find(from, "\n").unwrap_or(self.code.len())
    }

    fn next_line_start(&self, from: usize) -> Option<usize> {
        self.code[from..].char_indices().find(|(_, c)| is_line_end(*c)).map(|(at, c)| from + at + c.len_utf8())
    }

    fn is_word_at(&self, at: usize) -> bool {
        self.code[at..].chars().next().is_some_and(is_word)
    }

    fn follows_space(&self, at: usize) -> bool {
        self.code[..at].chars().next_back().is_some_and(is_space)
    }

    fn scan(&self, scan: &Scan, claim: &mut dyn FnMut(usize, usize)) {
        match scan {
            Scan::Block(openers, closer) => self.blocks(openers, closer, claim),
            Scan::ToLineEnd(opener) => {
                let mut at = 0;
                while let Some(start) = self.find(at, opener) {
                    at = self.line_end(start);
                    claim(start, at);
                }
            }
            Scan::LineStart(opener) => {
                let mut line = Some(0);
                while let Some(start) = line {
                    let mut end = start;
                    if self.code[start..].starts_with(opener) {
                        end = self.line_end(start);
                        claim(start, end);
                    }
                    line = self.next_line_start(end);
                }
            }
            Scan::HashComment => {
                let mut at = 0;
                while let Some(start) = self.find(at, "#") {
                    at = start + 1;
                    if start == 0 || self.follows_space(start) {
                        at = self.line_end(start);
                        claim(start, at);
                    }
                }
            }
            Scan::Quoted(quote) => self.quoted(*quote, claim),
            Scan::Directive => self.directives(claim),
            Scan::YamlKey => self.yaml_keys(claim),
            Scan::ShellVariable => {
                let mut at = 0;
                while let Some(start) = self.find(at, "$") {
                    let name = start + 1 + usize::from(self.byte(start + 1) == Some(b'{'));
                    at = start + 1;
                    if self.byte(name).is_some_and(is_identifier_start) {
                        let end = self.identifier_end(name);
                        at = end + usize::from(self.byte(end) == Some(b'}'));
                        claim(start, at);
                    }
                }
            }
            Scan::ShellOption => {
                let mut at = 0;
                while let Some(start) = self.find(at, "-") {
                    let name = start + 1 + usize::from(self.byte(start + 1) == Some(b'-'));
                    at = start + 1;
                    if self.byte(name).is_some_and(|byte| byte.is_ascii_alphabetic()) && self.follows_space(start) {
                        at = self.end_where(name, |c| c == '-' || is_word(c));
                        claim(start, at);
                    }
                }
            }
            Scan::Annotation => {
                let mut at = 0;
                while let Some(start) = self.find(at, "@") {
                    at = start + 1;
                    if self.byte(at).is_some_and(is_identifier_start) {
                        at = self.identifier_end(at);
                        claim(start, at);
                    }
                }
            }
            Scan::Keywords(list) => {
                let list = sorted_words(list);
                self.each_word(claim, |word| list.binary_search(&word).is_ok());
            }
            Scan::SqlKeywords(list) => {
                let list = sorted_words(list);
                self.each_word(claim, |word| {
                    word.chars().count() <= 8 && list.binary_search(&word.replace('ſ', "s").replace('\u{212a}', "k").to_ascii_lowercase().as_str()).is_ok()
                });
            }
            Scan::Number => self.numbers(claim),
            Scan::TypeName => {
                self.each_word(claim, |word| word.as_bytes()[0].is_ascii_uppercase() && word.is_ascii());
            }
            Scan::FunctionCall => {
                for (start, end) in &self.words {
                    let name = &self.code[*start..*end];
                    let first = name.as_bytes()[0];
                    if (first.is_ascii_lowercase() || first == b'_') && name.is_ascii() && self.byte(self.space_end(*end)) == Some(b'(') {
                        claim(*start, *end);
                    }
                }
            }
        }
    }

    fn each_word(&self, claim: &mut dyn FnMut(usize, usize), wanted: impl Fn(&str) -> bool) {
        for (start, end) in &self.words {
            if wanted(&self.code[*start..*end]) {
                claim(*start, *end);
            }
        }
    }

    fn blocks(&self, openers: &[&str], closer: &str, claim: &mut dyn FnMut(usize, usize)) {
        let mut next: Vec<Option<usize>> = openers.iter().map(|opener| self.find(0, opener)).collect();
        while let Some((index, start)) = next.iter().enumerate().filter_map(|(index, at)| Some((index, (*at)?))).min_by_key(|(_, at)| *at) {
            let opener = openers[index];
            let closer = if closer.is_empty() { opener } else { closer };
            let Some(close) = self.find(start + opener.len(), closer) else {
                next[index] = None;
                continue;
            };
            let end = close + closer.len();
            claim(start, end);
            for (at, opener) in next.iter_mut().zip(openers) {
                if at.is_some_and(|at| at < end) {
                    *at = self.find(end, opener);
                }
            }
        }
    }

    fn quoted(&self, quote: u8, claim: &mut dyn FnMut(usize, usize)) {
        let bytes = self.code.as_bytes();
        let mut start = None;
        let mut at = 0;
        while at < bytes.len() {
            let byte = bytes[at];
            at += 1;
            let Some(from) = start else {
                if byte == quote {
                    start = Some(at - 1);
                }
                continue;
            };
            if byte == quote {
                claim(from, at);
                start = None;
            } else if byte == b'\\' {
                match self.code[at..].chars().next() {
                    Some(c) if !is_line_end(c) => at += c.len_utf8(),
                    _ => start = None,
                }
            } else if byte == b'\n' && quote != b'`' {
                start = None;
            }
        }
    }

    fn directives(&self, claim: &mut dyn FnMut(usize, usize)) {
        let mut line = Some(0);
        while let Some(start) = line {
            let mut end = self.space_end(start);
            if self.byte(end) == Some(b'#') {
                let word = self.space_end(end + 1);
                if self.is_word_at(word) {
                    end = self.end_where(word, is_word);
                    claim(start, end);
                }
            }
            line = self.next_line_start(end);
        }
    }

    fn yaml_keys(&self, claim: &mut dyn FnMut(usize, usize)) {
        let mut line = Some(0);
        while let Some(start) = line {
            let mut next = self.space_end(start);
            let key = if self.byte(next) == Some(b'-') { self.space_end(next + 1) } else { next };
            if self.byte(key).is_some_and(is_identifier_start) {
                let end = self.end_where(key, |c| c == '.' || c == '-' || is_word(c));
                let colon = self.space_end(end);
                if self.byte(colon) == Some(b':') {
                    claim(key, end);
                    next = colon;
                }
            }
            line = self.next_line_start(next);
        }
    }

    fn numbers(&self, claim: &mut dyn FnMut(usize, usize)) {
        let mut done = 0;
        for (start, word_end) in &self.words {
            if *start < done || !self.code[*start..].chars().next().is_some_and(is_decimal) {
                continue;
            }
            if let Some(end) = self.number_end(*start, *word_end) {
                claim(*start, end);
                done = end;
            }
        }
    }

    fn number_end(&self, start: usize, word_end: usize) -> Option<usize> {
        let word = &self.code[start..word_end];
        if word.strip_prefix("0x").is_some_and(|hex| !hex.is_empty() && hex.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'_')) {
            return Some(word_end);
        }
        let whole = self.end_where(start, |c| c == '_' || is_decimal(c));
        let fraction = (self.byte(whole) == Some(b'.')).then(|| self.end_where(whole + 1, is_decimal)).filter(|end| *end > whole + 1);
        let ends = |end: usize| (!self.is_word_at(end)).then_some(end);
        if let Some(fraction) = fraction {
            return self.exponent_end(fraction).and_then(ends).or_else(|| ends(fraction)).or(Some(whole));
        }
        self.exponent_end(whole).and_then(ends).or_else(|| ends(whole))
    }

    fn exponent_end(&self, at: usize) -> Option<usize> {
        self.byte(at).filter(|byte| matches!(byte, b'e' | b'E'))?;
        let digits = at + 1 + usize::from(matches!(self.byte(at + 1), Some(b'+' | b'-')));
        Some(self.end_where(digits, is_decimal)).filter(|end| *end > digits)
    }
}

fn sorted_words(list: &'static str) -> Vec<&'static str> {
    let mut words: Vec<&str> = list.split(' ').collect();
    words.sort_unstable();
    words
}

fn utf16_tokens(code: &str, found: &[(usize, usize, TokenKind)]) -> Vec<Token> {
    let is_ascii = code.is_ascii();
    let mut byte = 0;
    let mut unit = 0;
    let mut unit_at = |at: usize| {
        unit += if is_ascii { at - byte } else { len(&code[byte..at]) };
        byte = at;
        unit as i64
    };
    found
        .iter()
        .map(|(start, end, kind)| {
            let location = unit_at(*start);
            Token { range: TokenRange { location, length: unit_at(*end) - location }, kind: *kind }
        })
        .collect()
}

pub struct CodeHighlighter;

impl CodeHighlighter {
    pub const MAX_LENGTH: usize = 60_000;

    pub fn tokens(code: &str, language: Option<&str>) -> Vec<Token> {
        if code.is_empty() || len(code) > Self::MAX_LENGTH {
            return Vec::new();
        }
        let source = Source::new(code);
        let mut covered = vec![false; code.len()];
        let mut found: Vec<(usize, usize, TokenKind)> = Vec::new();
        for Rule(scan, kind) in grammar_for(language).iter().copied().flatten() {
            source.scan(scan, &mut |start, end| {
                let range = &mut covered[start..end];
                if !range.contains(&true) {
                    range.fill(true);
                    found.push((start, end, *kind));
                }
            });
        }
        found.sort_unstable_by_key(|(start, _, _)| *start);
        utf16_tokens(code, &found)
    }

    pub fn normalized(language: Option<&str>) -> String {
        let lowered = language.unwrap_or_default().to_lowercase();
        match trim_whitespaces(&lowered) {
            "kt" | "kts" => "kotlin",
            "ts" => "typescript",
            "js" => "javascript",
            "py" => "python",
            "rb" => "ruby",
            "rs" => "rust",
            "yml" => "yaml",
            "c++" => "cpp",
            "objective-c" | "m" | "mm" => "objectivec",
            "h" => "c",
            other => other,
        }
        .to_owned()
    }
}
