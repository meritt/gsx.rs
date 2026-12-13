mod change;
mod entities;
pub(crate) mod facts;
mod fit;
mod layout;
pub mod links;
mod markup;
mod media;
pub mod nfc;
mod outline;
mod table;
mod thread;

use std::borrow::Cow;
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range as Span;

use crate::document::{DecodedOffsets, Document, Kind, Node, OriginKind, Provenance, Range, SourceMap, TimeFormat};
use crate::measure::{self, Fact};

pub use crate::measure::{MediaKind, Placement, Unit};
pub use change::{Change, Class, Feature, FieldName, Slot, Truncated};
pub use entities::Entity;
pub use facts::{FACT_MAX_ITEMS, FACT_MAX_UNITS, Facts, Format, MediaFact, Overflow};
pub use fit::WINDOW;
pub(crate) use layout::blank;
pub use layout::{CELL, ELLIPSIS, QUOTE, RULE, Writer, marker, single_line};
pub use links::href;
pub use media::{Attachment, Block, Item, placed, references};
pub use table::{
    BlocksForm, Ceiling, Condition, Detection, EntityForm, Escape, FieldSpec, Form, Group, HtmlBlocks, HtmlForm,
    LineStart, MarkdownForm, MathTags, Media, MediaShape, Normalization, Offsets, Renderer, Rule, Search, Source,
    SpoilerMode, Spoilers, Structure, Style, Target, TimeFormats, Truncation, Unplaced, When, date_refusal,
    time_format,
};

use layout::{Origin, Styled};
use media::Anchor;
use outline::{Cut, Outline};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub name: FieldName,
    pub text: String,
    pub links: Vec<Range>,
    pub entities: Vec<Entity>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Measurement {
    pub field: FieldName,
    pub unit: Unit,
    pub value: usize,
    pub maximum: Option<usize>,
    pub block: Option<usize>,
    pub item: Option<usize>,
}

impl Measurement {
    fn exceeds(&self) -> bool {
        self.maximum.is_some_and(|maximum| self.value > maximum)
    }

    fn links_exceeded(measurements: &[Measurement]) -> bool {
        measurements.iter().any(|measured| measured.unit == Unit::Links && measured.exceeds())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Projection {
    pub fields: Vec<Field>,
    pub measurements: Vec<Measurement>,
    pub changes: Vec<Change>,
    pub media: Vec<String>,
    pub blocks: Vec<Block>,
    pub items: Vec<Attachment>,
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub fields: Vec<Field>,
    pub measurements: Vec<Measurement>,
    pub media: Vec<String>,
    pub items: Vec<Attachment>,
    pub range: Range,
    pub boundary: Option<Boundary>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    Paragraph,
    Sentence,
    Word,
    Grapheme,
}

impl Boundary {
    pub const fn name(self) -> &'static str {
        match self {
            Boundary::Paragraph => "paragraph",
            Boundary::Sentence => "sentence",
            Boundary::Word => "word",
            Boundary::Grapheme => "grapheme",
        }
    }
}

impl Projection {
    pub fn field(&self, name: FieldName) -> Option<&Field> {
        self.fields.iter().find(|field| field.name == name)
    }

    pub fn is_blocked(&self) -> bool {
        self.changes.iter().any(|change| change.class == Class::Blocked)
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    pub search: Option<Search>,
    pub maximum: Option<usize>,
}

#[derive(Debug)]
pub struct Context<'a> {
    pub target: &'static Target,
    field: FieldName,
    writer: Writer,
    changes: Vec<Change>,
    cut: Option<&'a Cut<'a>>,
    done: bool,
    link_depth: u32,
    open: Vec<Style>,
    allowed: bool,
    items: Option<&'a [MediaFact<'a>]>,
    positions: OnceCell<media::Positions<'a>>,
    anchors: Vec<Anchor>,
    alts: Vec<(usize, Option<String>)>,
    urls: Vec<String>,
    url_cap: Option<usize>,
    uncapped: bool,
    thread: bool,
    origins: bool,
}

impl<'a> Context<'a> {
    pub fn items(&self) -> &[MediaFact<'_>] {
        self.items.unwrap_or_default()
    }

    pub fn position(&self, id: &str) -> Option<usize> {
        self.positions.get_or_init(|| media::Positions::new(self.items.unwrap_or_default())).get(id)
    }

    pub fn admit(&mut self, href: &str) -> bool {
        let Some(cap) = self.url_cap else { return true };
        if self.urls.iter().any(|url| url == href) {
            return true;
        }
        if self.urls.len() < cap {
            self.urls.push(href.to_owned());
            return true;
        }
        self.uncapped = self.thread;
        self.thread
    }

    pub fn published_alt(&mut self, item: usize, alt: Option<String>) {
        self.alts.push((item, alt));
    }

    pub fn gap(&mut self, after: Option<u32>, node: &Node, gap: u32) -> u32 {
        if gap <= 2 {
            return gap;
        }
        if !self.target.conditions(Feature::Text, When::BlankLines) {
            return gap;
        }
        if let Some(start) = after {
            let range = Range { start, end: node.range.start.max(start) };
            self.report_when(Feature::Text, Some(range), Some(When::BlankLines));
        }
        2
    }

    pub fn break_before(&mut self, after: Option<u32>, node: &Node) {
        let gap = self.gap(after, node, node.gap_before.unwrap_or(1));
        self.writer.newlines(gap);
    }

    pub fn anchor(&mut self, node: Option<&Node>) {
        self.anchors.push(Anchor { at: self.writer.mark(), node: node.map(|node| node.range), cut: self.done });
    }

    pub fn declared(&self, feature: Feature) -> bool {
        self.target.form.entities().is_some_and(|form| form.style(feature).is_some())
    }

