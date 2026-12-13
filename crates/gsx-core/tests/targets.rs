mod support;

use gsx_core::document::{Media, Range, parse};
use gsx_core::measure::{Context, Field, Maximum};
use gsx_core::project::{
    Block, Facts, Feature, FieldName, Format, HtmlBlocks, MediaFact, MediaKind, Offsets, Placement, Projection, Style,
    Target, Unit, When, project,
};
use gsx_core::targets::{TARGETS, target};
use gsx_core::wire;
use serde_json::Value;
use support::documents;

#[test]
fn at_most_one_limit_applies_to_a_field_unit_placement_and_media_kind() {
    let kinds = [None, Some(MediaKind::Image), Some(MediaKind::Video), Some(MediaKind::Gif), Some(MediaKind::Audio)];
    for target in TARGETS {
        for field in [Field::Text, Field::Title, Field::Description, Field::Alt] {
            for &placement in Placement::ALL {
                for media in kinds {
                    let applicable: Vec<_> = target.applicable(field, Context { placement, media }).collect();
                    for limit in &applicable {
                        let same = applicable.iter().filter(|other| other.unit == limit.unit).count();
                        assert_eq!(
                            same,
                            1,
                            "{} applies {same} {} limits to {} in {} with {media:?}",
                            target.name,
                            limit.unit.name(),
                            field.name(),
                            placement.name()
                        );
                    }
                }
            }
        }
    }
}

#[test]
fn a_target_declares_alt_refusal_exactly_when_it_omits_alt() {
    for target in TARGETS {
        let media = target.media();
        let narrowed = media.formats.iter().any(|format| !media.alt.contains(format))
            || target.alt_placements != Placement::ALL
            || target.form.blocks().is_some();
        assert_eq!(target.conditions(Feature::Media, When::Refused), narrowed, "{}", target.name);
    }
}

#[test]
fn a_marker_count_shared_by_fields_has_one_maximum_and_scope() {
    for target in TARGETS {
        for unit in [Unit::Hashtags, Unit::Mentions, Unit::Links] {
            let mut shared = target.limits.iter().filter(|limit| limit.unit == unit);
            let Some(first) = shared.next() else { continue };
            for limit in shared {
                assert!(
                    limit.field != first.field
                        && (limit.maximum, limit.placements, limit.media, limit.rendering)
                            == (first.maximum, first.placements, first.media, first.rendering),
                    "{} lists {} for {} and {} with different scopes",
                    target.name,
                    unit.name(),
                    first.field.name(),
                    limit.field.name()
                );
            }
        }
    }
}

#[test]
fn target_rules_match_quote_and_marker_constraints() {
    for target in TARGETS {
        let name = target.name;
        if let Some(form) = target.form.html() {
            assert!(
                form.blocks != HtmlBlocks::Rich || form.quote_contains_code,
                "{name} must allow code in rich HTML block quotes"
            );
        }
        let capped = target
            .limits
            .iter()
            .any(|limit| matches!(limit.unit, Unit::Hashtags | Unit::Mentions) && limit.maximum != Maximum::Unlimited);
        let anchored = target.form.blocks().is_some() || target.threads();
        assert!(
            !capped || (target.form.entities().is_none() && !anchored),
            "{name} caps hashtags or mentions under styled spans or media anchors"
        );
    }
}

fn utf16_slice(text: &str, range: Range) -> String {
    let units: Vec<_> = text.encode_utf16().collect();
    String::from_utf16(&units[range.start as usize..range.end as usize]).unwrap()
}

#[test]
fn removing_a_hashtag_marker_keeps_the_link_on_the_published_url() {
    let document = parse("🌍 #keep #drop [map](https://example.com/map) here", &[]).unwrap();
    let facts = Facts { hashtag_limit: Some(1), ..Facts::default() };
    let projection = project(&document, target("instagram-plain").unwrap(), &facts);
    let field = projection.field(FieldName::Text).unwrap();
    assert_eq!(field.text, "🌍 #keep drop map (https://example.com/map) here");
    let [link] = field.links.as_slice() else { panic!("expected one link") };
    assert_eq!(utf16_slice(&field.text, *link), "https://example.com/map");
}

