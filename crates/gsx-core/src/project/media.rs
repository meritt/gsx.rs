use std::collections::HashMap;

use crate::document::{Kind, Layout, Node, Range};
use crate::measure::{self, Fact, MediaKind, Placement};

use super::change::{Change, Feature, FieldName, Slot, Truncated};
use super::facts::{Facts, Format, MediaFact};
use super::layout::{blank, lines};
use super::table::{BlocksForm, HtmlForm, Spoilers, Target, Unplaced, When};
use super::{Measurement, shortened};

const SCANNED_ITEMS: usize = 16;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub reference: String,
    pub alt: Option<String>,
    pub spoiler: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub reference: String,
    pub alt: Option<String>,
    pub spoiler: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Block {
    Text(String),
    Media { items: Vec<Item>, layout: Option<Layout> },
    File(Item),
    Separator,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Anchor {
    pub at: usize,
    pub node: Option<Range>,
    pub cut: bool,
}

pub(super) struct Laid {
    pub blocks: Vec<Block>,
    pub attachments: Vec<Attachment>,
    pub changes: Vec<Change>,
    pub measurements: Vec<Measurement>,
}

pub(super) struct Attached {
    pub items: Vec<Attachment>,
    pub changes: Vec<Change>,
    pub measurements: Vec<Measurement>,
}

struct Alt {
    text: Option<String>,
    measurements: Vec<Measurement>,
    change: Option<Change>,
}

impl Alt {
    fn place(
        &self,
        range: Option<Range>,
        slot: Slot,
        measurements: &mut Vec<Measurement>,
        changes: &mut Vec<Change>,
    ) -> Option<String> {
        let (block, item) = (slot.block.map(|block| block as usize), Some(slot.item as usize));
        measurements.extend(self.measurements.iter().map(|measured| Measurement { block, item, ..*measured }));
        changes.extend(self.change.clone().map(|change| Change { range, slot: Some(slot), ..change }));
        self.text.clone()
    }
}

fn fit_alt(
    target: &'static Target,
    alt: &str,
    format: Format,
    placement: Option<Placement>,
    resolved: &[(Fact, u32)],
    unplaced: Option<&'static measure::Limit>,
) -> Alt {
    if !target.carries_alt(format, placement) {
        let change = target.change(Feature::Media, Some(When::Refused), FieldName::Alt, None);
        return Alt { text: None, measurements: vec![], change: Some(change) };
    }
    let context = measure::Context { placement: Placement::Post, media: kind(format) };
    let facts = measure::Facts { resolved, ..measure::Facts::default() };
    let limits: Vec<_> = match unplaced {
        Some(limit) => limit.applies(FieldName::Alt, context).then_some(limit).into_iter().collect(),
        None => target.applicable(FieldName::Alt, context).collect(),
    };
    let fits = |text: &str| limits.iter().all(|limit| !limit.measure(text, &facts).exceeds());
    let measured: Vec<_> = limits.iter().map(|limit| limit.measure(alt, &facts)).collect();
    let worst = measured.iter().copied().find(measure::Measurement::exceeds);
    let reach = measured
        .iter()
        .filter_map(|m| Some((m.maximum? as usize).saturating_add(1).saturating_mul(m.unit.max_bytes()?)))
        .min();
    let text = match worst {
        Some(_) => {
            let probe = &alt[..alt.floor_char_boundary(reach.unwrap_or(usize::MAX))];
            Some(shortened(probe, fits)).filter(|kept| fits(kept))
        }
        None => Some(alt.to_owned()),
    };
    let mut measurements = vec![];
    if let Some(kept) = &text {
        for limit in &limits {
            let measured = limit.measure(kept, &facts);
            measurements.push(Measurement {
                field: FieldName::Alt,
                unit: measured.unit,
                value: measured.value as usize,
                maximum: measured.maximum.map(|maximum| maximum as usize),
                block: None,
                item: None,
            });
        }
    }
    let change = worst.map(|worst| {
        let when = if text.is_some() { When::Truncated } else { When::Overflow };
        let truncated =
            Truncated { unit: worst.unit, maximum: worst.maximum.unwrap_or(0), value: worst.value, exact: false };
        Change { truncated: Some(truncated), ..target.change(Feature::Media, Some(when), FieldName::Alt, None) }
    });
    Alt { text, measurements, change }
}

fn authored<'a>(fact: &MediaFact<'a>) -> Option<&'a str> {
    fact.alt.filter(|alt| !alt.trim().is_empty())
}