    fn open_form(&self) -> Option<&'static EntityForm> {
        self.target.form.entities().filter(|form| self.allowed || !form.gated)
    }

    pub fn native(&self, feature: Feature) -> Option<Style> {
        self.open_form().and_then(|form| form.style(feature))
    }

    pub fn time_format(&self, format: Option<TimeFormat>) -> Option<&'static str> {
        self.open_form().and_then(|form| table::time_format(form.time_formats, format))
    }

    pub fn heading(&self) -> Option<Style> {
        self.open_form().and_then(|form| form.heading)
    }

    pub fn styled(
        &mut self,
        style: Style,
        value: Option<String>,
        feature: Feature,
        node: &Node,
        draw: impl FnOnce(&mut Self),
    ) {
        self.formatted(style, value, None, feature, node, draw);
    }

    pub fn formatted(
        &mut self,
        style: Style,
        value: Option<String>,
        format: Option<&'static str>,
        feature: Feature,
        node: &Node,
        draw: impl FnOnce(&mut Self),
    ) {
        let mark = self.writer.mark();
        let origins = self.origins;
        self.origins |= style == Style::Spoiler && fragment_spoilers(self.target);
        self.within(style, draw);
        self.origins = origins;
        if !self.open.contains(&style) {
            self.writer.style(style, value, format, mark, Some((feature, node.range)));
        }
    }

    pub fn within(&mut self, style: Style, draw: impl FnOnce(&mut Self)) {
        self.open.push(style);
        draw(self);
        self.open.pop();
    }

    pub fn inside(&self, style: Style) -> bool {
        self.open.contains(&style)
    }

    pub fn nested(&self) -> bool {
        !self.open.is_empty() || self.link_depth > 0
    }

    pub fn linked(&self) -> bool {
        self.link_depth > 0
    }

    pub fn within_link(&mut self, draw: impl FnOnce(&mut Self)) {
        self.link_depth += 1;
        draw(self);
        self.link_depth -= 1;
    }

    pub fn report(&mut self, feature: Feature, range: Range) {
        self.report_when(feature, Some(range), None);
    }

    pub fn report_media(&mut self, node: &Node) {
        self.anchor(Some(node));
        let ids = node.media_ids().unwrap_or_default();
        let listed = |id: &String| self.items.is_none() || self.position(id).is_some();
        let (some_listed, some_missing) = (ids.iter().any(listed), !ids.iter().all(listed));
        if some_missing {
            self.report_when(Feature::Media, Some(node.range), Some(When::Missing));
        }
        if some_listed {
            self.report(Feature::Media, node.range);
        }
    }

    pub fn report_when(&mut self, feature: Feature, range: Option<Range>, when: Option<When>) {
        self.changes.push(self.target.change(feature, when, self.field, range));
    }

    pub fn record(&mut self, change: Change) {
        self.changes.push(change);
    }

    pub fn class(&self, feature: Feature) -> Class {
        self.target.class(feature)
    }

    pub fn writer(&mut self) -> &mut Writer {
        &mut self.writer
    }

    pub(crate) fn bare_link(&mut self, href: &str, range: Range) {
        self.writer.source(range);
        let start = self.writer.mark();
        self.writer.link(href);
        if self.origins && fragment_spoilers(self.target) {
            self.writer.origin(start, range, OriginKind::LinkDestination, false);
        }
    }

    pub(crate) fn link_suffix_origin(&mut self, start: usize, range: Range) {
        if self.origins && self.inside(Style::Spoiler) {
            self.writer.origin(start, range, OriginKind::LinkDestination, false);
        }
    }

    pub fn group(&mut self, mark: usize) {
        if self.thread {
            self.writer.group(mark);
        }
    }

    pub(crate) fn thematic_break(&mut self, range: Range) {
        self.writer.source(range);
        let mark = self.writer.mark();
        self.writer.push(RULE);
        if self.thread {
            self.writer.origin(mark, range, OriginKind::Atomic, false);
        }
    }

    pub fn done(&self) -> bool {
        self.done
    }

    pub fn leaf(&mut self, node: &Node, value: &str) {
        self.writer.source(node.range);
        let authored =
            self.link_depth == 0 && node.provenance == Provenance::Authored && matches!(node.kind, Kind::Text { .. });
        let start = self.writer.mark();
        if let Some(cut) = self.cut_at(node) {
            self.writer.push(&cut.replacement[..cut.kept]);
            let kept = self.writer.mark();
            if self.origins && self.inside(Style::Spoiler) {
                self.writer.origin(start, node.range, OriginKind::of(node), true);
            }
            self.push_suffix(&cut.replacement[cut.kept..]);
            if authored {
                self.writer.eligible(start..kept);
            }
            self.done = true;
        } else {
            self.writer.push(value);
            if authored {
                let end = self.writer.mark();
                self.writer.eligible(start..end);
            }
            if self.origins {
                self.writer.origin(start, node.range, OriginKind::of(node), false);
            }
        }
    }

    pub fn leaf_with(&mut self, node: &Node, value: &str, map: impl Fn(&str, Piece) -> String) {
        self.writer.source(node.range);
        let start = self.writer.mark();
        if let Some(cut) = self.cut_at(node) {
            let (kept, suffix) = cut.replacement.split_at(cut.kept);
            self.writer.push(&map(kept, Piece::Kept));
            if self.origins && self.inside(Style::Spoiler) {
                self.writer.origin(start, node.range, OriginKind::of(node), true);
            }
            self.push_suffix(&map(suffix, Piece::Suffix));
            self.done = true;
        } else {
            self.writer.push(&map(value, Piece::Whole));
            if self.origins {
                self.writer.origin(start, node.range, OriginKind::of(node), false);
            }
        }
    }

    pub(crate) fn cut_at(&self, node: &Node) -> Option<&'a Cut<'a>> {
        self.cut.filter(|cut| cut.leaf.node.is_some_and(|leaf| std::ptr::eq(leaf, node)))
    }

    fn push_suffix(&mut self, suffix: &str) {
        let start = self.writer.mark();
        self.writer.push(suffix);
        let end = self.writer.mark();
        if end > start {
            self.writer.suffix(start..end);
        }
    }

    pub fn rendered<'s>(&'s self, node: &Node, value: &'s str) -> &'s str {
        self.cut_at(node).map_or(value, |cut| &cut.replacement)
    }

    pub fn contains_cut(&self, node: &Node) -> bool {
        self.cut.and_then(|cut| cut.leaf.node).is_some_and(|leaf| contains(node, leaf))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Piece {
    Whole,
    Kept,
    Suffix,
}

fn contains(node: &Node, leaf: &Node) -> bool {
    std::ptr::eq(node, leaf) || node.children.iter().any(|child| contains(child, leaf))
}

#[derive(Clone, Debug)]
struct Rendered {
    text: String,
    links: Vec<Span<usize>>,
    styled: Vec<Styled>,
    changes: Vec<Change>,
    anchors: Vec<Anchor>,
    alts: Vec<(usize, Option<String>)>,
    prefixes: Vec<Span<usize>>,
    origins: Vec<Origin>,
    groups: Vec<Span<usize>>,
    uncapped: bool,
}

#[derive(Clone, Copy)]
struct Fragment<'a> {
    text: &'a str,
    links: &'a [Span<usize>],
    start: usize,
}

impl<'a> Fragment<'a> {
    fn explicit(self) -> impl Iterator<Item = Span<usize>> + 'a {
        let end = self.start + self.text.len();
        self.links
            .iter()
            .filter(move |link| link.start >= self.start && link.end <= end)
            .map(move |link| link.start - self.start..link.end - self.start)
    }

    fn urls(self) -> Vec<Span<usize>> {
        let mut urls = links::x_urls(self.text, None).unwrap_or_default();
        if !self.links.is_empty() {
            let mut explicit = self.links;
            urls.retain(|url| {
                while let Some((link, rest)) = explicit.split_first() {
                    if link.end > self.start + url.start {
                        return link.start >= self.start + url.end;
                    }
                    explicit = rest;
                }
                true
            });
            let detected = !urls.is_empty();
            urls.extend(self.explicit());
            if detected {
                crate::order::sort_by_key(&mut urls, |url| url.start as u64);
            }
        }
        urls
    }
}

