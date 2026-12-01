use std::ops::Range;
use std::sync::OnceLock;

use super::tables::{ASCII_LABEL, DOMAIN, PATH, PATH_END, PRECEDING, QUERY, QUERY_END, Set, TLDS};

mod stream;
pub(super) use stream::{byte_urls, possible_tld};

pub(super) const MAX_URL_LENGTH: usize = 4096;
pub(super) const MAX_TCO_SLUG_LENGTH: usize = 40;
pub(super) const MAX_LABEL_LENGTH: usize = 63;
const DEFAULT_PROTOCOL: usize = "https://".len();
const MAX_INT: u64 = 2_147_483_647;

fn canonical(unit: u16) -> u16 {
    if let Ok(byte) = u8::try_from(unit)
        && byte.is_ascii()
    {
        return u16::from(byte.to_ascii_uppercase());
    }
    let Some(char) = char::from_u32(u32::from(unit)) else {
        return unit;
    };
    let mut upper = char.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(single), None) => {
            u16::try_from(u32::from(single)).ok().filter(|&mapped| unit < 128 || mapped >= 128).unwrap_or(unit)
        }
        _ => unit,
    }
}

pub(super) fn at(text: &[u16], index: usize) -> Option<u16> {
    text.get(index).copied()
}

pub(super) fn is(text: &[u16], index: usize, char: char) -> bool {
    at(text, index) == Some(char as u16)
}

pub(super) trait Units: Copy {
    fn step(self, index: usize) -> Option<(u16, usize)>;

    fn ascii(self, start: usize, pattern: &[u8]) -> Option<usize>;

    fn unit(self, index: usize) -> Option<u16> {
        self.step(index).map(|(unit, _)| unit)
    }

    fn take(self, start: usize, predicate: impl Fn(u16) -> bool) -> usize {
        let mut index = start;
        while let Some((unit, end)) = self.step(index)
            && predicate(unit)
        {
            index = end;
        }
        index
    }
}

impl Units for &[u16] {
    fn step(self, index: usize) -> Option<(u16, usize)> {
        at(self, index).map(|unit| (unit, index + 1))
    }

    fn ascii(self, start: usize, pattern: &[u8]) -> Option<usize> {
        let end = start + pattern.len();
        let same = self
            .get(start..end)?
            .iter()
            .zip(pattern)
            .all(|(&unit, byte)| u8::try_from(unit).is_ok_and(|unit| unit.eq_ignore_ascii_case(byte)));
        same.then_some(end)
    }
}

pub(super) fn literal(text: impl Units, start: usize, pattern: &str) -> Option<usize> {
    if pattern.is_ascii() {
        return text.ascii(start, pattern.as_bytes());
    }
    let mut index = start;
    for unit in pattern.encode_utf16() {
        let (actual, after) = text.step(index)?;
        if canonical(actual) != canonical(unit) {
            return None;
        }
        index = after;
    }
    Some(index)
}

fn scan(text: impl Units, start: usize, set: &Set) -> usize {
    text.take(start, |unit| set.contains(unit))
}

