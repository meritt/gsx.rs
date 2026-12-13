mod support;
#[allow(dead_code)]
#[path = "support/schema.rs"]
mod validator;

use std::slice::from_ref;
use std::sync::LazyLock;

use gsx_core::document::{Document, Kind, Media, Node, Range, parse};
use gsx_core::measure;
use gsx_core::project::{
    Attachment, Block, Change, Class, Facts, Feature, Field, FieldName, Form, Format, Measurement, MediaFact,
    MediaKind, Offsets, Options, Overflow, Placement, Projection, Slot, Source, Target, Unit, placed, project,
    project_with,
};
use gsx_core::targets::{TARGETS, target};
use gsx_core::wire;
use proptest::prelude::*;
use support::Json;
use support::markup::boundaries;
use validator::Schema;

static SCHEMA: LazyLock<Schema> = LazyLock::new(Schema::load);

const FRAGMENTS: &[&str] = &[
    "a",
    "word ",
    "слово ",
    "漢字",
    "é",
    "e\u{301}",
    "🚀",
    "👩‍👩‍👧",
    "🇺🇦",
    " ",
    "\n",
    "\n\n",
    "\t",
    "*",
    "**strong**",
    "_em_",
    "~~gone~~",
    "++under++",
    "==mark==",
    "||spoiler||",
    "`code`",
    "\n```js\nlet x = 1;\n```\n",
    "\\*",
    "&amp;",
    "<b>",
    "# ",
    "## Heading\n",
    "- ",
    "1. ",
    "- [ ] ",
    "> ",
    "---\n",
    "| a | b |\n| --- | :-: |\n| c | d |\n",
    "[label](https://example.com/a \"t\")",
    "[https://example.com](https://example.com)",
    "https://example.com/path?q=1",
    "www.example.org",
    "mail@example.net",
    "@alice",
    "@alice@social.example",
    "#hashtag",
    "::time[tomorrow]{datetime=\"2026-11-06T18:00:00Z\"}",
    "::time[soon]{unix=\"1785423600\" format=\"relative\"}",
    "::time[at]{format=\"datetime-short\" datetime=\"2026-11-06T18:00:00Z\"}",
    "::time[a label longer than thirty-one units]{unix=\"1\" format=\"full\"}",
    "::time[bad]{unix=\"1\" format=\"Relative\"}",
    "$x^2 + y^2$",
    "$\\sum_{i=1}^{n} i^2 = \\frac{n(n+1)(2n+1)}{6}$",
    "$a$1",
    "$ a $",
    "$5 and $10",
    "\n```math\n\\frac{1}{2}\n```\n",
    "::media{id=\"-bad\"}\n",
    "::media{id=\"a\"}\n",
    "::media{id=\"b\"}\n",
    "::media{ids=\"a,b\" layout=\"collage\"}\n",
    "a-very-long-hyphenated-compound-word",
    "end.",
    "...",
];

const MEDIA: [Media<'static>; 4] = [
    Media { id: "a", cover: None },
    Media { id: "b", cover: Some("c") },
    Media { id: "d", cover: None },
    Media { id: "e", cover: None },
];
const IDS: [&str; 6] = ["a", "b", "c", "d", "e", "x"];
const FORMATS: [Format; 4] = [Format::Image, Format::Gif, Format::Video, Format::Audio];
const PLACEMENTS: [Placement; 3] = [Placement::Post, Placement::Reel, Placement::Story];
const KINDS: [MediaKind; 4] = [MediaKind::Image, MediaKind::Gif, MediaKind::Video, MediaKind::Audio];
const URLS: &[&str] = &[
    "https://example.com/post/1",
    "https://www.threads.net/@alice/post/C1a2b3",
    "http://пример.рф/путь?q=1#frag",
    "https://example.com/a_(b)*c*",
    "example.com",
    "not a url",
    "https://",
    "javascript:alert(1)",
    "",
    " ",
    "https://example.com/\nnext",
    "**https://example.com**",
];
const ALTS: &[&str] = &["", " ", "\n", "**a**", "https://example.com", "🇺🇦 e\u{301}"];

#[derive(Clone, Debug)]
struct Item {
    id: usize,
    format: usize,
    alt: Option<String>,
    spoiler: bool,
    inline: bool,
}