pub(super) fn post_spoilers(spoilers: Spoilers, items: &[MediaFact]) -> bool {
    spoilers == Spoilers::Post && items.iter().any(|fact| fact.spoiler)
}

pub(super) fn attach(
    target: &'static Target,
    field: FieldName,
    facts: &Facts,
    children: &[Node],
    threaded: bool,
) -> Attached {
    let mut attached = Attached { items: vec![], changes: vec![], measurements: vec![] };
    let items = facts.items.unwrap_or_default();
    if items.is_empty() {
        return attached;
    }
    let resolved = super::resolved(facts);
    let ranges = references(children);
    let limit = target.form.html().map_or(usize::MAX, HtmlForm::item_limit);
    let items = &items[..items.len().min(limit)];
    let spoilers = if super::story(target, facts) { Spoilers::None } else { target.spoilers };
    let marked = !threaded && post_spoilers(spoilers, items);
    for (index, fact) in items.iter().enumerate() {
        let range = ranges.get(fact.id).map(|&top| children[top].range);
        let alt = authored(fact).and_then(|alt| {
            let slot = Slot { block: None, item: index as u32 };
            fit_alt(target, alt, fact.format, facts.placement, &resolved, None).place(
                range,
                slot,
                &mut attached.measurements,
                &mut attached.changes,
            )
        });
        let spoiler = match spoilers {
            Spoilers::None => false,
            Spoilers::Items(formats) => fact.spoiler && formats.contains(&fact.format),
            Spoilers::Post => fact.spoiler || marked,
        };
        let when = match (fact.spoiler, spoiler) {
            (true, false) => Some(When::Spoiler),
            (false, true) => Some(When::Post),
            _ => None,
        };
        if let Some(when) = when {
            let slot = Some(Slot { block: None, item: index as u32 });
            attached.changes.push(spoiler_change(target, field, when, range, slot));
        }
        attached.items.push(Attachment { reference: format!("media:{}", fact.id), alt, spoiler });
    }
    attached
}

pub(super) fn widen_post(
    target: &Target,
    field: FieldName,
    item: &mut Attachment,
    range: Option<Range>,
    slot: Option<Slot>,
) -> Change {
    item.spoiler = true;
    spoiler_change(target, field, When::Post, range, slot)
}

fn spoiler_change(target: &Target, field: FieldName, when: When, range: Option<Range>, slot: Option<Slot>) -> Change {
    Change { slot, ..target.change(Feature::Media, Some(when), field, range) }
}

pub fn placed(node: &Node) -> Option<Vec<&str>> {
    node.media_ids().map(|ids| ids.iter().map(String::as_str).collect())
}

pub fn references(nodes: &[Node]) -> HashMap<&str, usize> {
    fn collect<'a>(node: &'a Node, top: usize, found: &mut HashMap<&'a str, usize>) {
        match node.media_ids() {
            Some(ids) => {
                for id in ids {
                    found.entry(id.as_str()).or_insert(top);
                }
            }
            None => {
                for child in &node.children {
                    collect(child, top, found);
                }
            }
        }
    }
    let mut found = HashMap::new();
    for (index, node) in nodes.iter().enumerate() {
        collect(node, index, &mut found);
    }
    found
}

pub(super) fn selection<'a>(items: &[MediaFact<'a>]) -> Option<Vec<MediaFact<'a>>> {
    let positions = Positions::new(items);
    let first = |&(index, item): &(usize, &MediaFact)| positions.get(item.id) == Some(index);
    if items.iter().enumerate().all(|entry| first(&entry)) {
        return None;
    }
    Some(items.iter().enumerate().filter(first).map(|(_, item)| *item).collect())
}

#[derive(Debug)]
pub(super) struct Positions<'a> {
    items: &'a [MediaFact<'a>],
    index: Option<HashMap<&'a str, usize>>,
}

