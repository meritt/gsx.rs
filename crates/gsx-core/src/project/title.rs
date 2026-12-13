use std::collections::HashSet;
use std::ops::Range as Span;

use crate::document::{Document, Kind, Node, OriginKind, Range, SourceMap};
use crate::measure;

use super::layout::{self, Origin};
use super::{BodyStart, Change, Feature, Fitted, Fragment, Outline, Rendered, Request, cap_markers, render_replaced};

impl Rendered {
    fn first_visible_line(&self) -> Option<Span<usize>> {
        let mut prefixes = self.prefixes.as_slice();
        let mut offset = 0;
        while offset < self.text.len() {
            let mut start = offset;
            offset += after_line(&self.text[start..], 0);
            while let [prefix, rest @ ..] = prefixes
                && prefix.start == start
            {
                start = prefix.end;
                prefixes = rest;
            }
            if !measure::blank(&self.text[start..offset]) {
                return Some(start..offset);
            }
        }
        None
    }

    fn first_line(mut self, replaced: Vec<(Range, usize)>, document: &Document, body: &[Node]) -> TitleLine {
        let mut line = TitleLine::default();
        if let Some(Span { start, end }) = self.first_visible_line() {
            let candidate = &self.text[start..end];
            line.replacements = replaced;
            line.replacements.retain(|&(_, at)| start < at && at <= end);
            line.text = layout::collapse_words(candidate, start, &mut line.replacements);
            line.body.rendered = end;
            line.source = self.origins.iter().rev().find(|node| node.rendered.contains(&start)).map(|node| node.source);
        }
        if line.text.is_empty() {
            let first = layout::lines(&self.text).start;
            line.body.rendered = first + after_line(&self.text[first..], 0);
            line.source = body.iter().find(|node| node.media_ids().is_none()).map(|node| node.range);
        }
        line.locate(document, &self.text, &self.origins);
        line.retain_changes(&mut self.changes, true);
        line.changes = self.changes;
        line
    }
}

#[derive(Default)]
pub(super) struct TitleLine {
    text: String,
    replacements: Vec<(Range, usize)>,
    pub(super) source: Option<Range>,
    title_end: u32,
    title_only: Option<HashSet<Range>>,
    pub(super) body: BodyStart,
    pub(super) changes: Vec<Change>,
}

impl TitleLine {
    pub(super) fn select(request: &Request, document: &Document, body: &[Node]) -> (Self, bool) {
        let Request { target, facts, spec, spent, .. } = *request;
        let (blocks, replaced) = render_replaced(target, facts, spec.name, spent, None, false, &|context| {
            context.selecting_title = true;
            context.origins = true;
            (target.renderer.blocks)(context, body);
        });
        let line = blocks.first_line(replaced, document, body);
        let fits = request.admits_text(&request.limits(), Fragment { start: 0, text: &line.text, links: &[] });
        (line, fits)
    }

    pub(super) fn fit(&self, request: &Request) -> Fitted {
        request.fit(&|_| Outline::of_text(&self.text, self.source), true, &|cut| {
            let mut rendered = Rendered::text(cut.map_or(&self.text, |cut| &cut.replacement).clone());
            let kept = cut.map_or(self.text.len(), |cut| cut.kept);
            for &(range, end) in &self.replacements {
                if end > kept {
                    break;
                }
                rendered.changes.push(request.change(Feature::AngleBrackets, Some(range), None));
            }
            cap_markers(request.target, &request.resolved(), request.spec.name, request.spent, &mut rendered);
            rendered
        })
    }

    fn locate(&mut self, document: &Document, text: &str, origins: &[Origin]) {
        let end = self.body.rendered;
        let mut origins = origins.iter();
        let newline = end.checked_sub(1).filter(|&at| text.as_bytes()[at] == b'\n');
        let Some(origin) = newline.and_then(|at| origins.find(|node| node.rendered.contains(&at))) else {
            if let Some(source) = self.source {
                self.title_end = source.end;
                self.body.source = source.end;
            }
            return;
        };
        if origin.kind == OriginKind::Atomic {
            self.title_end = origin.source.start;
            self.body.source = origin.source.end;
            return;
        }
        let before = &text[origin.rendered.start..end - 1];
        let skipped = before.bytes().filter(|&b| b == b'\n').count();
        self.split_leaf(document, origin, skipped);
        let mut checked = end;
        for scope in std::iter::once(origin).chain(origins) {
            if scope.kind == OriginKind::Atomic {
                break;
            }
            if scope.rendered.start >= end - 1 {
                continue;
            }
            if !measure::blank(&text[checked..scope.rendered.end]) {
                break;
            }
            checked = scope.rendered.end;
            self.title_only.get_or_insert_default().insert(scope.source);
        }
    }

    fn split_leaf(&mut self, document: &Document, origin: &Origin, skipped: usize) {
        let map = SourceMap::new(document);
        let Some(node) = map.leaf(origin.source) else { return };
        let (Kind::Text { value } | Kind::InlineCode { value } | Kind::Code { value, .. } | Kind::Math { value }) =
            &node.kind
        else {
            return;
        };
        let prefix = after_line(value, skipped);
        self.body.leaf = Some((origin.source, prefix));
        self.title_end = origin.source.start;
        self.body.source = origin.source.start;
        if let Some(offsets) = map.offsets(origin.source, value, origin.kind, false) {
            self.title_end = map.offset(origin.source, offsets.source_byte(prefix.saturating_sub(1), true));
            self.body.source = map.offset(origin.source, offsets.source_byte(prefix, false));
        }
    }

    pub(super) fn retain_changes(&self, changes: &mut Vec<Change>, title: bool) {
        let only = |range: &Range| self.title_only.as_ref().is_some_and(|ranges| ranges.contains(range));
        changes.retain(|change| {
            let extracted = !matches!(change.feature, Feature::Media | Feature::AngleBrackets)
                && change.truncated.is_none()
                && change.range.is_some_and(|range| range.end <= self.title_end || only(&range));
            extracted == title
        });
    }
}

fn after_line(text: &str, index: usize) -> usize {
    text.match_indices('\n').nth(index).map_or(text.len(), |(at, _)| at + 1)
}
