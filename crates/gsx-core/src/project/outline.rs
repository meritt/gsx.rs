use std::cell::RefCell;
use std::ops::Range as Span;

use crate::document::{Document, Kind, Node, Range};

use super::layout::ELLIPSIS;
use super::links::unicode::letter_or_number;
use super::table::{Form, Truncation};
use super::{Change, Class, Feature};
use crate::measure::{self, simple_width};

const LONGEST_WORD: usize = 32;
const CHUNK: usize = 512;
const HIDDEN: u32 = u32::MAX;
const RETAINED_LETTER: u8 = 1;
const ADDRESS: u8 = 2;
const RISKY: u8 = 4;
const DATETIME_BOUNDARIES: &str = "  ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Content {
    Text,
    UnwrappedCode,
    Code,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Destination {
    None,
    Visible,
    Appended,
}

#[derive(Clone, Copy, Debug)]
struct Leaf<'a> {
    node: Option<&'a Node>,
    text: &'a str,
    content: Content,
    atomic: bool,
    nested: bool,
    destination_after: Destination,
    has_previous: bool,
    start: u32,
}

impl Leaf<'_> {
    fn tokens(&self) -> bool {
        self.content != Content::Code && !self.atomic
    }

    fn code(&self) -> bool {
        self.content != Content::Text
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Segment {
    leaf: u32,
    offset: u32,
}

#[derive(Clone, Copy, Debug)]
struct Unit {
    segment: Segment,
    effective: u32,
    visible: u32,
    flags: u8,
}

#[derive(Debug)]
struct Cursor {
    first: usize,
    last: usize,
    leaf: usize,
    start: usize,
    next: usize,
    segmenter: measure::Segmenter,
}

#[derive(Debug, Default)]
struct Built {
    flows: usize,
    from: (usize, usize),
    cursor: Option<Cursor>,
    units: Vec<Unit>,
    checked: usize,
    visible: String,
    settled: usize,
    scanned: usize,
    starts: Vec<usize>,
    value: String,
}

#[derive(Clone, Copy, Debug)]
struct Boundary<'a> {
    position: usize,
    node: &'a Node,
    site: Site,
}

enum Position<'a> {
    Boundary(Boundary<'a>),
    Segment(Segment),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Site {
    Before(u32),
    Prefix,
    Leaf(u32),
}

#[derive(Debug)]
pub struct Outline<'a> {
    document: Option<&'a Document>,
    leaves: Vec<Leaf<'a>>,
    flows: Vec<(usize, usize)>,
    source: Range,
    exact: bool,
    prefix: &'a str,
    stops: Vec<Boundary<'a>>,
    nodes: &'a [Node],
    built: RefCell<Built>,
}

#[derive(Clone, Debug)]
pub struct Cut<'a> {
    pub node: Option<&'a Node>,
    site: Site,
    pub kept: usize,
    pub replacement: String,
    pub after_atomic: bool,
}

impl Cut<'_> {
    pub(super) fn before(&self) -> bool {
        matches!(self.site, Site::Before(_))
    }

    pub(super) fn key(&self) -> (Site, usize) {
        (self.site, self.kept + usize::from(self.after_atomic))
    }
}

fn continuous(kind: &Kind) -> bool {
    matches!(
        kind,
        Kind::Paragraph
            | Kind::Heading { .. }
            | Kind::TableCell
            | Kind::Emphasis
            | Kind::Strong
            | Kind::Delete
            | Kind::Underline
            | Kind::Highlight
            | Kind::Spoiler
            | Kind::Link { .. }
            | Kind::Datetime { .. }
    )
}

struct Builder<'a, 'b> {
    leaves: Vec<Leaf<'a>>,
    flows: Vec<(usize, usize)>,
    open: usize,
    nested: usize,
    math: bool,
    inline_code: Content,
    code_block: Content,
    destinations: Option<std::slice::Iter<'b, Change>>,
    omits_datetime_label: bool,
    body: super::BodyStart,
    prefix: &'a str,
    pending: bool,
    stops: Vec<Boundary<'a>>,
}