#[derive(Clone, Debug)]
struct Setup {
    media: usize,
    kind: Option<usize>,
    media_count: usize,
    placement: Option<Placement>,
    listed: bool,
    items: Vec<Item>,
    title: Option<String>,
    target_url: Option<String>,
    max_characters: Option<u32>,
    characters_reserved_per_url: Option<u32>,
    caption_limit: Option<u32>,
    description_limit: Option<u32>,
    hashtag_limit: Option<u32>,
    spoiler_text: Option<String>,
    thread: bool,
    entities_allowed: bool,
    maximum: Option<usize>,
}

fn markup() -> impl Strategy<Value = String> {
    prop::collection::vec(prop::sample::select(FRAGMENTS), 0..64).prop_map(|parts| parts.concat())
}

fn alt() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-zé🚀 ]{0,24}",
        "[a-z🚀 ]{1,6}".prop_map(|part| part.repeat(500)),
        prop::sample::select(ALTS).prop_map(str::to_owned),
    ]
}

fn item() -> impl Strategy<Value = Item> {
    (0..IDS.len(), 0..FORMATS.len(), prop::option::of(alt()), any::<bool>(), any::<bool>())
        .prop_map(|(id, format, alt, spoiler, inline)| Item { id, format, alt, spoiler, inline })
}

fn target_url() -> impl Strategy<Value = String> {
    prop_oneof![prop::sample::select(URLS).prop_map(str::to_owned), "[a-z:/.?#@ ]{0,32}"]
}

fn setup() -> impl Strategy<Value = Setup> {
    (
        (0..=MEDIA.len(), prop::option::of(0..KINDS.len()), 0..=IDS.len()),
        prop::collection::vec(item(), 0..=IDS.len()),
        (
            prop::option::of("[a-zé🚀 ]{0,24}"),
            prop::option::of(target_url()),
            prop::option::of("[a-z🚀 ]{0,60}|https://example.com/cw"),
        ),
        (
            prop::option::of(1..1000u32),
            prop::option::of(0..64u32),
            prop::option::of(1..2000u32),
            prop::option::of(0..2000u32),
            prop::option::of(0..40u32),
        ),
        (
            any::<bool>(),
            prop::option::of(0..160usize),
            prop::option::of(prop::sample::select(&PLACEMENTS[..])),
            any::<bool>(),
            any::<bool>(),
        ),
    )
        .prop_map(
            |(
                (media, kind, media_count),
                items,
                (title, target_url, spoiler_text),
                (max_characters, characters_reserved_per_url, caption_limit, description_limit, hashtag_limit),
                (entities_allowed, maximum, placement, listed, thread),
            )| {
                Setup {
                    media,
                    kind,
                    media_count,
                    placement,
                    listed,
                    items,
                    title,
                    target_url,
                    max_characters,
                    characters_reserved_per_url,
                    caption_limit,
                    description_limit,
                    hashtag_limit,
                    spoiler_text,
                    thread,
                    entities_allowed,
                    maximum,
                }
            },
        )
}

fn within(range: Range, boundaries: &[bool]) -> bool {
    let (start, end) = (range.start as usize, range.end as usize);
    start <= end && end < boundaries.len() && boundaries[start] && boundaries[end]
}

fn whole_parts(document: &Document, target: &Target, projection: &Projection) -> Result<(), TestCaseError> {
    let name = target.name;
    let parts = &projection.parts;
    for part in parts {
        for measurement in part.measurements.iter().filter(|measurement| !measurement.unit.counts_markers()) {
            prop_assert!(
                measurement.maximum.is_none_or(|maximum| measurement.value <= maximum),
                "{name} part exceeds its limit: {measurement:?}"
            );
        }
    }
    for (index, pair) in parts.windows(2).enumerate() {
        prop_assert!(
            pair[0].range.end <= pair[1].range.start,
            "{name} part {index} range {:?} overlaps the next {:?}",
            pair[0].range,
            pair[1].range
        );
    }
    let mut elements = vec![];
    for node in document.children() {
        match node.kind {
            Kind::Paragraph => elements.extend(
                node.children
                    .iter()
                    .filter(|child| !matches!(child.kind, Kind::Text { .. } | Kind::Break))
                    .map(|child| child.range),
            ),
            _ => elements.push(node.range),
        }
    }
    for element in elements {
        let touched = parts.iter().filter(|part| part.range.start < element.end && element.start < part.range.end);
        prop_assert!(touched.count() <= 1, "{name} splits the element at {element:?} across parts");
    }
    Ok(())
}