impl<'a> Positions<'a> {
    pub(super) fn new(items: &'a [MediaFact<'a>]) -> Self {
        let index = (items.len() > SCANNED_ITEMS).then(|| {
            let mut index = HashMap::new();
            for (at, item) in items.iter().enumerate() {
                index.entry(item.id).or_insert(at);
            }
            index
        });
        Self { items, index }
    }

    pub(super) fn get(&self, id: &str) -> Option<usize> {
        match &self.index {
            Some(index) => index.get(id).copied(),
            None => self.items.iter().position(|item| item.id == id),
        }
    }
}

pub(super) fn kind(format: Format) -> Option<MediaKind> {
    match format {
        Format::Image | Format::Gif => Some(MediaKind::Image),
        Format::Video => Some(MediaKind::Video),
        Format::Audio => Some(MediaKind::Audio),
    }
}

struct Layouter {
    target: &'static Target,
    form: &'static BlocksForm,
    resolved: Vec<(Fact, u32)>,
    placement: Option<Placement>,
    alts: Vec<Option<Alt>>,
    laid: Laid,
}

impl Layouter {
    fn change(&mut self, field: FieldName, range: Option<Range>, when: When) {
        self.change_at(field, range, when, None);
    }

    fn change_at(&mut self, field: FieldName, range: Option<Range>, when: When, slot: Option<Slot>) {
        let change = Change { slot, ..self.target.change(Feature::Media, Some(when), field, range) };
        if !self.laid.changes.contains(&change) {
            self.laid.changes.push(change);
        }
    }

    fn item(&mut self, (index, fact): (usize, &MediaFact), range: Option<Range>, slot: (usize, usize)) -> Item {
        let slot = Slot { block: Some(slot.0 as u32), item: slot.1 as u32 };
        if fact.spoiler && !self.form.spoiler {
            self.change_at(FieldName::Text, range, When::Spoiler, Some(slot));
        }
        let alt = authored(fact).and_then(|alt| {
            let (target, placement, resolved) = (self.target, self.placement, &self.resolved);
            let fitted =
                self.alts[index].get_or_insert_with(|| fit_alt(target, alt, fact.format, placement, resolved, None));
            fitted.place(range, slot, &mut self.laid.measurements, &mut self.laid.changes)
        });
        Item { reference: format!("media:{}", fact.id), alt, spoiler: fact.spoiler && self.form.spoiler }
    }

    fn text(&mut self, text: &str) {
        let text = &text[lines(text)];
        if !text.trim_matches(blank).is_empty() {
            self.laid.blocks.push(Block::Text(text.to_owned()));
        }
    }

    fn media(&mut self, ids: &[(usize, &MediaFact)], node: Option<&Node>, cut: bool) {
        let range = node.map(|node| node.range);
        let layout = node.and_then(|node| match &node.kind {
            Kind::MediaGroup { layout, .. } => Some(*layout),
            _ => None,
        });
        let shown: Vec<(usize, &MediaFact)> = ids.iter().copied().filter(|(_, fact)| self.form.shows(fact)).collect();
        if shown.is_empty() {
            return;
        }
        if cut {
            self.change(FieldName::Text, range, When::Cut);
        }
        let (placed, files): (Vec<_>, Vec<_>) = shown.into_iter().partition(|(_, fact)| self.form.places(fact));
        let grouped = layout.is_some_and(|layout| {
            placed.len() > 1
                && self.form.group.is_some_and(|(native, maximum)| native == layout && placed.len() <= maximum)
        });
        if placed.len() > 1 && layout.is_some() && !grouped {
            self.change(FieldName::Text, range, When::Group);
        }
        let first = self.laid.blocks.len();
        let items: Vec<Item> = placed
            .iter()
            .enumerate()
            .map(|(index, &fact)| self.item(fact, range, if grouped { (first, index) } else { (first + index, 0) }))
            .collect();
        if grouped {
            self.laid.blocks.push(Block::Media { items, layout });
        } else {
            for item in items {
                self.laid.blocks.push(Block::Media { items: vec![item], layout: None });
            }
        }
        for (_, fact) in files {
            self.unplaced(fact, range);
        }
    }

