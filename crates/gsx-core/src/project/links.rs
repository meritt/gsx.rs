pub mod bluesky;
pub mod mastodon;
mod tables;
pub mod twitter;
pub(super) mod unicode;

use std::ops::Range;

use crate::measure::X_URL_WEIGHT;

pub fn accepted(raw: &str) -> Option<String> {
    let url = url::Url::parse(raw).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.into())
}

struct Units {
    units: Vec<u16>,
    bytes: Vec<usize>,
}

impl Units {
    fn new(text: &str) -> Self {
        let units: Vec<u16> = text.encode_utf16().collect();
        let mut bytes = vec![usize::MAX; units.len() + 1];
        let mut offset = 0;
        for (byte, char) in text.char_indices() {
            bytes[offset] = byte;
            offset += char.len_utf16();
        }
        bytes[units.len()] = text.len();
        Units { units, bytes }
    }

    fn bytes(&self, range: Range<usize>) -> Option<Range<usize>> {
        let (start, end) = (self.bytes[range.start], self.bytes[range.end]);
        (start != usize::MAX && end != usize::MAX).then_some(start..end)
    }
}

fn x_separator(char: char) -> bool {
    char.is_whitespace() || matches!(char, '\\' | '<' | '>' | '{' | '}')
}

pub fn x_urls(text: &str, maximum: Option<usize>) -> Option<Vec<Range<usize>>> {
    let ceiling = maximum.map(|maximum| maximum.saturating_mul(twitter::MAX_URL_LENGTH) / X_URL_WEIGHT);
    let bytes = text.as_bytes();
    let mut urls = vec![];
    let mut end = 0;
    for (dot, _) in text.match_indices('.') {
        let suffix = &text[dot + 1..];
        if dot < end || dot == 0 || bytes[dot - 1].is_ascii_whitespace() || !twitter::possible_tld(suffix) {
            continue;
        }
        if end == 0
            && let Some(ceiling) = ceiling
            && text.len() > ceiling
            && text.encode_utf16().count() > ceiling
        {
            return None;
        }
        let start = end + text[end..dot].rfind(x_separator).unwrap_or(0);
        end = suffix.find(x_separator).map_or(text.len(), |offset| dot + 1 + offset);
        twitter::byte_urls(&text[start..end], start, dot - start, &mut urls);
    }
    Some(urls)
}

pub fn bare_urls(text: &str, x: bool, mastodon: bool) -> Vec<Range<usize>> {
    let mut urls = if x { x_urls(text, None).unwrap_or_default() } else { vec![] };
    if mastodon && text.contains('.') {
        let units = Units::new(text);
        urls.extend(mastodon::urls(&units.units).into_iter().filter_map(|range| units.bytes(range)));
    }
    urls
}

pub fn mastodon_entities(text: &str) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    if !text.contains("://") && !text.contains('@') && !text.contains('＠') {
        return (vec![], vec![]);
    }
    let units = Units::new(text);
    let urls = mastodon::urls(&units.units).into_iter().filter_map(|range| units.bytes(range)).collect();
    let elided = mastodon::mentions(&units.units)
        .into_iter()
        .filter(|mention| mention.local < mention.range.end)
        .filter_map(|mention| units.bytes(mention.local..mention.range.end))
        .collect();
    (urls, elided)
}

pub fn href(url: &str) -> String {
    url::Url::parse(url).map_or_else(|_| url.to_owned(), String::from)
}