impl Rendered {
    fn text(text: String) -> Self {
        Rendered {
            text,
            links: vec![],
            styled: vec![],
            changes: vec![],
            anchors: vec![],
            alts: vec![],
            prefixes: vec![],
            origins: vec![],
            groups: vec![],
            uncapped: false,
        }
    }

    fn unprefixed(&self) -> String {
        let mut out = String::with_capacity(self.text.len());
        let mut cursor = 0;
        for prefix in &self.prefixes {
            out.push_str(&self.text[cursor..prefix.start]);
            cursor = prefix.end;
        }
        out.push_str(&self.text[cursor..]);
        out
    }

    fn fragment(&self, span: Span<usize>) -> Fragment<'_> {
        let from = self.links.partition_point(|link| link.end <= span.start);
        let links = &self.links[from..];
        let end = links.partition_point(|link| link.start < span.end);
        Fragment { start: span.start, text: &self.text[span], links: &links[..end] }
    }

    fn content(&self) -> Fragment<'_> {
        Fragment { start: 0, text: &self.text, links: &self.links }
    }
}

const MARKERS: [(Unit, Feature); 2] = [(Unit::Hashtags, Feature::Hashtag), (Unit::Mentions, Feature::Mention)];

type Spent = [usize; 2];

fn fragment_spoilers(target: &Target) -> bool {
    target.form.entities().is_some_and(|form| form.cap.is_some() && form.style(Feature::Spoiler).is_some())
}

fn render(
    target: &'static Target,
    facts: &Facts,
    field: FieldName,
    spent: Spent,
    cut: Option<&Cut>,
    thread: bool,
    draw: impl FnOnce(&mut Context),
) -> Rendered {
    let url_cap = target.form.entities().and_then(|form| form.links);
    let target_url = facts.target_url.filter(|_| url_cap.is_some() && target.handles(Feature::TargetUrl));
    let mut context = Context {
        target,
        field,
        writer: Writer::new(target.form.escape()),
        changes: vec![],
        cut,
        done: false,
        link_depth: 0,
        open: vec![],
        allowed: facts.entities_allowed,
        items: facts.items,
        positions: OnceCell::new(),
        anchors: vec![],
        alts: vec![],
        urls: target_url.and_then(links::accepted).into_iter().collect(),
        url_cap,
        uncapped: false,
        thread,
        origins: thread,
    };
    draw(&mut context);
    let mut written = std::mem::replace(&mut context.writer, Writer::new(Escape::None)).finish();
    let kept = written.trim_lines();
    for anchor in &mut context.anchors {
        anchor.at = anchor.at.clamp(kept.start, kept.end) - kept.start;
    }
    for &range in &written.replaced {
        context.report(Feature::AngleBrackets, range);
    }
    let styled = target.form.entities().map_or_else(Vec::new, |form| entities::finish(form, &mut written));
    let mut anchors = context.anchors;
    let mut origins = written.origins;
    let mut groups = written.groups;
    let (text, links, prefixes) = match target.normalization {
        Normalization::None => (written.text, written.links, written.prefixes),
        Normalization::Nfc => {
            let (text, links) = (&written.text, &written.links);
            nfc_offsets(text, links, &mut anchors.iter_mut().map(|anchor| &mut anchor.at));
            nfc_offsets(
                text,
                links,
                &mut origins.iter_mut().flat_map(|origin| [&mut origin.rendered.start, &mut origin.rendered.end]),
            );
            nfc_offsets(text, links, &mut groups.iter_mut().flat_map(|span| [&mut span.start, &mut span.end]));
            let (text, links) = normalized(text, links);
            (text, links, vec![])
        }
    };
    let mut rendered = Rendered {
        text,
        links,
        styled,
        changes: context.changes,
        anchors,
        alts: context.alts,
        prefixes,
        origins,
        groups,
        uncapped: context.uncapped,
    };
    cap_markers(target, &resolved(facts), field, spent, &mut rendered);
    rendered
}

fn cap_rendered(document: &Document, target: &Target, field: FieldName, rendered: &mut Rendered) {
    let Some(cap) = target.form.entities().and_then(|form| form.cap).filter(|&cap| cap < rendered.styled.len()) else {
        return;
    };
    let mut styled = std::mem::take(&mut rendered.styled);
    Locator::new(document, rendered).narrow_spoiler_ranges(&mut styled[cap..], 0);
    entities::cap(target, field, [&mut styled], &mut rendered.changes);
    rendered.styled = styled;
}

fn cap_markers(
    target: &'static Target,
    resolved: &[(Fact, u32)],
    field: FieldName,
    spent: Spent,
    rendered: &mut Rendered,
) {
    let facts = measure::Facts { resolved, ..measure::Facts::default() };
    for ((unit, feature), spent) in MARKERS.into_iter().zip(spent) {
        let cap = target.limits.iter().find(|limit| limit.field == field && limit.unit == unit);
        let Some(maximum) = cap.and_then(|limit| limit.maximum(&facts)) else {
            continue;
        };
        let markers = measure::markers(unit, &rendered.text);
        let kept = (maximum as usize).saturating_sub(spent);
        let Some(dropped) = markers.get(kept..).filter(|dropped| !dropped.is_empty()) else {
            continue;
        };
        rendered.text =
            without_sigils(&rendered.text, dropped, &mut rendered.links, &mut rendered.groups, &mut rendered.origins);
        rendered.prefixes.clear();
        let value = u32::try_from(spent + markers.len()).unwrap_or(u32::MAX);
        let truncated = Some(Truncated { unit, maximum, value, exact: true });
        rendered.changes.push(Change { truncated, ..target.change(feature, None, field, None) });
    }
}

fn without_sigils(
    text: &str,
    sigils: &[usize],
    links: &mut [Span<usize>],
    groups: &mut [Span<usize>],
    origins: &mut [Origin],
) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0;
    for &at in sigils {
        out.push_str(&text[cursor..at]);
        cursor = at + 1;
    }
    out.push_str(&text[cursor..]);
    let shift = |offset: usize| offset - sigils.partition_point(|&at| at < offset);
    for span in links.iter_mut().chain(groups.iter_mut()).chain(origins.iter_mut().map(|origin| &mut origin.rendered)) {
        *span = shift(span.start)..shift(span.end);
    }
    out
}

fn nfc_offsets(text: &str, links: &[Span<usize>], offsets: &mut dyn Iterator<Item = &mut usize>) {
    let mut edges = links.iter().flat_map(|link| [link.start, link.end]).peekable();
    let (mut from, mut to) = (0, 0);
    let mut held: Option<(usize, usize)> = None;
    for offset in offsets {
        let at = *offset;
        while let Some(edge) = edges.next_if(|&edge| edge <= at) {
            to += nfc::nfc(&text[from..edge]).len();
            from = edge;
            held = None;
        }
        let next = text[at..].chars().next();
        if let Some((last, mapped)) = held
            && next.is_some_and(|next| !nfc::opens(next))
            && !text[last..at].chars().any(nfc::opens)
        {
            *offset = mapped;
            held = Some((at, mapped));
            continue;
        }
        let piece = nfc::nfc(&text[from..at]);
        match next {
            Some(next) if at > from && !nfc::boundary(piece.chars().next_back(), next) => {
                let cluster = piece.char_indices().rev().find(|&(_, char)| nfc::starter(char));
                *offset = to + cluster.map_or(0, |(index, _)| index);
                held = Some((at, *offset));
                if let Some((start, length)) = nfc_boundary_before(text, from, at) {
                    from = start;
                    to += length;
                }
            }
            _ => {
                to += piece.len();
                from = at;
                held = None;
                *offset = to;
            }
        }
    }
}