    fn unplaced(&mut self, fact: &MediaFact, range: Option<Range>) {
        self.change(FieldName::Text, range, When::Inline);
        let (slot, carried) = match self.form.unplaced {
            Unplaced::File => (Slot { block: Some(self.laid.blocks.len() as u32), item: 0 }, self.form.spoiler),
            Unplaced::Attach => (Slot { block: None, item: self.laid.attachments.len() as u32 }, false),
        };
        if fact.spoiler && !carried {
            self.change_at(FieldName::Text, range, When::Spoiler, Some(slot));
        }
        let alt = authored(fact).and_then(|alt| {
            let Some(limit) = self.form.unplaced_alt.as_ref() else {
                self.change_at(FieldName::Alt, range, When::Refused, Some(slot));
                return None;
            };
            let fitted = fit_alt(self.target, alt, fact.format, self.placement, &self.resolved, Some(limit));
            fitted.place(range, slot, &mut self.laid.measurements, &mut self.laid.changes)
        });
        let reference = format!("media:{}", fact.id);
        let spoiler = fact.spoiler && carried;
        match self.form.unplaced {
            Unplaced::File => self.laid.blocks.push(Block::File(Item { reference, alt, spoiler })),
            Unplaced::Attach => self.laid.attachments.push(Attachment { reference, alt, spoiler }),
        }
    }
}

pub(super) fn layout(
    target: &'static Target,
    form: &'static BlocksForm,
    facts: &Facts,
    children: &[Node],
    text: &str,
    anchors: &[Anchor],
) -> Laid {
    let maximum = form.items.unwrap_or(usize::MAX);
    let items = facts.items.unwrap_or_default();
    let mut layouter = Layouter {
        target,
        form,
        resolved: super::resolved(facts),
        placement: facts.placement,
        alts: items.iter().map(|_| None).collect(),
        laid: Laid { blocks: vec![], attachments: vec![], changes: vec![], measurements: vec![] },
    };
    let ranges = references(children);
    let positions = Positions::new(items);
    for fact in items.iter().skip(maximum) {
        layouter.change(FieldName::Text, ranges.get(fact.id).map(|&top| children[top].range), When::Count);
    }
    for node in children {
        if placed(node).is_some_and(|ids| ids.iter().any(|id| positions.get(id).is_none())) {
            layouter.change(FieldName::Text, Some(node.range), When::Missing);
        }
    }
    let mut cursor = 0;
    for anchor in anchors {
        layouter.text(&text[cursor..anchor.at]);
        cursor = anchor.at;
        let found = anchor.node.and_then(|range| {
            let at = children.binary_search_by_key(&range.start, |node| node.range.start).ok()?;
            Some(&children[at]).filter(|node| node.range == range)
        });
        let Some(node) = found else {
            let unplaced = items.iter().enumerate().take(maximum).filter(|(_, fact)| !ranges.contains_key(fact.id));
            for entry in unplaced {
                layouter.media(&[entry], None, false);
            }
            continue;
        };
        if matches!(node.kind, Kind::ThematicBreak) {
            layouter.laid.blocks.push(Block::Separator);
            continue;
        }
        let mut kept = vec![];
        for id in placed(node).unwrap_or_default() {
            match positions.get(id) {
                Some(index) if index < maximum => kept.push((index, &items[index])),
                _ => {}
            }
        }
        layouter.media(&kept, Some(node), anchor.cut);
    }
    layouter.text(&text[cursor..]);
    for fact in items.iter().take(maximum).filter(|fact| !form.shows(fact)) {
        layouter.unplaced(fact, ranges.get(fact.id).map(|&top| children[top].range));
    }
    if let Some(ceiling) = form.ceiling {
        let count: usize = layouter
            .laid
            .blocks
            .iter()
            .map(|block| match block {
                Block::Media { items, layout: Some(_) } if ceiling.per_item => 1 + items.len(),
                _ => 1,
            })
            .sum();
        if count > ceiling.blocks {
            layouter.change(FieldName::Text, None, When::Blocks);
        }
    }
    layouter.laid
}