fn published<'a>(
    items: &'a [Attachment],
    blocks: &'a [Block],
    block: Option<usize>,
    item: usize,
) -> Option<(&'a str, Option<&'a str>, bool)> {
    let Some(index) = block else {
        let item = items.get(item)?;
        return Some((&item.reference, item.alt.as_deref(), item.spoiler));
    };
    let item = match blocks.get(index)? {
        Block::Media { items, .. } => items.get(item)?,
        Block::File(file) if item == 0 => file,
        _ => return None,
    };
    Some((&item.reference, item.alt.as_deref(), item.spoiler))
}

fn check_measurement(
    name: &str,
    measurement: &Measurement,
    items: &[Attachment],
    blocks: &[Block],
) -> Result<(), TestCaseError> {
    let Some(index) = measurement.item else {
        prop_assert!(measurement.field != FieldName::Alt && measurement.block.is_none(), "{name}: {measurement:?}");
        return Ok(());
    };
    let Some((reference, Some(alt), _)) = published(items, blocks, measurement.block, index) else {
        return Err(TestCaseError::fail(format!("{name} missing published alt for {measurement:?}")));
    };
    prop_assert_eq!(measurement.field, FieldName::Alt, "{}: {}", name, reference);
    let value = measure::measure(measurement.unit, alt, &measure::Facts::default());
    prop_assert_eq!(measurement.value, value as usize, "{}: {} {:?}", name, reference, measurement);
    Ok(())
}

fn references_item(node: &Node, id: &str) -> bool {
    support::any(from_ref(node), &|node| placed(node).is_some_and(|ids| ids.contains(&id)))
}

fn check_media(
    name: &str,
    document: &Document,
    facts: &Facts,
    projection: &Projection,
    change: &Change,
) -> Result<(), TestCaseError> {
    let matches = |reference: &str, alt: Option<&str>, spoiler: bool| {
        let Some(id) = reference.strip_prefix("media:") else { return false };
        let Some(request) = facts.items.unwrap_or_default().iter().find(|item| item.id == id) else { return false };
        let authored = request.alt.is_some_and(|text| !text.trim().is_empty());
        let affected = match change.reason {
            "media_alt_omitted" => authored && alt.is_none(),
            "media_alt_truncated" => authored && alt != request.alt && alt.is_some_and(|text| text.ends_with('…')),
            "media_spoiler_omitted" => request.spoiler && !spoiler,
            "media_spoiler_widened" => !request.spoiler && spoiler,
            _ => false,
        };
        affected
            && change.range.is_none_or(|range| {
                document.children().iter().any(|node| node.range == range && references_item(node, id))
            })
    };
    let resolved = if let Some(slot) = change.slot {
        published(&projection.items, &projection.blocks, slot.block.map(|b| b as usize), slot.item as usize)
            .is_some_and(|(reference, alt, spoiler)| matches(reference, alt, spoiler))
    } else {
        projection.parts.iter().skip(1).any(|part| {
            change.range.is_some_and(|range| part.range.start <= range.start && range.end <= part.range.end)
                && part.items.iter().any(|item| {
                    matches(&item.reference, item.alt.as_deref(), item.spoiler)
                        && part.media.iter().any(|id| item.reference.strip_prefix("media:") == Some(id.as_str()))
                })
        })
    };
    prop_assert!(resolved, "{name} no matching request and publication for {change:?}");
    Ok(())
}

fn has_visible_text(node: &Node) -> bool {
    support::any(from_ref(node), &|node| matches!(&node.kind, Kind::Text { value } if !measure::blank(value)))
}

fn single_line(node: &Node) -> bool {
    !support::any(from_ref(node), &|node| match &node.kind {
        Kind::Text { value } => value.contains(['\r', '\n']),
        kind => *kind == Kind::Break,
    })
}