fn nfc_boundary_before(text: &str, from: usize, at: usize) -> Option<(usize, usize)> {
    text[from..at]
        .char_indices()
        .rev()
        .take_while(|&(index, _)| index > 0)
        .filter(|&(_, char)| nfc::opens(char))
        .find_map(|(index, char)| {
            let prefix = nfc::nfc(&text[from..from + index]);
            nfc::boundary(prefix.chars().next_back(), char).then(|| (from + index, prefix.len()))
        })
}

fn normalized(text: &str, links: &[Span<usize>]) -> (String, Vec<Span<usize>>) {
    let mut out = String::with_capacity(text.len());
    let mut spans = Vec::with_capacity(links.len());
    let mut cursor = 0;
    for link in links {
        out.push_str(&nfc::nfc(&text[cursor..link.start]));
        let start = out.len();
        out.push_str(&nfc::nfc(&text[link.clone()]));
        spans.push(start..out.len());
        cursor = link.end;
    }
    out.push_str(&nfc::nfc(&text[cursor..]));
    (out, spans)
}

type Probe = (Rendered, Vec<u64>);
type Entities<'t> = (Cow<'t, str>, Vec<Span<usize>>, Vec<Span<usize>>, bool);

fn within(limits: &[Bound], values: &[u64]) -> bool {
    limits.iter().zip(values).all(|(limit, value)| limit.cap().is_none_or(|maximum| *value <= maximum as u64))
}

struct Fitted {
    rendered: Rendered,
    measurements: Vec<Measurement>,
}

enum Outcome {
    Whole(Fitted),
    Cut(Fitted, Change),
    Overflow(Fitted),
}

struct Split {
    parts: Vec<Fitted>,
    ranges: Vec<Range>,
    boundaries: Vec<Option<Boundary>>,
    media: Vec<Vec<String>>,
    media_ranges: Vec<Vec<Range>>,
}

#[derive(Clone, Copy, Debug)]
struct Bound {
    unit: Unit,
    maximum: Option<usize>,
    binding: bool,
}

impl Bound {
    fn cap(self) -> Option<usize> {
        self.maximum.filter(|_| self.binding)
    }

    fn binds(self) -> bool {
        self.cap().is_some()
    }
}

struct Request<'a, 'b> {
    target: &'static Target,
    spec: &'a FieldSpec,
    facts: &'a Facts<'b>,
    options: &'a Options,
    spent: Spent,
}

fn story(target: &Target, facts: &Facts) -> bool {
    facts.placement == Some(Placement::Story) && target.has_story()
}

fn resolved(facts: &Facts) -> Vec<(Fact, u32)> {
    [
        (Fact::MaxCharacters, facts.max_characters),
        (Fact::CharactersReservedPerUrl, facts.characters_reserved_per_url),
        (Fact::CaptionLimit, facts.caption_limit),
        (Fact::DescriptionLimit, facts.description_limit),
        (Fact::HashtagLimit, facts.hashtag_limit),
    ]
    .into_iter()
    .filter_map(|(fact, value)| value.map(|value| (fact, value)))
    .collect()
}

impl Request<'_, '_> {
    fn resolved(&self) -> Vec<(Fact, u32)> {
        resolved(self.facts)
    }

    fn measure(&self, unit: Unit, rendered: &Rendered) -> u64 {
        self.measure_text(unit, rendered.content(), None)
    }

