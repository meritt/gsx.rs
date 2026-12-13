use std::str::CharIndices;

use super::tables::{BREAK_BLOCK, BREAK_CLASSES, BREAK_DELTAS, BREAK_STARTS};

const OTHER: u8 = 0;
const CR: u8 = 1;
const LF: u8 = 2;
const CONTROL: u8 = 3;
const EXTEND: u8 = 4;
const ZWJ: u8 = 5;
const REGIONAL_INDICATOR: u8 = 6;
const PREPEND: u8 = 7;
const SPACING_MARK: u8 = 8;
const L: u8 = 9;
const V: u8 = 10;
const T: u8 = 11;
const LV: u8 = 12;
const LVT: u8 = 13;

const INCB_LINKER: u8 = 1;
const INCB_CONSONANT: u8 = 2;
const INCB_EXTEND: u8 = 3;

#[derive(Clone, Copy)]
struct Property(u8);

impl Property {
    fn class(self) -> u8 {
        self.0 & 0x0F
    }

    fn pictographic(self) -> bool {
        self.0 & 0x10 != 0
    }

    fn conjunct(self) -> u8 {
        self.0 >> 5
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Emoji {
    #[default]
    None,
    Pictographic,
    Joined,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Conjunct {
    #[default]
    None,
    Consonant,
    Linked,
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Segmenter {
    previous: Option<u8>,
    regional_odd: bool,
    emoji: Emoji,
    conjunct: Conjunct,
    range: (u32, u32, u8),
}

impl Segmenter {
    fn property(&mut self, point: u32) -> Property {
        if !(self.range.0..self.range.1).contains(&point) {
            let block = BREAK_STARTS.partition_point(|&start| start <= point) - 1;
            let (mut index, mut start) = (block * BREAK_BLOCK, BREAK_STARTS[block]);
            let end = loop {
                let end = BREAK_DELTAS.get(index + 1).map_or(u32::MAX, |&delta| start + u32::from(delta));
                if end > point {
                    break end;
                }
                (index, start) = (index + 1, end);
            };
            self.range = (start, end, BREAK_CLASSES[index]);
        }
        Property(self.range.2)
    }

    pub(crate) fn starts(&mut self, char: char) -> bool {
        let point = char as u32;
        if let Some(class) = uniform(point) {
            let starts = self.previous.is_none_or(|previous| match class {
                OTHER => previous != PREPEND,
                LF => previous != CR,
                _ => true,
            });
            self.regional_odd = false;
            self.emoji = Emoji::None;
            self.conjunct = Conjunct::None;
            self.previous = Some(class);
            return starts;
        }
        let next = self.property(point);
        let class = next.class();
        let starts = self.previous.is_none_or(|previous| self.breaks(previous, next));
        self.regional_odd =
            class == REGIONAL_INDICATOR && !(self.previous == Some(REGIONAL_INDICATOR) && self.regional_odd);
        self.emoji = match (class, self.emoji) {
            _ if next.pictographic() => Emoji::Pictographic,
            (EXTEND, Emoji::Pictographic) => Emoji::Pictographic,
            (ZWJ, Emoji::Pictographic) => Emoji::Joined,
            _ => Emoji::None,
        };
        self.conjunct = match (next.conjunct(), self.conjunct) {
            (INCB_CONSONANT, _) => Conjunct::Consonant,
            (INCB_EXTEND, state) => state,
            (INCB_LINKER, Conjunct::Consonant | Conjunct::Linked) => Conjunct::Linked,
            _ => Conjunct::None,
        };
        self.previous = Some(class);
        starts
    }

    fn breaks(&self, previous: u8, next: Property) -> bool {
        match (previous, next.class()) {
            (CR, LF) => false,
            (CR | LF | CONTROL, _) | (_, CR | LF | CONTROL) => true,
            (L, L | V | LV | LVT) | (LV | V, V | T) | (LVT | T, T) => false,
            (_, EXTEND | ZWJ | SPACING_MARK) | (PREPEND, _) => false,
            _ if self.conjunct == Conjunct::Linked && next.conjunct() == INCB_CONSONANT => false,
            _ if self.emoji == Emoji::Joined && next.pictographic() => false,
            (REGIONAL_INDICATOR, REGIONAL_INDICATOR) => !self.regional_odd,
            _ => true,
        }
    }
}

fn uniform(point: u32) -> Option<u8> {
    match point {
        0x20..0x7F | 0x400..0x480 => Some(OTHER),
        0x0A => Some(LF),
        0x0D => Some(CR),
        0x00..0x20 => Some(CONTROL),
        _ => None,
    }
}

pub(crate) fn simple_width(byte: u8) -> usize {
    match byte {
        b' '..=b'~' => 1,
        0xD0 | 0xD1 => 2,
        _ => 0,
    }
}

#[derive(Clone, Debug)]
pub struct Clusters<'a> {
    text: &'a str,
    chars: CharIndices<'a>,
    segmenter: Segmenter,
    start: usize,
}

impl<'a> Iterator for Clusters<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        for (at, char) in self.chars.by_ref() {
            if self.segmenter.starts(char) && at > self.start {
                let cluster = &self.text[self.start..at];
                self.start = at;
                return Some(cluster);
            }
        }
        let cluster = &self.text[self.start..];
        self.start = self.text.len();
        (!cluster.is_empty()).then_some(cluster)
    }
}

pub fn clusters(text: &str) -> Clusters<'_> {
    Clusters { text, chars: text.char_indices(), segmenter: Segmenter::default(), start: 0 }
}

#[cfg(test)]
mod tests {
    use super::{OTHER, Segmenter, simple_width, uniform};

    #[test]
    fn shortcuts_agree_with_the_break_table() {
        let mut segmenter = Segmenter::default();
        for char in (0..0x3000).filter_map(char::from_u32) {
            let point = u32::from(char);
            let listed = segmenter.property(point).0;
            if let Some(class) = uniform(point) {
                assert_eq!(class, listed, "U+{point:04X}");
            }
            let width = simple_width(char.to_string().as_bytes()[0]);
            if width > 0 {
                assert_eq!((width, listed), (char.len_utf8(), OTHER), "U+{point:04X}");
                assert!(width == 1 || char.is_alphabetic(), "U+{point:04X}");
            }
        }
    }
}