struct Tlds {
    ascii: [Vec<&'static str>; 128],
    other: Vec<(u16, Vec<&'static str>)>,
}

fn tlds(first: u16) -> &'static [&'static str] {
    static INDEX: OnceLock<Tlds> = OnceLock::new();
    let index = INDEX.get_or_init(|| {
        let mut index = Tlds { ascii: std::array::from_fn(|_| vec![]), other: vec![] };
        for tld in TLDS.split('|') {
            if let Some(first) = tld.encode_utf16().next() {
                let key = canonical(first);
                if let Some(group) = index.ascii.get_mut(usize::from(key)) {
                    group.push(tld);
                } else {
                    match index.other.binary_search_by_key(&key, |(key, _)| *key) {
                        Ok(at) => index.other[at].1.push(tld),
                        Err(at) => index.other.insert(at, (key, vec![tld])),
                    }
                }
            }
        }
        index
    });
    match index.ascii.get(usize::from(first)) {
        Some(group) => group,
        None => index.other.binary_search_by_key(&first, |(key, _)| *key).map_or(&[], |at| &index.other[at].1),
    }
}

fn top_level(text: impl Units, start: usize) -> Option<usize> {
    let separated = |end: usize| {
        text.unit(end).is_none_or(|unit| {
            u8::try_from(unit).map_or(true, |byte| !byte.is_ascii_alphanumeric() && !b"@+-".contains(&byte))
        })
    };
    for tld in tlds(canonical(text.unit(start)?)) {
        if let Some(end) = literal(text, start, tld)
            && separated(end)
        {
            return Some(end);
        }
    }
    let prefix = literal(text, start, "xn--")?;
    let end = text.take(prefix, |unit| unit < 128 && ((unit as u8).is_ascii_alphanumeric() || unit == u16::from(b'-')));
    (end > prefix).then_some(end)
}

pub(super) struct Chains<'t> {
    pub(super) text: &'t [u16],
    ascii: bool,
    runs: Vec<u32>,
    underscores: Vec<u32>,
    best: Vec<Option<Option<u32>>>,
    tlds: Vec<Option<Option<u32>>>,
}

impl<'t> Chains<'t> {
    pub(super) fn new(text: &'t [u16], ascii: bool) -> Self {
        let length = text.len();
        let (mut runs, mut underscores) = (vec![length as u32; length + 1], vec![length as u32; length + 1]);
        for index in (0..length).rev() {
            let unit = text[index];
            let inner = if ascii {
                ASCII_LABEL.contains(unit)
            } else {
                DOMAIN.contains(unit) || unit == u16::from(b'_') || unit == u16::from(b'-')
            };
            runs[index] = if inner { runs[index + 1] } else { index as u32 };
            underscores[index] = if unit == u16::from(b'_') { index as u32 } else { underscores[index + 1] };
        }
        Chains { text, ascii, runs, underscores, best: vec![None; length + 2], tlds: vec![None; length + 2] }
    }

    fn label(&self, start: usize) -> Option<Range<usize>> {
        let end = *self.runs.get(start)? as usize;
        (end > start && is(self.text, end, '.')).then_some(start..end)
    }

    fn tld(&mut self, start: usize) -> Option<usize> {
        let text = self.text;
        self.tlds[start].get_or_insert_with(|| top_level(text, start).map(|end| end as u32)).map(|end| end as usize)
    }

    fn edges(&self, label: &Range<usize>) -> bool {
        self.ascii || DOMAIN.contains(self.text[label.start]) && DOMAIN.contains(self.text[label.end - 1])
    }

    fn named(&mut self, label: &Range<usize>) -> Option<usize> {
        if self.edges(label) && (self.ascii || self.underscores[label.start] as usize >= label.end) {
            self.tld(label.end + 1)
        } else {
            None
        }
    }

    pub(super) fn domain(&mut self, start: usize) -> Option<usize> {
        let mut pending = vec![];
        let mut index = start;
        let mut after = loop {
            if let Some(known) = self.best[index] {
                break known.map(|end| end as usize);
            }
            match self.label(index) {
                Some(label) => {
                    pending.push(label.clone());
                    index = label.end + 1;
                }
                None => break None,
            }
        };
        while let Some(label) = pending.pop() {
            if !(self.edges(&label) && after.is_some()) {
                after = self.named(&label);
            }
            self.best[label.start] = Some(after.map(|end| end as u32));
        }
        self.label(start).and(after)
    }
}

fn ascii_domains(text: &[u16]) -> Vec<Range<usize>> {
    let mut chains = Chains::new(text, true);
    let mut found = vec![];
    let mut index = 0;
    while index < text.len() {
        match chains.domain(index) {
            Some(end) => {
                found.push(index..end);
                index = end;
            }
            None => index += 1,
        }
    }
    found
}

pub(super) fn parens(text: impl Units, start: usize) -> Option<usize> {
    let (open, after) = text.step(start)?;
    if open != u16::from(b'(') {
        return None;
    }
    let first = scan(text, after, &PATH);
    let (boundary, next) = text.step(first)?;
    if first > after && boundary == u16::from(b')') {
        return Some(next);
    }
    if boundary != u16::from(b'(') {
        return None;
    }
    let inner = scan(text, next, &PATH);
    let (close, after_inner) = text.step(inner)?;
    if inner == next || close != u16::from(b')') {
        return None;
    }
    let last = scan(text, after_inner, &PATH);
    let (close, end) = text.step(last)?;
    (close == u16::from(b')')).then_some(end)
}