    fn entities<'t>(&self, unit: Unit, fragment: Fragment<'t>, maximum: Option<usize>) -> Entities<'t> {
        let mut text = self.target.form.visible(fragment.text);
        if let (Unit::MastodonWeighted, Some(spoiler)) = (unit, self.facts.spoiler_text) {
            text = Cow::Owned(format!("{spoiler}{text}"));
        }
        let (urls, elided, whole) = match unit {
            Unit::Links => (fragment.urls(), vec![], true),
            Unit::XWeighted => match links::x_urls(&text, maximum) {
                Some(urls) => (urls, vec![], true),
                None => (vec![], vec![], false),
            },
            Unit::MastodonWeighted => {
                let (urls, elided) = links::mastodon_entities(&text);
                (urls, elided, true)
            }
            _ => (vec![], vec![], true),
        };
        (text, urls, elided, whole)
    }

    fn measure_text(&self, unit: Unit, fragment: Fragment<'_>, maximum: Option<usize>) -> u64 {
        let (text, urls, elided, _) = self.entities(unit, fragment, maximum);
        let resolved = self.resolved();
        let facts = measure::Facts { urls: &urls, elided: &elided, resolved: &resolved };
        let earlier = MARKERS.into_iter().zip(self.spent).find(|((marker, _), _)| *marker == unit);
        measure::full_count(unit, &text, &facts) + earlier.map_or(0, |(_, spent)| spent as u64)
    }

    fn change(&self, feature: Feature, range: Option<Range>, when: Option<When>) -> Change {
        self.target.change(feature, when, self.spec.name, range)
    }

    fn limits(&self) -> Vec<Bound> {
        let field = self.spec.name;
        let placement = self
            .facts
            .placement
            .into_iter()
            .chain([Placement::Post, Placement::Reel, Placement::Story])
            .find(|&placement| {
                self.target.applicable(field, measure::Context { placement, media: self.facts.media }).next().is_some()
            });
        let Some(placement) = placement else {
            return vec![];
        };
        let resolved = self.resolved();
        let facts = measure::Facts { resolved: &resolved, ..measure::Facts::default() };
        let mut limits: Vec<Bound> = self
            .target
            .applicable(field, measure::Context { placement, media: self.facts.media })
            .map(|limit| Bound {
                unit: limit.unit,
                maximum: limit.maximum(&facts).map(|maximum| maximum as usize),
                binding: !limit.unit.counts_markers(),
            })
            .collect();
        if let Some(first) = limits.iter_mut().find(|limit| limit.binding) {
            first.maximum = self.options.maximum.or(first.maximum);
        }
        limits
    }

    fn fits(&self, rendered: &Rendered) -> bool {
        self.admits(&self.limits(), rendered)
    }

    fn admits(&self, limits: &[Bound], rendered: &Rendered) -> bool {
        self.admits_text(limits, rendered.content())
    }

    fn prefixes(&self, limit: Bound, fragment: Fragment<'_>, ends: &[usize]) -> Vec<Option<u64>> {
        let (joined, urls, elided, whole) = self.entities(limit.unit, fragment, limit.cap());
        if !whole || self.target.form.html().is_some() {
            return vec![None; ends.len()];
        }
        let shift = joined.len() - fragment.text.len();
        let ends: Vec<usize> = ends.iter().map(|end| end + shift).collect();
        let resolved = self.resolved();
        let facts = measure::Facts { urls: &urls, elided: &elided, resolved: &resolved };
        measure::prefixes(limit.unit, &joined, &facts, &ends)
    }

    fn admitted(&self, limits: &[Bound], fragment: Fragment<'_>, ends: &[usize]) -> Vec<Option<bool>> {
        let mut admitted = vec![Some(true); ends.len()];
        for &limit in limits {
            let Some(maximum) = limit.cap() else { continue };
            for (admitted, value) in admitted.iter_mut().zip(self.prefixes(limit, fragment, ends)) {
                *admitted = match (*admitted, value.map(|value| value <= maximum as u64)) {
                    (Some(false), _) | (_, Some(false)) => Some(false),
                    (Some(true), Some(true)) => Some(true),
                    _ => None,
                };
            }
        }
        admitted
    }

    fn admits_text(&self, limits: &[Bound], fragment: Fragment<'_>) -> bool {
        limits.iter().all(|limit| {
            limit.cap().is_none_or(|maximum| self.measure_text(limit.unit, fragment, Some(maximum)) <= maximum as u64)
        })
    }

    fn values(&self, limits: &[Bound], rendered: &Rendered) -> Vec<u64> {
        limits.iter().map(|limit| self.measure(limit.unit, rendered)).collect()
    }

    fn bounded(&self, limits: &[Bound], rendered: &Rendered) -> Vec<u64> {
        limits
            .iter()
            .map(|limit| {
                limit.cap().map_or(0, |maximum| self.measure_text(limit.unit, rendered.content(), Some(maximum)))
            })
            .collect()
    }

    fn measurements(&self, limits: &[Bound], values: &[u64]) -> Vec<Measurement> {
        limits
            .iter()
            .zip(values)
            .map(|(limit, &value)| Measurement {
                field: self.spec.name,
                unit: limit.unit,
                value: value.min(u64::from(u32::MAX)) as usize,
                maximum: limit.maximum,
                block: None,
                item: None,
            })
            .collect()
    }

    fn fit<'o>(
        &self,
        outline: &dyn Fn() -> Outline<'o>,
        bounded: bool,
        draw: &dyn Fn(Option<&Cut>) -> Rendered,
    ) -> Fitted {
        self.fit_from(draw(None), outline, bounded, draw)
    }

    fn fit_from<'o>(
        &self,
        full: Rendered,
        outline: &dyn Fn() -> Outline<'o>,
        bounded: bool,
        draw: &dyn Fn(Option<&Cut>) -> Rendered,
    ) -> Fitted {
        let (mut fitted, change) = match self.outcome(full, outline, bounded, draw) {
            Outcome::Whole(fitted) => return fitted,
            Outcome::Cut(fitted, change) => (fitted, change),
            Outcome::Overflow(fitted) => (fitted, self.change(Feature::Text, None, Some(When::Overflow))),
        };
        fitted.rendered.changes.push(change);
        fitted
    }

    fn outcome<'o>(
        &self,
        full: Rendered,
        make_outline: &dyn Fn() -> Outline<'o>,
        bounded: bool,
        draw: &dyn Fn(Option<&Cut>) -> Rendered,
    ) -> Outcome {
        let limits = self.limits();
        let values = self.values(&limits, &full);
        let fits = |values: &[u64]| within(&limits, values);
        if fits(&values) {
            return Outcome::Whole(Fitted { rendered: full, measurements: self.measurements(&limits, &values) });
        }
        let (worst, value, maximum) = limits
            .iter()
            .zip(values.iter().copied())
            .filter_map(|(limit, value)| limit.cap().map(|maximum| (limit, value, maximum)))
            .reduce(|worst, item| if load(item.1, item.2) > load(worst.1, worst.2) { item } else { worst })
            .expect("an overflowing field has a limited measurement");
        let probe = |cut: &Cut| {
            let rendered = draw(Some(cut));
            let values = self.bounded(&limits, &rendered);
            (rendered, values)
        };
        let mut outline = make_outline();
        let mode = self.options.search.unwrap_or(self.target.search);
        let (cut, (rendered, mut fitted)) = 'search: {
            if mode == Search::Monotone
                && value.saturating_sub(maximum as u64) == 1
                && let Some(tail) = outline.index_tail()
            {
                for keep in tail.rev() {
                    let cut = outline.cut(keep, self.spec.truncation);
                    let candidate = probe(&cut);
                    if fits(&candidate.1) {
                        break 'search (cut, candidate);
                    }
                }
                outline = make_outline();
            }
            if outline.is_empty() {
                return Outcome::Overflow(Fitted { rendered: full, measurements: self.measurements(&limits, &values) });
            }
            let least = limits.iter().filter_map(|limit| limit.cap()).min().unwrap_or(maximum);
            let bound = bounded.then(|| outline.upper(least)).flatten();
            let upper = bound.unwrap_or_else(|| outline.units() - 1);
            let load_values = |values: &[u64]| {
                limits
                    .iter()
                    .zip(values)
                    .filter_map(|(limit, &value)| limit.cap().map(|maximum| load(value, maximum)))
                    .fold(0.0, f64::max)
            };
            let mut probes: HashMap<(u32, usize), (bool, f64)> = HashMap::new();
            let mut best: Option<(usize, (u32, usize), Probe)> = None;
            let start = bound.map(|upper| outline.share(1.0 / load_values(&values), upper));
            let keep = fit::search(
                mode,
                upper,
                start,
                |keep| outline.clean(keep),
                |keep| {
                    let cut = outline.cut(keep, self.spec.truncation);
                    *probes.entry(cut.key()).or_insert_with(|| {
                        let (rendered, values) = probe(&cut);
                        let (fit, load) = (fits(&values), load_values(&values));
                        if fit && best.as_ref().is_none_or(|(kept, ..)| keep > *kept) {
                            best = Some((keep, cut.key(), (rendered, values)));
                        }
                        (fit, load)
                    })
                },
            );
            let Some(keep) = keep else {
                return Outcome::Overflow(Fitted { rendered: full, measurements: self.measurements(&limits, &values) });
            };
            let cut = outline.cut(keep, self.spec.truncation);
            let chosen = match best {
                Some((_, key, probe)) if key == cut.key() => probe,
                _ => probe(&cut),
            };
            (cut, chosen)
        };
        for (limit, value) in limits.iter().zip(&mut fitted) {
            if !limit.binds() {
                *value = self.measure(limit.unit, &rendered);
            }
        }
        let (range, exact) = cut.dropped(outline.end());
        let mut change = self.change(Feature::Text, Some(range), None);
        change.truncated = Some(Truncated {
            unit: worst.unit,
            maximum: u32::try_from(maximum).unwrap_or(u32::MAX),
            value: u32::try_from(value).unwrap_or(u32::MAX),
            exact,
        });
        Outcome::Cut(Fitted { rendered, measurements: self.measurements(&limits, &fitted) }, change)
    }

    fn fit_part<'o>(
        &self,
        outline: &dyn Fn() -> Outline<'o>,
        draw: &dyn Fn(Option<&Cut>) -> Rendered,
    ) -> Option<(Fitted, Option<Change>)> {
        match self.outcome(draw(None), outline, true, draw) {
            Outcome::Whole(fitted) => Some((fitted, None)),
            Outcome::Cut(fitted, change) => Some((fitted, Some(change))),
            Outcome::Overflow(_) => None,
        }
    }
}

