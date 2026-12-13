use std::ops::Range;

use super::accepted;
use super::unicode;
use crate::measure::clusters;

const MAX_TAG_BYTES: usize = 640;
const MAX_TAG_LENGTH: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Autolink {
    Link { range: Range<usize>, uri: String },
    Tag { range: Range<usize>, tag: String },
    Mention { range: Range<usize>, handle: String },
}

impl Autolink {
    pub fn range(&self) -> &Range<usize> {
        match self {
            Autolink::Link { range, .. } | Autolink::Tag { range, .. } | Autolink::Mention { range, .. } => range,
        }
    }
}

pub fn space(char: char) -> bool {
    unicode::space(u32::from(char))
}

pub fn visible(text: &str) -> bool {
    text.chars().any(|char| !unicode::invisible(u32::from(char)))
}

fn punctuation(char: char) -> bool {
    unicode::punctuation(u32::from(char))
}

fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.len() >= prefix.len() && text.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

fn preceded(text: &str, at: usize, opens: impl Fn(char) -> bool) -> bool {
    text[..at].chars().next_back().is_none_or(opens)
}

fn link_at(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at..];
    let protocol = ["https://", "http://", "www."].into_iter().find(|prefix| starts_with_ignore_case(rest, prefix))?;
    let run = rest[protocol.len()..].find(space).unwrap_or(rest.len() - protocol.len());
    (run > 0).then_some(at + protocol.len() + run)
}

fn links(text: &str) -> Vec<Autolink> {
    let mut found = vec![];
    let mut at = 0;
    while let Some(next) = text.as_bytes()[at..].iter().position(|&byte| matches!(byte | 0x20, b'h' | b'w')) {
        let start = at + next;
        at = start + 1;
        if !preceded(text, start, |char| space(char) || char == '(') {
            continue;
        }
        let Some(end) = link_at(text, start) else { continue };
        let mut value = &text[start..end];
        let open = value.contains('(');
        while value.ends_with(['.', ',', ';', ':', '!', '?']) || (value.ends_with(')') && !open) {
            value = &value[..value.len() - 1];
        }
        let raw = if starts_with_ignore_case(value, "www.") { format!("https://{value}") } else { value.to_owned() };
        if let Some(uri) = accepted(&raw) {
            found.push(Autolink::Link { range: start..start + value.len(), uri });
        }
        at = end;
    }
    found
}

fn overlaps(links: &[Autolink], range: &Range<usize>) -> bool {
    let after = links.partition_point(|link| link.range().end <= range.start);
    links.get(after).is_some_and(|link| link.range().start < range.end)
}

fn tag_char(char: char) -> bool {
    !space(char)
        && !matches!(char, '\u{AD}' | '\u{2060}' | '\u{200A}' | '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{20E2}')
}

fn tags(text: &str, links: &[Autolink]) -> Vec<Autolink> {
    let mut found = vec![];
    let mut at = 0;
    while let Some(next) = text[at..].find(['#', '＃']) {
        let hash = at + next;
        let body = hash + if text[hash..].starts_with('#') { 1 } else { '＃'.len_utf8() };
        if !preceded(text, hash, space) {
            at = body;
            continue;
        }
        let run = text[body..].find(|char| !tag_char(char)).map_or(text.len(), |end| body + end);
        let group = &text[body..run];
        let valid =
            !group.starts_with('\u{FE0F}') && group.chars().any(|char| !char.is_ascii_digit() && !punctuation(char));
        at = if valid { run } else { body };
        if !valid {
            continue;
        }
        let value = group.trim_end_matches(punctuation);
        if value.is_empty()
            || value.len() > MAX_TAG_BYTES
            || (value.encode_utf16().count() > MAX_TAG_LENGTH && clusters(value).count() > MAX_TAG_LENGTH)
        {
            continue;
        }
        let range = hash..body + value.len();
        if overlaps(links, &range) {
            continue;
        }
        found.push(Autolink::Tag { range, tag: value.to_owned() });
    }
    found
}

fn handle(value: &str) -> bool {
    let label = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    };
    let mut labels = value.split('.');
    let last = labels.next_back().filter(|last| last.starts_with(|char: char| char.is_ascii_alphabetic()));
    value.len() <= 253 && value.contains('.') && last.is_some_and(label) && labels.all(label)
}

fn mentions(text: &str, links: &[Autolink]) -> Vec<Autolink> {
    let bytes = text.as_bytes();
    let word = |at: usize| bytes.get(at).is_some_and(|&byte| byte.is_ascii_alphanumeric() || byte == b'_');
    let mut found = vec![];
    for (at, _) in text.match_indices('@') {
        if text[..at].chars().next_back().is_some_and(|char| !space(char) && char != '(') {
            continue;
        }
        let body = at + 1;
        let run = text[body..]
            .find(|char: char| !(char.is_ascii_alphanumeric() || matches!(char, '.' | '-')))
            .map_or(text.len(), |end| body + end);
        let mut end = run;
        while end > body && word(end - 1) == word(end) {
            end -= 1;
        }
        let range = at..end;
        if end == body || !handle(&text[body..end]) || overlaps(links, &range) {
            continue;
        }
        found.push(Autolink::Mention { handle: text[body..end].to_owned(), range });
    }
    found
}

pub fn autolinks(text: &str) -> Vec<Autolink> {
    autolinks_where(text, |_| true).collect()
}

pub(crate) fn autolinks_where(text: &str, eligible: impl Fn(&Range<usize>) -> bool) -> impl Iterator<Item = Autolink> {
    let links = links(text);
    let tags = tags(text, &links);
    let mentions = mentions(text, &links);
    let mut all: Vec<Autolink> = links.into_iter().chain(tags).chain(mentions).collect();
    crate::order::sort_by_key(&mut all, |item| item.range().start as u64);
    let mut tag_end = 0;
    all.into_iter().filter(move |item| {
        if !eligible(item.range()) {
            return false;
        }
        match item {
            Autolink::Tag { range, .. } => tag_end = range.end,
            Autolink::Mention { range, .. } => return range.end > tag_end,
            Autolink::Link { .. } => {}
        }
        true
    })
}