fn check_cut(
    document: &Document,
    projection: &Projection,
    change: &Change,
    selected: Option<Range>,
) -> Result<(), TestCaseError> {
    let (Some(range), Some(cut)) = (change.range, change.truncated) else {
        return Err(TestCaseError::fail(format!("incomplete cut: {change:?}")));
    };
    let owns = |source: Range, fields: &[Field], measurements: &[Measurement]| {
        let Some(field) = fields.iter().find(|f| f.name == change.field) else { return false };
        let measured = measurements
            .iter()
            .any(|m| m.field == change.field && m.unit == cut.unit && m.maximum == Some(cut.maximum as usize));
        if !measured || range.start < source.start || range.end > source.end {
            return false;
        }
        if cut.exact
            && let Some(block) = document.children().iter().find(|node| node.range.end > source.start)
            && matches!(block.kind, Kind::Paragraph | Kind::Heading { .. })
            && let [leaf] = block.children.as_slice()
            && let Kind::Text { value } = &leaf.kind
            && document.source(leaf.range) == value
        {
            let start = source.start.max(leaf.range.start);
            let end = source.end.min(leaf.range.end);
            let kept = field.text.strip_suffix('…').map_or(field.text.as_str(), str::trim_end);
            if start < end && document.source(Range { start, end }).starts_with(kept) {
                return start + kept.encode_utf16().count() as u32 <= range.start;
            }
        }
        true
    };
    let valid = if projection.parts.is_empty() {
        let end = document.end().offset;
        let source = match (selected, change.field) {
            (Some(title), FieldName::Title) => title,
            (Some(title), _) if cut.exact => Range { start: title.end, end },
            _ => Range { start: 0, end },
        };
        owns(source, &projection.fields, &projection.measurements)
    } else {
        projection.parts.iter().any(|part| owns(part.range, &part.fields, &part.measurements))
    };
    prop_assert!(valid, "cut exceeds its source, includes retained text or lacks its limit: {change:?}");
    Ok(())
}