fn load(value: u64, maximum: usize) -> f64 {
    value as f64 / maximum.max(1) as f64
}

fn appended(target: &Target, mut rendered: Rendered, url: Option<&str>) -> Rendered {
    if let Some(url) = url {
        if target.form.visible_blank(&rendered.text, measure::blank) {
            rendered.text.clear();
            rendered.links.clear();
            rendered.styled.clear();
            rendered.changes.retain(|change| change.feature == Feature::Media);
        } else {
            rendered.text.push_str("\n\n");
        }
        let start = rendered.text.len();
        rendered.text.push_str(url);
        rendered.links.push(start..rendered.text.len());
    }
    rendered
}

fn without_first_line_offset(text: &str) -> usize {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        at += line.len();
        if !line.trim().is_empty() {
            let trimmed = text[at..].trim_start();
            return text.len() - trimmed.len();
        }
    }
    text.len()
}

fn first_line(text: &str) -> String {
    single_line(text.split('\n').find(|line| !line.trim().is_empty()).unwrap_or(""))
}

pub fn shortened(text: &str, fits: impl Fn(&str) -> bool) -> String {
    let outline = Outline::of_text(text);
    let units = outline.units();
    if units == 0 {
        return ELLIPSIS.to_owned();
    }
    let (mut low, mut high) = (0, units - 1);
    let mut kept = ELLIPSIS.to_owned();
    while low <= high {
        let keep = low + (high - low) / 2;
        let candidate = outline.cut(keep, Truncation::Ellipsis).replacement;
        if fits(&candidate) {
            kept = candidate;
            low = keep + 1;
        } else if keep == 0 {
            break;
        } else {
            high = keep - 1;
        }
    }
    kept
}

fn merge_spans(mut spans: Vec<Span<usize>>, join_adjacent: bool) -> Vec<Span<usize>> {
    crate::order::sort_by_key(&mut spans, |span| span.start as u64);
    spans.dedup_by(|next, previous| {
        if next.start > previous.end || (!join_adjacent && next.start == previous.end) {
            return false;
        }
        previous.end = previous.end.max(next.end);
        true
    });
    spans
}

fn utf16_ranges(text: &str, spans: &[Span<usize>]) -> Vec<Range> {
    let mut ranges = Vec::with_capacity(spans.len());
    let (mut byte, mut unit) = (0, 0u32);
    let mut advance = |to: usize| {
        unit += text[byte..to].encode_utf16().count() as u32;
        byte = to;
        unit
    };
    for span in spans {
        let start = advance(span.start);
        ranges.push(Range { start, end: advance(span.end) });
    }
    ranges
}

fn media(nodes: &[Node], out: &mut Vec<String>) {
    for node in nodes {
        match node.media_ids() {
            Some(ids) => out.extend_from_slice(ids),
            None => media(&node.children, out),
        }
    }
}

pub fn project(document: &Document, target: &'static Target, facts: &Facts) -> Projection {
    project_with(document, target, facts, &Options::default())
}

pub fn project_checked(document: &Document, target: &'static Target, facts: &Facts) -> Result<Projection, String> {
    if let Some(error) = facts::refused(facts) {
        return Err(error);
    }
    Ok(project(document, target, facts))
}