#[test]
fn entities_select_the_label_after_a_rendered_task_marker() {
    let facts = Facts { entities_allowed: true, ..Facts::default() };
    let link = "[café🚀](https://example.com/map)";
    for (name, offsets, markup, style) in [
        ("bluesky-entities", Offsets::Utf8, link, Style::Link),
        ("telegram-entities", Offsets::Utf16, link, Style::Link),
        ("threads-entities", Offsets::Utf16, "||café🚀||", Style::Spoiler),
    ] {
        let target = target(name).unwrap();
        assert_eq!(target.form.entities().unwrap().offsets, offsets, "{name}");
        let document = parse(&format!("- [x] 🌍 {markup} here"), &[]).unwrap();
        let projection = project(&document, target, &facts);
        let field = projection.field(FieldName::Text).unwrap();
        assert_eq!(field.text, "☑ 🌍 café🚀 here", "{name}");
        let entity = field.entities.iter().find(|entity| entity.style == style).unwrap();
        let range = entity.range;
        let selected = match offsets {
            Offsets::Utf8 => &field.text[range.start as usize..range.end as usize],
            Offsets::Utf16 => &utf16_slice(&field.text, range),
        };
        assert_eq!(selected, "café🚀", "{name}");
    }
}

#[test]
fn a_rendered_heading_keeps_the_caption_and_media_between_text_blocks() {
    let source = "> ## 🌍 Trip\n\n::media{id=\"map\"}\n\nAfter";
    let document = parse(source, &[Media { id: "map", cover: None }]).unwrap();
    let items =
        [MediaFact { id: "map", format: Format::Image, alt: Some("Café & 🚀"), spoiler: false, inline: true }];
    let facts = Facts { media: Some(MediaKind::Image), media_count: 1, items: Some(&items), ..Facts::default() };
    let rich = project(&document, target("telegram-html-rich").unwrap(), &facts);
    assert_eq!(
        rich.field(FieldName::Text).unwrap().text,
        concat!(
            "<blockquote><b>🌍 Trip</b></blockquote>",
            "<figure><img src=\"media:map\"/><figcaption>Café &amp; 🚀</figcaption></figure>After"
        )
    );
    let discord = project(&document, target("discord-blocks").unwrap(), &facts);
    assert_eq!(discord.field(FieldName::Text).unwrap().text, "> **🌍 Trip**\n\nAfter");
    let [Block::Text(before), Block::Media { items, .. }, Block::Text(after)] = discord.blocks.as_slice() else {
        panic!("expected the map between two text blocks");
    };
    assert_eq!(before, "> **🌍 Trip**");
    let [map] = items.as_slice() else { panic!("expected one image") };
    assert_eq!(map.reference, "media:map");
    assert_eq!(after, "After");
}

#[test]
fn corpus_projections_respect_change_declarations_and_line_breaks() {
    let documents = documents();
    let allowed = Facts { entities_allowed: true, caption_limit: Some(1024), ..Facts::default() };
    for target in TARGETS {
        for (id, document) in &documents {
            {
                let projection = project(document, target, &Facts::default());
                emitted_changes_are_declared_by_the_table(target, id, "default", &projection);
                no_line_break_stands_between_blocks_or_at_a_field_edge(target, id, &projection);
            }
            let projection = project(document, target, &allowed);
            emitted_changes_are_declared_by_the_table(target, id, "entities and caption limit", &projection);
        }
    }
}

fn emitted_changes_are_declared_by_the_table(target: &Target, id: &str, profile: &str, projection: &Projection) {
    for change in &projection.changes {
        assert!(
            target.declares(change.feature, change.class, change.reason),
            "{} {id} ({profile}) emits undeclared ({}, {}, {})",
            target.name,
            change.feature.name(),
            change.class.name(),
            change.reason
        );
    }
}