fn check(
    input: &str,
    document: &Document,
    target: &Target,
    facts: &Facts,
    projection: &Projection,
) -> Result<(), TestCaseError> {
    let name = target.name;
    let positions = boundaries(input);
    let units = (positions.len() - 1) as u32;
    let body = projection.fields.iter().find(|field| field.name != FieldName::Title).unwrap().name;
    let title = target.fields(facts).find(|field| field.name == FieldName::Title).map(|field| field.source);
    let supplied = title == Some(Source::Title { fact: true }) && facts.title.is_some();
    let selected = if matches!(title, Some(Source::Title { .. })) && !supplied {
        let first = document.children().first();
        if let Some(heading) = first.filter(|node| matches!(node.kind, Kind::Heading { .. }) && has_visible_text(node))
        {
            Some(heading.range)
        } else {
            document
                .children()
                .iter()
                .find(|node| node.kind == Kind::Paragraph)
                .filter(|node| {
                    !document.source(node.range).contains(['\r', '\n'])
                        && single_line(node)
                        && has_visible_text(node)
                        && projection
                            .changes
                            .iter()
                            .any(|c| c.reason == "first_line_became_title" && c.range == Some(node.range))
                })
                .map(|node| node.range)
        }
    } else {
        None
    };
    for change in &projection.changes {
        prop_assert!(
            target.declares(change.feature, change.class, change.reason),
            "{name} emits undeclared ({}, {}, {})",
            change.feature.name(),
            change.class.name(),
            change.reason
        );
        if let Some(range) = change.range {
            prop_assert!(within(range, &positions), "{name} invalid change range {range:?} in {units} units");
        }
        let alt = matches!(change.reason, "media_alt_omitted" | "media_alt_truncated");
        if alt || matches!(change.reason, "media_spoiler_omitted" | "media_spoiler_widened") {
            prop_assert_eq!(change.feature, Feature::Media, "{}: {:?}", name, change);
            check_media(name, document, facts, projection, change)?;
        } else {
            prop_assert!(change.slot.is_none(), "{name} unexpected item: {change:?}");
        }
        if change.feature == Feature::Media {
            let field = if alt { FieldName::Alt } else { body };
            prop_assert_eq!(change.field, field, "{}: {:?}", name, change);
            continue;
        }
        prop_assert!(projection.field(change.field).is_some(), "{name} missing producing field: {change:?}");
        let owner = match change.reason {
            "text_truncated" => {
                check_cut(document, projection, change, selected)?;
                continue;
            }
            "text_too_long" => {
                prop_assert!(
                    projection.measurements.iter().any(|m| m.field == change.field
                        && !m.unit.counts_markers()
                        && m.maximum.is_some_and(|max| m.value > max)),
                    "{name} no overflow for {change:?}"
                );
                continue;
            }
            _ if title == Some(Source::Body) => body,
            "text_empty" => body,
            "heading_became_title" => FieldName::Title,
            _ if change.feature == Feature::Title => FieldName::Title,
            _ if change.feature == Feature::AngleBrackets && supplied && change.range.is_none() => FieldName::Title,
            _ if supplied || change.feature == Feature::TargetUrl => body,
            _ if matches!(change.feature, Feature::Hashtag | Feature::Mention) => {
                let cap =
                    change.truncated.ok_or_else(|| TestCaseError::fail(format!("{name} missing count: {change:?}")))?;
                let count = projection.measurements.iter().find(|m| m.field == change.field && m.unit == cap.unit);
                prop_assert!(
                    count.is_some_and(|m| m.maximum == Some(cap.maximum as usize)
                        && (m.field != FieldName::Title || m.value == cap.maximum as usize)),
                    "{name} no marker count for {change:?}"
                );
                continue;
            }
            _ => {
                let (Some(title), Some(range)) = (selected, change.range) else { continue };
                if title.start <= range.start && range.end <= title.end {
                    FieldName::Title
                } else if title.end <= range.start {
                    body
                } else {
                    continue;
                }
            }
        };
        prop_assert_eq!(change.field, owner, "{}: {:?}", name, change);
    }
    for measurement in &projection.measurements {
        check_measurement(name, measurement, &projection.items, &projection.blocks)?;
        let Some(maximum) = measurement.maximum else { continue };
        let blocked =
            projection.changes.iter().any(|change| change.field == measurement.field && change.class == Class::Blocked);
        prop_assert!(
            measurement.value <= maximum || blocked,
            "{name} {:?} measures {} > {maximum} {:?} without a blocking change",
            measurement.field,
            measurement.value,
            measurement.unit
        );
    }
    if let Some(first) = projection.parts.first() {
        prop_assert_eq!(&projection.items, &first.items, "{} first part items", name);
        prop_assert_eq!(&projection.measurements, &first.measurements, "{} first part measurements", name);
    }
    for (index, part) in projection.parts.iter().enumerate() {
        for measurement in &part.measurements {
            check_measurement(name, measurement, &part.items, &[])?;
            let Some(maximum) = measurement.maximum else { continue };
            let links = measurement.unit == Unit::Links;
            let blocked = projection.changes.iter().any(|change| {
                change.class == Class::Blocked
                    && (!links
                        || index == 0
                        || change
                            .range
                            .is_some_and(|range| part.range.start <= range.start && range.end <= part.range.end))
            });
            prop_assert!(
                measurement.value <= maximum || measurement.unit.counts_markers() && !links || blocked,
                "{name} part measures {} > {maximum} {:?}",
                measurement.value,
                measurement.unit
            );
        }
        let media = !part.media.is_empty() || !part.items.is_empty() || index == 0 && facts.media.is_some();
        prop_assert!(part.fields.iter().all(|field| media || !field.text.is_empty()), "{name} has an empty part");
        prop_assert!(
            part.range.start <= part.range.end && part.range.end <= units,
            "{name} part range {:?} outside the input",
            part.range
        );
    }
    for (index, pair) in projection.parts.windows(2).enumerate() {
        prop_assert!(pair[0].range.start <= pair[1].range.start, "{name} part {index} ranges run backwards");
        prop_assert!(pair[0].boundary.is_some(), "{name} part {index} has no boundary before the next part");
    }
    if let Some(last) = projection.parts.last() {
        prop_assert!(last.boundary.is_none(), "{name} last part has a boundary");
    }
    if matches!(target.form, Form::Html(_) | Form::Markdown(_)) {
        whole_parts(document, target, projection)?;
    }
    for field in &projection.fields {
        let utf16 = boundaries(&field.text);
        for link in &field.links {
            prop_assert!(within(*link, &utf16), "{name} {:?} link {link:?} off a UTF-16 boundary", field.name);
        }
        match target.form.entities().map(|form| form.offsets) {
            None => prop_assert!(field.entities.is_empty(), "{name} emits entities without an entity form"),
            Some(Offsets::Utf16) => {
                for entity in &field.entities {
                    prop_assert!(
                        within(entity.range, &utf16),
                        "{name} entity {:?} off a UTF-16 boundary",
                        entity.range
                    );
                }
            }
            Some(Offsets::Utf8) => {
                for entity in &field.entities {
                    let (start, end) = (entity.range.start as usize, entity.range.end as usize);
                    prop_assert!(
                        start <= end && field.text.is_char_boundary(start) && field.text.is_char_boundary(end),
                        "{name} entity {:?} off a UTF-8 boundary of {} bytes",
                        entity.range,
                        field.text.len()
                    );
                }
            }
        }
    }
    Ok(())
}