pub fn project_with(document: &Document, target: &'static Target, facts: &Facts, options: &Options) -> Projection {
    let selection = facts.items.and_then(media::selection);
    let facts = &Facts { items: selection.as_deref().or(facts.items), ..*facts };
    let children = document.children();
    let title = target.fields(facts).find_map(|spec| match spec.source {
        Source::Title { fact } => Some((spec, fact)),
        Source::Body => None,
    });
    let explicit = title.and_then(|(_, fact)| if fact { facts.title } else { None });
    let leading = children
        .first()
        .filter(|node| title.is_some() && explicit.is_none() && matches!(node.kind, Kind::Heading { .. }));
    let body = if leading.is_some() { &children[1..] } else { children };
    let draw_heading = |heading: &Node, field, spent, cut: Option<&Cut>| {
        let mut rendered = render(target, facts, field, spent, cut, false, |context| {
            context.report_when(Feature::Heading, Some(heading.range), Some(When::TitleSource));
            (target.renderer.inline)(context, &heading.children);
        });
        rendered.text = single_line(&rendered.text);
        rendered.links.clear();
        rendered.styled.clear();
        rendered
    };
    let titled = leading.filter(|heading| !draw_heading(heading, FieldName::Title, [0; 2], None).text.is_empty());
    let (mut title_line, removed) = if let Some((spec, _)) = title.filter(|_| titled.is_none() && explicit.is_none()) {
        let request = Request { target, spec, facts, options, spent: [0; 2] };
        let blocks = render(target, facts, spec.name, [0; 2], None, false, |context| {
            (target.renderer.blocks)(context, body);
        });
        let line = Rendered::text(first_line(&blocks.unprefixed()));
        let fits = request.fits(&line);
        (line.text, fits)
    } else {
        (String::new(), false)
    };
    let draw_body = |field, spent, cut: Option<&Cut>, origins| {
        let spent = if removed { [0; 2] } else { spent };
        let mut rendered = render(target, facts, field, spent, cut, origins, |context| {
            context.origins |= removed;
            (target.renderer.blocks)(context, body);
        });
        if removed {
            let drop = without_first_line_offset(&rendered.text);
            let kept_start = rendered
                .origins
                .iter()
                .find(|origin| origin.rendered.end > drop)
                .map_or(u32::MAX, |origin| origin.source.start);
            let title_end = rendered
                .origins
                .iter()
                .take_while(|origin| origin.rendered.start < drop)
                .last()
                .and_then(|origin| {
                    body.iter()
                        .find(|node| node.range.start <= origin.source.start && origin.source.end <= node.range.end)
                })
                .map_or(u32::MAX, |node| node.range.end);
            let boundary = kept_start.min(title_end);
            for change in &mut rendered.changes {
                if change.feature != Feature::Media && change.range.is_some_and(|range| range.end <= boundary) {
                    change.field = FieldName::Title;
                }
            }
            rendered.text.drain(..drop);
            let shift = |span: &mut Span<usize>| {
                if span.start >= drop {
                    span.start -= drop;
                    span.end -= drop;
                    true
                } else {
                    false
                }
            };
            rendered.links.retain_mut(shift);
            rendered.styled.clear();
            if origins {
                rendered.origins.retain_mut(|origin| shift(&mut origin.rendered));
            } else {
                rendered.origins.clear();
            }
        }
        rendered
    };

    let target_url = facts.target_url.filter(|_| target.handles(Feature::TargetUrl)).map(links::accepted);

    let mut fields = vec![];
    let mut measurements = vec![];
    let mut changes = vec![];
    let mut required = vec![];
    let mut blocks = vec![];
    let mut items = vec![];
    let mut alts = vec![];
    let mut body_field = None;
    let mut threaded = None;
    let mut spent: Spent = [0; 2];
    for spec in target.fields(facts) {
        let request = Request { target, spec, facts, options, spent };
        let fitted = match (spec.source, explicit, titled) {
            (Source::Body, ..) => {
                let derived = body_field.is_some();
                body_field.get_or_insert(spec.name);
                if !derived && selection.is_some() {
                    changes.push(request.change(Feature::Media, None, Some(When::Duplicate)));
                }
                if !derived && matches!(target_url, Some(None)) {
                    changes.push(request.change(Feature::TargetUrl, None, Some(When::Refused)));
                }
                let markup = target.form.splits_by_nodes();
                let threading =
                    facts.overflow == Overflow::Thread && !story(target, facts) && target.threads() && !derived;
                let mut full = None;
                let suffix = target_url.as_ref().and_then(Option::as_deref).filter(|_| !derived).filter(|url| {
                    let drawn = full.insert(draw_body(spec.name, spent, None, threading && !markup));
                    let blank = target.form.visible_blank(&drawn.text, measure::blank);
                    let least = if blank { (*url).to_owned() } else { format!("{ELLIPSIS}\n\n{url}") };
                    let fits = request.fits(&Rendered::text(least));
                    if !fits {
                        changes.push(request.change(Feature::TargetUrl, None, Some(When::Overflow)));
                    }
                    fits
                });
                if threading && full.is_none() {
                    full = Some(draw_body(spec.name, spent, None, !markup));
                }
                let split = full.as_ref().filter(|_| threading).and_then(|full| {
                    if markup {
                        markup::split(&request, document, body, full, suffix)
                    } else {
                        let reserve_url = target_url.as_ref().is_some_and(Option::is_some);
                        thread::split(&request, full, suffix, reserve_url).map(|thread| {
                            let post_spoilers = media::post_spoilers(target.spoilers, facts.items.unwrap_or_default());
                            let cap = target.form.entities().and_then(|form| form.cap);
                            anchored(document, full, thread, cap, post_spoilers)
                        })
                    }
                });
                let mut fitted = match (split, full) {
                    (Some(mut split), Some(full)) => {
                        let mut first = split.parts.remove(0);
                        let mut changes = full.changes;
                        if suffix == Some(first.rendered.text.as_str())
                            && let Some(kept) = split.ranges.get(1)
                        {
                            let start = kept.start;
                            let next = full.origins.partition_point(|origin| origin.source.end <= start);
                            let next = full.origins.get(next).map_or(u32::MAX, |origin| origin.source.start);
                            changes.retain(|change| {
                                change.feature == Feature::Media
                                    || change.range.is_none_or(|range| {
                                        range.end > start && (range.start >= start || range.end > next)
                                    })
                            });
                        }
                        changes.reserve_exact(first.rendered.changes.len() + 1);
                        changes.append(&mut first.rendered.changes);
                        entities::cap(
                            target,
                            spec.name,
                            std::iter::once(&mut first).chain(&mut split.parts).map(|part| &mut part.rendered.styled),
                            &mut changes,
                        );
                        changes.push(request.change(Feature::Text, None, Some(When::Thread)));
                        let parts = std::iter::once(&first).chain(&split.parts);
                        for (part, range) in parts.zip(&split.ranges) {
                            if Measurement::links_exceeded(&part.measurements) {
                                changes.push(request.change(Feature::Link, Some(*range), Some(When::Overflow)));
                            }
                        }
                        first.rendered.changes = changes;
                        first.rendered.alts = full.alts;
                        threaded = Some((spec.name, split));
                        first
                    }
                    (_, full) => {
                        let draw =
                            |cut: Option<&Cut>| appended(target, draw_body(spec.name, spent, cut, false), suffix);
                        let full = full.filter(|full| !full.uncapped);
                        let whole = full.map_or_else(|| draw(None), |full| appended(target, full, suffix));
                        let mut fitted = request.fit_from(
                            whole,
                            &|| Outline::of_nodes(document, body, target.form),
                            !removed,
                            &draw,
                        );
                        cap_rendered(document, target, spec.name, &mut fitted.rendered);
                        fitted
                    }
                };
                if suffix.is_some() {
                    fitted.rendered.changes.push(request.change(Feature::TargetUrl, None, None));
                }
                if derived {
                    fitted.rendered.changes.retain(|change| {
                        change.feature == Feature::Text
                            && (change.truncated.is_some() || change.class == Class::Blocked)
                    });
                }
                fitted
            }
            (Source::Title { .. }, Some(title), _) => explicit_title(&request, title),
            (Source::Title { .. }, None, Some(heading)) => {
                request.fit(&|| Outline::of_nodes(document, std::slice::from_ref(heading), target.form), true, &|cut| {
                    draw_heading(heading, spec.name, spent, cut)
                })
            }
            (Source::Title { .. }, None, None) => {
                let source = std::mem::take(&mut title_line);
                let enclosing = body.iter().find(|node| node.media_ids().is_none()).map(|node| node.range);
                let outline = || {
                    enclosing.map_or_else(|| Outline::of_text(&source), |range| Outline::of_text_within(&source, range))
                };
                let mut fitted = request.fit(&outline, true, &|cut| {
                    Rendered::text(cut.map_or_else(|| source.clone(), |cut| cut.replacement.clone()))
                });
                if let Some(heading) = leading {
                    fitted.rendered.changes.extend(draw_heading(heading, spec.name, spent, None).changes);
                }
                if removed {
                    fitted.rendered.changes.push(request.change(Feature::Title, enclosing, Some(When::TitleSource)));
                }
                fitted
            }
        };
        let Fitted { mut rendered, measurements: measured } = fitted;
        if spec.required && measure::blank(&rendered.text) {
            required.push(request.change(Feature::Title, None, Some(When::Empty)));
        }
        if threaded.as_ref().is_none_or(|(field, _)| *field != spec.name) && Measurement::links_exceeded(&measured) {
            rendered.changes.push(request.change(Feature::Link, None, Some(When::Overflow)));
        }
        for ((unit, _), spent) in MARKERS.into_iter().zip(&mut spent) {
            if target.limits.iter().any(|limit| limit.field == spec.name && limit.unit == unit) {
                *spent += measure::markers(unit, &rendered.text).len();
            }
        }
        changes.append(&mut rendered.changes);
        alts.append(&mut rendered.alts);
        measurements.extend(measured);
        if let (Some(form), Source::Body) = (target.form.blocks(), spec.source) {
            let laid = media::layout(target, form, facts, body, &rendered.text, &rendered.anchors);
            blocks = laid.blocks;
            items = laid.attachments;
            changes.extend(laid.changes);
            measurements.extend(laid.measurements);
        }
        fields.push(Field {
            name: spec.name,
            links: utf16_ranges(&rendered.text, &rendered.links),
            entities: target
                .form
                .entities()
                .map_or_else(Vec::new, |form| entities::offsets(form, &rendered.text, rendered.styled)),
            text: rendered.text,
        });
    }
    let body_field = body_field.unwrap_or(FieldName::Text);
    let blank = |text: &str| target.form.visible_blank(text, measure::blank);
    let later = threaded.as_ref().is_some_and(|(_, split)| split.parts.iter().any(|part| !blank(&part.rendered.text)));
    if facts.media_count == 0 && !later && fields.iter().all(|field| blank(&field.text)) {
        let end = children.last().map_or(0, |node| node.range.end);
        changes.push(target.change(Feature::Text, Some(When::Empty), body_field, Some(Range { start: 0, end })));
    } else {
        changes.append(&mut required);
    }
    if target.form.blocks().is_none() {
        let attached = media::attach(target, body_field, facts, children, threaded.is_some());
        items = attached.items;
        for (index, alt) in alts {
            items[index].alt = alt;
        }
        changes.extend(attached.changes);
        measurements.extend(attached.measurements);
    }
    let mut references = vec![];
    media(children, &mut references);
    let mut parts = vec![];
    if let Some(threaded) = threaded {
        let name = threaded.0;
        let previous_changes = changes.len();
        let (built, part0_items) = threaded_parts(target, threaded, &fields, &measurements, &items, &mut changes);
        parts = built;
        references.clone_from(&parts[0].media);
        items.clone_from(&parts[0].items);
        measurements.retain(|measurement| {
            measurement.field != name && measurement.item.is_none() && measurement.block.is_none()
        });
        measurements.extend(parts[0].measurements.iter().copied());
        for change in &mut changes[..previous_changes] {
            if let Some(slot) = &mut change.slot
                && slot.block.is_none()
            {
                match part0_items.get(slot.item as usize).copied().flatten() {
                    Some(mapped) => slot.item = mapped as u32,
                    None => change.slot = None,
                }
            }
        }
    }
    crate::order::sort_by_key(&mut changes, |change| change.range.map_or(0, |range| u64::from(range.start) + 1));
    Projection { fields, measurements, changes, media: references, blocks, items, parts }
}