#[test]
fn markdown_capabilities_match_native_text_and_reported_exceptions() {
    let catalog: Value = serde_json::from_str(&wire::targets()).unwrap();
    for name in ["slack-markdown", "slack-blocks", "discord-markdown", "discord-blocks"] {
        let target = target(name).unwrap();
        let entry = catalog["targets"].as_array().unwrap().iter().find(|entry| entry["name"] == name).unwrap();
        let features = entry["features"].as_array().unwrap();
        let render = |source: &str, text: &str| {
            let projection = project(&parse(source, &[]).unwrap(), target, &Facts::default());
            assert_eq!(projection.field(FieldName::Text).unwrap().text, text, "{name} {source}");
            projection.changes
        };
        let rule = |feature: Feature| features.iter().find(|rule| rule["feature"] == feature.name());
        let native = |source: &str, text: &str, constructs: &[Feature]| {
            assert!(render(source, text).is_empty(), "{name} {source}");
            for &feature in constructs {
                assert!(!target.handles(feature), "{name} {feature:?}");
                assert!(rule(feature).is_none(), "{name} {feature:?}");
            }
        };
        let fallback = |source: &str, text: &str, when: Option<When>| {
            let changes = render(source, text);
            assert!(!changes.is_empty(), "{name} {source}");
            for change in changes {
                let rule = rule(change.feature).unwrap();
                assert_eq!(rule["reason"], change.reason, "{name}");
                assert_eq!(rule["class"], change.class.name(), "{name}");
                if let Some(when) = when {
                    assert!(rule["conditions"].as_array().unwrap().iter().any(|condition| {
                        condition["when"] == when.name()
                            && condition["class"] == change.class.name()
                            && condition["reason"] == change.reason
                    }));
                }
            }
        };
        let list = "- a\n  1. b";
        native(list, list, &[Feature::BulletList, Feature::OrderedList, Feature::CompoundList]);
        fallback("~~~rs meta\nx\n~~~", "```rs\nx\n```", Some(When::Info));
        let table = "| a | b |\n| :--- | :--- |\n| c | d |";
        if name.starts_with("slack") {
            native(table, table, &[Feature::Table]);
            native("- [x] a", "- [x] a", &[Feature::TaskList]);
            native("> ---", "> ---", &[Feature::ThematicBreak]);
            native("> > b", "> > b", &[Feature::Blockquote]);
            fallback("::time[*a* **b** ~~c~~ `d`]{unix=1}", "<!date^1^{date_short} {time}|a b c d>", None);
        } else {
            fallback(table, "a | b\nc | d", None);
            fallback("- [x] a", "- [x] a", None);
            fallback("> ---", "> ———", None);
            fallback("> > b", "> b", Some(When::Nested));
            native(
                "*a* **b** ~~c~~ ++d++ ||e|| `f`",
                "*a* **b** ~~c~~ __d__ ||e|| `f`",
                &[
                    Feature::Emphasis,
                    Feature::Strong,
                    Feature::Strikethrough,
                    Feature::Underline,
                    Feature::Spoiler,
                    Feature::InlineCode,
                ],
            );
        }
    }
}

const CLOSED: [&str; 7] = ["blockquote", "pre", "table", "figure", "tg-slideshow", "tg-collage", "details"];
const OPENED: [&str; 13] = [
    "ul",
    "ol",
    "blockquote",
    "pre",
    "table",
    "figure",
    "tg-slideshow",
    "tg-collage",
    "details",
    "img",
    "video",
    "audio",
    "hr",
];

fn breaks_between_blocks(html: &str) -> Option<String> {
    let closed = CLOSED.iter().map(|tag| format!("</{tag}><br>"));
    let opened = OPENED.iter().map(|tag| format!("<br><{tag}"));
    let edges = [
        "/><br>",
        "<br><br><br>",
        "<li><br>",
        "<br></li>",
        "<blockquote><br>",
        "<br></blockquote>",
        "<br></td>",
        "<br></th>",
    ]
    .map(str::to_owned);
    if html.starts_with("<br>") || html.ends_with("<br>") {
        return Some("<br> at a field edge".to_owned());
    }
    closed.chain(opened).chain(edges).find(|pattern| html.contains(pattern.as_str()))
}

fn no_line_break_stands_between_blocks_or_at_a_field_edge(target: &Target, id: &str, projection: &Projection) {
    for field in &projection.fields {
        let text = &field.text;
        assert!(
            !text.starts_with(['\n', '\r']) && !text.trim_end_matches([' ', '\t']).ends_with(['\n', '\r']),
            "{} {id} {:?} starts or ends with a line break: {text:?}",
            target.name,
            field.name
        );
        if target.form.html().is_some_and(|form| form.blocks == HtmlBlocks::Rich) {
            assert_eq!(breaks_between_blocks(text), None, "{} {id} {:?}: {text}", target.name, field.name);
        }
    }
    for block in &projection.blocks {
        if let Block::Text(text) = block {
            assert!(
                !text.starts_with('\n') && !text.ends_with('\n') && !text.trim().is_empty(),
                "{} {id} text block {text:?}",
                target.name
            );
        }
    }
}
