use std::ops::{Range, RangeInclusive};

use super::{DEFAULT_PROTOCOL, DOMAIN, MAX_LABEL_LENGTH, MAX_TCO_SLUG_LENGTH, MAX_URL_LENGTH, Units};
use super::{ascii_parts, idna, next, tco, top_level};

#[derive(Clone, Copy)]
struct Utf8<'a>(&'a str);

impl Units for Utf8<'_> {
    fn step(self, index: usize) -> Option<(u16, usize)> {
        let byte = index / 2;
        let first = *self.0.as_bytes().get(byte)?;
        if first.is_ascii() {
            return Some((u16::from(first), index + 2));
        }
        let char = self.0[byte..].chars().next()?;
        let next = (byte + char.len_utf8()) * 2;
        let point = u32::from(char);
        if let Ok(unit) = u16::try_from(point) {
            return Some((unit, next));
        }
        let point = point - 0x10000;
        if index.is_multiple_of(2) {
            Some((0xD800 + (point >> 10) as u16, index + 1))
        } else {
            Some((0xDC00 + (point & 0x3FF) as u16, next))
        }
    }

    fn ascii(self, start: usize, pattern: &[u8]) -> Option<usize> {
        if !start.is_multiple_of(2) {
            return None;
        }
        let byte = start / 2;
        let end = byte + pattern.len();
        self.0.as_bytes().get(byte..end)?.eq_ignore_ascii_case(pattern).then_some(end * 2)
    }
}

impl<'a> Utf8<'a> {
    fn slice(self, range: Range<usize>) -> Option<&'a str> {
        (range.start.is_multiple_of(2) && range.end.is_multiple_of(2)).then(|| &self.0[range.start / 2..range.end / 2])
    }

    fn positions(self, range: Range<usize>) -> impl Iterator<Item = (u16, usize)> {
        let mut index = range.start;
        std::iter::from_fn(move || {
            if index >= range.end {
                return None;
            }
            let (unit, step) = self.step(index)?;
            index = step;
            Some((unit, step))
        })
    }

    fn fits(self, range: Range<usize>, limit: usize) -> bool {
        range.end - range.start <= 2 * limit || self.positions(range).nth(limit).is_none()
    }
}

pub(in crate::project::links) fn possible_tld(text: &str) -> bool {
    text.chars().next().is_some_and(char::is_alphabetic) && top_level(Utf8(text), 0).is_some()
}

#[derive(Default)]
struct LabelRun {
    range: Range<usize>,
    after_dot: Option<usize>,
    last_underscore: Option<usize>,
    tld_end: Option<usize>,
}

impl LabelRun {
    fn read(text: Utf8<'_>, start: usize) -> Self {
        let mut index = start;
        let mut last_in_domain = false;
        let mut last_underscore = None;
        let mut after_dot = None;
        while let Some((unit, after)) = text.step(index) {
            let in_domain = DOMAIN.contains(unit);
            if !in_domain && !matches!(unit, 0x2D | 0x5F) {
                if last_in_domain && unit == 0x2E {
                    after_dot = Some(after);
                }
                break;
            }
            if unit == 0x5F {
                last_underscore = Some(index);
            }
            last_in_domain = in_domain;
            index = after;
        }
        let tld_end = after_dot.and_then(|after| top_level(text, after));
        Self { range: start..index, after_dot, last_underscore, tld_end }
    }

    fn named(&self, start: usize) -> Option<usize> {
        if self.last_underscore.is_some_and(|underscore| underscore >= start) { None } else { self.tld_end }
    }
}

struct Domains<'a> {
    text: Utf8<'a>,
    first: LabelRun,
    empty_continuation: Option<RangeInclusive<usize>>,
    last_dot: usize,
}