impl<'a> Builder<'a, '_> {
    fn flush(&mut self) {
        if self.leaves.len() > self.open {
            self.flows.push((self.open, self.leaves.len()));
            self.open = self.leaves.len();
        }
    }

    fn boundary(&mut self, node: &'a Node, site: Site) {
        self.flush();
        self.stops.push(Boundary { position: self.leaves.len(), node, site });
        self.pending = false;
    }

    fn leaf(&mut self, node: &'a Node, mut text: &'a str, content: Content, atomic: bool) {
        let mut start = node.range.start;
        if let Some((crossing, offset)) = self.body.leaf
            && crossing == node.range
        {
            if offset == text.len() {
                return;
            }
            (self.prefix, text) = text.split_at(offset);
            self.boundary(node, Site::Prefix);
            start = self.body.source;
        }
        self.leaves.push(Leaf {
            node: Some(node),
            text,
            content,
            atomic,
            nested: self.nested > 0,
            destination_after: Destination::None,
            has_previous: self.leaves.len() > self.open,
            start,
        });
    }

    fn visit(&mut self, node: &'a Node) {
        if node.range.end <= self.body.source || node.media_ids().is_some() {
            return;
        }
        if self.pending && node.range.start >= self.body.leaf.map_or(self.body.source, |(range, _)| range.end) {
            self.boundary(node, Site::Before(node.range.start));
        }
        match &node.kind {
            Kind::Text { value } => self.leaf(node, value, Content::Text, false),
            Kind::Math { value } => self.leaf(node, value, Content::Text, self.math),
            Kind::Code { lang, value, .. } => {
                self.leaf(node, value, self.code_block, self.math && lang.as_deref() == Some("math"));
            }
            Kind::InlineCode { value } => self.leaf(node, value, self.inline_code, false),
            Kind::Datetime { .. } if self.omits_datetime_label => {
                self.leaf(node, DATETIME_BOUNDARIES, Content::Text, false);
            }
            Kind::Paragraph | Kind::Heading { .. } | Kind::TableCell => {
                node.children.iter().for_each(|child| self.visit(child));
            }
            kind if continuous(kind) => {
                self.nested += 1;
                node.children.iter().for_each(|child| self.visit(child));
                self.nested -= 1;
                if matches!(kind, Kind::Link { .. }) {
                    if let Some(last) = self.leaves.last_mut() {
                        last.destination_after = match &mut self.destinations {
                            None => Destination::Visible,
                            Some(changes) => match changes
                                .find(|c| c.feature == Feature::Link && c.range == Some(node.range))
                                .map(|c| c.class)
                            {
                                Some(Class::TextualFallback) => Destination::Appended,
                                Some(Class::Approximated) => Destination::Visible,
                                _ => last.destination_after,
                            },
                        };
                    }
                    if node.range.start < self.body.source && !node.children.is_empty() {
                        self.pending = true;
                    }
                }
            }
            _ => {
                self.flush();
                for child in &node.children {
                    self.visit(child);
                    self.flush();
                }
            }
        }
    }
}

impl<'a> Outline<'a> {
    pub fn of_nodes(document: &'a Document, nodes: &'a [Node], form: Form, end: u32) -> Self {
        Self::of_body(document, nodes, form, false, super::BodyStart::default(), &[], end)
    }