fn path(text: impl Units, start: usize) -> usize {
    let (mut index, mut end) = (start, start);
    while let Some((unit, after)) = text.step(index) {
        if PATH.contains(unit) {
            index = after;
            if PATH_END.contains(unit) {
                end = index;
            }
        } else if let Some(close) = parens(text, index) {
            index = close;
        } else {
            break;
        }
    }
    while let Some(close) = parens(text, end) {
        end = close;
    }
    end
}

fn query(text: impl Units, start: usize) -> Option<usize> {
    let (mut index, mut end) = (start, None);
    while let Some((unit, after)) = text.step(index)
        && QUERY.contains(unit)
    {
        if QUERY_END.contains(unit) {
            end = Some(after);
        }
        index = after;
    }
    end
}

struct Found {
    url: Range<usize>,
    protocol: bool,
    domain: Range<usize>,
    path: bool,
}

fn rest(
    text: impl Units,
    start: usize,
    after: usize,
    domain: &mut impl FnMut(usize) -> Option<usize>,
) -> Option<Found> {
    let end = domain(after)?;
    let domain = after..end;
    let mut index = end;
    if let Some((0x3A, next)) = text.step(index) {
        let digits = text.take(next, |unit| (0x30..=0x39).contains(&unit));
        if digits > next {
            index = digits;
        }
    }
    let path = if let Some((0x2F, next)) = text.step(index) {
        index = self::path(text, next);
        true
    } else {
        false
    };
    if let Some((0x3F, next)) = text.step(index)
        && let Some(end) = query(text, next)
    {
        index = end;
    }
    Some(Found { url: start..index, protocol: after > start, domain, path })
}

fn url(text: impl Units, start: usize, domain: &mut impl FnMut(usize) -> Option<usize>) -> Option<Found> {
    let protocol = text.ascii(start, b"https://").or_else(|| text.ascii(start, b"http://"));
    protocol.and_then(|after| rest(text, start, after, domain)).or_else(|| rest(text, start, start, domain))
}

fn next(
    text: impl Units,
    search: Range<usize>,
    domain: &mut impl FnMut(usize) -> Option<usize>,
) -> Option<(Option<u16>, Found)> {
    let mut start = search.start;
    while start < search.end
        && let Some((unit, after)) = text.step(start)
    {
        if PRECEDING.contains(unit)
            && let Some(found) = url(text, after, domain)
        {
            return Some((Some(unit), found));
        }
        if start == 0
            && let Some(found) = url(text, 0, domain)
        {
            return Some((None, found));
        }
        start = after;
    }
    None
}

fn encoded(label: &[u16]) -> usize {
    if label.iter().all(|unit| (0x20..0x7F).contains(unit)) {
        return label.len();
    }
    let points: Vec<u32> = char::decode_utf16(label.iter().copied())
        .map(|item| item.map_or_else(|error| u32::from(error.unpaired_surrogate()), u32::from))
        .collect();
    let basic = points.iter().filter(|&&point| point < 0x80).count();
    let mut length = 4 + basic + usize::from(basic > 0);
    let (mut n, mut delta, mut bias, mut handled) = (0x80u32, 0u64, 72u64, basic);
    while handled < points.len() {
        let next = points.iter().copied().filter(|&point| point >= n).min().unwrap_or(n);
        let plus_one = handled as u64 + 1;
        delta += u64::from(next - n) * plus_one;
        n = next;
        for &point in &points {
            if point < n {
                delta += 1;
            }
            if delta > MAX_INT {
                return usize::MAX;
            }
            if point == n {
                let mut q = delta;
                let mut k = 36;
                loop {
                    let threshold = if k <= bias {
                        1
                    } else if k >= bias + 26 {
                        26
                    } else {
                        k - bias
                    };
                    if q < threshold {
                        break;
                    }
                    length += 1;
                    q = (q - threshold) / (36 - threshold);
                    k += 36;
                }
                length += 1;
                bias = adapt(delta, plus_one, handled == basic);
                delta = 0;
                handled += 1;
            }
        }
        delta += 1;
        n += 1;
    }
    length
}