fn properties(input: &str, setup: &Setup) -> Result<(), TestCaseError> {
    let Ok(document) = parse(input, &MEDIA[..setup.media]) else {
        return Ok(());
    };
    let items: Vec<MediaFact> = setup
        .items
        .iter()
        .map(|item| MediaFact {
            id: IDS[item.id],
            format: FORMATS[item.format],
            alt: item.alt.as_deref(),
            spoiler: item.spoiler,
            inline: item.inline,
        })
        .collect();
    let facts = Facts {
        media: setup.kind.map(|kind| KINDS[kind]),
        media_count: setup.media_count,
        placement: setup.placement,
        title: setup.title.as_deref(),
        target_url: setup.target_url.as_deref(),
        max_characters: setup.max_characters,
        characters_reserved_per_url: setup.characters_reserved_per_url,
        caption_limit: setup.caption_limit,
        description_limit: setup.description_limit,
        hashtag_limit: setup.hashtag_limit,
        spoiler_text: setup.spoiler_text.as_deref(),
        overflow: if setup.thread { Overflow::Thread } else { Overflow::Truncate },
        entities_allowed: setup.entities_allowed,
        items: setup.listed.then_some(&items[..]),
    };
    let options = Options { search: None, maximum: setup.maximum };
    for target in TARGETS {
        let first = project_with(&document, target, &facts, &options);
        let second = project_with(&document, target, &facts, &options);
        prop_assert_eq!(&first, &second, "{} is not deterministic", target.name);
        check(input, &document, target, &facts, &first)?;
    }
    let sampled = TARGETS[input.len() % TARGETS.len()];
    let out = wire::project(input.as_bytes(), &MEDIA[..setup.media], sampled, &facts);
    SCHEMA.check_wire(&out).map_err(TestCaseError::fail)?;
    let parsed = Json::parse(&wire::parse(input.as_bytes(), &MEDIA[..setup.media]));
    let projected = Json::parse(&out);
    prop_assert_eq!(
        projected.get("projection").get("diagnostics"),
        parsed.get("document").get("diagnostics"),
        "{} diagnostics differ from the document's",
        sampled.name
    );
    Ok(())
}

#[test]
fn precise_cut_excludes_the_retained_literal_after_unwrapped_markup() {
    let amber = format!("До ||тайна||. {}", "Amber ".repeat(90));
    let facts = Facts::default();
    for (name, input, maximum, kept, range) in [
        ("mastodon-plain", "*a*aaa", Some(3), "aa…".to_owned(), Range { start: 4, end: 6 }),
        ("bluesky-entities", "||a||b🚀xyz", Some(4), "ab🚀…".to_owned(), Range { start: 8, end: 11 }),
        (
            "bluesky-entities",
            amber.as_str(),
            None,
            format!("До тайна.{}…", " Amber".repeat(48)),
            Range { start: 301, end: 554 },
        ),
    ] {
        let document = parse(input, &[]).unwrap();
        let target = target(name).unwrap();
        let projection = project_with(&document, target, &facts, &Options { maximum, search: None });
        check(input, &document, target, &facts, &projection).unwrap();
        let cut = projection.changes.iter().find(|c| c.reason == "text_truncated").unwrap();
        assert_eq!(projection.field(FieldName::Text).unwrap().text, kept);
        assert!(cut.truncated.unwrap().exact);
        assert_eq!(cut.range, Some(range));
    }
}

