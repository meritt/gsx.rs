use std::ops::Range as Span;

use crate::document::{DecodedOffsets, Document, OriginKind, Range, SourceMap};

use super::layout::{Origin, Styled};
use super::{Feature, Rendered, Split, thread};

pub(super) fn anchored(
    document: &Document,
    full: &Rendered,
    mut thread: thread::Thread,
    cap: Option<usize>,
    post_spoilers: bool,
) -> Split {
    let children = document.children();
    let mut locator = Locator::new(document, full);
    let mut ranges = locator.part_ranges(&thread.spans);
    if let Some(cap) = cap {
        for (part, span) in thread.parts.iter_mut().zip(&thread.spans) {
            if let Some(dropped) = part.rendered.styled.get_mut(cap..) {
                locator.narrow_spoiler_ranges(dropped, span.start);
            }
        }
    }
    for (index, at, mut change) in thread.truncated {
        let range = ranges[index];
        let (start, exact) = locator.start(at);
        change.range = Some(Range { start: start.clamp(range.start, range.end), end: range.end });
        if let Some(truncated) = &mut change.truncated {
            truncated.exact = exact;
        }
        thread.parts[0].rendered.changes.push(change);
    }
    let mut ids: Vec<Vec<String>> = vec![vec![]; thread.spans.len()];
    let mut media_ranges = if post_spoilers { vec![vec![]; ids.len()] } else { vec![] };
    for anchor in &full.anchors {
        let Some(range) = anchor.node else { continue };
        let Ok(at) = children.binary_search_by_key(&range.start, |node| node.range.start) else { continue };
        let Some(placed) = children[at].media_ids() else { continue };
        let index = thread.spans.partition_point(|span| span.start <= anchor.at).saturating_sub(1);
        let part = &mut ranges[index];
        part.start = part.start.min(range.start);
        part.end = part.end.max(locator.source.through_line_endings(range.end));
        for id in placed {
            if !ids[index].contains(id) {
                ids[index].push(id.clone());
                if let Some(ranges) = media_ranges.get_mut(index) {
                    ranges.push(range);
                }
            }
        }
    }
    Split { parts: thread.parts, ranges, boundaries: thread.boundaries, media: ids, media_ranges }
}

struct LeafOffsets {
    source: DecodedOffsets,
    prefixes: Vec<(Span<usize>, usize)>,
}

impl LeafOffsets {
    fn new(map: &SourceMap, full: &Rendered, origin: &Origin) -> Option<Self> {
        let span = &origin.rendered;
        let text = full.text.get(span.clone())?;
        let first = full.prefixes.partition_point(|prefix| prefix.end <= span.start);
        let mut content = String::new();
        let mut prefixes = vec![];
        let (mut cursor, mut width) = (0, 0);
        for prefix in full.prefixes[first..].iter().take_while(|prefix| prefix.start < span.end) {
            let start = prefix.start.saturating_sub(span.start);
            let end = prefix.end.min(span.end) - span.start;
            content.push_str(text.get(cursor..start)?);
            width += end - start;
            prefixes.push((start..end, width));
            cursor = end;
        }
        let value = if prefixes.is_empty() {
            text
        } else {
            content.push_str(text.get(cursor..)?);
            &content
        };
        let source = map.offsets(origin.source, value, origin.kind, origin.partial)?;
        Some(Self { source, prefixes })
    }

    fn source_byte(&self, rendered: usize, end: bool) -> usize {
        let next = self.prefixes.partition_point(|(span, _)| span.end <= rendered);
        let before = next.checked_sub(1).map_or(0, |previous| self.prefixes[previous].1);
        let inside = self.prefixes.get(next).map_or(0, |(span, _)| rendered.saturating_sub(span.start));
        self.source.source_byte(rendered - before - inside, end)
    }
}

pub(super) struct Locator<'a> {
    source: SourceMap<'a>,
    full: &'a Rendered,
    exact: Vec<Option<bool>>,
    cursor: (usize, usize, u32),
    decoded: Option<(usize, Option<LeafOffsets>)>,
}

impl<'a> Locator<'a> {
    pub(super) fn new(document: &'a Document, full: &'a Rendered) -> Self {
        Self {
            source: SourceMap::new(document),
            full,
            exact: vec![None; full.origins.len()],
            cursor: (usize::MAX, 0, 0),
            decoded: None,
        }
    }

