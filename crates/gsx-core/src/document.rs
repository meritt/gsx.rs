mod convert;
mod markers;
mod time;
mod tree;

use std::borrow::Cow;
use std::cell::OnceCell;
use std::fmt;

pub use self::convert::is_media_id;
pub(crate) use self::tree::DecodedOffsets;
pub use crate::source::{Limit, Point};
pub use crate::syntax::Align;

use crate::source::{self, LineIndex};
use crate::syntax;

pub const MEDIA_ID_MAX_BYTES: usize = 128;
pub const MEDIA_ID_PATTERN: &str = r"^[A-Za-z0-9][A-Za-z0-9._:\-]{0,127}$";
pub const MEDIA_GROUP_MIN: usize = 2;
pub const MEDIA_GROUP_MAX: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Media<'a> {
    pub id: &'a str,
    pub cover: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Range {
    pub start: u32,
    pub end: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Provenance {
    Authored,
    Literal,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layout {
    Collage,
    Slideshow,
}

impl Layout {
    pub const fn as_str(self) -> &'static str {
        match self {
            Layout::Collage => "collage",
            Layout::Slideshow => "slideshow",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TimeFormat {
    Time,
    TimeSeconds,
    DateShort,
    Date,
    DatetimeShort,
    Datetime,
    Full,
    Relative,
}

impl TimeFormat {
    pub const ALL: [TimeFormat; 8] = [
        TimeFormat::Time,
        TimeFormat::TimeSeconds,
        TimeFormat::DateShort,
        TimeFormat::Date,
        TimeFormat::DatetimeShort,
        TimeFormat::Datetime,
        TimeFormat::Full,
        TimeFormat::Relative,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            TimeFormat::Time => "time",
            TimeFormat::TimeSeconds => "time-seconds",
            TimeFormat::DateShort => "date-short",
            TimeFormat::Date => "date",
            TimeFormat::DatetimeShort => "datetime-short",
            TimeFormat::Datetime => "datetime",
            TimeFormat::Full => "full",
            TimeFormat::Relative => "relative",
        }
    }

    pub fn parse(value: &str) -> Option<TimeFormat> {
        TimeFormat::ALL.into_iter().find(|format| format.as_str() == value)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Paragraph,
    Heading { depth: u8 },
    ThematicBreak,
    Blockquote,
    List { ordered: bool, start: Option<u32>, spread: bool },
    ListItem { spread: bool, checked: Option<bool> },
    Code { lang: Option<String>, meta: Option<String>, value: String },
    Table { align: Vec<Align> },
    TableRow,
    TableCell,
    Text { value: String },
    Emphasis,
    Strong,
    Delete,
    Underline,
    Highlight,
    Spoiler,
    InlineCode { value: String },
    Math { value: String },
    Break,
    Link { url: String, source: String, title: Option<String> },
    Datetime { datetime: Option<String>, unix: i64, format: Option<TimeFormat> },
    MediaReference { id: String },
    MediaGroup { ids: Vec<String>, layout: Layout },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Node {
    pub kind: Kind,
    pub range: Range,
    pub provenance: Provenance,
    pub gap_before: Option<u32>,
    pub children: Vec<Node>,
}

impl Node {
    pub(crate) fn media_ids(&self) -> Option<&[String]> {
        match &self.kind {
            Kind::MediaReference { id } => Some(std::slice::from_ref(id)),
            Kind::MediaGroup { ids, .. } => Some(ids),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkerKind {
    Emphasis,
    Strong,
    Strikethrough,
    Spoiler,
    Underline,
    Highlight,
    CodeText,
    CodeFence,
    Heading,
    ThematicBreak,
    BlockQuote,
    ListItem,
    TaskCheck,
    TableDelimiter,
    Link,
    Autolink,
    Escape,
    CharacterReference,
    HardBreak,
    Directive,
    Media,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Marker {
    pub kind: MarkerKind,
    pub range: Range,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Code {
    DatetimeInvalid,
    DatetimeTimezoneRequired,
    LinkLiteralized,
    MarkdownInvalidText,
    MarkdownMalformed,
    MarkdownTooComplex,
    MediaDirectiveInvalid,
    MediaReferenceContextUnsupported,
    MediaReferenceCover,
    MediaReferenceDuplicate,
    MediaReferenceUnknown,
}

impl Code {
    pub const fn as_str(self) -> &'static str {
        match self {
            Code::DatetimeInvalid => "DATETIME_INVALID",
            Code::DatetimeTimezoneRequired => "DATETIME_TIMEZONE_REQUIRED",
            Code::LinkLiteralized => "LINK_LITERALIZED",
            Code::MarkdownInvalidText => "MARKDOWN_INVALID_TEXT",
            Code::MarkdownMalformed => "MARKDOWN_MALFORMED",
            Code::MarkdownTooComplex => "MARKDOWN_TOO_COMPLEX",
            Code::MediaDirectiveInvalid => "MEDIA_DIRECTIVE_INVALID",
            Code::MediaReferenceContextUnsupported => "MEDIA_REFERENCE_CONTEXT_UNSUPPORTED",
            Code::MediaReferenceCover => "MEDIA_REFERENCE_COVER",
            Code::MediaReferenceDuplicate => "MEDIA_REFERENCE_DUPLICATE",
            Code::MediaReferenceUnknown => "MEDIA_REFERENCE_UNKNOWN",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Severity {
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scheme {
    Http,
    Https,
    Relative,
    Unsupported,
}

impl Scheme {
    pub const fn as_str(self) -> &'static str {
        match self {
            Scheme::Http => "http",
            Scheme::Https => "https",
            Scheme::Relative => "relative",
            Scheme::Unsupported => "unsupported",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Details {
    None,
    Scheme(Scheme),
    Media { id: String, index: Option<u32> },
    Limit(Limit),
    CodePoint(u32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Diagnostic {
    pub code: Code,
    pub severity: Severity,
    pub range: Range,
    pub details: Details,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Error {
    pub code: Code,
    pub range: Option<Range>,
    pub details: Details,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.code.as_str())?;
        if let Some(range) = self.range {
            write!(formatter, " at {}..{}", range.start, range.end)?;
        }
        match self.details {
            Details::Limit(limit) => write!(formatter, " ({} > {})", limit.key(), limit.maximum())?,
            Details::CodePoint(code_point) => write!(formatter, " (U+{code_point:04X})")?,
            _ => {}
        }
        Ok(())
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Debug)]
pub struct Document {
    text: String,
    input: Option<String>,
    lines: LineIndex,
    children: Vec<Node>,
    markers: Vec<Marker>,
    diagnostics: Vec<Diagnostic>,
}

impl Document {
    pub fn text(&self) -> &str {
        &self.text
    }

    pub(crate) fn is_normalized(&self) -> bool {
        self.input.is_none()
    }

    pub fn children(&self) -> &[Node] {
        &self.children
    }

    pub fn markers(&self) -> &[Marker] {
        &self.markers
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn point(&self, offset: u32) -> Point {
        self.lines.point(offset)
    }

    pub fn end(&self) -> Point {
        self.lines.point(self.lines.len())
    }

    pub(crate) fn normalized(&self, range: Range) -> &str {
        &self.text[self.lines.byte(range.start)..self.lines.byte(range.end)]
    }

    pub fn source(&self, range: Range) -> &str {
        let end = range.end.min(self.lines.len());
        let start = range.start.min(end);
        match &self.input {
            Some(input) => &input[self.lines.source_byte(start)..self.lines.source_byte(end)],
            None => &self.text[self.lines.byte(start)..self.lines.byte(end)],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OriginKind {
    Unknown,
    Text,
    Literal,
    Math,
    InlineCode,
    Atomic,
    LinkDestination,
}

impl OriginKind {
    pub(crate) fn of(node: &Node) -> Self {
        match node.kind {
            Kind::Text { .. } if node.provenance == Provenance::Authored => Self::Text,
            Kind::Text { .. } => Self::Literal,
            Kind::Math { .. } => Self::Math,
            Kind::InlineCode { .. } => Self::InlineCode,
            _ => Self::Unknown,
        }
    }
}

pub(crate) struct SourceMap<'a> {
    pub(crate) document: &'a Document,
    syntax: OnceCell<Option<tree::SourceSyntax>>,
}

impl<'a> SourceMap<'a> {
    pub(crate) fn new(document: &'a Document) -> Self {
        Self { document, syntax: OnceCell::new() }
    }

    pub(crate) fn offset(&self, source: Range, byte: usize) -> u32 {
        let lines = &self.document.lines;
        lines.utf16(lines.byte(source.start) + byte)
    }

    pub(crate) fn through_line_endings(&self, end: u32) -> u32 {
        let lines = &self.document.lines;
        let byte = lines.byte(end);
        let count = self.document.text.as_bytes()[byte..].iter().take_while(|&&byte| byte == b'\n').count();
        lines.utf16(byte + count)
    }

    fn syntax(&self) -> Option<&tree::SourceSyntax> {
        self.syntax
            .get_or_init(|| {
                let events = syntax::tokenize(&self.document.text).ok()?;
                Some(tree::SourceSyntax::new(&events, self.document.text.as_bytes()))
            })
            .as_ref()
    }

    pub(crate) fn link_destination(&self, source: Range) -> Option<Range> {
        let lines = &self.document.lines;
        let range = lines.byte(source.start)..lines.byte(source.end);
        let raw = &self.document.text[range.clone()];
        let span = if raw.starts_with('<') && raw.ends_with('>') {
            range.start + 1..range.end - 1
        } else {
            self.syntax()?.link_destination(range)?
        };
        Some(Range { start: lines.utf16(span.start), end: lines.utf16(span.end) })
    }

    pub(crate) fn leaf(&self, source: Range) -> Option<&Node> {
        let mut nodes = self.document.children();
        loop {
            let first = nodes.partition_point(|node| node.range.end <= source.start);
            let node = nodes.get(first)?;
            if node.range.start > source.start || node.range.end < source.end {
                return None;
            }
            if node.range == source && node.children.is_empty() {
                return Some(node);
            }
            nodes = &node.children;
        }
    }

    pub(crate) fn offsets(&self, source: Range, text: &str, kind: OriginKind, partial: bool) -> Option<DecodedOffsets> {
        let document = self.document;
        let byte = |offset| document.lines.byte(offset);
        let span = byte(source.start)..byte(source.end);
        let raw = document.text.get(span.clone())?;
        let math;
        let value = if partial {
            match &self.leaf(source)?.kind {
                Kind::Text { value } | Kind::InlineCode { value } => value,
                Kind::Math { value } => {
                    math = format!("${value}$");
                    &math
                }
                _ => return None,
            }
        } else {
            text
        };
        if partial && !value.starts_with(text) {
            return None;
        }
        if kind != OriginKind::InlineCode && raw == value {
            return Some(DecodedOffsets::identity());
        }
        if kind == OriginKind::Unknown {
            return None;
        }
        let markers = &document.markers;
        let first = markers.partition_point(|marker| marker.range.start < source.start);
        let last = markers.partition_point(|marker| marker.range.start < source.end);
        let markers = &markers[first..last];
        let relative = |range: Range| byte(range.start) - span.start..byte(range.end) - span.start;
        let within = || markers.iter().filter(|marker| marker.range.end <= source.end);
        match kind {
            OriginKind::Text | OriginKind::Literal | OriginKind::Math => {
                let quotes = within().filter(|marker| marker.kind == MarkerKind::BlockQuote);
                if let Some(offsets) = DecodedOffsets::indented(raw, value, quotes.map(|marker| relative(marker.range)))
                {
                    return Some(offsets);
                }
                if kind != OriginKind::Math
                    && let Some(offsets) =
                        DecodedOffsets::marked(raw, value, within().map(|marker| (relative(marker.range), marker.kind)))
                {
                    return Some(offsets);
                }
                let syntax = self.syntax()?;
                match kind {
                    OriginKind::Text => syntax.mapped_text(&document.text, span, value),
                    OriginKind::Literal => syntax
                        .mapped_unprefixed(&document.text, span.clone(), value)
                        .or_else(|| syntax.mapped_text(&document.text, span, value)),
                    _ => syntax.mapped_unprefixed(&document.text, span, value),
                }
            }
            OriginKind::InlineCode => {
                let [open, .., close] = markers else { return None };
                if open.kind != MarkerKind::CodeText
                    || close.kind != MarkerKind::CodeText
                    || open.range.start != source.start
                    || close.range.end != source.end
                {
                    return None;
                }
                let inner = byte(open.range.end)..byte(close.range.start);
                DecodedOffsets::code(&document.text, value, span.start, inner.clone(), &[]).or_else(|| {
                    DecodedOffsets::code(&document.text, value, span.start, inner, self.syntax()?.prefixes())
                })
            }
            OriginKind::Unknown | OriginKind::Atomic | OriginKind::LinkDestination => None,
        }
    }
}

pub(crate) fn oversized(input: &[u8]) -> Option<Error> {
    source::oversized(input).map(too_large)
}

pub(crate) fn too_large((start, end): (u32, u32)) -> Error {
    Error {
        code: Code::MarkdownTooComplex,
        range: Some(Range { start, end }),
        details: Details::Limit(source::Limit::DocumentUnits),
    }
}

pub fn parse(input: &str, media: &[Media]) -> Result<Document, Error> {
    let error = |code, range, details| Error { code, range, details };
    if let Some(oversized) = oversized(input.as_bytes()) {
        return Err(oversized);
    }
    let normalized = source::normalize(input).map_err(|invalid| {
        let range = Range { start: invalid.start, end: invalid.start + 1 };
        error(Code::MarkdownInvalidText, Some(range), Details::CodePoint(invalid.code_point))
    })?;
    let lines = LineIndex::new(&normalized, input);
    let (text, input) = match normalized {
        Cow::Borrowed(text) => (text.to_owned(), None),
        Cow::Owned(text) => (text, Some(input.to_owned())),
    };
    let events = syntax::tokenize(&text).map_err(|exceeded| {
        let range = Range { start: lines.utf16(exceeded.start), end: lines.utf16(exceeded.end) };
        error(Code::MarkdownTooComplex, Some(range), Details::Limit(exceeded.limit))
    })?;
    let (root, prefixes) = tree::build(&events, text.as_bytes());
    let markers = markers::collect(&events, text.as_bytes(), &lines);
    drop(events);
    let (children, diagnostics) = convert::convert(&root, &prefixes, &text, &lines, media);
    Ok(Document { text, input, lines, children, markers, diagnostics })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_id_pattern_quantifier_follows_the_byte_limit() {
        assert!(MEDIA_ID_PATTERN.ends_with(&format!("]{{0,{}}}$", MEDIA_ID_MAX_BYTES - 1)), "{MEDIA_ID_PATTERN}");
    }
}