#[test]
fn unwrapped_spans_follow_the_source_of_each_title() {
    use FieldName::{Description, Text, Title};

    let video = Facts { media: Some(MediaKind::Video), ..Facts::default() };
    let supplied = Facts { title: Some("Custom"), ..Facts::default() };
    let heading = "# **Trip**\n\n**Body**";
    let extracted = &[(Title, "**Trip**"), (Description, "**Body**")][..];
    for (name, facts, input, title, body, expected) in [
        ("vk-plain", video, "Short **video** post", "Short video post", "Short video post", &[(Text, "**video**")][..]),
        (
            "youtube-plain",
            supplied,
            heading,
            "Custom",
            "Trip\n\nBody",
            &[(Description, "**Trip**"), (Description, "**Body**")],
        ),
        ("youtube-plain", Facts::default(), heading, "Trip", "Body", extracted),
        ("youtube-plain", Facts::default(), "# &nbsp;\n\n**Trip**\n\nBody", "Trip", "Body", &[(Title, "**Trip**")]),
        ("youtube-plain", Facts::default(), "**Trip**\r\n**Body**", "Trip", "Body", extracted),
        ("youtube-plain", Facts::default(), "*a*aaa", "aaaa", "", &[(Title, "*a*")]),
    ] {
        let document = parse(input, &[]).unwrap();
        let target = target(name).unwrap();
        let projection = project(&document, target, &facts);
        check(input, &document, target, &facts, &projection).unwrap();
        let field = if name == "vk-plain" { Text } else { Description };
        assert_eq!(projection.field(Title).unwrap().text, title, "{input}");
        assert_eq!(projection.field(field).unwrap().text, body, "{input}");
        let spans: Vec<_> = projection
            .changes
            .iter()
            .filter(|c| matches!(c.feature, Feature::Strong | Feature::Emphasis))
            .map(|c| (c.field, document.source(c.range.unwrap())))
            .collect();
        assert_eq!(spans, expected, "{name} {input}");
    }

    let document = parse("---\n---\n", &[]).unwrap();
    let projection = project(&document, target("youtube-plain").unwrap(), &Facts::default());
    assert_eq!(projection.field(Title).unwrap().text, "———");
    assert_eq!(projection.field(Description).unwrap().text, "———");
    let rules: Vec<_> = projection
        .changes
        .iter()
        .filter(|c| c.reason == "thematic_break_as_text")
        .map(|c| (c.field, c.range.unwrap()))
        .collect();
    assert_eq!(rules, [(Title, Range { start: 0, end: 3 }), (Description, Range { start: 4, end: 7 })]);
}

#[test]
fn a_formula_crossing_the_title_boundary_still_changes_the_body() {
    let input = "A $a\nb$";
    let document = parse(input, &[]).unwrap();
    let target = target("youtube-plain").unwrap();
    let facts = Facts::default();
    let projection = project(&document, target, &facts);
    check(input, &document, target, &facts, &projection).unwrap();
    assert_eq!(projection.field(FieldName::Title).unwrap().text, "A $a");
    assert_eq!(projection.field(FieldName::Description).unwrap().text, "b$");
    let math = projection.changes.iter().find(|c| c.reason == "math_as_text").unwrap();
    assert_eq!((math.field, document.source(math.range.unwrap())), (FieldName::Description, "$a\nb$"));
}

#[test]
fn hashtag_cap_names_the_field_that_lost_the_sigil() {
    let tags = vec!["#x"; 61].join(" ");
    let target = target("youtube-plain").unwrap();
    let facts = Facts::default();
    for (input, field) in
        [(format!("# {tags}\n\nBody"), FieldName::Title), (format!("# Trip\n\n{tags}"), FieldName::Description)]
    {
        let document = parse(&input, &[]).unwrap();
        let projection = project_with(&document, target, &facts, &Options { maximum: Some(200), search: None });
        check(&input, &document, target, &facts, &projection).unwrap();
        let cap = projection.changes.iter().find(|c| c.reason == "hashtag_limit_exceeded").unwrap();
        assert_eq!(cap.field, field);
        assert_eq!(projection.field(field).unwrap().text, format!("{}x", "#x ".repeat(60)));
    }
}