fn adapt(delta: u64, points: u64, first: bool) -> u64 {
    let mut delta = if first { delta / 700 } else { delta / 2 };
    delta += delta / points;
    let mut k = 0;
    while delta > 35 * 26 / 2 {
        delta /= 35;
        k += 36;
    }
    k + 36 * delta / (delta + 38)
}

fn separator(unit: u16) -> bool {
    matches!(unit, 0x2E | 0x3002 | 0xFF0E | 0xFF61)
}

pub(super) fn ascii_length(label: &[u16]) -> usize {
    label
        .split(|&unit| separator(unit))
        .enumerate()
        .fold(0usize, |sum, (index, piece)| sum.saturating_add(usize::from(index > 0)).saturating_add(encoded(piece)))
}

pub(super) fn idna(domain: &[u16]) -> bool {
    if domain.starts_with(&[0x78, 0x6E, 0x2D, 0x2D]) && ascii_domains(domain).is_empty() {
        return false;
    }
    domain
        .split(|&unit| unit == u16::from(b'.'))
        .all(|label| label.len() <= 2 * MAX_LABEL_LENGTH && (1..=MAX_LABEL_LENGTH).contains(&ascii_length(label)))
}

fn valid(text: &[u16], found: &Found) -> bool {
    let protocol = if found.protocol { found.domain.start - found.url.start } else { DEFAULT_PROTOCOL };
    idna(&text[found.domain.clone()]) && protocol + found.url.len() <= MAX_URL_LENGTH
}

pub(super) fn tco(text: impl Units, start: usize) -> Option<(usize, usize)> {
    let after = text.ascii(start, b"https://t.co/").or_else(|| text.ascii(start, b"http://t.co/"))?;
    let slug = text.take(after, |unit| unit < 128 && (unit as u8).is_ascii_alphanumeric());
    if slug == after {
        return None;
    }
    let end = if let Some((0x3F, next)) = text.step(slug) { query(text, next).unwrap_or(slug) } else { slug };
    Some((slug - after, end))
}

fn find(haystack: &[u16], needle: &[u16], from: usize) -> Option<usize> {
    (from..=haystack.len().saturating_sub(needle.len())).find(|&index| haystack[index..].starts_with(needle))
}

fn ascii_parts(domain: &[u16]) -> impl Iterator<Item = Range<usize>> {
    let mut end = 0;
    ascii_domains(domain).into_iter().map(move |ascii| {
        let piece = &domain[ascii.clone()];
        let start = find(domain, piece, end).unwrap_or(ascii.start);
        end = start + piece.len();
        start..end
    })
}

pub fn urls(text: &[u16]) -> Vec<Range<usize>> {
    if !text.contains(&u16::from(b'.')) {
        return vec![];
    }
    let mut chains = Chains::new(text, false);
    let mut urls = vec![];
    let mut from = 0;
    while let Some((before, found)) = next(text, from..text.len(), &mut |index| chains.domain(index)) {
        from = found.url.end;
        if !valid(text, &found) {
            continue;
        }
        if found.protocol {
            match tco(text, found.url.start) {
                Some((slug, _)) if slug > MAX_TCO_SLUG_LENGTH => {}
                Some((_, end)) => urls.push(found.url.start..end),
                None => urls.push(found.url.clone()),
            }
            continue;
        }
        if before.is_some_and(|unit| b"-_./".iter().any(|&byte| unit == u16::from(byte))) {
            continue;
        }
        let domain = &text[found.domain.clone()];
        let mut last = None;
        for range in ascii_parts(domain) {
            urls.push(found.domain.start + range.start..found.domain.start + range.end);
            last = Some(urls.len() - 1);
        }
        if let Some(last) = last
            && found.path
        {
            urls[last].end = found.url.end;
        }
    }
    urls
}