    pub(super) fn of_body(
        document: &'a Document,
        nodes: &'a [Node],
        form: Form,
        entities_allowed: bool,
        body: super::BodyStart,
        changes: &[Change],
        end: u32,
    ) -> Self {
        let code = |feature| match form {
            Form::Plain { .. } => Content::UnwrappedCode,
            Form::Entities(_) if form.native_style(entities_allowed, feature).is_none() => Content::UnwrappedCode,
            _ => Content::Code,
        };
        let mut builder = Builder {
            body,
            prefix: "",
            pending: body.rendered > 0,
            stops: vec![],
            leaves: vec![],
            flows: vec![],
            open: 0,
            nested: 0,
            math: form.math().is_some(),
            inline_code: code(Feature::InlineCode),
            code_block: code(Feature::CodeBlock),
            destinations: match form {
                Form::Markdown(_) | Form::Blocks(_) => None,
                Form::Plain { .. } | Form::Entities(_) => Some(changes.iter()),
                Form::Html(_) => Some([].iter()),
            },
            omits_datetime_label: form.markdown().is_some_and(|form| !form.labels_datetime()),
        };
        for node in nodes {
            builder.flush();
            builder.visit(node);
        }
        builder.flush();
        let source = Range { start: body.source, end };
        let mut outline = Self::new(builder.leaves, builder.flows, source, builder.prefix);
        outline.document = Some(document);
        outline.nodes = nodes;
        for (index, stop) in builder.stops.iter_mut().enumerate() {
            if stop.position > 0 {
                let built = outline.built(|_| false);
                stop.position = built.units.partition_point(|unit| (unit.segment.leaf as usize) < stop.position);
            }
            stop.position += index;
        }
        outline.stops = builder.stops;
        outline
    }

    pub fn of_heading(document: &'a Document, heading: &'a Node, form: Form, changes: &[Change]) -> Self {
        Self::of_body(
            document,
            std::slice::from_ref(heading),
            form,
            false,
            super::BodyStart::default(),
            changes,
            heading.range.end,
        )
    }

    pub fn of_text(text: &'a str, source: Option<Range>) -> Self {
        Self::text(text, source.unwrap_or(Range { start: 0, end: 0 }), false)
    }

    pub fn of_rendered(text: &'a str) -> Self {
        Self::text(text, Range { start: 0, end: text.encode_utf16().count() as u32 }, true)
    }

    fn text(text: &'a str, source: Range, exact: bool) -> Self {
        let leaf = Leaf {
            node: None,
            text,
            content: Content::Text,
            atomic: false,
            nested: false,
            destination_after: Destination::None,
            has_previous: false,
            start: source.start,
        };
        let mut outline = Self::new(vec![leaf], vec![(0, usize::from(!text.is_empty()))], source, "");
        outline.exact = exact;
        outline
    }

    fn new(leaves: Vec<Leaf<'a>>, flows: Vec<(usize, usize)>, source: Range, prefix: &'a str) -> Self {
        Outline {
            document: None,
            leaves,
            flows,
            source,
            exact: false,
            prefix,
            stops: vec![],
            nodes: &[],
            built: RefCell::default(),
        }
    }

    fn source(&self, index: u32) -> (u32, bool) {
        let leaf = &self.leaves[index as usize];
        let exact = match (self.document, leaf.node) {
            (Some(document), Some(node)) => {
                leaf.text.is_empty() || document.source(Range { start: leaf.start, end: node.range.end }) == leaf.text
            }
            _ => self.exact,
        };
        (leaf.start, exact)
    }

    fn open(&self, built: &mut Built) -> bool {
        let Some(&(first, last)) = self.flows.get(built.flows) else {
            return false;
        };
        built.flows += 1;
        let Built { from, cursor, starts, value, .. } = built;
        starts.clear();
        value.clear();
        for leaf in &self.leaves[first..last] {
            starts.push(value.len());
            value.push_str(leaf.text);
        }
        starts.push(value.len());
        let (leaf, offset) = std::mem::take(from);
        let start = starts[leaf] + offset;
        *cursor = Some(Cursor { first, last, leaf, start, next: start, segmenter: measure::Segmenter::default() });
        true
    }

