use std::ops::Range as Span;

use crate::document::{OriginKind, Range};

use super::change::Feature;
use super::table::{Escape, Style};

pub const BULLET: &str = "– ";
pub const CHECKED: &str = "☑ ";
pub const UNCHECKED: &str = "☐ ";
pub const RULE: &str = "———";
pub const QUOTE: &str = "› ";
pub const CELL: &str = " | ";
pub const ELLIPSIS: &str = "…";

pub(super) fn markup(text: &str) -> Option<usize> {
    let marks = |byte: u8| u8::from(byte == b'&') | u8::from(byte == b'<') | u8::from(byte == b'>');
    let bytes = text.as_bytes();
    let mut at = 0;
    while let Some(chunk) = bytes.get(at..at + 16)
        && chunk.iter().fold(0, |any, &byte| any | marks(byte)) == 0
    {
        at += 16;
    }
    bytes[at..].iter().position(|&byte| marks(byte) != 0).map(|found| at + found)
}

pub(super) fn within(span: &mut Span<usize>, kept: &Span<usize>) -> bool {
    *span = span.start.clamp(kept.start, kept.end) - kept.start..span.end.clamp(kept.start, kept.end) - kept.start;
    span.start < span.end
}

pub fn marker(ordered: bool, start: Option<u32>, index: usize, checked: Option<bool>) -> String {
    let task = match checked {
        None => "",
        Some(true) => CHECKED,
        Some(false) => UNCHECKED,
    };
    if ordered {
        format!("{}. {task}", u64::from(start.unwrap_or(1)) + index as u64)
    } else if task.is_empty() {
        BULLET.into()
    } else {
        task.into()
    }
}