impl Domains<'_> {
    fn domain(&mut self, start: usize) -> Option<usize> {
        if start >= self.last_dot || !self.text.unit(start).is_some_and(|unit| DOMAIN.contains(unit)) {
            return None;
        }
        if !self.first.range.contains(&start) {
            self.first = LabelRun::read(self.text, start);
        }
        let mut index = self.first.after_dot?;
        let mut best = self.first.named(start);
        let mut empty_start = index;
        let empty_end = loop {
            if let Some(empty) = &self.empty_continuation
                && empty.contains(&index)
            {
                break *empty.end();
            }
            if index >= self.last_dot || !self.text.unit(index).is_some_and(|unit| DOMAIN.contains(unit)) {
                break index;
            }
            let label = LabelRun::read(self.text, index);
            let Some(after) = label.after_dot else {
                break index;
            };
            if let Some(end) = label.named(index) {
                best = Some(end);
                empty_start = after;
            }
            index = after;
        };
        self.empty_continuation = Some(empty_start..=empty_end);
        best
    }
}

fn push(urls: &mut Vec<Range<usize>>, range: Range<usize>, base: usize) {
    if range.start.is_multiple_of(2) && range.end.is_multiple_of(2) {
        urls.push(base + range.start / 2..base + range.end / 2);
    }
}

pub(in crate::project::links) fn byte_urls(text: &str, base: usize, first_dot: usize, urls: &mut Vec<Range<usize>>) {
    let barrier = text.as_bytes()[..first_dot]
        .iter()
        .rposition(|&byte| byte.is_ascii() && !matches!(byte, b'.' | b'-' | b'_') && !DOMAIN.contains(u16::from(byte)));
    let mut from = barrier.map_or(0, |at| text.floor_char_boundary(at.saturating_sub(b"https://".len())) * 2);
    let last_dot = text.rfind('.').unwrap_or(first_dot) * 2;
    let text = Utf8(text);
    let mut domains = Domains { text, first: LabelRun::default(), empty_continuation: None, last_dot };
    let mut domain_units = Vec::new();
    while let Some((before, found)) = next(text, from..last_dot, &mut |index| domains.domain(index)) {
        from = found.url.end;
        let protocol = if found.protocol { (found.domain.start - found.url.start) / 2 } else { DEFAULT_PROTOCOL };
        let limit = MAX_URL_LENGTH - protocol;
        if !text.fits(found.url.clone(), limit) {
            continue;
        }
        if !found.protocol && before.is_some_and(|unit| matches!(unit, 0x2D | 0x5F | 0x2E | 0x2F)) {
            continue;
        }
        let simple = text
            .slice(found.domain.clone())
            .filter(|domain| domain.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-')));
        let valid = if let Some(domain) = simple {
            domain.split('.').all(|label| (1..=MAX_LABEL_LENGTH).contains(&label.len()))
        } else {
            domain_units.clear();
            domain_units.extend(text.positions(found.domain.clone()).map(|(unit, _)| unit));
            idna(&domain_units)
        };
        if !valid {
            continue;
        }
        if found.protocol {
            match tco(text, found.url.start) {
                Some((slug, _)) if slug > MAX_TCO_SLUG_LENGTH * 2 => {}
                Some((_, end)) => push(urls, found.url.start..end, base),
                None => push(urls, found.url, base),
            }
        } else if simple.is_some() {
            let end = if found.path { found.url.end } else { found.domain.end };
            push(urls, found.domain.start..end, base);
        } else {
            let mut positions = text.positions(found.domain.clone()).map(|(_, index)| index);
            let mut current = found.domain.start;
            let mut offset = 0;
            let mut last = None;
            for ascii in ascii_parts(&domain_units) {
                if let Some(range) = last.take() {
                    push(urls, range, base);
                }
                if ascii.start > offset {
                    current = positions.nth(ascii.start - offset - 1).unwrap_or(current);
                }
                let end = positions.nth(ascii.len() - 1).unwrap_or(current);
                last = Some(current..end);
                current = end;
                offset = ascii.end;
            }
            if let Some(mut range) = last {
                if found.path {
                    range.end = found.url.end;
                }
                push(urls, range, base);
            }
        }
    }
}