    fn extend(&self, built: &mut Built) -> bool {
        if built.cursor.is_none() && !self.open(built) {
            return false;
        }
        let Built { cursor: Some(cursor), units, visible, starts, value, .. } = built else {
            unreachable!("an open flow has a cursor")
        };
        let flow = &self.leaves[cursor.first..cursor.last];
        let (head, fresh, first_leaf) = (cursor.start, units.len(), cursor.leaf);
        let room = (value.len() - head).min(CHUNK) + 1;
        if units.capacity() - fresh < room {
            units.reserve_exact(room.max(fresh / 4));
        }
        let bytes = value.as_bytes();
        let mut leaf = first_leaf;
        let mut run = None;
        let mut emit = |start: usize, end: usize, simple: bool| {
            while leaf + 1 < flow.len() && start >= starts[leaf + 1] {
                leaf += 1;
            }
            let (mut tokens, mut code) = (flow[leaf].tokens(), flow[leaf].code());
            for (next, &from) in flow[leaf + 1..].iter().zip(&starts[leaf + 1..]) {
                if end <= from {
                    break;
                }
                tokens &= next.tokens();
                code |= next.code();
            }
            if !tokens && let Some(from) = run.take() {
                visible.push_str(&value[from..start]);
            }
            let shown = if tokens { visible.len() + start - *run.get_or_insert(start) } else { 0 };
            let mut unit = |at: usize, letter: bool| {
                units.push(Unit {
                    segment: Segment { leaf: (cursor.first + leaf) as u32, offset: (at - starts[leaf]) as u32 },
                    effective: units.len() as u32,
                    visible: if tokens { (shown + at - start) as u32 } else { HIDDEN },
                    flags: if tokens && !code && letter { RETAINED_LETTER } else { 0 },
                });
            };
            if simple {
                for (at, &byte) in bytes[start..end].iter().enumerate().filter(|&(_, byte)| byte & 0xC0 != 0x80) {
                    unit(start + at, byte >= 0x80 || byte.is_ascii_alphanumeric());
                }
            } else {
                unit(start, value[start..end].chars().any(|char| letter_or_number(u32::from(char))));
            }
        };
        let mut done = true;
        let mut at = cursor.next;
        let mut scanning = first_leaf;
        let mut simple = at > cursor.start && simple_width(bytes[at - 1]) == 1;
        while let Some(&byte) = bytes.get(at) {
            let (boundary, mut width) = match simple_width(byte) {
                width if simple && width > 0 => (true, width),
                width => {
                    let char = value[at..].chars().next().unwrap_or_default();
                    simple = width > 0;
                    (cursor.segmenter.starts(char), char.len_utf8())
                }
            };
            if boundary && at > cursor.start {
                while at > starts[scanning + 1] {
                    scanning += 1;
                }
                if !flow[scanning].atomic || at == starts[scanning + 1] {
                    emit(cursor.start, at, false);
                    cursor.start = at;
                    if at - head >= CHUNK && value[..at].ends_with(char::is_whitespace) {
                        cursor.next = at + width;
                        done = false;
                        break;
                    }
                    let limit = starts[scanning + 1].min(head + CHUNK);
                    while simple && at + width < limit && simple_width(bytes[at + width]) > 0 {
                        at += width;
                        width = simple_width(bytes[at]);
                    }
                    if at > cursor.start {
                        emit(cursor.start, at, true);
                        cursor.start = at;
                    }
                }
            }
            at += width;
        }
        if done && cursor.start < value.len() {
            emit(cursor.start, value.len(), false);
        }
        if done && flow.last().is_some_and(|leaf| leaf.atomic) {
            emit(value.len(), value.len(), false);
        }
        let tail = if done { value.len() } else { cursor.start };
        if let Some(from) = run {
            visible.push_str(&value[from..tail]);
        }
        cursor.leaf = leaf;
        let first = cursor.first;
        let position = |unit: &Unit| starts[unit.segment.leaf as usize - first] + unit.segment.offset as usize;
        let mut run = first_leaf;
        while run < flow.len() && starts[run] < tail {
            if !flow[run].tokens() {
                run += 1;
                continue;
            }
            let mut stop = run + 1;
            while stop < flow.len()
                && flow[stop - 1].destination_after != Destination::Appended
                && flow[stop].tokens()
                && starts[stop] < tail
            {
                stop += 1;
            }
            let offset = starts[run].max(head);
            let text = &value[offset..starts[stop].min(tail).max(offset)];
            for span in entities(text) {
                let added = &mut units[fresh..];
                let beginning = added.partition_point(|unit| position(unit) <= offset + span.start) - 1;
                let end = offset + span.end;
                let ending = added.partition_point(|unit| position(unit) < end);
                let effective = added[beginning].effective;
                added[beginning..ending].iter_mut().for_each(|unit| unit.effective = effective);
                if span.end < text.len() && address_tail(&text[span]) {
                    let complete = ending - usize::from(added.get(ending).map(position) != Some(end));
                    added[beginning..complete].iter_mut().for_each(|unit| unit.flags |= ADDRESS);
                }
            }
            run = stop;
        }
        if done {
            built.cursor = None;
        }
        self.settle(built);
        true
    }