    pub(super) fn narrow_spoiler_ranges(&mut self, dropped: &mut [Styled], base: usize) {
        for entity in dropped {
            if entity.fragment && matches!(entity.source, Some((Feature::Spoiler, _))) {
                let start = base + entity.span.start;
                let text = &self.full.text[start..base + entity.span.end];
                let span = start..start + text.trim_end_matches('\n').len();
                entity.source = Some((Feature::Spoiler, self.fragment_range(span)));
            }
        }
    }

    fn fragment_range(&mut self, span: Span<usize>) -> Option<Range> {
        if span.is_empty() {
            return None;
        }
        let origins = &self.full.origins;
        let first = origins.partition_point(|origin| origin.rendered.end <= span.start);
        let last = origins.partition_point(|origin| origin.rendered.start < span.end).checked_sub(1)?;
        if first > last {
            return None;
        }
        let start = self.fragment_offset(first, span.start.max(origins[first].rendered.start), false)?;
        let end = self.fragment_offset(last, span.end.min(origins[last].rendered.end), true)?;
        (end >= start).then_some(Range { start, end })
    }

    fn fragment_offset(&mut self, index: usize, at: usize, end: bool) -> Option<u32> {
        let origin = &self.full.origins[index];
        if matches!(origin.kind, OriginKind::Atomic | OriginKind::LinkDestination) {
            return self.atomic_offset(origin, at, end);
        }
        if self.decoded.as_ref().is_none_or(|(previous, _)| *previous != index) {
            self.decoded = Some((index, LeafOffsets::new(&self.source, self.full, origin)));
        }
        let offsets = self.decoded.as_ref()?.1.as_ref()?;
        let byte = offsets.source_byte(at - origin.rendered.start, end);
        Some(self.source.offset(origin.source, byte))
    }

    fn atomic_offset(&self, origin: &Origin, at: usize, end: bool) -> Option<u32> {
        let edge = if end {
            origin.rendered.end
        } else {
            let mut start = origin.rendered.start;
            let first = self.full.prefixes.partition_point(|prefix| prefix.end <= start);
            for prefix in &self.full.prefixes[first..] {
                if prefix.start > start {
                    break;
                }
                start = prefix.end.min(origin.rendered.end);
            }
            start
        };
        if at != edge {
            return None;
        }
        let source = if origin.kind == OriginKind::LinkDestination {
            self.source.link_destination(origin.source)?
        } else {
            origin.source
        };
        Some(if end { source.end } else { source.start })
    }

    fn offset(&mut self, index: usize, at: usize) -> Option<u32> {
        let origin = &self.full.origins[index];
        let text = self.full.text.get(origin.rendered.clone())?;
        let exact = *self.exact[index].get_or_insert_with(|| text == self.source.document.source(origin.source));
        if !exact {
            return None;
        }
        let at = at - origin.rendered.start;
        let (previous, byte, units) = self.cursor;
        let (from, counted) = if previous == index && byte <= at { (byte, units) } else { (0, 0) };
        let units = counted + text[from..at].encode_utf16().count() as u32;
        self.cursor = (index, at, units);
        Some(origin.source.start + units)
    }

    fn start(&mut self, at: usize) -> (u32, bool) {
        let origins = &self.full.origins;
        let first = origins.partition_point(|origin| origin.rendered.end <= at);
        match origins.get(first) {
            Some(origin) if origin.rendered.start <= at => {
                self.offset(first, at).map_or((origin.source.start, false), |at| (at, true))
            }
            _ => (first.checked_sub(1).map_or(0, |previous| origins[previous].source.end), false),
        }
    }

    fn part_ranges(&mut self, spans: &[Span<usize>]) -> Vec<Range> {
        let mut ranges: Vec<Range> = spans.iter().map(|span| self.range(span)).collect();
        if let Some(last) = ranges.last_mut() {
            last.end = self.source.through_line_endings(last.end);
        }
        ranges
    }

    fn range(&mut self, span: &Span<usize>) -> Range {
        let origins = &self.full.origins;
        let (start, _) = self.start(span.start);
        let last = origins.partition_point(|origin| origin.rendered.start < span.end);
        let end = match last.checked_sub(1) {
            Some(index) if span.end <= origins[index].rendered.end => {
                self.offset(index, span.end).unwrap_or(origins[index].source.end)
            }
            _ => origins.get(last).map_or(self.source.document.end().offset, |next| next.source.start),
        };
        Range { start, end: end.max(start) }
    }
}