fn anchored(
    document: &Document,
    full: &Rendered,
    mut thread: thread::Thread,
    cap: Option<usize>,
    post_spoilers: bool,
) -> Split {
    let children = document.children();
    let mut locator = Locator::new(document, full);
    let mut ranges: Vec<Range> = thread.spans.iter().map(|span| locator.range(span)).collect();
    if let Some(last) = ranges.last_mut() {
        last.end = locator.source.through_line_endings(last.end);
    }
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

fn threaded_parts(
    target: &'static Target,
    (name, split): (FieldName, Split),
    fields: &[Field],
    measurements: &[Measurement],
    items: &[Attachment],
    changes: &mut Vec<Change>,
) -> (Vec<Part>, Vec<Option<usize>>) {
    let placed: HashSet<String> = split.media.iter().flatten().cloned().collect();
    let mut parts = vec![];
    let mut part0_items = vec![];
    let first = fields.iter().find(|field| field.name == name).cloned();
    let mut rest = split.parts.into_iter();
    let mut spoiler_sources = vec![];
    for (index, media) in split.media.into_iter().enumerate() {
        let (field, mut measured) = if index == 0 {
            let measured = measurements
                .iter()
                .filter(|measurement| {
                    measurement.field == name && measurement.item.is_none() && measurement.block.is_none()
                })
                .copied()
                .collect();
            (first.clone(), measured)
        } else {
            let Some(Fitted { rendered, measurements }) = rest.next() else { break };
            let field = Field {
                name,
                links: utf16_ranges(&rendered.text, &rendered.links),
                entities: target
                    .form
                    .entities()
                    .map_or_else(Vec::new, |form| entities::offsets(form, &rendered.text, rendered.styled)),
                text: rendered.text,
            };
            (Some(field), measurements)
        };
        let candidates = if index == 0 || !media.is_empty() { items } else { &[] };
        let mut mapping = vec![None; candidates.len()];
        let mut attached = vec![];
        let mut marked = false;
        let spoiler_ranges = split.media_ranges.get(index);
        for (old, item) in candidates.iter().enumerate() {
            let id = item.reference.strip_prefix("media:");
            let reference = id.and_then(|id| media.iter().position(|placed| placed == id));
            if reference.is_some() || (index == 0 && !id.is_some_and(|id| placed.contains(id))) {
                let local = attached.len();
                mapping[old] = Some(local);
                if let Some(ranges) = spoiler_ranges {
                    if item.spoiler {
                        marked = true;
                    } else {
                        spoiler_sources.push((local, reference.map(|reference| ranges[reference])));
                    }
                }
                attached.push(item.clone());
            }
        }
        if !attached.is_empty() {
            for measurement in measurements {
                if let (Some(old), None) = (measurement.item, measurement.block)
                    && let Some(mapped) = mapping.get(old).copied().flatten()
                {
                    measured.push(Measurement { item: Some(mapped), ..*measurement });
                }
            }
        }
        if marked {
            for &(local, range) in &spoiler_sources {
                let slot = (index == 0).then_some(Slot { block: None, item: local as u32 });
                changes.push(media::widen_post(target, name, &mut attached[local], range, slot));
            }
        }
        spoiler_sources.clear();
        if index == 0 {
            part0_items = mapping;
        }
        parts.push(Part {
            fields: field.into_iter().collect(),
            measurements: measured,
            media,
            items: attached,
            range: split.ranges[index],
            boundary: split.boundaries[index],
        });
    }
    (parts, part0_items)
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

struct Locator<'a> {
    source: SourceMap<'a>,
    full: &'a Rendered,
    exact: Vec<Option<bool>>,
    cursor: (usize, usize, u32),
    decoded: Option<(usize, Option<LeafOffsets>)>,
}

impl<'a> Locator<'a> {
    fn new(document: &'a Document, full: &'a Rendered) -> Self {
        Self {
            source: SourceMap::new(document),
            full,
            exact: vec![None; full.origins.len()],
            cursor: (usize::MAX, 0, 0),
            decoded: None,
        }
    }

    fn narrow_spoiler_ranges(&mut self, dropped: &mut [Styled], base: usize) {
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

fn explicit_title(request: &Request, title: &str) -> Fitted {
    let mut writer = Writer::new(request.target.form.escape());
    writer.push(title);
    let text = writer.finish().text;
    let mut changes = vec![];
    if text != title && request.target.form.escape() == Escape::Angle {
        changes.push(request.change(Feature::AngleBrackets, None, None));
    }
    let mut rendered = Rendered { changes, ..Rendered::text(text) };
    let limits = request.limits();
    let values = request.values(&limits, &rendered);
    if !within(&limits, &values) {
        rendered.changes.push(request.change(Feature::Title, None, None));
    }
    Fitted { measurements: request.measurements(&limits, &values), rendered }
}