#[test]
fn authored_ellipsis_is_not_a_truncated_alt() {
    let input = "Look\n\n::media{ids=\"a,b\" layout=\"collage\"}";
    let document = parse(input, &MEDIA).unwrap();
    let a = MediaFact { id: "a", format: Format::Image, alt: Some("longer"), spoiler: false, inline: true };
    let items = [a, MediaFact { id: "b", alt: Some("b…"), ..a }];
    let facts = Facts { items: Some(&items), description_limit: Some(4), ..Facts::default() };
    let target = target("mastodon-plain").unwrap();
    let projection = project(&document, target, &facts);
    check(input, &document, target, &facts, &projection).unwrap();
    let alts: Vec<_> = projection.items.iter().map(|item| (item.reference.as_str(), item.alt.as_deref())).collect();
    assert_eq!(alts, [("media:a", Some("lon…")), ("media:b", Some("b…"))]);
    let cuts: Vec<_> =
        projection.changes.iter().filter(|c| c.reason == "media_alt_truncated").map(|c| c.slot).collect();
    assert_eq!(cuts, [Some(Slot { block: None, item: 0 })]);
}

#[test]
fn vk_video_reports_each_overflow_against_its_own_limit() {
    let input = "1. ";
    let document = parse(input, &[]).unwrap();
    let target = target("vk-plain").unwrap();
    for items in [None, Some(&[][..])] {
        let facts = Facts { media: Some(MediaKind::Video), items, ..Facts::default() };
        let projection = project_with(&document, target, &facts, &Options { maximum: Some(0), search: None });
        check(input, &document, target, &facts, &projection).unwrap();
        let measured: Vec<_> = projection.measurements.iter().map(|m| (m.field, m.unit, m.value, m.maximum)).collect();
        assert_eq!(
            measured,
            [(FieldName::Text, Unit::CodePoints, 3, Some(0)), (FieldName::Title, Unit::CodePoints, 3, Some(0))],
            "{projection:?}"
        );
        let blocked: Vec<_> =
            projection.changes.iter().filter(|c| c.reason == "text_too_long").map(|c| c.field).collect();
        assert_eq!(blocked, [FieldName::Text, FieldName::Title]);
    }
}

#[test]
fn thread_slots_follow_the_first_selection_and_the_local_attachment_order() {
    let input = "First\n\n::media{id=\"a\"}\n\nLast\n\n::media{id=\"b\"}";
    let document = parse(input, &MEDIA).unwrap();
    let later = MediaFact { id: "b", format: Format::Image, alt: Some("longer"), spoiler: false, inline: false };
    let items = [
        later,
        MediaFact { alt: Some("no"), spoiler: true, ..later },
        MediaFact { id: "d", alt: Some("D"), ..later },
        MediaFact { id: "a", alt: Some("AA"), spoiler: true, ..later },
    ];
    let facts = Facts {
        items: Some(&items),
        max_characters: Some(5),
        description_limit: Some(4),
        overflow: Overflow::Thread,
        ..Facts::default()
    };
    let target = target("mastodon-plain").unwrap();
    let unique = [items[0], items[2], items[3]];
    for (facts, warnings) in [(Facts { items: Some(&unique), ..facts }, 0), (facts, 1)] {
        let projection = project(&document, target, &facts);
        check(input, &document, target, &facts, &projection).unwrap();
        assert_eq!(projection.changes.iter().filter(|c| c.reason == "media_duplicate_omitted").count(), warnings);
        let [first, second] = projection.parts.as_slice() else { panic!("expected two posts") };
        let widened = projection.changes.iter().find(|c| c.reason == "media_spoiler_widened").unwrap();
        let shortened = projection.changes.iter().find(|c| c.reason == "media_alt_truncated").unwrap();
        assert_eq!(widened.slot, Some(Slot { block: None, item: 0 }));
        assert_eq!(shortened.slot, None);
        for (part, expected) in [
            (first, &[("media:d", "D", true), ("media:a", "AA", true)][..]),
            (second, &[("media:b", "lon…", false)][..]),
        ] {
            let published: Vec<_> = part
                .items
                .iter()
                .map(|item| (item.reference.as_str(), item.alt.as_deref().unwrap(), item.spoiler))
                .collect();
            assert_eq!(published, expected);
            let measured: Vec<_> = part.measurements.iter().filter_map(|m| Some((m.item?, m.value))).collect();
            let lengths: Vec<_> =
                expected.iter().enumerate().map(|(i, (_, alt, _))| (i, alt.chars().count())).collect();
            assert_eq!(measured, lengths);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn projections_are_deterministic_declared_and_within_bounds(input in markup(), setup in setup()) {
        properties(&input, &setup)?;
    }
}