    fn settle(&self, built: &mut Built) {
        let from = built.settled;
        let settled = if built.flows == self.flows.len() && built.cursor.is_none() {
            built.visible.len()
        } else {
            let scanned = built.scanned;
            built.visible[scanned..]
                .char_indices()
                .rev()
                .find(|(_, char)| char.is_whitespace())
                .map_or(from, |(at, char)| scanned + at + char.len_utf8())
        };
        built.scanned = built.visible.len();
        let text = &built.visible[..settled];
        let (mut next, mut token_end, mut risky) = (from, from, false);
        while let Some(unit) = built.units.get_mut(built.checked) {
            if unit.visible != HIDDEN {
                let start = unit.visible as usize;
                if start >= settled {
                    break;
                }
                while start >= next {
                    (token_end, next, risky) = (settled, settled, false);
                    for (at, char) in text[start..].char_indices() {
                        if char.is_whitespace() {
                            token_end = start + at;
                            next = token_end + char.len_utf8();
                            break;
                        }
                        risky |= matches!(char, '.' | '@' | '#' | ':' | '/');
                    }
                }
                if risky && start < token_end {
                    unit.flags |= RISKY;
                }
            }
            built.checked += 1;
        }
        built.settled = settled;
    }

    fn built(&self, enough: impl Fn(&Built) -> bool) -> std::cell::RefMut<'_, Built> {
        let mut built = self.built.borrow_mut();
        while !enough(&built) && self.extend(&mut built) {}
        built
    }

    pub fn index_tail(&mut self) -> Option<(std::ops::Range<usize>, usize)> {
        if self.stops.len() > 1 {
            return None;
        }
        let flow = self.flows.len().checked_sub(1)?;
        let (first, last) = self.flows[flow];
        let index = last.checked_sub(1)?;
        if self.leaves[index].atomic {
            return None;
        }
        let text = self.leaves[index].text;
        let anchored = first != index || text.len() > CHUNK;
        let start = if anchored {
            let from = text.len().saturating_sub(CHUNK);
            let tail = &text.as_bytes()[from..];
            let mut spaces = (0..tail.len()).rev().filter(|&at| tail[at] == b' ');
            let last = spaces.next()?;
            let previous = spaces.next().filter(|&at| at > 0 && tail[at - 1].is_ascii() && tail[last - 1].is_ascii());
            from + previous.unwrap_or(last)
        } else {
            0
        };
        let built = self.built.get_mut();
        built.flows = flow;
        built.from = (index - first, start);
        let count = self.built(|_| false).units.len();
        let built = self.built.get_mut();
        let mut keep = count.saturating_sub(2)..count;
        while anchored && !keep.is_empty() && built.units[keep.start].effective == 0 {
            keep.start += 1;
        }
        let minimum = if anchored { self.prefix(index as u32).len() + start + 1 } else { 0 };
        Some((keep.start + self.stops.len()..keep.end + self.stops.len(), minimum))
    }

    pub fn restart(&mut self) {
        self.built.take();
    }

    pub fn is_empty(&self) -> bool {
        self.stops.is_empty() && self.built(|built| !built.units.is_empty()).units.is_empty()
    }

    pub fn units(&self) -> usize {
        self.stops.len() + self.built(|_| false).units.len()
    }

    fn position(&self, keep: usize) -> Position<'a> {
        let skipped = self.stops.partition_point(|stop| stop.position < keep);
        if let Some(stop) = self.stops.get(skipped)
            && stop.position == keep
        {
            return Position::Boundary(*stop);
        }
        let index = keep - skipped;
        let built = self.built(|built| built.units.len() > index);
        Position::Segment(built.units[built.units[index].effective as usize].segment)
    }

    pub fn next(&self, keep: usize) -> usize {
        let skipped = self.stops.partition_point(|stop| stop.position <= keep);
        let index = keep + 1 - skipped;
        let next = skipped + self.built.borrow().units.partition_point(|unit| (unit.effective as usize) < index);
        self.stops.get(skipped).map_or(next, |stop| next.min(stop.position))
    }

    pub fn clean(&self, keep: usize) -> bool {
        let Position::Segment(segment) = self.position(keep) else { return true };
        let leaf = self.leaves[segment.leaf as usize];
        let (before, after) = leaf.text.split_at(segment.offset as usize);
        let space = |char: Option<char>| char.is_none_or(char::is_whitespace);
        !leaf.nested && (leaf.code() || space(before.chars().next_back()) || space(after.chars().next()))
    }

    pub fn upper(&self, maximum: usize) -> Option<usize> {
        let mut built = self.built.borrow_mut();
        let (mut index, mut floor) = (0, 0);
        loop {
            while index < built.checked {
                if built.units[index].flags & (RISKY | RETAINED_LETTER) == RETAINED_LETTER {
                    floor += 1;
                    if floor > maximum {
                        return Some(index);
                    }
                }
                index += 1;
            }
            if !self.extend(&mut built) {
                return None;
            }
        }
    }

    pub fn share(&self, fraction: f64, upper: usize) -> usize {
        let mut starts = Vec::with_capacity(self.leaves.len());
        let mut total = 0;
        for leaf in &self.leaves {
            starts.push(total);
            total += leaf.text.len();
        }
        let target = (total as f64 * fraction) as usize;
        let built = self.built.borrow();
        let units = &built.units[..upper.min(built.units.len())];
        let at =
            units.partition_point(|unit| starts[unit.segment.leaf as usize] + (unit.segment.offset as usize) < target);
        at.min(upper.saturating_sub(1))
    }

    fn prefix(&self, index: u32) -> &str {
        if index == 0 { self.prefix } else { "" }
    }

    pub(super) fn dropped(&self, cut: &Cut, rendered: &super::Rendered, form: Form) -> (Range, bool) {
        let (start, mut exact) = match cut.site {
            Site::Before(start) => (start, true),
            Site::Prefix => self.source(0),
            Site::Leaf(index) => {
                let (mut start, mut exact) = self.source(index);
                if cut.after_atomic
                    && let Some(node) = cut.node
                {
                    start = node.range.end;
                    exact = true;
                } else if exact {
                    start += cut.replacement[self.prefix(index).len()..cut.kept].encode_utf16().count() as u32;
                }
                (start, exact)
            }
        };
        let mut range = Range { start, end: self.source.end };
        let mut nodes = self.nodes;
        while let Some(node) = nodes.iter().find(|node| node.range.start < start && start < node.range.end) {
            nodes = &node.children;
            if matches!(node.kind, Kind::Link { .. })
                && (exact || node.range.start < self.source.start)
                && let Some(last) = nodes.last()
                && rendered.retains_link(form, node.range)
            {
                if start == last.range.end {
                    range.start = node.range.end;
                } else if node.range.end == range.end && last.range.end + 1 < range.end {
                    range.end = last.range.end;
                } else {
                    exact = false;
                }
            }
        }
        (range, exact)
    }

    pub fn cut(&self, keep: usize, truncation: Truncation) -> Cut<'a> {
        let mut segment = match self.position(keep) {
            Position::Segment(segment) => segment,
            Position::Boundary(stop) => {
                let prefix = if stop.site == Site::Prefix { self.prefix } else { "" };
                return Cut {
                    node: Some(stop.node),
                    site: stop.site,
                    kept: prefix.len(),
                    replacement: prefix.to_owned(),
                    after_atomic: false,
                };
            }
        };
        let leaf = self.leaves[segment.leaf as usize];
        let offset = segment.offset as usize;
        if offset > 0
            && let Some(node) = leaf.node
            && (leaf.atomic || matches!(node.kind, Kind::Datetime { .. }))
        {
            let replacement = match truncation {
                Truncation::Hard => String::new(),
                Truncation::Ellipsis => ELLIPSIS.to_owned(),
            };
            return Cut { node: leaf.node, site: Site::Leaf(segment.leaf), kept: 0, replacement, after_atomic: true };
        }
        if matches!(truncation, Truncation::Ellipsis) && !leaf.code() {
            segment.offset = word_end(leaf.text, offset) as u32;
        }
        self.replacement(self.trim(segment, truncation), truncation)
    }

    fn trim(&self, mut segment: Segment, truncation: Truncation) -> Segment {
        let leaf = self.leaves[segment.leaf as usize];
        let text = &leaf.text[..segment.offset as usize];
        segment.offset = match truncation {
            Truncation::Ellipsis if !leaf.code() => trimmed_end(text),
            _ => text.trim_end().len(),
        } as u32;
        segment
    }

    pub(super) fn repair(&self, cut: &mut Cut<'a>, truncation: Truncation, protect: bool) -> bool {
        let Site::Leaf(leaf) = cut.site else { return false };
        if cut.after_atomic {
            return false;
        }
        let original = Segment { leaf, offset: (cut.kept - self.prefix(leaf).len()) as u32 };
        let mut end = original;
        let built = self.built.borrow();
        let mut at = built.units.partition_point(|unit| unit.segment < end);
        while at > 0 && built.units.get(at).map(|unit| unit.segment) != Some(end) {
            at -= 1;
            let previous = built.units[at].segment;
            if previous >= end {
                continue;
            }
            if protect {
                if let Some(last) =
                    (previous.leaf..end.leaf).rfind(|&i| self.leaves[i as usize].destination_after != Destination::None)
                {
                    end = Segment { leaf: last + 1, offset: 0 };
                    break;
                }
                at = built.units[at].effective as usize;
            }
            end = self.trim(built.units[at].segment, truncation);
        }
        if end == original {
            return false;
        }
        drop(built);
        *cut = self.replacement(end, truncation);
        true
    }

    fn ends_address(&self, segment: Segment, prose: &str) -> bool {
        let leaf = self.leaves[segment.leaf as usize];
        if leaf.tokens() {
            let built = self.built.borrow();
            let end = built.units.partition_point(|unit| unit.segment < segment);
            if built.units.get(end).is_some_and(|unit| unit.segment == segment) {
                return end > 0 && built.units[end - 1].flags & ADDRESS != 0;
            }
        }
        if leaf.code() {
            return false;
        }
        if prose.is_empty() && leaf.has_previous {
            let previous = self.leaves[segment.leaf as usize - 1];
            return previous.tokens()
                && previous.destination_after != Destination::Appended
                && address_tail(previous.text);
        }
        address_tail(prose)
    }

    fn replacement(&self, segment: Segment, truncation: Truncation) -> Cut<'a> {
        let leaf = self.leaves[segment.leaf as usize];
        let prose = &leaf.text[..segment.offset as usize];
        let prefix = self.prefix(segment.leaf);
        let mut replacement = String::with_capacity(prefix.len() + prose.len() + 4);
        replacement.push_str(prefix);
        replacement.push_str(prose);
        let kept = replacement.len();
        if matches!(truncation, Truncation::Ellipsis) {
            if self.ends_address(segment, prose) {
                replacement.push(' ');
            }
            replacement.push_str(ELLIPSIS);
        }
        Cut { node: leaf.node, site: Site::Leaf(segment.leaf), kept, replacement, after_atomic: false }
    }
}