#[derive(Debug)]
enum Prefix {
    Quote { pending: bool, mark: &'static str },
    Item { width: usize, marker: Option<String> },
}

impl Prefix {
    fn pending(&self) -> bool {
        matches!(self, Prefix::Quote { pending: true, .. } | Prefix::Item { marker: Some(_), .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Styled {
    pub style: Style,
    pub value: Option<String>,
    pub format: Option<&'static str>,
    pub span: Span<usize>,
    pub source: Option<(Feature, Option<Range>)>,
    pub decoration: bool,
    pub fragment: bool,
}

#[derive(Clone, Debug)]
pub(super) struct Origin {
    pub rendered: Span<usize>,
    pub source: Range,
    pub(crate) kind: OriginKind,
    pub(crate) partial: bool,
}

#[derive(Debug, Default)]
pub struct Written {
    pub text: String,
    pub links: Vec<Span<usize>>,
    pub replaced: Vec<(Range, usize)>,
    body_offset: usize,
    pub styled: Vec<Styled>,
    pub prefixes: Vec<Span<usize>>,
    pub eligible: Vec<Span<usize>>,
    pub suffix: Option<Span<usize>>,
    pub(super) origins: Vec<Origin>,
    pub groups: Vec<Span<usize>>,
}

impl Written {
    pub fn trim_lines(&mut self) -> Span<usize> {
        let removed = std::mem::take(&mut self.body_offset);
        let mut kept = lines(&self.text);
        if removed > 0 {
            let rest = &self.text[removed.min(kept.end)..kept.end];
            kept.start = kept.end - rest.trim_start().len();
        }
        if kept.len() == self.text.len() {
            return kept;
        }
        self.text.truncate(kept.end);
        self.text.replace_range(..kept.start, "");
        let clamp = |span: &mut Span<usize>| within(span, &kept);
        self.links.retain_mut(|span| clamp(span));
        self.styled.retain_mut(|styled| clamp(&mut styled.span));
        self.prefixes.retain_mut(|span| clamp(span));
        self.eligible.retain_mut(|span| clamp(span));
        self.suffix = self.suffix.take().and_then(|mut span| clamp(&mut span).then_some(span));
        self.origins.retain_mut(|origin| clamp(&mut origin.rendered));
        self.groups.retain_mut(|span| clamp(span));
        kept
    }
}

pub fn lines(text: &str) -> Span<usize> {
    let content = text.len() - text.trim_start_matches(blank).len();
    let start = text[..content].rfind('\n').map_or(0, |at| at + 1);
    let end = text.trim_end_matches(blank).len();
    let end = if text[end..].contains('\n') { end } else { text.len() };
    start..end.max(start)
}

#[derive(Debug)]
pub struct Writer {
    out: Written,
    escape: Escape,
    prefixes: Vec<Prefix>,
    fresh: bool,
    emitted: usize,
    verbatim: bool,
    source: Option<Range>,
}

impl Writer {
    pub fn new(escape: Escape) -> Self {
        Writer {
            out: Written::default(),
            escape,
            prefixes: vec![],
            fresh: true,
            emitted: 0,
            verbatim: false,
            source: None,
        }
    }

    pub(super) fn start_body(&mut self, offset: usize) {
        self.out.body_offset = offset;
    }

    pub fn source(&mut self, range: Range) {
        self.source = Some(range);
    }

    pub fn push(&mut self, value: &str) {
        let mut lines = value.split('\n');
        if let Some(line) = lines.next() {
            self.put_line(line);
        }
        for line in lines {
            if self.verbatim {
                self.out.text.push('\n');
            } else if self.escape == Escape::HtmlBreaks {
                self.raw("<br>");
            } else {
                if self.fresh {
                    self.blank();
                }
                self.out.text.push('\n');
                self.fresh = true;
                self.emitted = 0;
            }
            self.put_line(line);
        }
    }

    fn put_line(&mut self, line: &str) {
        if line.is_empty() {
            return;
        }
        self.begin();
        let escape = self.escape;
        let linkedin =
            |byte| matches!(byte, b'(' | b')' | b'*' | b'#' | b'<' | b'>' | b'@' | b'['..=b']' | b'_' | b'{'..=b'~');
        let next = |rest: &str| match escape {
            Escape::None => None,
            Escape::LinkedIn => rest.bytes().position(linkedin),
            _ => markup(rest),
        };
        let mut rest = line;
        while let Some(at) = next(rest) {
            self.out.text.push_str(&rest[..at]);
            let byte = rest.as_bytes()[at];
            if self.escape == Escape::LinkedIn && byte == b'#' && self.hashtag(&rest[at + 1..]) {
                self.out.text.push('#');
            } else {
                self.put(char::from(byte));
            }
            rest = &rest[at + 1..];
        }
        self.out.text.push_str(rest);
    }

    pub fn raw(&mut self, markup: &str) {
        self.flush();
        self.out.text.push_str(markup);
    }

    pub fn verbatim(&mut self, verbatim: bool) {
        self.verbatim = verbatim;
    }

    pub fn flush(&mut self) {
        if self.fresh {
            self.begin_with(self.prefixes.len());
            self.emitted = self.prefixes.len();
        }
    }

    pub fn markers(&mut self) {
        if self.fresh
            && let Some(last) = self.prefixes.iter().rposition(Prefix::pending)
        {
            self.begin_with(last + 1);
            self.emitted = self.emitted.max(last + 1);
        }
    }

    pub fn insert(&mut self, at: usize, markup: &str) {
        self.unspanned();
        self.out.text.insert_str(at, markup);
    }

    pub fn edit(&mut self, edit: impl FnOnce(&mut String)) {
        self.unspanned();
        edit(&mut self.out.text);
    }

    fn unspanned(&mut self) {
        debug_assert!(
            self.out.links.is_empty() && self.out.styled.is_empty() && self.out.replaced.is_empty(),
            "text rewritten under recorded links, styles or replacements"
        );
        self.out.prefixes.clear();
        self.out.eligible.clear();
        self.out.suffix = None;
        self.out.origins.clear();
        self.out.groups.clear();
    }

    pub fn newlines(&mut self, count: u32) {
        for _ in 0..count {
            self.push("\n");
        }
    }

    pub fn link(&mut self, href: &str) {
        self.begin();
        let start = self.out.text.len();
        self.push(href);
        self.out.links.push(start..self.out.text.len());
    }

    pub fn open_quote(&mut self, mark: &'static str) {
        self.prefixes.push(Prefix::Quote { pending: true, mark });
    }

    pub fn open_item(&mut self, marker: String) {
        self.prefixes.push(Prefix::Item { width: marker.chars().count(), marker: Some(marker) });
    }

    pub fn close(&mut self) {
        if self.prefixes.last().is_some_and(Prefix::pending) {
            self.begin_with(self.prefixes.len());
            self.fresh = false;
            self.emitted = 0;
        }
        self.prefixes.pop();
        self.emitted = self.emitted.min(self.prefixes.len());
    }

    pub fn mark(&self) -> usize {
        self.out.text.len()
    }

    pub fn lines(&self, mark: usize) -> Vec<Span<usize>> {
        self.content_lines(mark).collect()
    }

    pub(crate) fn content_lines(&self, mark: usize) -> impl Iterator<Item = Span<usize>> + '_ {
        let first = self.out.prefixes.partition_point(|span| span.start < mark);
        let mut prefixes = self.out.prefixes[first..].iter().peekable();
        let mut start = mark;
        self.out.text[mark..].split('\n').map(move |line| {
            let end = start + line.len();
            while prefixes.next_if(|span| span.start < start).is_some() {}
            let content = prefixes.next_if(|span| span.start == start).map_or(start, |span| span.end.min(end));
            start = end + 1;
            content..end
        })
    }

    pub fn group(&mut self, mark: usize) {
        let inner = self.out.groups.partition_point(|span| span.start < mark);
        self.out.groups.truncate(inner);
        self.out.groups.push(mark..self.out.text.len());
    }

    pub fn since(&self, mark: usize) -> &str {
        &self.out.text[mark..]
    }

    pub fn style(
        &mut self,
        style: Style,
        value: Option<String>,
        format: Option<&'static str>,
        mark: usize,
        source: Option<(Feature, Range)>,
    ) {
        let span = mark..self.out.text.len();
        self.out.styled.push(Styled {
            style,
            value,
            format,
            span,
            source: source.map(|(feature, range)| (feature, Some(range))),
            decoration: false,
            fragment: false,
        });
    }

    pub fn decorate(&mut self, style: Style, mark: usize) {
        let span = mark..self.out.text.len();
        self.out.styled.push(Styled {
            style,
            value: None,
            format: None,
            span,
            source: None,
            decoration: true,
            fragment: false,
        });
    }

    pub(crate) fn origin(&mut self, start: usize, source: Range, kind: OriginKind, partial: bool) {
        let end = self.out.text.len();
        if end > start {
            self.out.origins.push(Origin { rendered: start..end, source, kind, partial });
        }
    }

    pub fn eligible(&mut self, span: Span<usize>) {
        if !span.is_empty() {
            self.out.eligible.push(span);
        }
    }

    pub fn suffix(&mut self, span: Span<usize>) {
        self.out.suffix = Some(span);
    }

    pub fn finish(self) -> Written {
        self.out
    }

    fn begin(&mut self) {
        if self.fresh {
            self.begin_with(self.prefixes.len());
            self.fresh = false;
            self.emitted = 0;
        }
    }

    fn blank(&mut self) {
        let last = self.prefixes.iter().rposition(|prefix| matches!(prefix, Prefix::Quote { .. }) || prefix.pending());
        if let Some(last) = last {
            self.begin_with(last + 1);
        }
    }

    fn begin_with(&mut self, count: usize) {
        let start = self.out.text.len();
        self.emit(self.emitted.min(count)..count);
        if self.out.text.len() > start {
            self.out.prefixes.push(start..self.out.text.len());
        }
    }

    fn emit(&mut self, range: Span<usize>) {
        let mut prefixes = std::mem::take(&mut self.prefixes);
        for prefix in &mut prefixes[range] {
            match prefix {
                Prefix::Quote { pending, mark } => {
                    *pending = false;
                    mark.chars().for_each(|char| self.put(char));
                }
                Prefix::Item { width, marker } => match marker.take() {
                    Some(marker) => marker.chars().for_each(|char| self.put(char)),
                    None => (0..*width).for_each(|_| self.put(' ')),
                },
            }
        }
        self.prefixes = prefixes;
    }

    fn hashtag(&self, after: &str) -> bool {
        self.out.text.chars().next_back().is_none_or(char::is_whitespace)
            && after.chars().next().is_some_and(|char| char.is_alphanumeric() || char == '_')
    }

    fn put(&mut self, char: char) {
        let text = &mut self.out.text;
        match (self.escape, char) {
            (
                Escape::LinkedIn,
                '|' | '{' | '}' | '@' | '[' | ']' | '(' | ')' | '<' | '>' | '#' | '\\' | '*' | '_' | '~',
            ) => {
                text.push('\\');
                text.push(char);
            }
            (Escape::Html | Escape::HtmlBreaks, '&') => text.push_str("&amp;"),
            (Escape::Html | Escape::HtmlBreaks, '<') => text.push_str("&lt;"),
            (Escape::Html | Escape::HtmlBreaks, '>') => text.push_str("&gt;"),
            (Escape::Angle, '<' | '>') => {
                text.push(if char == '<' { '‹' } else { '›' });
                if let Some(source) = self.source
                    && text.len() > self.out.body_offset
                    && self.out.replaced.last().is_none_or(|&(range, _)| range != source)
                {
                    self.out.replaced.push((source, text.len()));
                }
            }
            _ => text.push(char),
        }
    }
}

pub(crate) fn blank(char: char) -> bool {
    char.is_whitespace() || char == '\u{feff}'
}

pub fn single_line(text: &str) -> String {
    collapse_words(text, 0, &mut [])
}

pub(super) fn collapse_words(text: &str, start: usize, replacements: &mut [(Range, usize)]) -> String {
    let mut positions = replacements.iter_mut().peekable();
    let mut line = String::with_capacity(text.len());
    let mut rest = text;
    loop {
        rest = rest.trim_start_matches(blank);
        if rest.is_empty() {
            return line;
        }
        let mut spaced = false;
        let end = rest.find(|char| {
            let again = spaced;
            spaced = blank(char);
            spaced && (again || char != ' ')
        });
        let words = rest[..end.unwrap_or(rest.len())].trim_end_matches(' ');
        if !line.is_empty() {
            line.push(' ');
        }
        let from = start + text.len() - rest.len();
        while let Some((_, end)) = positions.next_if(|(_, end)| *end <= from + words.len()) {
            *end = line.len() + (*end - from);
        }
        line.push_str(words);
        rest = &rest[words.len()..];
    }
}