fn address_tail(prose: &str) -> bool {
    let token = prose.rsplit(char::is_whitespace).next().unwrap_or("");
    token.find("://").is_some_and(|at| at > 0) || token.starts_with("www.")
}

fn closing_punctuation(char: char) -> bool {
    matches!(char, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '»' | '”' | '’' | '"' | '\'')
}

fn word_end(value: &str, offset: usize) -> usize {
    let mut end = offset;
    let next = value[end..].chars().next();
    let previous = value[..end].chars().next_back();
    let inside = previous.is_some_and(|char| !char.is_whitespace()) && next.is_some_and(|char| !char.is_whitespace());
    let mut distance = 0;
    if inside
        && !next.is_some_and(closing_punctuation)
        && let Some((at, _)) = value[..end]
            .char_indices()
            .rev()
            .take_while(|(_, char)| {
                distance += char.len_utf16();
                distance <= LONGEST_WORD
            })
            .find(|(_, char)| char.is_whitespace())
    {
        end = at;
    }
    end
}

fn trimmed_end(prose: &str) -> usize {
    prose.trim_end().trim_end_matches(['.', ',', ';', ':']).len()
}

fn word(char: char) -> bool {
    char.is_alphanumeric()
}

fn token_ends(value: &str) -> impl FnMut(usize) -> usize + '_ {
    let mut end = 0;
    move |at: usize| {
        if at >= end {
            end = value[at..].find(char::is_whitespace).map_or(value.len(), |found| at + found);
        }
        end
    }
}

fn entities(value: &str) -> Vec<Span<usize>> {
    let mut ranges = vec![];
    let mut token_end = token_ends(value);
    for (marker, _) in value.match_indices("://") {
        let mut start = marker;
        for (at, byte) in value[..marker].bytes().enumerate().rev() {
            if byte.is_ascii_alphabetic() {
                start = at;
            } else if !byte.is_ascii_digit() && !b"+.-".contains(&byte) {
                break;
            }
        }
        let end = token_end(marker);
        if start < marker && end > marker + 3 {
            ranges.push(start..end);
        }
    }
    let mut token_end = token_ends(value);
    for (start, _) in value.match_indices("www.") {
        let end = token_end(start);
        if end > start + 4 {
            ranges.push(start..end);
        }
    }
    for (at, sigil) in value.match_indices(['@', '#']) {
        let rest = &value[at + 1..];
        if sigil == "@" {
            let start = at
                - value[..at]
                    .chars()
                    .rev()
                    .take_while(|&char| word(char) || matches!(char, '.' | '_' | '%' | '+' | '-'))
                    .map(char::len_utf8)
                    .sum::<usize>();
            let end = at
                + 1
                + rest
                    .chars()
                    .take_while(|&char| word(char) || matches!(char, '.' | '-'))
                    .map(char::len_utf8)
                    .sum::<usize>();
            if start < at && end > at + 1 {
                ranges.push(start..end);
            }
        }
        let name = |char: char| word(char) || char == '_' || (sigil == "@" && matches!(char, '.' | '-'));
        let end = at + 1 + rest.chars().take_while(|&char| name(char)).map(char::len_utf8).sum::<usize>();
        if end > at + 1 {
            ranges.push(at..end);
        }
    }
    super::merge_spans(ranges, false)
}
