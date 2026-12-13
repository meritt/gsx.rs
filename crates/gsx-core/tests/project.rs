use std::collections::HashSet;

use gsx_core::document::{Code, Details, Document, Error, Limit, Media, Range, parse};
use gsx_core::project::links::bluesky::{Autolink, autolinks};
use gsx_core::project::{
    Block, Boundary, Change, Class, Facts, Feature, FieldName, Format, MediaFact, MediaKind, Options, Overflow, Part,
    Placement, Projection, Slot, Style, Target, Unit, project, project_checked, project_with,
};
use gsx_core::serialize::serialize;
use gsx_core::targets::{TARGETS, target};

#[path = "support/timing.rs"]
mod timing;
use timing::{best, relative_cost, scales};

fn run(name: &str, markdown: &str, facts: &Facts) -> Projection {
    let document = parse(markdown, &[]).unwrap();
    project(&document, target(name).unwrap(), facts)
}

fn text(projection: &Projection, name: FieldName) -> &str {
    &projection.field(name).unwrap().text
}

const THREAD_DEFAULTS: Options = Options { search: None, maximum: None };
const WHITESPACE_FREE_SIZES: (usize, usize) = (6_000, 4);
const WHITESPACE_FREE_OPTIONS: Options = Options { search: None, maximum: Some(500) };
const THREAD_RUN_SIZES: (usize, usize) = (20_000, 4);
const TINY_PART_SIZES: (usize, usize) = (1_600, 8);
const WHITESPACE_FREE: [&str; 3] = ["http", "://", "www."];
const THREAD_PATTERNS: [&str; 3] = ["word ", "x", "One sentence here. "];
const TINY_PART_PATTERNS: [(&str, usize); 3] = [("word ", 1), ("x", 1), ("*a* https://example.com/c ", 30)];
const GIANT_WORD_SIZES: [usize; 2] = [16_000, 128_000];
const MASTODON_HEAVY_URL_SIZES: [usize; 2] = [200, 1_600];
const HASHTAG_SIZES: [usize; 2] = [16, 64];
const HASHTAG_TARGETS: [(&str, FieldName); 2] =
    [("instagram-plain", FieldName::Text), ("youtube-plain", FieldName::Description)];

fn repeat_pair(pattern: &str, (bytes, growth): (usize, usize)) -> [String; 2] {
    [1, growth].map(|scale| pattern.repeat(scale * (bytes / pattern.len())))
}

fn giant_word(size: usize) -> String {
    format!("{} y", "x".repeat(size))
}

fn heavy_urls(count: usize) -> String {
    "word https://example.com/c ".repeat(count)
}

fn capped_hashtags(paragraphs: usize) -> String {
    vec!["#a *b* ".repeat(200); paragraphs].join("\n\n")
}

fn thread_facts() -> Facts<'static> {
    Facts { overflow: Overflow::Thread, ..Facts::default() }
}

fn mastodon_heavy_url_facts() -> Facts<'static> {
    Facts { characters_reserved_per_url: Some(u32::MAX), ..thread_facts() }
}

fn thread_targets() -> impl Iterator<Item = &'static Target> {
    TARGETS.iter().copied().filter(|target| target.threads())
}

fn check_thread(
    document: &Document,
    target: &'static Target,
    facts: &Facts,
    options: &Options,
    minimum_parts: usize,
) -> Projection {
    let projection = project_with(document, target, facts, options);
    assert!(projection.parts.len() >= minimum_parts, "{} split into {} parts", target.name, projection.parts.len());
    assert_eq!(projection.fields, projection.parts[0].fields, "{}", target.name);
    let mut end = 0;
    let document_end = document.end().offset;
    for (index, part) in projection.parts.iter().enumerate() {
        assert!(end <= part.range.start && part.range.start < part.range.end, "{} part {index}", target.name);
        assert!(part.range.end <= document_end, "{} part {index}", target.name);
        assert_eq!(part.boundary.is_some(), index + 1 < projection.parts.len(), "{} part {index}", target.name);
        assert!(!part.fields[0].text.is_empty(), "{} part {index}", target.name);
        for measurement in &part.measurements {
            assert!(
                measurement.maximum.is_none_or(|maximum| measurement.value <= maximum),
                "{} part {index}: {measurement:?}",
                target.name
            );
        }
        end = part.range.end;
    }
    projection
}

fn measure_projections(
    documents: &[Document; 2],
    target: &'static Target,
    facts: &Facts,
    options: &Options,
    factor: u32,
    case: &str,
) {
    let [small, large] = documents.each_ref().map(|document| best(|| project_with(document, target, facts, options)));
    assert!(
        scales(small, large, factor),
        "{} {case}: {small:?} for {} bytes, {large:?} for {} bytes (limit {factor}x)",
        target.name,
        documents[0].text().len(),
        documents[1].text().len()
    );
}

#[test]
fn projects_long_whitespace_free_runs() {
    for pattern in WHITESPACE_FREE {
        for markdown in repeat_pair(pattern, WHITESPACE_FREE_SIZES) {
            let document = parse(&markdown, &[]).unwrap();
            for target in TARGETS {
                let projection = project_with(&document, target, &Facts::default(), &WHITESPACE_FREE_OPTIONS);
                let field = projection.fields.iter().find(|field| !field.text.is_empty());
                let block = projection.blocks.iter().find_map(|block| match block {
                    Block::Text(text) => Some(text.as_str()),
                    _ => None,
                });
                let rendered = field.map(|field| field.text.as_str()).or(block).unwrap_or_default();
                assert!(rendered == "…" || rendered.starts_with(pattern), "{} {pattern:?}", target.name);
                for change in projection.changes.iter().filter(|change| change.truncated.is_some()) {
                    let range = change.range.unwrap();
                    assert!(range.start < range.end && range.end <= markdown.len() as u32, "{}", target.name);
                }
            }
        }
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_projects_whitespace_free_runs() {
    for pattern in WHITESPACE_FREE.into_iter().chain(["xwww."]) {
        let documents = repeat_pair(pattern, WHITESPACE_FREE_SIZES).map(|markdown| parse(&markdown, &[]).unwrap());
        for target in TARGETS {
            measure_projections(&documents, target, &Facts::default(), &WHITESPACE_FREE_OPTIONS, 10, pattern);
        }
    }
}

#[test]
fn threads_split_long_runs_at_output_boundaries() {
    for pattern in THREAD_PATTERNS {
        for markdown in repeat_pair(pattern, THREAD_RUN_SIZES) {
            let document = parse(&markdown, &[]).unwrap();
            for target in thread_targets() {
                let projection = check_thread(&document, target, &thread_facts(), &THREAD_DEFAULTS, 2);
                for part in &projection.parts {
                    assert_eq!(part.fields[0].text, document.source(part.range).trim(), "{}", target.name);
                }
                let joined: String = projection.parts.iter().map(|part| part.fields[0].text.as_str()).collect();
                assert!(joined.bytes().filter(|byte| *byte != b' ').eq(markdown.bytes().filter(|byte| *byte != b' ')));
            }
        }
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_splits_threads() {
    for pattern in THREAD_PATTERNS {
        let documents = repeat_pair(pattern, THREAD_RUN_SIZES).map(|markdown| parse(&markdown, &[]).unwrap());
        for target in thread_targets() {
            measure_projections(&documents, target, &thread_facts(), &THREAD_DEFAULTS, 10, pattern);
        }
    }
}

#[test]
fn threads_split_into_tiny_parts_within_the_limit() {
    for (pattern, maximum) in TINY_PART_PATTERNS {
        let options = Options { search: None, maximum: Some(maximum) };
        for markdown in repeat_pair(pattern, TINY_PART_SIZES) {
            let document = parse(&markdown, &[]).unwrap();
            for target in thread_targets() {
                let projection = check_thread(&document, target, &thread_facts(), &options, 51);
                if maximum == 1 {
                    let output: String = projection.parts.iter().map(|part| part.fields[0].text.as_str()).collect();
                    assert!(output.bytes().eq(markdown.bytes().filter(|byte| *byte != b' ')), "{}", target.name);
                }
            }
        }
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_splits_threads_of_tiny_parts() {
    for (pattern, maximum) in TINY_PART_PATTERNS {
        let options = Options { search: None, maximum: Some(maximum) };
        let documents = repeat_pair(pattern, TINY_PART_SIZES).map(|markdown| parse(&markdown, &[]).unwrap());
        for target in thread_targets() {
            measure_projections(&documents, target, &thread_facts(), &options, 16, pattern);
        }
    }
}

#[test]
fn threads_cut_giant_words_at_grapheme_boundaries() {
    for size in GIANT_WORD_SIZES {
        let markdown = giant_word(size);
        let document = parse(&markdown, &[]).unwrap();
        for target in thread_targets() {
            let projection = check_thread(&document, target, &thread_facts(), &THREAD_DEFAULTS, 2);
            let name = target.name;
            let mut previous_end = 0;
            for (index, part) in projection.parts.iter().enumerate() {
                let (start, end) = (part.range.start as usize, part.range.end as usize);
                assert!(markdown[previous_end..start].bytes().all(|byte| byte == b' '), "{name} {size} part {index}");
                assert_eq!(part.fields[0].text, markdown[start..end].trim(), "{name} {size} part {index}");
                let boundary = if index + 1 == projection.parts.len() {
                    None
                } else if end < size {
                    Some(Boundary::Grapheme)
                } else {
                    Some(Boundary::Word)
                };
                assert_eq!(part.boundary, boundary, "{name} {size} part {index}");
                previous_end = end;
            }
            assert_eq!(previous_end, markdown.len(), "{name} {size}");

            if name == "x-plain" {
                let limit = target
                    .limits
                    .iter()
                    .find(|limit| limit.field == FieldName::Text && limit.unit == Unit::XWeighted)
                    .unwrap();
                let capacity = limit.maximum(&gsx_core::measure::Facts::default()).unwrap() as usize;
                assert_eq!(projection.parts.len(), markdown.len().div_ceil(capacity), "{name} {size}");
                for (index, part) in projection.parts.iter().enumerate() {
                    let start = index * capacity;
                    let end = (start + capacity).min(markdown.len());
                    assert_eq!(
                        (part.range.start as usize, part.range.end as usize),
                        (start, end),
                        "{name} {size} part {index}"
                    );
                }
            }
        }
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_cuts_giant_words_in_threads() {
    let documents = GIANT_WORD_SIZES.map(|size| parse(&giant_word(size), &[]).unwrap());
    for target in thread_targets() {
        measure_projections(&documents, target, &thread_facts(), &THREAD_DEFAULTS, 16, "giant word");
    }
}

const HEAVY_URL_OPTIONS: Options = Options { search: None, maximum: Some(1_000_000) };

#[test]
fn threads_split_heavy_urls_even_with_a_large_maximum() {
    for size in MASTODON_HEAVY_URL_SIZES {
        let target = target("mastodon-plain").unwrap();
        let document = parse(&heavy_urls(size), &[]).unwrap();
        let projection = check_thread(&document, target, &mastodon_heavy_url_facts(), &HEAVY_URL_OPTIONS, 51);
        let joined: String = projection.parts.iter().map(|part| part.fields[0].text.as_str()).collect();
        assert_eq!(joined.matches("word").count(), size);
        assert_eq!(joined.matches('…').count(), size);
        assert_eq!(projection.parts.last().unwrap().range.end as usize, document.text().trim_end().len());
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_splits_threads_with_a_large_maximum() {
    let documents = MASTODON_HEAVY_URL_SIZES.map(|size| parse(&heavy_urls(size), &[]).unwrap());
    measure_projections(
        &documents,
        target("mastodon-plain").unwrap(),
        &mastodon_heavy_url_facts(),
        &HEAVY_URL_OPTIONS,
        16,
        "heavy URLs",
    );
}

#[test]
fn projects_long_runs_with_capped_hashtags() {
    for size in HASHTAG_SIZES {
        let markdown = capped_hashtags(size);
        for (name, field) in HASHTAG_TARGETS {
            let projection = run(name, &markdown, &Facts::default());
            assert!(projection.changes.iter().any(|change| change.feature == Feature::Hashtag), "{name}");
            let measured =
                projection.measurements.iter().find(|item| item.field == field && item.unit == Unit::Hashtags).unwrap();
            assert!(measured.value > 0 && measured.value <= measured.maximum.unwrap(), "{name}");
            assert!(text(&projection, field).starts_with("#a b "), "{name}");
        }
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_projects_capped_hashtags() {
    let documents = HASHTAG_SIZES.map(|size| parse(&capped_hashtags(size), &[]).unwrap());
    for (name, _) in HASHTAG_TARGETS {
        measure_projections(&documents, target(name).unwrap(), &Facts::default(), &Options::default(), 10, "hashtags");
    }
}

fn project_growth(inputs: [&str; 2], name: &str, facts: &Facts) -> f64 {
    let documents = inputs.map(|markdown| parse(markdown, &[]).unwrap());
    let target = target(name).unwrap();
    relative_cost(inputs.map(str::len), |side| project(&documents[side], target, facts))
}

const BLUESKY: &str = "bluesky-entities";
const PAREN_SIZES: [usize; 2] = [16_000, 64_000];

fn bluesky_link_tail(tail: &str, times: usize) -> String {
    format!("https&#58;//a{} x", tail.repeat(times))
}

#[test]
fn strips_closing_parentheses_after_bluesky_links() {
    let projection = run(BLUESKY, &bluesky_link_tail(")", 8), &Facts::default());
    let field = projection.field(FieldName::Text).unwrap();
    let [entity] = field.entities.as_slice() else { panic!("expected one link") };
    assert_eq!((entity.style, entity.value.as_deref()), (Style::Link, Some("https://a/")));
    assert_eq!((entity.range.start, entity.range.end), (0, 9));

    for size in PAREN_SIZES {
        let markdown = bluesky_link_tail(")", size);
        let projection = run(BLUESKY, &markdown, &Facts::default());
        let field = projection.field(FieldName::Text).unwrap();
        assert!(field.text.ends_with('…') && field.text.len() <= 302, "{size}");
        assert_eq!(
            autolinks(&markdown.replace("&#58;", ":")),
            [Autolink::Link { range: 0..9, uri: "https://a/".to_owned() }]
        );
    }
    let projection = run(BLUESKY, &bluesky_link_tail("a", PAREN_SIZES[1]), &Facts::default());
    assert_eq!(projection.field(FieldName::Text).unwrap().entities, []);
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_strips_closing_parentheses_after_bluesky_links() {
    let facts = Facts::default();
    let [small, large] = PAREN_SIZES.map(|size| bluesky_link_tail(")", size));
    let letters = bluesky_link_tail("a", PAREN_SIZES[1]);
    let growth = project_growth([&small, &large], BLUESKY, &facts);
    let ratio = project_growth([&letters, &large], BLUESKY, &facts);
    assert!(growth <= 2.5, "closing parentheses cost {growth:.1} times more per byte at four times the size");
    assert!(ratio <= 2.0, "closing parentheses cost {ratio:.1} times more per byte than letters");
}

const BLUESKY_MARKERS: [(&str, &str, Style); 2] = [("tags", "#a", Style::Tag), ("mentions", "@a.bc", Style::Mention)];
const BLUESKY_MARKER_SIZES: [usize; 2] = [2_000, 8_000];

fn bluesky_link_markers(marker: &str, count: usize) -> String {
    format!("https&#58;//a.co {marker} ").repeat(count)
}

fn bluesky_unlinked_markers(marker: &str) -> String {
    format!("a.co {marker} ").repeat(BLUESKY_MARKER_SIZES[1] * (17 + marker.len()) / (5 + marker.len() + 1))
}

#[test]
fn detects_bluesky_tags_and_mentions_after_links() {
    for (name, marker, style) in BLUESKY_MARKERS {
        let [small, large] = BLUESKY_MARKER_SIZES.map(|size| bluesky_link_markers(marker, size));
        for (markdown, linked) in [(small, true), (large, true), (bluesky_unlinked_markers(marker), false)] {
            let projection = run(BLUESKY, &markdown, &Facts::default());
            let field = projection.field(FieldName::Text).unwrap();
            assert_eq!(field.entities.iter().any(|entity| entity.style == Style::Link), linked, "{name}");
            let mut markers = field.entities.iter().filter(|entity| entity.style == style).peekable();
            assert!(markers.peek().is_some(), "{name}, linked {linked}");
            for entity in markers {
                assert_eq!(&field.text[entity.range.start as usize..entity.range.end as usize], marker);
            }
        }
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_checks_bluesky_tags_and_mentions_against_links() {
    let facts = Facts::default();
    for (name, marker, _) in BLUESKY_MARKERS {
        let [small, large] = BLUESKY_MARKER_SIZES.map(|size| bluesky_link_markers(marker, size));
        let unlinked = bluesky_unlinked_markers(marker);
        let growth = project_growth([&small, &large], BLUESKY, &facts);
        let ratio = project_growth([&unlinked, &large], BLUESKY, &facts);
        assert!(growth <= 2.5, "{name} after links cost {growth:.1} times more per byte at four times the size");
        assert!(ratio <= 2.0, "{name} after links cost {ratio:.1} times more per byte than without links");
    }
}

const TELEGRAM_ENTITY_SIZES: [usize; 2] = [10, 40];

fn telegram_entity_paragraphs(times: usize) -> String {
    format!("{}\n\n", "*a* ".repeat(200)).repeat(times)
}

#[test]
fn caps_telegram_entities_and_preserves_their_ranges() {
    let facts = Facts { entities_allowed: true, ..Facts::default() };
    for size in [1, TELEGRAM_ENTITY_SIZES[0], TELEGRAM_ENTITY_SIZES[1]] {
        let projection = run("telegram-entities", &telegram_entity_paragraphs(size), &facts);
        let field = projection.field(FieldName::Text).unwrap();
        assert_eq!(field.entities.len(), 100);
        for (index, entity) in field.entities.iter().enumerate() {
            assert_eq!(entity.style, Style::Italic);
            assert_eq!((entity.range.start, entity.range.end), ((2 * index) as u32, (2 * index + 1) as u32));
            assert_eq!(&field.text[entity.range.start as usize..entity.range.end as usize], "a");
        }
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_caps_telegram_entities() {
    let facts = Facts { entities_allowed: true, ..Facts::default() };
    let inputs = TELEGRAM_ENTITY_SIZES.map(telegram_entity_paragraphs);
    let growth = project_growth(inputs.each_ref().map(String::as_str), "telegram-entities", &facts);
    assert!(growth <= 2.5, "capped entities cost {growth:.1} times more per byte at four times the size");
}

const ALT_SIZES: [usize; 2] = [4096, 65_536];
const ALT_PLACEMENTS: usize = 2000;

fn repeated_alt_markdown() -> String {
    "::media{id=\"m\"}\n\nText.\n\n".repeat(ALT_PLACEMENTS)
}

fn image_item(alt: &str, inline: bool) -> MediaFact<'_> {
    MediaFact { id: "m", format: Format::Image, alt: Some(alt), spoiler: false, inline }
}

fn image_facts<'a>(items: &'a [MediaFact<'a>]) -> Facts<'a> {
    Facts { media: Some(MediaKind::Image), media_count: 1, items: Some(items), ..Facts::default() }
}

fn long_alt(length: usize) -> String {
    "word ".repeat(length / 5)
}

#[test]
fn alt_prefers_nearby_word_boundaries_and_keeps_whole_graphemes() {
    let prefix = format!("A {}ab", "🦊".repeat(15));
    let long = format!("{prefix}e\u{301}nd");
    for (alt, limit, expected) in [
        ("Red fox, asleep", 11, "Red fox…"),
        ("#abc#defghijklmnop", 5, "#abc…"),
        ("#abc\u{d4e}#defghijklmnop", 5, "…"),
        ("#abc\u{d4e}#def\u{d4e}#ghijklmnop", 10, "…"),
        ("Red https://a.com/\u{600}, asleep", 21, "Red https://a.com/ …"),
        ("Red fox! Run", 8, "Red fox…"),
        ("Red fox! Run", 9, "Red fox!…"),
        (&long, 19, "A…"),
        (&long, 21, &format!("{prefix}…")),
        ("Red \u{600}, asleep", 9, "Red…"),
        ("Red \u{600} asleep", 9, "Red…"),
        ("Red blue\u{600}, asleep", 9, "Red…"),
        ("Red blue\u{600} asleep", 9, "Red…"),
        ("Red\u{600}\u{600}, asleep", 9, "Red…"),
        ("Red \u{600},\u{600} asleep", 9, "Red…"),
        ("Red \u{600},", 6, "Red \u{600},"),
    ] {
        let items = [image_item(alt, false)];
        let facts = Facts { description_limit: Some(limit), ..image_facts(&items) };
        let projection = run("mastodon-plain", "Photo", &facts);
        assert_eq!(projection.items[0].alt.as_deref(), Some(expected), "{alt} at {limit}");
        let measured = projection.measurements.iter().find(|m| m.field == FieldName::Alt).unwrap();
        assert_eq!(
            (measured.unit, measured.value, measured.maximum),
            (Unit::CodePoints, expected.chars().count(), Some(limit as usize))
        );
    }
}

#[test]
fn bluesky_alt_fits_both_grapheme_and_byte_limits() {
    let emoji = "👩‍💻";
    let fitting_emoji = (20_000 - "…".len()) / emoji.len();
    for (grapheme, kept) in [("e\u{301}", 1999), (emoji, fitting_emoji)] {
        let alt = grapheme.repeat(2001);
        let items = [image_item(&alt, false)];
        let projection = run(BLUESKY, "Photo", &image_facts(&items));
        let expected = format!("{}…", grapheme.repeat(kept));
        assert_eq!(projection.items[0].alt.as_deref(), Some(expected.as_str()));
    }
}

#[test]
fn fits_alt_for_every_placement() {
    let document = parse(&repeated_alt_markdown(), &[]).unwrap();
    for length in ALT_SIZES {
        let alt = long_alt(length);
        let items = [image_item(&alt, true)];
        let projection = project(&document, target("discord-blocks").unwrap(), &image_facts(&items));
        let placed = projection.blocks.iter().filter_map(|block| match block {
            Block::Media { items, .. } => Some(items.as_slice()),
            _ => None,
        });
        let expected = format!("{}…", alt[..1023].rsplit_once(' ').unwrap().0);
        for items in placed.clone() {
            let [item] = items else { panic!("expected one image per placement") };
            assert_eq!(item.alt.as_deref(), Some(expected.as_str()));
        }
        assert_eq!(placed.count(), ALT_PLACEMENTS);
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_fits_repeatedly_placed_alt() {
    let markdown = repeated_alt_markdown();
    let document = parse(&markdown, &[]).unwrap();
    let target = target("discord-blocks").unwrap();
    let alts = ALT_SIZES.map(long_alt);
    let items = alts.each_ref().map(|alt| [image_item(alt, true)]);
    let facts = items.each_ref().map(|items| image_facts(items));
    let growth = relative_cost([markdown.len(); 2], |side| project(&document, target, &facts[side]));
    assert!(growth <= 3.0, "placements cost {growth:.1} times more with a sixteen times longer alt");
}

const RICH_CAPTIONS: [usize; 2] = [500, 2000];
const ADJACENT_RICH_CAPTIONS: [usize; 2] = [1875, 15_000];

fn rich_caption_markdown(figures: usize) -> String {
    "::media{id=\"m\"}\n\n".repeat(figures) + &"a ".repeat(20000)
}

fn adjacent_rich_captions(figures: usize) -> String {
    "::media{id=\"m\"}\n".repeat(figures)
}

#[test]
fn renders_rich_captions_on_growing_inputs() {
    let items = [image_item("b", false)];
    let facts = image_facts(&items);
    for (markdown, figures) in [3]
        .into_iter()
        .chain(RICH_CAPTIONS)
        .map(|count| (rich_caption_markdown(count), count))
        .chain(ADJACENT_RICH_CAPTIONS.map(|count| (adjacent_rich_captions(count), count)))
    {
        let projection = run("telegram-html-rich", &markdown, &facts);
        let body = text(&projection, FieldName::Text);
        assert_eq!(body.matches("<figcaption>b</figcaption>").count(), figures);
        assert_eq!(body.matches("<img src=\"media:m\"/>").count(), figures);
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_measures_rich_captions() {
    let items = [image_item("b", false)];
    let facts = image_facts(&items);
    for (shape, sizes, maximum, name) in [
        (rich_caption_markdown as fn(usize) -> String, RICH_CAPTIONS, 2.0, "captions"),
        (adjacent_rich_captions, ADJACENT_RICH_CAPTIONS, 1.6, "figure markup"),
    ] {
        let documents = sizes.map(|figures| parse(&shape(figures), &[]).unwrap());
        let target = target("telegram-html-rich").unwrap();
        let growth = relative_cost(sizes, |side| project(&documents[side], target, &facts));
        assert!(
            growth <= maximum,
            "{name} costs {growth:.1} times more per figure at {} times the figures",
            sizes[1] / sizes[0]
        );
    }
}

fn reasons(projection: &Projection) -> Vec<(Class, Feature, &'static str)> {
    projection.changes.iter().map(|change| (change.class, change.feature, change.reason)).collect()
}

#[test]
fn link_with_href_label_becomes_bare_url() {
    let projection = run("x-plain", "[https://example.com](https://example.com)", &Facts::default());
    assert_eq!(text(&projection, FieldName::Text), "https://example.com/");
    assert_eq!(reasons(&projection), [(Class::Approximated, Feature::Link, "link_bare_url")]);
}

#[test]
fn link_with_other_label_keeps_label_and_destination() {
    let projection = run("x-plain", "[site](https://example.com)", &Facts::default());
    assert_eq!(text(&projection, FieldName::Text), "site (https://example.com/)");
    assert_eq!(reasons(&projection), [(Class::TextualFallback, Feature::Link, "link_destination_as_text")]);
}

#[test]
fn tiktok_photo_takes_title_from_heading() {
    let facts = Facts { media: Some(MediaKind::Image), media_count: 1, ..Facts::default() };
    let projection = run("tiktok-plain", "# Trip\n\nDay one", &facts);
    assert_eq!(text(&projection, FieldName::Title), "Trip");
    assert_eq!(text(&projection, FieldName::Text), "Day one");
    assert!(reasons(&projection).contains(&(Class::Approximated, Feature::Heading, "heading_became_title")));
}

#[test]
fn discarded_title_suffix_stops_before_the_retained_body() {
    let document = parse(&format!("# {}\n\nBody", "x".repeat(101)), &[]).unwrap();
    let facts = Facts { media: Some(MediaKind::Image), ..Facts::default() };
    let cuts = [("youtube-plain", FieldName::Description, 99), ("tiktok-plain", FieldName::Text, 89)].map(
        |(name, body, kept)| {
            let projection = project(&document, target(name).unwrap(), &facts);
            let cut = projection.changes.iter().find(|c| c.reason == "text_truncated").unwrap();
            assert_eq!(text(&projection, body), "Body");
            assert_eq!(text(&projection, FieldName::Title), format!("{}…", "x".repeat(kept)));
            assert!(cut.truncated.unwrap().exact);
            (cut.field, cut.range.unwrap())
        },
    );
    assert_eq!(
        cuts,
        [(FieldName::Title, Range { start: 101, end: 103 }), (FieldName::Title, Range { start: 91, end: 103 })]
    );
}

#[test]
fn tiktok_photo_moves_first_line_into_title() {
    let facts = Facts { media: Some(MediaKind::Image), media_count: 1, ..Facts::default() };
    let projection = run("tiktok-plain", "Trip\nDay one", &facts);
    assert_eq!(text(&projection, FieldName::Title), "Trip");
    assert_eq!(text(&projection, FieldName::Text), "Day one");
}

#[test]
fn tiktok_video_has_no_title() {
    let facts = Facts { media: Some(MediaKind::Video), media_count: 1, ..Facts::default() };
    let projection = run("tiktok-plain", "Trip\nDay one", &facts);
    assert!(projection.field(FieldName::Title).is_none());
    assert_eq!(text(&projection, FieldName::Text), "Trip\nDay one");
}

#[test]
fn youtube_explicit_title_over_limit_is_blocked() {
    let title = "a".repeat(101);
    let facts = Facts { title: Some(&title), ..Facts::default() };
    let projection = run("youtube-plain", "Body", &facts);
    let blocked: Vec<_> = projection.changes.iter().filter(|change| change.class == Class::Blocked).collect();
    assert_eq!(blocked.len(), 1);
    assert_eq!(blocked[0].field, FieldName::Title);
    assert_eq!(blocked[0].code().as_deref(), Some("TITLE_TOO_LONG"));
}

#[test]
fn youtube_counts_hashtags_across_title_and_description() {
    let tags = |prefix: &str, count: usize| (0..count).map(|i| format!("#{prefix}{i}")).collect::<Vec<_>>().join(" ");
    let hashtags = |projection: &Projection, field| {
        let measured = projection.measurements.iter().find(|m| m.field == field && m.unit == Unit::Hashtags).unwrap();
        (measured.value, measured.maximum)
    };
    let title = tags("t", 10);
    let facts = Facts { title: Some(&title), ..Facts::default() };
    let projection = run("youtube-plain", &tags("d", 55), &facts);
    assert_eq!(text(&projection, FieldName::Title), title);
    let words = (50..55).map(|i| format!("d{i}")).collect::<Vec<_>>().join(" ");
    assert_eq!(text(&projection, FieldName::Description), format!("{} {words}", tags("d", 50)));
    assert_eq!(hashtags(&projection, FieldName::Title), (10, Some(60)));
    assert_eq!(hashtags(&projection, FieldName::Description), (60, Some(60)));
    let capped: Vec<_> = projection.changes.iter().filter(|change| change.feature == Feature::Hashtag).collect();
    assert_eq!(capped.len(), 1);
    assert_eq!(capped[0].field, FieldName::Description);
    let truncated = capped[0].truncated.unwrap();
    assert_eq!((truncated.unit, truncated.maximum, truncated.value), (Unit::Hashtags, 60, 65));

    let projection = run("youtube-plain", &format!("{}\n\n{}", tags("t", 2), tags("d", 60)), &Facts::default());
    assert_eq!(text(&projection, FieldName::Title), tags("t", 2));
    assert_eq!(measure_markers(text(&projection, FieldName::Description)), 58);
    assert_eq!(hashtags(&projection, FieldName::Description), (60, Some(60)));

    let projection = run("youtube-plain", &format!("# {}\n\n{}", tags("t", 3), tags("d", 57)), &Facts::default());
    assert_eq!(text(&projection, FieldName::Title), tags("t", 3));
    assert_eq!(measure_markers(text(&projection, FieldName::Description)), 57);
    assert!(projection.changes.iter().all(|change| change.feature != Feature::Hashtag));
}

fn measure_markers(text: &str) -> usize {
    text.split_whitespace().filter(|word| word.starts_with('#')).count()
}

#[test]
fn empty_document_is_blocked_once() {
    for target in TARGETS {
        let document = parse("", &[]).unwrap();
        let projection = project(&document, target, &Facts::default());
        let blocked: Vec<_> = projection.changes.iter().filter(|change| change.class == Class::Blocked).collect();
        assert_eq!(blocked.len(), 1, "{}", target.name);
        assert_eq!(blocked[0].code().as_deref(), Some("TEXT_EMPTY"), "{}", target.name);
    }
}

#[test]
fn mastodon_counts_entities_in_the_content_warning_when_fitting_the_body() {
    for (warning, maximum) in [("😀 https://example.com ", 15), ("😀 @bob@test ", 10)] {
        let facts = Facts {
            spoiler_text: Some(warning),
            characters_reserved_per_url: Some(9),
            max_characters: Some(maximum),
            ..Facts::default()
        };
        let exact = run("mastodon-plain", "abc", &facts);
        assert_eq!(text(&exact, FieldName::Text), "abc");
        assert_eq!(exact.measurements[0].value, maximum as usize);
        let fitted = run("mastodon-plain", "abcd", &facts);
        assert_eq!(text(&fitted, FieldName::Text), "ab…");
        assert_eq!(fitted.measurements[0].value, maximum as usize);
        let change = fitted.changes.iter().find(|change| change.reason == "text_truncated").unwrap();
        assert_eq!(source("abcd", change.range.unwrap()), "cd");
    }
}

#[test]
fn mastodon_limit_follows_instance_fact() {
    let facts = Facts { max_characters: Some(12), ..Facts::default() };
    let projection = run("mastodon-plain", "one two three four five", &facts);
    let measurement = projection.measurements.iter().find(|item| item.field == FieldName::Text).unwrap();
    assert_eq!(measurement.maximum, Some(12));
    assert!(measurement.value <= 12);
    assert!(text(&projection, FieldName::Text).ends_with('…'));
    assert!(reasons(&projection).contains(&(Class::Approximated, Feature::Text, "text_truncated")));
}

#[test]
fn x_reports_the_original_long_url_weight_separately_from_the_fitted_text() {
    let url = format!("https://example.com/{}", "a".repeat(550));
    assert_eq!(url.len(), 570);
    let projection = |maximum| run("x-plain", &url, &Facts { max_characters: Some(maximum), ..Facts::default() });

    let exact = projection(23);
    assert_eq!(text(&exact, FieldName::Text), url);
    assert_eq!((exact.measurements[0].value, exact.measurements[0].maximum), (23, Some(23)));
    assert!(!exact.changes.iter().any(|change| change.feature == Feature::Text));

    let fitted = projection(3);
    assert!(!fitted.is_blocked());
    assert_eq!(text(&fitted, FieldName::Text), "…");
    assert_eq!((fitted.measurements[0].value, fitted.measurements[0].maximum), (2, Some(3)));
    let change = fitted.changes.iter().find(|change| change.reason == "text_truncated").unwrap();
    let truncated = change.truncated.unwrap();
    assert_eq!((truncated.unit, truncated.value, truncated.maximum), (Unit::XWeighted, 23, 3));
    assert_eq!(source(&url, change.range.unwrap()), url);

    let blocked = projection(0);
    assert!(reasons(&blocked).contains(&(Class::Blocked, Feature::Text, "text_too_long")));
    assert_eq!(text(&blocked, FieldName::Text), url);
    assert_eq!((blocked.measurements[0].value, blocked.measurements[0].maximum), (23, Some(0)));
}

#[test]
fn x_fits_past_a_full_url_across_outline_chunks() {
    let prefix = "word ".repeat(8);
    let url = format!("https://example.com/{}", "a".repeat(4000));
    let markdown = format!("{prefix}<{url}>{}", " word".repeat(128));
    let fitted = run("x-plain", &markdown, &Facts { max_characters: Some(80), ..Facts::default() });

    assert!(!fitted.is_blocked());
    let field = fitted.field(FieldName::Text).unwrap();
    assert_eq!(field.text, format!("{prefix}{url} word word word…"));
    let [link] = field.links.as_slice() else { panic!("expected one complete link") };
    assert_eq!(source(&field.text, *link), url);
    assert_eq!((fitted.measurements[0].value, fitted.measurements[0].maximum), (80, Some(80)));
    let change = fitted.changes.iter().find(|change| change.reason == "text_truncated").unwrap();
    let truncated = change.truncated.unwrap();
    assert_eq!((truncated.unit, truncated.value, truncated.maximum, truncated.exact), (Unit::XWeighted, 703, 80, true));
    let tail = " word".repeat(125);
    let end = markdown.encode_utf16().count();
    let start = end - tail.encode_utf16().count();
    let range = change.range.unwrap();
    assert_eq!((range.start as usize, range.end as usize), (start, end));
    assert_eq!(source(&markdown, range), tail);
}

#[test]
fn mastodon_fits_against_the_full_weight_before_reporting_measurements() {
    let url = "https://example.com/";
    let max = u32::MAX as usize;
    let facts =
        Facts { max_characters: Some(u32::MAX), characters_reserved_per_url: Some(u32::MAX), ..Facts::default() };
    let exact = run("mastodon-plain", url, &facts);
    assert_eq!(text(&exact, FieldName::Text), url);
    assert_eq!((exact.measurements[0].value, exact.measurements[0].maximum), (max, Some(max)));
    assert!(!exact.changes.iter().any(|change| change.feature == Feature::Text));

    for excess in [".", " a"] {
        let input = format!("{url}{excess}");
        let fitted = run("mastodon-plain", &input, &facts);
        assert!(!fitted.is_blocked());
        assert_eq!(text(&fitted, FieldName::Text), "…", "{input}");
        assert_eq!((fitted.measurements[0].value, fitted.measurements[0].maximum), (1, Some(max)));
        let change = fitted.changes.iter().find(|change| change.reason == "text_truncated").unwrap();
        let truncated = change.truncated.unwrap();
        assert_eq!((truncated.unit, truncated.value, truncated.maximum), (Unit::MastodonWeighted, u32::MAX, u32::MAX));
        assert_eq!(source(&input, change.range.unwrap()), input);
    }

    let zero = Facts { max_characters: Some(0), characters_reserved_per_url: Some(0), ..Facts::default() };
    let free_url = run("mastodon-plain", url, &zero);
    assert!(!free_url.is_blocked());
    assert_eq!(text(&free_url, FieldName::Text), url);
    assert_eq!((free_url.measurements[0].value, free_url.measurements[0].maximum), (0, Some(0)));
    let blocked = run("mastodon-plain", &format!("{url} a"), &zero);
    assert!(reasons(&blocked).contains(&(Class::Blocked, Feature::Text, "text_too_long")));
    assert_eq!((blocked.measurements[0].value, blocked.measurements[0].maximum), (2, Some(0)));
}

#[test]
fn mastodon_threads_measure_each_part_joined_to_the_warning() {
    for (warning, body, maximum, reserved, expected) in [
        ("CW \u{600} ", "\u{301}a b", 5, 0, [("\u{301}a", 5), ("b", 5)]),
        ("CW https://a.co ", "\u{301}a b", 5, 0, [("\u{301}a", 5), ("b", 5)]),
        ("CW https://a.co?x=\u{a0}", "foo abc", 4, 0, [("foo", 3), ("abc", 3)]),
        ("C ", "https://example.com/ a b", u32::MAX, u32::MAX, [("…", 3), ("a b", 5)]),
    ] {
        let facts = Facts {
            spoiler_text: Some(warning),
            max_characters: Some(maximum),
            characters_reserved_per_url: Some(reserved),
            ..thread_facts()
        };
        let projection = run("mastodon-plain", body, &facts);
        assert!(!projection.is_blocked());
        let parts = projection.parts.iter().map(|part| (part.fields[0].text.as_str(), part.measurements[0].value));
        assert_eq!(parts.collect::<Vec<_>>(), expected, "{warning:?}");
    }
}

#[test]
fn mastodon_thread_prefixes_compare_the_full_weight() {
    let url = "https://example.com/";
    let input = format!("{url} a b");
    let facts = Facts {
        max_characters: Some(u32::MAX),
        characters_reserved_per_url: Some(u32::MAX),
        overflow: Overflow::Thread,
        ..Facts::default()
    };
    let projection = run("mastodon-plain", &input, &facts);
    assert!(!projection.is_blocked());
    let [first, second] = projection.parts.as_slice() else { panic!("expected two fitting parts") };
    assert_eq!(first.fields[0].text, url);
    assert_eq!(second.fields[0].text, "a b");
    assert_eq!(first.measurements[0].value, u32::MAX as usize);
    assert_eq!(second.measurements[0].value, 3);
    assert_eq!(projection.measurements, first.measurements);
}

#[test]
fn instagram_publishes_alt_for_images_only() {
    let long = "a".repeat(1001);
    let item = |id, format| MediaFact { id, format, alt: Some(&long), spoiler: false, inline: false };
    let items = [item("i", Format::Image), item("g", Format::Gif), item("v", Format::Video), item("a", Format::Audio)];
    let facts = Facts { media: Some(MediaKind::Image), media_count: 4, items: Some(&items), ..Facts::default() };
    let projection = run("instagram-plain", "Look", &facts);
    let image = projection.items[0].alt.as_deref().unwrap();
    assert_eq!((image.chars().count(), image.ends_with('…')), (1000, true));
    assert!(projection.items[1..].iter().all(|item| item.alt.is_none()));
    let alt: Vec<_> = projection
        .changes
        .iter()
        .filter(|change| change.field == FieldName::Alt)
        .map(|change| (change.class, change.reason, change.slot.unwrap().item))
        .collect();
    assert_eq!(
        alt,
        [
            (Class::Approximated, "media_alt_truncated", 0),
            (Class::Omitted, "media_alt_omitted", 1),
            (Class::Omitted, "media_alt_omitted", 2),
            (Class::Omitted, "media_alt_omitted", 3),
        ]
    );
    assert!(
        projection
            .changes
            .iter()
            .filter(|change| change.slot.is_some_and(|slot| slot.item > 0))
            .all(|change| change.truncated.is_none())
    );
    assert_eq!(projection.measurements.iter().filter(|measured| measured.field == FieldName::Alt).count(), 1);
    assert_eq!(target("instagram-plain").unwrap().media().alt, [Format::Image]);
    for placement in [Placement::Reel, Placement::Story] {
        let placed = Facts { placement: Some(placement), items: Some(&items[..1]), media_count: 1, ..facts };
        let projection = run("instagram-plain", "Look", &placed);
        assert_eq!(projection.items[0].alt, None);
        let alt: Vec<_> = projection
            .changes
            .iter()
            .filter(|change| change.field == FieldName::Alt)
            .map(|change| (change.class, change.reason, change.truncated))
            .collect();
        assert_eq!(alt, [(Class::Omitted, "media_alt_omitted", None)]);
        assert!(projection.measurements.iter().all(|measured| measured.field != FieldName::Alt));
    }
}

#[test]
fn attached_media_report_only_listed_items() {
    let markdown = "Look\n\n::media{id=\"a\"}\n\n::media{ids=\"b,c\" layout=\"collage\"}\n\n::media{id=\"c\"}";
    let items = [MediaFact { id: "c", format: Format::Image, alt: None, spoiler: false, inline: false }];
    let listed = Facts { media: Some(MediaKind::Image), media_count: 1, items: Some(&items), ..Facts::default() };
    let unlisted = Facts { items: None, ..listed };
    let attached = (Class::Approximated, "media_attached");
    let missing = (Class::Omitted, "media_missing");
    for target in TARGETS.iter().filter(|target| target.form.blocks().is_none() && target.name != "telegram-html-rich")
    {
        let media = |facts: &Facts| -> Vec<_> {
            run(target.name, markdown, facts)
                .changes
                .iter()
                .filter(|change| change.feature == Feature::Media)
                .map(|change| (change.range.unwrap().start, (change.class, change.reason)))
                .collect()
        };
        assert_eq!(media(&listed), [(6, missing), (23, missing), (23, attached), (60, attached)], "{}", target.name);
        assert_eq!(media(&unlisted), [(6, attached), (23, attached), (60, attached)], "{}", target.name);
    }
}

#[test]
fn repeated_selections_report_one_omission_on_the_publishing_field() {
    let p = MediaFact { id: "p", format: Format::Image, alt: Some("First"), spoiler: false, inline: true };
    let q = MediaFact { id: "q", alt: Some("Q"), ..p };
    let later = MediaFact { alt: Some("Ignored"), spoiler: true, ..p };
    let document = parse("Title\n\nBody\n\n::media{id=\"p\"}", &[Media { id: "p", cover: None }]).unwrap();
    for target in TARGETS {
        let field = if target.name == "youtube-plain" { FieldName::Description } else { FieldName::Text };
        let warning = Change {
            feature: Feature::Media,
            class: Class::Omitted,
            reason: "media_duplicate_omitted",
            field,
            range: None,
            slot: None,
            truncated: None,
        };
        for (selected, unique) in [(&[p, later][..], &[p][..]), (&[p, p, q, later, q], &[p, q])] {
            let facts = Facts { media: Some(MediaKind::Video), items: Some(unique), ..Facts::default() };
            let control = project(&document, target, &facts);
            let facts = Facts { items: Some(selected), ..facts };
            let mut projection = project(&document, target, &facts);
            assert_eq!(project_checked(&document, target, &facts).unwrap(), projection, "{}", target.name);
            let index = projection
                .changes
                .iter()
                .position(|c| *c == warning)
                .unwrap_or_else(|| panic!("{} missing {warning:?} in {:?}", target.name, projection.changes));
            projection.changes.remove(index);
            assert_eq!(projection, control, "{}", target.name);
        }
    }
}

#[test]
fn repeated_selections_keep_the_first_attachment_and_its_position() {
    let p = MediaFact { id: "p", format: Format::Image, alt: Some("First"), spoiler: false, inline: true };
    let q = MediaFact { id: "q", alt: Some("Q"), ..p };
    let later = MediaFact { format: Format::Audio, alt: Some("Ignored"), spoiler: true, inline: false, ..p };
    for items in [[p, q, later], [p, later, q], [p, p, q]] {
        let facts = Facts { media: Some(MediaKind::Image), media_count: 2, items: Some(&items), ..Facts::default() };
        for name in ["x-plain", "mastodon-plain", "threads-entities"] {
            let projection = run(name, "", &facts);
            let published: Vec<_> = projection
                .items
                .iter()
                .map(|item| (item.reference.as_str(), item.alt.as_deref(), item.spoiler))
                .collect();
            assert_eq!(published, [("media:p", Some("First"), false), ("media:q", Some("Q"), false)], "{name}");
            let measured: Vec<_> = projection.measurements.iter().filter_map(|m| Some((m.item?, m.value))).collect();
            assert_eq!(measured, [(0, 5), (1, 1)], "{name}");
            assert!(projection.changes.iter().all(|c| c.class != Class::Blocked && c.slot.is_none()));
        }
    }
}

#[test]
fn repeated_selection_cannot_request_a_spoiler_for_an_unreferenced_item() {
    let first = MediaFact { id: "a", format: Format::Image, alt: None, spoiler: false, inline: false };
    let items = [first, MediaFact { spoiler: true, ..first }];
    let projection = run("linkedin-plain", "", &Facts { items: Some(&items), ..Facts::default() });
    assert!(projection.changes.iter().all(|c| c.reason != "media_spoiler_omitted"));
    assert!(projection.changes.iter().any(|c| c.reason == "text_empty" && c.class == Class::Blocked));
}

#[test]
fn omitted_spoiler_belongs_to_the_attached_image_in_the_description() {
    let document = parse("Hello\n\n::media{id=\"p\"}", &[Media { id: "p", cover: None }]).unwrap();
    let items = [MediaFact { id: "p", format: Format::Image, alt: None, spoiler: true, inline: false }];
    for title in [None, Some("Given")] {
        let facts = Facts { title, items: Some(&items), ..Facts::default() };
        let projection = project(&document, target("youtube-plain").unwrap(), &facts);
        assert_eq!(text(&projection, FieldName::Title), title.unwrap_or("Hello"));
        assert_eq!(text(&projection, FieldName::Description), if title.is_some() { "Hello" } else { "" });
        let attached = projection.changes.iter().find(|c| c.reason == "media_attached").unwrap();
        let omitted = projection.changes.iter().find(|c| c.reason == "media_spoiler_omitted").unwrap();
        assert_eq!(attached.field, FieldName::Description);
        assert_eq!(document.source(attached.range.unwrap()), r#"::media{id="p"}"#);
        assert_eq!(omitted.range, attached.range);
        assert_eq!(omitted.slot, Some(Slot { block: None, item: 0 }));
        assert_eq!(projection.items[0].reference, "media:p");
        assert!(!projection.items[0].spoiler);
        assert_eq!(omitted.field, FieldName::Description);
    }
}

#[test]
fn media_after_the_cut_still_report_their_change() {
    let markdown = format!("{}\n\n::media{{id=\"c\"}}", "word ".repeat(2000));
    let items = [MediaFact { id: "c", format: Format::Image, alt: None, spoiler: false, inline: false }];
    let facts = Facts { media: Some(MediaKind::Image), media_count: 1, items: Some(&items), ..Facts::default() };
    let mut cut = vec![];
    for target in TARGETS.iter().filter(|target| target.form.blocks().is_none() && target.name != "telegram-html-rich")
    {
        let projection = run(target.name, &markdown, &facts);
        let reasons: Vec<_> = projection.changes.iter().map(|change| change.reason).collect();
        if reasons.contains(&"text_truncated") {
            cut.push(target.name);
            assert!(reasons.contains(&"media_attached"), "{}: {reasons:?}", target.name);
        }
    }
    assert!(cut.contains(&"x-plain") && cut.contains(&"telegram-html") && cut.contains(&"discord-markdown"), "{cut:?}");
}

#[test]
fn telegram_limits_count_code_points() {
    let emoji = "\u{1F600}";
    let cases = [
        ("telegram-html", Facts { media: Some(MediaKind::Image), media_count: 1, ..Facts::default() }, 1024),
        ("telegram-entities", Facts { caption_limit: Some(200), ..Facts::default() }, 200),
    ];
    for (name, facts, maximum) in cases {
        let full = run(name, &emoji.repeat(maximum), &facts);
        assert_eq!(text(&full, FieldName::Text), emoji.repeat(maximum), "{name}");
        let measurement = full.measurements.iter().find(|item| item.field == FieldName::Text).unwrap();
        assert_eq!(
            (measurement.unit, measurement.value, measurement.maximum),
            (Unit::CodePoints, maximum, Some(maximum))
        );
        let over = run(name, &emoji.repeat(maximum + 1), &facts);
        assert_eq!(text(&over, FieldName::Text), format!("{}…", emoji.repeat(maximum - 1)), "{name}");
        assert!(reasons(&over).contains(&(Class::Approximated, Feature::Text, "text_truncated")), "{name}");
    }
}

#[test]
fn placement_selects_limits() {
    let body = "word ".repeat(300);
    let image = |placement| Facts { media: Some(MediaKind::Image), media_count: 1, placement, ..Facts::default() };
    let maximum = |name, facts: &Facts| {
        let projection = run(name, &body, facts);
        projection.measurements.iter().find(|item| item.field == FieldName::Text).unwrap().maximum
    };
    assert_eq!(maximum("telegram-html", &image(None)), Some(1024));
    assert_eq!(maximum("telegram-html", &image(Some(Placement::Post))), Some(1024));
    assert_eq!(maximum("telegram-html", &image(Some(Placement::Story))), Some(2048));
    let story = run("telegram-html", &body, &image(Some(Placement::Story)));
    assert_eq!(text(&story, FieldName::Text), body.trim_end());
    assert_eq!(
        maximum("telegram-entities", &Facts { placement: Some(Placement::Post), ..Facts::default() }),
        Some(200)
    );
}

#[test]
fn list_item_continuation_is_indented() {
    let projection = run("facebook-plain", "- one\n\n  more\n- two", &Facts::default());
    assert_eq!(text(&projection, FieldName::Text), "– one\n\n  more\n– two");
}

#[test]
fn quote_prefixes_every_line() {
    let projection = run("facebook-plain", "> one\n>\n> two", &Facts::default());
    assert_eq!(text(&projection, FieldName::Text), "› one\n› \n› two");
}

#[test]
fn table_cut_keeps_row_shape() {
    let document = parse("| one two three | four | five |\n| - | - | - |\n| six | seven | eight |", &[]).unwrap();
    let options = Options { search: None, maximum: Some(14) };
    let projection = project_with(&document, target("facebook-plain").unwrap(), &Facts::default(), &options);
    assert_eq!(text(&projection, FieldName::Text), "one two… |  | ");
}

fn entities(projection: &Projection) -> Vec<(Style, u32, u32, Option<&str>)> {
    projection
        .field(FieldName::Text)
        .unwrap()
        .entities
        .iter()
        .map(|entity| (entity.style, entity.range.start, entity.range.end, entity.value.as_deref()))
        .collect()
}

#[test]
fn bluesky_only_retained_tags_suppress_mentions() {
    let mention = (Style::Mention, 5, 10, Some("a.bc"));
    let url = Some("https://example.com/");
    for (markdown, expected) in [
        ("#tag(@a.bc)", vec![(Style::Tag, 0, 10, Some("tag(@a.bc"))]),
        ("[#tag](https://example.com)(@a.bc)", vec![(Style::Link, 0, 4, url), mention]),
        ("`#tag`(@a.bc)", vec![mention]),
        ("#tag([@a.bc](https://example.com))", vec![(Style::Link, 5, 10, url)]),
    ] {
        let projection = run(BLUESKY, markdown, &Facts::default());
        assert_eq!(text(&projection, FieldName::Text), "#tag(@a.bc)", "{markdown}");
        assert_eq!(entities(&projection), expected, "{markdown}");
    }
    let projection = run(BLUESKY, "Я #тег(@a.bc)! @d.ef", &Facts::default());
    assert_eq!(text(&projection, FieldName::Text), "Я #тег(@a.bc)! @d.ef");
    assert_eq!(entities(&projection), [(Style::Tag, 3, 16, Some("тег(@a.bc")), (Style::Mention, 19, 24, Some("d.ef"))]);
}

#[test]
fn bluesky_facets_use_byte_offsets_and_skip_literals() {
    let markdown = "Привет [сайт](https://example.com) #тег `#code` \\#escaped www.example.org";
    let projection = run("bluesky-entities", markdown, &Facts::default());
    assert_eq!(text(&projection, FieldName::Text), "Привет сайт #тег #code #escaped www.example.org");
    assert_eq!(
        entities(&projection),
        [
            (Style::Link, 13, 21, Some("https://example.com/")),
            (Style::Tag, 22, 29, Some("тег")),
            (Style::Link, 45, 60, Some("https://www.example.org/")),
        ]
    );
    let projection = run("bluesky-entities", "[\u{200B}](https://example.com) text", &Facts::default());
    assert_eq!(entities(&projection), []);
    assert_eq!(reasons(&projection), [(Class::Omitted, Feature::Link, "link_label_invisible")]);
}

#[test]
fn entity_offsets_follow_each_targets_unit_after_an_emoji() {
    let document = "😀[ab](https://example.com)";
    let facts = Facts { entities_allowed: true, ..Facts::default() };
    for (target, start) in [("bluesky-entities", 4), ("telegram-entities", 2)] {
        let projection = run(target, document, &facts);
        assert_eq!(text(&projection, FieldName::Text), "😀ab");
        let link = entities(&projection).into_iter().find(|entity| entity.0 == Style::Link).unwrap();
        assert_eq!(link, (Style::Link, start, start + 2, Some("https://example.com/")), "{target}");
    }
}

#[test]
fn links_are_underlined_where_underline_is_native() {
    let facts = Facts::default();
    let link = "[docs](https://example.com)";
    assert_eq!(
        text(&run("telegram-html", link, &facts), FieldName::Text),
        "<u><a href=\"https://example.com/\">docs</a></u>"
    );
    assert_eq!(text(&run("discord-markdown", link, &facts), FieldName::Text), "__[docs](https://example.com/)__");
    assert_eq!(text(&run("slack-markdown", link, &facts), FieldName::Text), "[docs](https://example.com/)");
    let outer = run("telegram-html", "++see [docs](https://example.com)++", &facts);
    assert_eq!(text(&outer, FieldName::Text), "<u>see <a href=\"https://example.com/\">docs</a></u>");
    let inner = run("discord-markdown", "[++docs++](https://example.com)", &facts);
    assert_eq!(text(&inner, FieldName::Text), "[__docs__](https://example.com/)");
    let allowed = Facts { entities_allowed: true, ..Facts::default() };
    let projection = run("telegram-entities", link, &allowed);
    assert_eq!(
        entities(&projection),
        [(Style::Underline, 0, 4, None), (Style::Link, 0, 4, Some("https://example.com/"))]
    );
    assert_eq!(reasons(&projection), []);
}

#[test]
fn entity_cap_drops_link_underlines_first() {
    let links = (0..60).map(|index| format!("[l{index}](https://example.com/{index})")).collect::<Vec<_>>();
    let markdown = format!("{} **end**", links.join(" "));
    let facts = Facts { entities_allowed: true, caption_limit: Some(1024), ..Facts::default() };
    let projection = run("telegram-entities", &markdown, &facts);
    let found = entities(&projection);
    let count = |style: Style| found.iter().filter(|entity| entity.0 == style).count();
    assert_eq!((found.len(), count(Style::Link), count(Style::Bold), count(Style::Underline)), (100, 60, 1, 39));
    assert_eq!(reasons(&projection), []);
}

#[test]
fn threads_spoilers_skip_prefixes_and_ellipsis() {
    let projection = run("threads-entities", "> ||один\nдва|| три", &Facts::default());
    assert_eq!(text(&projection, FieldName::Text), "› один\n› два три");
    assert_eq!(entities(&projection), [(Style::Spoiler, 2, 7, None), (Style::Spoiler, 9, 12, None)]);
    let document = parse("||secret words here||", &[]).unwrap();
    let options = Options { search: None, maximum: Some(10) };
    let projection = project_with(&document, target("threads-entities").unwrap(), &Facts::default(), &options);
    assert_eq!(text(&projection, FieldName::Text), "secret…");
    assert_eq!(entities(&projection), [(Style::Spoiler, 0, 6, None)]);
}

#[test]
fn threads_caps_spoiler_ranges() {
    let markdown = (0..11).map(|index| format!("||s{index}||")).collect::<Vec<_>>().join(" ");
    for overflow in [Overflow::Truncate, Overflow::Thread] {
        let projection = run("threads-entities", &markdown, &Facts { overflow, ..Facts::default() });
        assert_eq!(projection.parts, []);
        assert_eq!(entities(&projection).len(), 10);
        let capped = caused(&projection, "spoiler_limit");
        let [change] = capped.as_slice() else { panic!("expected one spoiler_limit: {capped:?}") };
        assert_eq!((change.class, change.feature, change.field), (Class::Unwrapped, Feature::Spoiler, FieldName::Text));
        assert_eq!(source(&markdown, change.range.unwrap()), "||s10||");
    }
}

#[test]
fn telegram_locates_a_capped_spoiler_beside_code() {
    let facts = Facts { entities_allowed: true, caption_limit: Some(1024), ..Facts::default() };
    let kept = "||a|| ".repeat(100);
    for (spoiler, exposed) in [
        ("||`c0de` exposed||", " exposed"),
        ("||exposed `c0de`||", "exposed"),
        ("||`c0de`exposed||", "exposed"),
        ("||`one` exposed `two`||", " exposed"),
        ("||exposed||", "||exposed||"),
        ("\n\n> ||exposed||", "||exposed||"),
    ] {
        let markdown = format!("{kept}{spoiler}");
        let projection = run("telegram-entities", &markdown, &facts);
        assert_eq!(projection.fields[0].entities.len(), 100);
        let lost: Vec<_> = caused(&projection, "entity_limit")
            .into_iter()
            .filter(|change| change.feature == Feature::Spoiler)
            .map(|change| source(&markdown, change.range.unwrap()))
            .collect();
        assert_eq!(lost, [exposed], "{spoiler}");
    }
}

fn thread(name: &str, markdown: &str) -> Projection {
    run(name, markdown, &thread_facts())
}

fn caused<'a>(projection: &'a Projection, reason: &str) -> Vec<&'a Change> {
    projection.changes.iter().filter(|change| change.reason == reason).collect()
}

fn caused_ranges(projection: &Projection, reason: &str) -> Vec<Option<Range>> {
    caused(projection, reason).iter().map(|change| change.range).collect()
}

fn source(markdown: &str, range: gsx_core::document::Range) -> String {
    let units: Vec<u16> = markdown.encode_utf16().collect();
    String::from_utf16(&units[range.start as usize..range.end as usize]).unwrap()
}

fn boundaries(projection: &Projection) -> Vec<Option<Boundary>> {
    projection.parts.iter().map(|part| part.boundary).collect()
}

#[test]
fn threads_keeps_spoilers_in_each_post() {
    let groups = [["a", "b", "c", "d", "e", "f", "g"].as_slice(), &["h", "i", "j", "k", "l", "m", "n"], &["o", "p"]];
    let paragraphs = groups.map(|spans| {
        let spoilers = spans.iter().map(|label| format!("||{label}||")).collect::<Vec<_>>().join(" ");
        format!("Post: {spoilers} {}", "x".repeat(300))
    });
    let markdown = paragraphs.join("\n\n");
    let projection = thread("threads-entities", &markdown);
    assert_eq!(projection.parts.len(), 3);
    for ((part, expected), paragraph) in projection.parts.iter().zip(groups).zip(paragraphs) {
        let field = &part.fields[0];
        let covered: Vec<_> = field
            .entities
            .iter()
            .map(|entity| {
                assert_eq!(entity.style, Style::Spoiler);
                source(&field.text, entity.range)
            })
            .collect();
        assert_eq!(covered, expected);
        assert_eq!(source(&markdown, part.range), paragraph);
    }
    assert_eq!(projection.fields, projection.parts[0].fields);
    assert_eq!(projection.measurements, projection.parts[0].measurements);
    assert_eq!(caused(&projection, "spoiler_limit"), [] as [&Change; 0]);
}

#[test]
fn threads_caps_spoilers_in_later_posts() {
    let spoilers = (0..11).map(|index| format!("||s{index}||")).collect::<Vec<_>>().join(" ");
    let markdown = format!("{}\n\n{spoilers}", "x".repeat(490));
    let projection = thread("threads-entities", &markdown);
    let [first, second] = projection.parts.as_slice() else { panic!("expected two posts") };
    assert_eq!(first.fields[0].entities, []);
    let second = &second.fields[0];
    let concealed: Vec<_> = second.entities.iter().map(|entity| source(&second.text, entity.range)).collect();
    assert_eq!(concealed, ["s0", "s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s9"]);
    let capped = caused(&projection, "spoiler_limit");
    let [change] = capped.as_slice() else { panic!("expected one spoiler_limit: {capped:?}") };
    assert_eq!((change.class, change.feature, change.field), (Class::Unwrapped, Feature::Spoiler, FieldName::Text));
    assert_eq!(source(&markdown, change.range.unwrap()), "||s10||");
}

#[test]
fn threads_reports_only_the_exposed_fragment_of_a_split_spoiler() {
    let inputs = [
        (format!("😀{}", "x".repeat(460)), "y".repeat(101), 524),
        (
            format!("😀&amp;{}\\*{}", "x".repeat(101), "x".repeat(356)),
            format!("{}&amp;{}", "y".repeat(40), "y".repeat(60)),
            528,
        ),
    ];
    for (exposed, hidden, end) in inputs {
        let markdown = format!("{}||{exposed} {hidden}||", "||a|| ".repeat(10));
        let projection = thread("threads-entities", &markdown);
        let [first, second] = projection.parts.as_slice() else { panic!("expected two posts") };
        assert_eq!(first.fields[0].entities.len(), 10);
        let [entity] = second.fields[0].entities.as_slice() else { panic!("expected one spoiler") };
        assert_eq!((entity.style, entity.range), (Style::Spoiler, Range { start: 0, end: 101 }));
        let capped = caused(&projection, "spoiler_limit");
        let [change] = capped.as_slice() else { panic!("expected one spoiler_limit: {capped:?}") };
        assert_eq!((change.class, change.range), (Class::Unwrapped, Some(Range { start: 62, end })));
    }
}

#[test]
fn threads_locates_exposed_spoilers_across_source_line_endings() {
    let (left, right) = ("x".repeat(227), "x".repeat(228));
    let hidden = "y".repeat(101);
    for newline in ["\r\n", "\r", "\n"] {
        for (exposed, split, end) in [
            (format!("{left}{right}"), newline, 517),
            (format!("{left}{newline}{right}"), " ", 517 + newline.len() as u32),
        ] {
            let markdown = format!("{}||{exposed}{split}{hidden}||", "||a|| ".repeat(10));
            let projection = thread("threads-entities", &markdown);
            let [first, second] = projection.parts.as_slice() else { panic!("expected two posts") };
            assert_eq!(first.fields[0].entities.len(), 10);
            assert_eq!(second.fields[0].text, hidden);
            let [entity] = second.fields[0].entities.as_slice() else { panic!("expected one spoiler") };
            assert_eq!((entity.style, entity.range), (Style::Spoiler, Range { start: 0, end: 101 }));
            let capped = caused(&projection, "spoiler_limit");
            let [change] = capped.as_slice() else { panic!("expected one spoiler_limit: {capped:?}") };
            assert_eq!((change.class, change.range), (Class::Unwrapped, Some(Range { start: 62, end })), "{newline:?}");
        }
    }
}

#[test]
fn threads_locates_exposed_fragments_of_quoted_spoilers() {
    let quoted = "||a|| ".repeat(10);
    let exposed = "x".repeat(455);
    let hidden = "y".repeat(101);
    let chapters = (0..11).map(|index| format!("chapter{index}")).collect::<Vec<_>>();
    for (newline, last_word) in [("\n> ", 114), ("\r\n> ", 124), ("\n", 94), ("\r\n", 104)] {
        let markdown = format!("> {quoted}||{exposed}{newline}{hidden}||");
        let projection = thread("threads-entities", &markdown);
        let [first, second] = projection.parts.as_slice() else { panic!("expected two posts") };
        assert_eq!(first.fields[0].entities.len(), 10);
        assert_eq!(second.fields[0].text, hidden);
        let [entity] = second.fields[0].entities.as_slice() else { panic!("expected one spoiler") };
        assert_eq!((entity.style, entity.range), (Style::Spoiler, Range { start: 0, end: 101 }));
        let lost = caused_ranges(&projection, "spoiler_limit");
        assert_eq!(lost, [Some(Range { start: 64, end: 519 })]);

        let markdown = format!("> ||{}||", chapters.join(newline));
        for overflow in [Overflow::Truncate, Overflow::Thread] {
            let projection = run("threads-entities", &markdown, &Facts { overflow, ..Facts::default() });
            assert_eq!(projection.parts, []);
            let field = &projection.fields[0];
            let kept: Vec<_> =
                field.entities.iter().map(|entity| source(&field.text, entity.range).trim().to_owned()).collect();
            assert_eq!(kept, chapters[..10]);
            let lost = caused_ranges(&projection, "spoiler_limit");
            assert_eq!(lost, [Some(Range { start: last_word, end: last_word + 9 })]);
        }
    }
}

#[test]
fn threads_preserves_spoiler_provenance_through_layout_and_fitting() {
    let chapters = (0..15).map(|index| format!("Chapter{index:02}End")).collect::<Vec<_>>();
    let name = "threads-entities";
    let losses = |projection: &Projection| caused_ranges(projection, "spoiler_limit");

    let quote_list = format!("> - ||{}||", chapters[..11].join("\n>   "));
    let projection = thread(name, &quote_list);
    assert_eq!(projection.parts, []);
    assert_eq!(projection.fields[0].entities.len(), 10);
    assert_eq!(losses(&projection), [Some(Range { start: 176, end: 188 })]);

    let crossing =
        format!("> - {}||PublicTag{}\n>   SecretTag{}||", "||p|| ".repeat(10), "x".repeat(405), "y".repeat(177));
    let projection = thread(name, &crossing);
    let [first, second] = projection.parts.as_slice() else { panic!("expected two posts") };
    assert_eq!(first.fields[0].entities.len(), 10);
    assert_eq!(second.fields[0].entities[0].range, Range { start: 0, end: 186 });
    assert_eq!(losses(&projection), [Some(Range { start: 66, end: 480 })]);

    let lines: Vec<_> = chapters.iter().map(|word| format!("{word} this room opens every Friday")).collect();
    let truncated = format!("> ||{}||", lines.join("\n> "));
    let projection = run(name, &truncated, &Facts::default());
    let output = &projection.fields[0];
    assert_eq!(output.entities.len(), 10);
    let tail = output.text.lines().last().unwrap().strip_prefix("› ").unwrap().strip_suffix('…').unwrap();
    assert!(lines[11].starts_with(tail));
    assert_eq!(
        losses(&projection),
        [(444, 485), (488, 488 + tail.encode_utf16().count() as u32)].map(|(start, end)| Some(Range { start, end }))
    );
    assert!(!output.text.contains("Chapter12End"));
}

#[test]
fn threads_maps_indented_text_and_literal_math_after_line_normalization() {
    let intro = "Hints for the practice paper, arranged in the order we discussed in class, so try the exercises before revealing the last expression: ";
    let hints = [
        "assume the sample is finite",
        "state the induction hypothesis",
        "identify the two endpoints",
        "keep the denominator nonzero",
        "factor the common numerator",
        "write both sides as products",
        "state the base case explicitly",
        "list the possible remainders",
        "replace the repeated factor",
        "compare the terms of equal degree",
    ];
    let prefix = format!("{intro}||{}|| ||", hints.join("|| ||"));
    let paragraph = "Review the table first\n and compare its final column with the values in the working sheet before you reveal the last answer";
    let math = concat!(
        r"$S = \{x \in U \mid x \ge 0\}",
        "\r\n",
        r"\cap \{x \in U \mid x^2 \le 9\} = \{x \in U \mid 0 \le x \le 3\}$"
    );
    for (value, end) in [(paragraph, 541), (math, 542)] {
        let markdown = format!("{prefix}{value}||");
        let projection = thread("threads-entities", &markdown);
        let [first, second] = projection.parts.as_slice() else { panic!("expected two posts") };
        assert_eq!(first.fields[0].entities.len(), 10);
        assert_eq!(second.fields[0].entities.len(), 1);
        let clipped = caused_ranges(&projection, "spoiler_limit");
        assert_eq!(clipped, [Some(Range { start: 470, end })]);
    }
}

#[test]
fn threads_maps_a_generated_link_suffix_to_the_authored_destination() {
    let chapters = (0..10).map(|index| format!("Chapter{index:02}End")).collect::<Vec<_>>();
    let url = "https://example.org/calendar";
    let markdown = format!("> ||[{}\\\n> ]({url})||", chapters.join("\n> "));
    let projection = run("threads-entities", &markdown, &Facts::default());
    let field = &projection.fields[0];
    assert_eq!(field.text.lines().last().unwrap(), format!("›  ({url})"), "{}", field.text);
    let hidden: Vec<_> =
        field.entities.iter().map(|entity| source(&field.text, entity.range).trim().to_owned()).collect();
    assert_eq!(hidden, chapters);
    let dropped = caused(&projection, "spoiler_limit")[0];
    let at = markdown.find(url).unwrap() as u32;
    assert_eq!(dropped.range, Some(Range { start: at, end: at + url.len() as u32 }));

    let markdown = format!("> ||{}[{url}]({url} \"Private title\")||", "x\n> ".repeat(10));
    let projection = run("threads-entities", &markdown, &Facts::default());
    assert!(projection.fields[0].text.ends_with(url));
    assert_eq!(projection.fields[0].entities.len(), 10);
    assert!(projection.changes.iter().any(|change| change.reason == "link_title_omitted"));
    let dropped = caused(&projection, "spoiler_limit")[0];
    let destination = markdown.rfind(url).unwrap() as u32;
    assert_eq!(dropped.range, Some(Range { start: destination, end: destination + url.len() as u32 }));
}

#[test]
fn threads_locates_escaped_characters_at_both_edges_of_each_exposed_line() {
    let prefix = format!("> ||{}", "x\n> ".repeat(10));
    for byte in (0x21u8..=0x7e).filter(u8::is_ascii_punctuation) {
        let mark = char::from(byte);
        let markdown = format!("{prefix}\\{mark}news\n> story\\{mark}||");
        let projection = run("threads-entities", &markdown, &Facts::default());
        assert_eq!(projection.fields[0].entities.len(), 10);
        assert!(projection.fields[0].text.ends_with(&format!("› {mark}news\n› story{mark}")));
        let ranges = caused_ranges(&projection, "spoiler_limit");
        assert_eq!(ranges, [Some(Range { start: 44, end: 50 }), Some(Range { start: 53, end: 60 })], "{markdown}");
    }
}

#[test]
fn threads_locates_a_single_retained_backtick_inside_padded_code() {
    let words = "Read the release notes before continuing. ".repeat(12);
    let prose = format!("{} ", &words[..477]);
    let markdown = format!("{}{prose}||`` `git status` ``|| ahead", "||p|| ".repeat(10));
    let projection = run("threads-entities", &markdown, &Facts::default());
    assert!(projection.fields[0].text.ends_with("`…"));
    assert_eq!(projection.fields[0].entities.len(), 10);
    let change = caused(&projection, "spoiler_limit")[0];
    assert_eq!(change.range, Some(Range { start: 543, end: 544 }));
}

#[test]
fn threads_locates_exposed_inline_code_in_a_split_spoiler() {
    let hidden = "y".repeat(101);
    let literal = format!("{}\\*&amp;{}", "x".repeat(225), "x".repeat(230));
    let inputs = [
        (format!("`{} {hidden}`", "x".repeat(462)), Range { start: 63, end: 525 }),
        (format!("`` {literal}\r\n\t{hidden} ``"), Range { start: 65, end: 527 }),
    ];
    for (code, expected) in inputs {
        let markdown = format!("{}||{code}||", "||a|| ".repeat(10));
        let projection = thread("threads-entities", &markdown);
        let [first, second] = projection.parts.as_slice() else { panic!("expected two posts") };
        assert_eq!(first.fields[0].entities.len(), 10);
        assert_eq!(second.fields[0].text, hidden);
        let [entity] = second.fields[0].entities.as_slice() else { panic!("expected one spoiler") };
        assert_eq!((entity.style, entity.range), (Style::Spoiler, Range { start: 0, end: 101 }));
        let capped = caused(&projection, "spoiler_limit");
        let [change] = capped.as_slice() else { panic!("expected one spoiler_limit: {capped:?}") };
        assert_eq!(change.range, Some(expected));
    }
}

#[test]
fn threads_clips_spoilers_at_boundaries_and_excludes_ellipsis() {
    let markdown = "Intro ||alpha beta gamma|| tail";
    let facts = thread_facts();
    let document = parse(markdown, &[]).unwrap();
    let options = Options { search: None, maximum: Some(16) };
    let projection = project_with(&document, target("threads-entities").unwrap(), &facts, &options);
    let [first, second] = projection.parts.as_slice() else { panic!("expected two posts") };
    for (part, expected, range) in [(first, "Intro alpha beta", (6, 16)), (second, "gamma tail", (0, 5))] {
        let field = &part.fields[0];
        assert_eq!(field.text, expected);
        let [entity] = field.entities.as_slice() else { panic!("expected one spoiler") };
        assert_eq!((entity.style, entity.range.start, entity.range.end), (Style::Spoiler, range.0, range.1));
    }

    let spoiler = format!("||<https://example.com/{}>||", "a".repeat(600));
    let markdown = format!("Start. {spoiler} End.");
    let projection = thread("threads-entities", &markdown);
    let [_, middle, _] = projection.parts.as_slice() else { panic!("expected three posts") };
    assert_eq!(middle.fields[0].text, "…");
    assert_eq!(middle.fields[0].entities, []);
    let truncated = projection.changes.iter().find(|change| change.reason == "text_truncated").unwrap().range.unwrap();
    assert!(middle.range.start <= truncated.start && truncated.end <= middle.range.end);
}

#[test]
fn thread_parts_locate_their_source() {
    let paragraph = "Ёжик в тумане 👩🏽‍💻 идёт по лесу и считает шаги до самого конца тропинки, не торопясь.";
    let cases = [
        ([paragraph; 8].join("\n\n"), Boundary::Paragraph),
        (["Каждое предложение здесь достаточно длинное."; 14].join(" "), Boundary::Sentence),
        (["слово"; 120].join(" "), Boundary::Word),
    ];
    for name in ["x-plain", "mastodon-plain", "bluesky-entities", "threads-entities"] {
        for (markdown, inner) in &cases {
            let projection = thread(name, markdown);
            assert!(projection.parts.len() > 1, "{name} did not split");
            for part in &projection.parts {
                assert_eq!(source(markdown, part.range), part.fields[0].text, "{name} {inner:?}");
            }
            let mut expected = vec![Some(*inner); projection.parts.len() - 1];
            expected.push(None);
            assert_eq!(boundaries(&projection), expected, "{name}");
        }
    }
}

#[test]
fn link_parts_select_only_their_own_source() {
    let document = parse("<https://example.com/a>\n\n<https://example.com/b>", &[]).unwrap();
    let facts = Facts { max_characters: Some(23), ..thread_facts() };
    for name in ["x-plain", "mastodon-plain"] {
        let projection = project(&document, target(name).unwrap(), &facts);
        let [first, second] = projection.parts.as_slice() else { panic!("expected two links") };
        for (part, link) in [(first, "https://example.com/a"), (second, "https://example.com/b")] {
            assert_eq!(part.fields[0].text, link);
            assert_eq!(document.source(part.range).trim_end_matches('\n'), format!("<{link}>"));
        }
    }
}

#[test]
fn matching_link_label_keeps_its_markup_and_final_line_endings() {
    let link = "[https://example.com/a](https://example.com/a)\r\n\r\n";
    let markdown = format!("Hi 😀\r\n\r\n{link}");
    let document = parse(&markdown, &[]).unwrap();
    let facts = Facts { max_characters: Some(23), ..thread_facts() };
    let projection = project(&document, target("mastodon-plain").unwrap(), &facts);
    let [first, second] = projection.parts.as_slice() else { panic!("expected text and a link") };
    assert_eq!(document.source(first.range), "Hi 😀");
    assert_eq!(second.fields[0].text, "https://example.com/a");
    assert_eq!(document.source(second.range), link);
}

#[test]
fn thread_parts_cut_a_long_word_by_graphemes() {
    let markdown = "x".repeat(700);
    let projection = thread("x-plain", &markdown);
    let ranges: Vec<_> = projection.parts.iter().map(|part| (part.range.start, part.range.end)).collect();
    assert_eq!(ranges, [(0, 280), (280, 560), (560, 700)]);
    assert_eq!(boundaries(&projection), [Some(Boundary::Grapheme), Some(Boundary::Grapheme), None]);
}

#[test]
fn thread_parts_cut_where_normalization_composes_across_a_label() {
    let tail = format!("{} z", "y".repeat(270));
    let projection = thread("x-plain", &format!("e[\u{301}x](https://a.example) {tail}"));
    let texts: Vec<_> = projection.parts.iter().map(|part| part.fields[0].text.as_str()).collect();
    assert_eq!(texts, ["\u{e9}x (https://a.example/)", tail.as_str()]);
    let long = "x".repeat(400);
    let label = format!("e[\u{301}{long}](https://a.example) tail");
    assert_eq!(thread("x-plain", &label).parts.len(), thread("x-plain", &label.replace("e[\u{301}", "[")).parts.len());
    assert!(thread("x-plain", &format!("e*\u{301}* a*\u{301}* {long}")).parts.len() > 1);
}

#[test]
fn thread_parts_split_link_labels_that_exceed_a_part() {
    for name in ["x-plain", "mastodon-plain", "threads-entities"] {
        for label in ["word ".repeat(120), "y".repeat(600)] {
            let projection = thread(name, &format!("[{}](https://a.example) tail", label.trim_end()));
            let joined: String = projection.parts.iter().map(|part| part.fields[0].text.as_str()).collect();
            let word = &label[..1];
            assert_eq!(joined.matches(word).count(), label.matches(word).count(), "{name} {joined:?}");
            assert!(joined.contains("https://a.example") && joined.ends_with("tail"), "{name} {joined:?}");
        }
    }
    let markdown = format!("[{}word](https://a.example.com) tail", "word ".repeat(93));
    let target_url = Some("https://www.threads.com/@gsx/post/C1");
    let projection =
        run("threads-entities", &markdown, &Facts { overflow: Overflow::Thread, target_url, ..Facts::default() });
    let joined: String = projection.parts.iter().map(|part| part.fields[0].text.as_str()).collect();
    assert!(projection.changes.iter().all(|change| change.reason != "text_truncated"), "{joined:?}");
    assert!(joined.matches("word").count() == 94 && joined.contains("(https://a.example.com/)"), "{joined:?}");
}

const SINGLETON_SIZES: [usize; 2] = [60, 240];

fn singleton_decompositions(count: usize) -> String {
    "\u{2126}*\u{2126}*".repeat(count)
}

#[test]
fn threads_map_singleton_decompositions_to_original_ranges() {
    let target = target("x-plain").unwrap();
    for size in SINGLETON_SIZES {
        let document = parse(&singleton_decompositions(size), &[]).unwrap();
        let output = if size == SINGLETON_SIZES[0] {
            let projection = project(&document, target, &thread_facts());
            assert_eq!(projection.parts, [] as [Part; 0]);
            text(&projection, FieldName::Text).to_owned()
        } else {
            let projection = check_thread(&document, target, &thread_facts(), &THREAD_DEFAULTS, 2);
            assert_eq!(projection.parts[0].range.start, 0);
            assert_eq!(projection.parts.last().unwrap().range.end as usize, 4 * size - 1);
            projection.parts.iter().map(|part| part.fields[0].text.as_str()).collect()
        };
        assert_eq!(output, "Ω".repeat(2 * size));
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_maps_singleton_decompositions_in_threads() {
    let target = target("x-plain").unwrap();
    let documents = SINGLETON_SIZES.map(|size| parse(&singleton_decompositions(size), &[]).unwrap());
    measure_projections(&documents, target, &thread_facts(), &THREAD_DEFAULTS, 10, "singleton decompositions");
}

#[test]
fn thread_parts_cover_text_rendered_differently_from_its_source() {
    let markdown = [r"Звёздочка \* и решётка \# стоят в середине довольно длинного предложения без точки"; 6].join(" ");
    let projection = thread("x-plain", &markdown);
    assert!(projection.parts.len() > 1);
    for part in &projection.parts {
        let covered = source(&markdown, part.range).replace('\\', "");
        assert!(covered.contains(&part.fields[0].text), "{covered:?} misses {:?}", part.fields[0].text);
    }
}

#[test]
fn thread_with_one_part_stays_unsplit() {
    let limited = Facts { max_characters: Some(1), ..Facts::default() };
    let projection = run("x-plain", "-", &Facts { overflow: Overflow::Thread, ..limited });
    assert_eq!(projection.parts, [] as [Part; 0]);
    assert!(projection.changes.iter().all(|change| change.reason != "text_threaded"));
    assert_eq!(projection, run("x-plain", "-", &limited));
}

#[test]
fn thread_parts_trim_whitespace_at_grapheme_cuts() {
    let facts = thread_facts();
    let options = Options { search: None, maximum: Some(5) };
    let threaded = |name: &str, markdown: &str| {
        project_with(&parse(markdown, &[]).unwrap(), target(name).unwrap(), &facts, &options)
    };
    assert_eq!(threaded("x-plain", &format!("{}&", "\t".repeat(21))).parts, [] as [Part; 0]);
}

#[test]
fn last_plain_thread_part_owns_the_line_endings_after_its_source() {
    let prose = "word ".repeat(140);
    for end in ["\n\n", "\r\n\r\n", "\r\r"] {
        let markdown = format!("{}\n\n---{end}", prose.trim_end());
        let projection = thread("x-plain", &markdown);
        assert!(projection.parts.len() > 1);
        let last = projection.parts.last().unwrap();
        assert!(last.fields[0].text.ends_with("———"));
        assert_eq!(last.range.end, markdown.encode_utf16().count() as u32);
        assert!(source(&markdown, last.range).ends_with(end));
    }
}

#[test]
fn plain_thread_parts_cover_the_source_of_the_media_they_attach() {
    let first = "Open Studios begins in the glass atrium. Pick up a printed map at reception, then follow the blue signs to the temporary galleries. Staff at the west door can help visitors using the step-free entrance.";
    let second = "After lunch, the printmakers will demonstrate the letterpress in Gallery Three. Advance registration is welcome, and a limited number of seats will be available at the desk on the morning of the event.";
    let directive = "::media{id=\"map\"}";
    let items = [MediaFact { id: "map", format: Format::Image, alt: None, spoiler: false, inline: true }];
    let facts = Facts { overflow: Overflow::Thread, items: Some(&items), ..Facts::default() };
    for separator in ["", "---\r\n\r\n", "***\r\n\r\n", "___\r\n\r\n"] {
        let retained = format!("{first}\r\n\r\n{separator}{directive}\r\n\r\n");
        let markdown = format!("{retained}{second}");
        let document = parse(&markdown, &[Media { id: "map", cover: None }]).unwrap();
        let projection = project(&document, target("bluesky-entities").unwrap(), &facts);
        let [left, right] = projection.parts.as_slice() else { panic!("expected two posts") };
        assert_eq!(left.media, ["map"]);
        assert_eq!(left.items[0].reference, "media:map");
        assert_eq!(source(&markdown, left.range), retained);
        assert_eq!(source(&markdown, right.range), second);
    }
}

#[test]
fn thread_parts_keep_links_whole() {
    let facts = thread_facts();
    let options = Options { search: None, maximum: Some(5) };
    let threaded = |markdown: &str| {
        project_with(&parse(markdown, &[]).unwrap(), target("bluesky-entities").unwrap(), &facts, &options)
    };
    let projection = threaded("ab[aaaabbbb](https://example.com) cd");
    let texts: Vec<_> = projection.parts.iter().map(|part| part.fields[0].text.as_str()).collect();
    assert_eq!(texts, ["ab", "aaaa…", "cd"]);
    assert_eq!(boundaries(&projection), [Some(Boundary::Grapheme), Some(Boundary::Word), None]);
    let link = &projection.parts[1];
    let facets: Vec<_> = link.fields[0]
        .entities
        .iter()
        .map(|entity| (entity.style, entity.range.start, entity.range.end, entity.value.as_deref()))
        .collect();
    assert_eq!(facets, [(Style::Link, 0, 7, Some("https://example.com/"))]);
    assert_eq!((link.range.start, link.range.end), (3, 11));
    let truncated: Vec<_> = projection
        .changes
        .iter()
        .filter_map(|change| change.truncated.map(|truncated| (change.range.unwrap(), truncated)))
        .map(|(range, truncated)| {
            (range.start, range.end, truncated.unit, truncated.maximum, truncated.value, truncated.exact)
        })
        .collect();
    assert_eq!(truncated, [(7, 11, Unit::Graphemes, 5, 8, true)]);
    let whole = threaded("[aaaa bbbb](https://example.com)");
    assert_eq!(whole.parts, [] as [Part; 0]);
    assert_eq!(text(&whole, FieldName::Text), "aaaa…");
}

#[test]
fn thread_parts_cut_back_before_a_link_fit_their_maximum() {
    let facts = thread_facts();
    let options = Options { search: None, maximum: Some(7) };
    let markdown = "漢字www.example.org[https://example.com](https://example.com)";
    let projection = project_with(&parse(markdown, &[]).unwrap(), target("x-plain").unwrap(), &facts, &options);
    let texts: Vec<_> = projection.parts.iter().map(|part| part.fields[0].text.as_str()).collect();
    assert_eq!(texts, ["漢字www", ".exampl", "e.or", "g", "…"]);
    for part in &projection.parts {
        for measurement in &part.measurements {
            assert!(measurement.maximum.is_none_or(|maximum| measurement.value <= maximum), "{texts:?}");
        }
    }
}

#[test]
fn thread_parts_keep_bare_urls_whole() {
    let facts = thread_facts();
    let url = "https://example.com/abcdefghij";
    for name in ["x-plain", "mastodon-plain"] {
        let options = Options { search: None, maximum: Some(25) };
        let markdown = format!("Смотри:{url}");
        let projection = project_with(&parse(&markdown, &[]).unwrap(), target(name).unwrap(), &facts, &options);
        let texts: Vec<_> = projection.parts.iter().map(|part| part.fields[0].text.as_str()).collect();
        let holders: Vec<_> = texts.iter().filter(|text| text.contains("example")).collect();
        assert_eq!(holders.len(), 1, "{name}: {texts:?}");
        assert!(holders[0].contains(url), "{name}: {texts:?}");
        for part in &projection.parts {
            for measurement in &part.measurements {
                assert!(measurement.maximum.is_none_or(|maximum| measurement.value <= maximum), "{name}: {texts:?}");
            }
        }
    }
    let markdown = format!("Начало поста. https://example.com/{} Конец поста.", "a".repeat(600));
    let projection = run("threads-entities", &markdown, &facts);
    let texts: Vec<_> = projection.parts.iter().map(|part| part.fields[0].text.as_str()).collect();
    assert_eq!(texts, ["Начало поста.", "…", "Конец поста."]);
    assert!(reasons(&projection).contains(&(Class::Approximated, Feature::Text, "text_truncated")));
}

#[test]
fn manifests_are_deterministic_and_distinct() {
    let digests: HashSet<_> = TARGETS.iter().map(|target| target.digest()).collect();
    assert_eq!(digests.len(), TARGETS.len());
    for target in TARGETS {
        assert_eq!(target.manifest(), target.manifest());
        assert_eq!(target.digest(), target.digest());
        assert_eq!(target.digest().len(), 16);
    }
}

#[test]
fn markup_thread_fills_parts_across_collapsed_blank_lines() {
    let facts = thread_facts();
    let paragraph = "word ".repeat(180);
    let paragraph = paragraph.trim();
    let markdown = format!("{paragraph}{}{paragraph}\n\n{paragraph}", "\n".repeat(300));
    let projection = run("discord-markdown", &markdown, &facts);
    assert_eq!(projection.parts.len(), 2);
    assert_eq!(projection.parts[0].fields[0].text, format!("{paragraph}\n\n{paragraph}"));
}

#[test]
fn markup_thread_opens_with_media_alone_when_the_element_then_fits() {
    let facts = Facts { overflow: Overflow::Thread, media: Some(MediaKind::Image), ..Facts::default() };
    let code = format!("```\n{}\n```", "x".repeat(1500));
    for markdown in [code.clone(), format!("#\n\n{code}")] {
        let projection = run("telegram-html", &markdown, &facts);
        let texts: Vec<_> = projection.parts.iter().map(|part| part.fields[0].text.as_str()).collect();
        assert_eq!(texts, ["", &format!("<pre>{}</pre>", "x".repeat(1500))], "{markdown:?}");
        assert!(projection.changes.iter().all(|change| change.reason != "text_truncated"));
    }
}

#[test]
fn telegram_thread_parts_without_listed_media_take_the_text_limit() {
    let paragraph = format!("{}.", "word ".repeat(180).trim_end());
    let markdown = format!("{}\n\n::media{{id=\"photo\"}}\n\nAfter the photo.", vec![paragraph; 6].join("\n\n"));
    let document = parse(&markdown, &[]).unwrap();
    let items = [MediaFact { id: "photo", format: Format::Image, alt: None, spoiler: false, inline: false }];
    let listed = Facts {
        overflow: Overflow::Thread,
        media: Some(MediaKind::Image),
        media_count: 1,
        items: Some(&items),
        ..Facts::default()
    };
    let maximum = |part: &Part| part.measurements.iter().find(|m| m.field == FieldName::Text).unwrap().maximum;
    let projection = project(&document, target("telegram-html").unwrap(), &listed);
    let (first, rest) = projection.parts.split_first().unwrap();
    assert!(first.media.is_empty() && first.items.is_empty());
    assert_eq!(maximum(first), Some(4096));
    assert!(first.fields[0].text.chars().count() > 1024, "{}", first.fields[0].text.len());
    let carrier = rest.iter().find(|part| part.media == ["photo"]).unwrap();
    assert_eq!(maximum(carrier), Some(1024));
    assert!(rest.iter().filter(|part| part.media.is_empty()).all(|part| maximum(part) == Some(4096)));

    let unlisted = Facts { items: None, ..listed };
    let projection = project(&document, target("telegram-html").unwrap(), &unlisted);
    assert_eq!(maximum(&projection.parts[0]), Some(1024));
}

#[test]
fn markup_thread_keeps_no_media_alone_part_before_an_element_truncated_anyway() {
    let facts = Facts { overflow: Overflow::Thread, media: Some(MediaKind::Image), ..Facts::default() };
    let options = Options { search: None, maximum: Some(3) };
    let document = parse("#\n\n- abcdef ghijkl", &[]).unwrap();
    let projection = project_with(&document, target("telegram-html").unwrap(), &facts, &options);
    assert_eq!(projection.parts, [] as [Part; 0]);
    assert_eq!(text(&projection, FieldName::Text), "– …");
}

#[test]
fn projects_a_document_at_each_size_limit_through_every_target() {
    type Shape = fn(usize) -> String;
    let limited = |text: &str| match parse(text, &[]) {
        Err(Error { details: Details::Limit(limit), .. }) => Some(limit),
        _ => None,
    };
    let shapes: [(Limit, Shape, usize); 13] = [
        (Limit::BlockDelimiters, |count| format!("a{}", "*".repeat(count)), 1024),
        (Limit::BlockLabels, |count| "[a ".repeat(count), 4096),
        (Limit::BlockLabelEnds, |count| "a]".repeat(count), 256),
        (Limit::ContainerDepth, |count| format!("{}a", "> ".repeat(count)), 32),
        (Limit::DocumentEscapes, |count| "\\*".repeat(count), 4096),
        (Limit::DocumentHardBreaks, |count| "a  \n".repeat(count) + "a", 1024),
        (Limit::DocumentLines, |count| "a\n".repeat(count), 16_383),
        (Limit::DocumentListItems, |count| "- a\n".repeat(count), 8192),
        (Limit::DocumentMathLiterals, |count| "$a=b$ ".repeat(count), 1024),
        (Limit::DocumentPairedDelimiters, |count| "||a|| ".repeat(count), 1024),
        (Limit::DocumentTableCells, |count| format!("| a | b |\n| - | - |\n{}", "| a | b |\n".repeat(count)), 4095),
        (Limit::DocumentUnits, |count| "word ".repeat(count / 5) + &"a".repeat(count % 5), 262_144),
        (Limit::InlineDepth, |count| format!("{0}a{0}", "**".repeat(count)), 16),
    ];
    let threaded = Facts { overflow: Overflow::Thread, entities_allowed: true, ..Facts::default() };
    for (limit, shape, count) in shapes {
        assert_eq!(limited(&shape(count + 1)), Some(limit), "{limit:?} one past the limit");
        let document = parse(&shape(count), &[]).unwrap_or_else(|error| panic!("{limit:?} at the limit: {error:?}"));
        serialize(&document);
        for target in TARGETS {
            for facts in [&Facts::default(), &threaded] {
                project(&document, target, facts);
            }
        }
    }
}

#[test]
fn every_output_trims_blank_lines_around_the_content() {
    fn check<'a>(texts: impl Iterator<Item = &'a str>, context: &str) {
        let blank = |line: Option<&str>| line.is_none_or(|line| line.trim().is_empty());
        let mut content = texts.filter(|text| !text.is_empty()).peekable();
        assert!(content.peek().is_some(), "{context}: missing text");
        for text in content {
            assert!(
                !text.starts_with(['\n', '\r'])
                    && !text.ends_with(['\n', '\r'])
                    && !blank(text.lines().next())
                    && !blank(text.lines().last()),
                "{context}: {text:?}"
            );
        }
    }

    let leads = ["\n", "\n\n\n", "  \n\t\n", "\r\n\r\n", "\u{a0}\n"];
    let paragraph = "One paragraph.";
    let bodies = [
        paragraph,
        "# Title\n\nFirst paragraph.\n\nSecond paragraph.",
        "- one\n- two\n- three",
        "> quoted\n> lines",
        "Before.\n\n::media{id=\"m\"}\n\nAfter.",
    ];
    let items = [MediaFact { id: "m", format: Format::Image, alt: None, spoiler: false, inline: false }];
    let listed = Facts { media: Some(MediaKind::Image), media_count: 1, items: Some(&items), ..Facts::default() };
    for lead in leads {
        for body in bodies {
            let markdown = format!("{lead}{body}{lead}");
            let document = parse(&markdown, &[]).unwrap();
            for target in TARGETS {
                for base in [Facts::default(), listed] {
                    for overflow in [Overflow::Truncate, Overflow::Thread] {
                        for maximum in [None, Some(12)] {
                            let facts = Facts { overflow, ..base };
                            let projection =
                                project_with(&document, target, &facts, &Options { search: None, maximum });
                            let context = format!("{} {overflow:?} {maximum:?} {markdown:?}", target.name);
                            check(projection.fields.iter().map(|field| field.text.as_str()), &context);
                            if target.form.blocks().is_some() {
                                let blocks = projection.blocks.iter().filter_map(|block| match block {
                                    Block::Text(text) => Some(text.as_str()),
                                    _ => None,
                                });
                                check(blocks, &context);
                            }
                            let threaded = overflow == Overflow::Thread && target.threads();
                            if threaded && body == paragraph && maximum.is_some() {
                                assert!(projection.parts.len() > 1, "{context}: expected a split");
                            }
                            for part in &projection.parts {
                                check(part.fields.iter().map(|field| field.text.as_str()), &context);
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn repeated_media_changes_slots_across_a_part_without_attachments() {
    let media = ["a", "b", "c", "d", "e", "f"].map(|id| Media { id, cover: None });
    let shared = r#"::media{id="a"}"#;
    let markdown = format!(
        "First\n\n{shared}\n\nAlone\n\nThird\n\n::media{{id=\"e\"}}\n\n{shared}\n\nFinal\n\n::media{{id=\"c\"}}"
    );
    let document = parse(&markdown, &media).unwrap();
    let items = [
        MediaFact { id: "c", ..image_item("longer", false) },
        MediaFact { id: "f", ..image_item("F", false) },
        MediaFact { id: "a", ..image_item("shared", false) },
        MediaFact { id: "e", spoiler: true, ..image_item("EE", false) },
    ];
    let facts = Facts {
        items: Some(&items),
        max_characters: Some(5),
        description_limit: Some(4),
        overflow: Overflow::Thread,
        ..Facts::default()
    };
    let projection = project(&document, target("mastodon-plain").unwrap(), &facts);
    let [first, empty, third, last] = projection.parts.as_slice() else { panic!("expected four posts") };
    assert_eq!(projection.items, first.items);
    assert_eq!(projection.measurements, first.measurements);
    assert_eq!(third.media, ["e", "a"]);
    for (part, expected) in [
        (first, &[("media:f", false), ("media:a", false)][..]),
        (empty, &[]),
        (third, &[("media:a", true), ("media:e", true)]),
        (last, &[("media:c", false)]),
    ] {
        let attached: Vec<_> = part.items.iter().map(|item| (item.reference.as_str(), item.spoiler)).collect();
        assert_eq!(attached, expected);
    }
    let measured = |part: &Part| part.measurements.iter().filter_map(|m| Some((m.item?, m.value))).collect::<Vec<_>>();
    assert_eq!(measured(first), [(0, 1), (1, 4)]);
    assert_eq!(measured(empty), []);
    assert_eq!(measured(third), [(0, 4), (1, 2)]);
    assert_eq!(measured(last), [(0, 4)]);
    let shortened = caused(&projection, "media_alt_truncated");
    let slots: Vec<_> = shortened.iter().map(|change| change.slot).collect();
    assert_eq!(slots, [Some(Slot { block: None, item: 1 }), None]);
}

#[test]
fn threaded_item_indices_stay_in_bounds_and_per_part() {
    let media =
        [gsx_core::document::Media { id: "a", cover: None }, gsx_core::document::Media { id: "b", cover: None }];
    let markdown =
        format!("{}\n\n::media{{id=\"a\"}}\n\n{}\n\n::media{{id=\"b\"}}", "word ".repeat(60), "more ".repeat(60));
    let document = parse(&markdown, &media).unwrap();
    let long_alt = "z".repeat(2500);
    let items = [
        MediaFact { id: "a", format: Format::Image, alt: Some("short"), spoiler: false, inline: false },
        MediaFact { id: "b", format: Format::Image, alt: Some(&long_alt), spoiler: false, inline: false },
    ];
    let facts = Facts {
        media: Some(MediaKind::Image),
        media_count: 2,
        overflow: Overflow::Thread,
        items: Some(&items),
        ..Facts::default()
    };
    let projection = project(&document, target("bluesky-entities").unwrap(), &facts);
    assert!(projection.parts.len() >= 2);
    for measurement in &projection.measurements {
        if let Some(index) = measurement.item {
            assert!(index < projection.items.len(), "top-level measurement item {index} >= {}", projection.items.len());
        }
    }
    for change in &projection.changes {
        if let Some(slot) = change.slot {
            assert!((slot.item as usize) < projection.items.len());
        }
    }
    for part in &projection.parts {
        let alt_measurements: Vec<_> = part.measurements.iter().filter(|m| m.item.is_some()).collect();
        assert_eq!(alt_measurements.len(), part.items.len() * 2);
        for m in alt_measurements {
            assert!(m.item.unwrap() < part.items.len());
        }
    }
}

#[test]
fn post_media_spoilers_widen_inside_each_part() {
    let marked = r#"::media{id="marked"}"#;
    let clear = r#"::media{id="clear"}"#;
    let items = [
        MediaFact { id: "clear", format: Format::Image, alt: Some("Clear"), spoiler: false, inline: false },
        MediaFact { id: "unused", format: Format::Image, alt: Some("Unused"), spoiler: false, inline: false },
        MediaFact { id: "marked", format: Format::Image, alt: Some("Marked"), spoiler: true, inline: false },
    ];
    let media = items.map(|item| gsx_core::document::Media { id: item.id, cover: None });
    let facts = Facts {
        media: Some(MediaKind::Image),
        media_count: 3,
        description_limit: Some(1000),
        overflow: Overflow::Thread,
        items: Some(&items),
        ..Facts::default()
    };
    let paired_items = [items[0], items[2]];
    let paired_facts = Facts { media_count: 2, items: Some(&paired_items), ..facts };
    let paragraph = "x".repeat(300);
    let separated = format!("First 🧩 {paragraph}\n\n{marked}\n\nSecond {paragraph}\n\n{clear}");
    let paired = format!("First 🧩\n\n{marked}\n\nSecond\n\n{clear}");
    let later = format!("First 🧩 {paragraph}\n\n{clear}\n\nSecond {}\n\n{clear}\n\n{marked}", "y".repeat(300));
    let duplicate = parse(&later, &media).unwrap();
    assert!(duplicate.diagnostics().iter().any(|diagnostic| diagnostic.code == Code::MediaReferenceDuplicate));
    let second_clear = later[..later.rfind(clear).unwrap()].encode_utf16().count() as u32;
    for name in ["mastodon-plain", "threads-entities"] {
        let target = target(name).unwrap();
        let run = |markdown| project(&parse(markdown, &media).unwrap(), target, &facts);
        let split = run(&separated);
        let [first, second] = split.parts.as_slice() else { panic!("{name}: expected two posts") };
        assert_eq!(first.media, ["marked"]);
        assert_eq!(second.media, ["clear"]);
        assert_eq!(
            first.items.iter().map(|item| (item.reference.as_str(), item.spoiler)).collect::<Vec<_>>(),
            [("media:unused", true), ("media:marked", true)],
        );
        assert_eq!(
            second.items.iter().map(|item| (item.reference.as_str(), item.spoiler)).collect::<Vec<_>>(),
            [("media:clear", false)],
        );
        for part in [first, second] {
            let alt_items: Vec<_> =
                part.measurements.iter().filter(|m| m.field == FieldName::Alt).map(|m| m.item).collect();
            assert_eq!(alt_items, (0..part.items.len()).map(Some).collect::<Vec<_>>());
        }
        assert_eq!(split.fields, first.fields);
        assert_eq!(split.media, first.media);
        assert_eq!(split.items, first.items);
        assert_eq!(split.measurements, first.measurements);
        let widened = caused(&split, "media_spoiler_widened");
        let [change] = widened.as_slice() else { panic!("{name}: expected only the unused item to widen") };
        assert_eq!((change.range, change.slot.unwrap().item), (None, 0));

        let single = project(&parse(&paired, &media).unwrap(), target, &paired_facts);
        assert_eq!(single.parts, []);
        assert_eq!(single.items.iter().map(|item| item.spoiler).collect::<Vec<_>>(), [true, true]);
        let widened = caused(&single, "media_spoiler_widened");
        let [change] = widened.as_slice() else { panic!("{name}: expected only the clear item to widen") };
        assert_eq!(
            (change.class, change.feature, change.field),
            (Class::Approximated, Feature::Media, FieldName::Text)
        );
        assert_eq!(change.slot.unwrap().item, 0);
        assert_eq!(source(&paired, change.range.unwrap()), clear);

        let split = project(&duplicate, target, &facts);
        let [first, second] = split.parts.as_slice() else { panic!("{name}: expected two posts") };
        assert_eq!(first.media, ["clear"]);
        assert_eq!(second.media, ["clear", "marked"]);
        assert_eq!(first.items.iter().map(|item| item.spoiler).collect::<Vec<_>>(), [false, false]);
        assert!(second.items.iter().all(|item| item.spoiler));
        let widened = caused(&split, "media_spoiler_widened");
        let [change] = widened.as_slice() else { panic!("{name}: expected only the later clear item to widen") };
        assert_eq!(change.slot, None);
        assert_eq!(change.range.unwrap().start, second_clear);
        assert_eq!(source(&later, change.range.unwrap()), clear);
    }
}

#[test]
fn threads_counts_links_above_49864_units_and_reports_part0_range() {
    let urls = (0..7).map(|i| format!("https://e{i}.example/")).collect::<Vec<_>>().join(" ");
    let markdown = format!("{urls}\n\n{}", "a ".repeat(30_000));
    let document = parse(&markdown, &[]).unwrap();
    let facts = thread_facts();
    let projection = project(&document, target("threads-entities").unwrap(), &facts);
    assert!(projection.parts.len() >= 2);
    assert!(
        !projection.is_blocked(),
        "threads should split at 5 links even on >49864-unit input: {:?}",
        projection.changes
    );

    let six_same_word = (0..6).map(|i| format!("https://e{i}.example/")).collect::<Vec<_>>().join(" ");
    let big_doc = parse(&format!("{six_same_word}\n\n{}", "w ".repeat(300)), &[]).unwrap();
    let blocked = project(
        &big_doc,
        target("threads-entities").unwrap(),
        &Facts { overflow: Overflow::Thread, max_characters: Some(500), ..Facts::default() },
    );
    assert!(blocked.parts.len() >= 2);
    for change in &blocked.changes {
        if change.reason == "link_limit_exceeded" && change.class == Class::Blocked {
            assert!(change.range.is_some(), "threaded blocked link_limit_exceeded must carry part range");
        }
    }
}

#[test]
fn extracted_title_preserves_media_and_body_link_positions() {
    let markdown = "::media{id=\"a\"}\n\n> **Trip notes**\n\nVisit [site](https://example.com/x).";
    let document = parse(markdown, &[Media { id: "a", cover: None }]).unwrap();
    let photo = Facts { media: Some(MediaKind::Image), media_count: 1, ..Facts::default() };
    for (name, facts, body) in
        [("youtube-plain", Facts::default(), FieldName::Description), ("tiktok-plain", photo, FieldName::Text)]
    {
        let projection = project(&document, target(name).unwrap(), &facts);
        assert_eq!(text(&projection, FieldName::Title), "Trip notes");
        assert_eq!(projection.field(FieldName::Title).unwrap().links, []);
        let body_field = projection.field(body).unwrap();
        assert_eq!(body_field.text, "Visit site (https://example.com/x).");
        assert_eq!(body_field.links, [Range { start: 12, end: 33 }]);
        let changes: Vec<_> = projection
            .changes
            .iter()
            .map(|change| {
                let range = change.range.unwrap();
                (change.field, change.reason, range.start, range.end)
            })
            .collect();
        assert_eq!(
            changes,
            [
                (body, "media_attached", 0, 15),
                (FieldName::Title, "first_line_became_title", 17, 33),
                (FieldName::Title, "blockquote_as_text", 17, 33),
                (FieldName::Title, "strong_unwrapped", 19, 33),
                (body, "link_destination_as_text", 41, 70),
            ]
        );
    }
}

fn title_targets() -> [(&'static str, Facts<'static>, FieldName); 2] {
    let photo = Facts { media: Some(MediaKind::Image), ..Facts::default() };
    [("youtube-plain", Facts::default(), FieldName::Description), ("tiktok-plain", photo, FieldName::Text)]
}

#[test]
fn extracted_line_owns_only_the_visible_title() {
    for (name, facts, body) in title_targets() {
        for (input, range, expected) in [
            (">\n\nTrip\n\nBody", Range { start: 3, end: 7 }, "Body"),
            (">\r\n\r\nTrip\r\n\r\nBody", Range { start: 5, end: 9 }, "Body"),
            ("-\n- Trip\n- Body", Range { start: 0, end: 15 }, "– Body"),
        ] {
            let document = parse(input, &[]).unwrap();
            let projection = project(&document, target(name).unwrap(), &facts);
            let title = caused(&projection, "first_line_became_title")[0];
            assert_eq!(text(&projection, FieldName::Title), "Trip");
            assert_eq!((title.field, title.range), (FieldName::Title, Some(range)));
            assert_eq!(text(&projection, body), expected);
        }

        let empty = run(name, ">\n\n- **\u{200b}**", &facts);
        assert_eq!(text(&empty, FieldName::Title), "");
        assert_eq!(text(&empty, body), "– \u{200b}");
        for reason in ["bullet_list_as_text", "strong_unwrapped"] {
            assert_eq!(caused(&empty, reason)[0].field, body);
        }
        for (source, reason, owner) in [
            ("**Trip&#10;**\n**Body**", "strong_unwrapped", FieldName::Title),
            (">\n\n[**Trip&#10;**](https://a.co)", "strong_unwrapped", FieldName::Title),
            ("**Trip&#10;more**", "strong_unwrapped", body),
            ("~~~\nTrip\n\n~~~\n\nBody", "code_block_as_text", FieldName::Title),
        ] {
            let projection = run(name, source, &facts);
            assert_eq!(caused(&projection, reason)[0].field, owner, "{source}");
        }
        for prefix in ["", ">\n\n"] {
            for (tail, expected) in
                [("Body".to_owned(), "– \n\nBody"), (format!("**#{}**", "x".repeat(5050)), "– \n\n…")]
            {
                let projection = run(name, &format!("{prefix}- Trip\n-\n\n{tail}"), &facts);
                assert_eq!(text(&projection, FieldName::Title), "Trip");
                assert_eq!(text(&projection, body), expected);
                let list = projection.changes.iter().find(|c| c.feature == Feature::BulletList).unwrap();
                assert_eq!(list.field, body);
            }

            for (quote, expected) in [
                ("> **Trip**\n> #\n> Body", "› \n› Body"),
                ("> **Trip**\n> #\n\nBody", "Body"),
                ("> **Trip**\n> #", ""),
                ("- **Trip**\n  #", ""),
            ] {
                let quoted = run(name, &format!("{prefix}{quote}"), &facts);
                assert_eq!(text(&quoted, body), expected);
                assert_eq!(caused(&quoted, "strong_unwrapped")[0].field, FieldName::Title);
                assert_eq!(caused(&quoted, "heading_as_text")[0].field, body);
            }
        }
    }
}

#[test]
fn extracted_line_leaves_generated_links_and_rules_in_the_body() {
    for (name, facts, body) in title_targets() {
        for (link, rendered, reason, start) in [
            ("<https://example.com>", "https://example.com/", "link_bare_url", 0),
            ("[](https://example.com)", "(https://example.com/)", "link_destination_as_text", 1),
        ] {
            let input = format!(">\n\nTrip\n{link}\n\nBody");
            let document = parse(&input, &[]).unwrap();
            let projection = project(&document, target(name).unwrap(), &facts);
            assert_eq!(text(&projection, FieldName::Title), "Trip");
            let field = projection.field(body).unwrap();
            assert_eq!(field.text, format!("{rendered}\n\nBody"));
            assert_eq!(field.links, [Range { start, end: start + 20 }]);
            let change = caused(&projection, reason)[0];
            assert_eq!((change.field, document.source(change.range.unwrap())), (body, link));
        }

        for prefix in ["", ">\n\n"] {
            let link = "[**Trip**\n](https://example.com)";
            let document = parse(&format!("{prefix}{link}\n\nBody"), &[]).unwrap();
            let projection = project(&document, target(name).unwrap(), &facts);
            assert_eq!(text(&projection, FieldName::Title), "Trip");
            assert_eq!(text(&projection, body), "(https://example.com/)\n\nBody");
            assert_eq!(projection.field(body).unwrap().links, [Range { start: 1, end: 21 }]);
            let owners: Vec<_> = projection
                .changes
                .iter()
                .filter(|c| matches!(c.feature, Feature::Title | Feature::Link | Feature::Strong))
                .map(|c| (c.feature, c.field, document.source(c.range.unwrap())))
                .collect();
            assert_eq!(
                owners,
                [
                    (Feature::Title, FieldName::Title, link),
                    (Feature::Link, body, link),
                    (Feature::Strong, FieldName::Title, "**Trip**"),
                ]
            );
        }

        let quoted = run(name, ">\n\n> Trip\n> ***\n> Body", &facts);
        assert_eq!(text(&quoted, body), "› ———\n› Body");
        let rule = quoted.changes.iter().find(|c| c.feature == Feature::ThematicBreak).unwrap();
        assert_eq!((rule.field, rule.range), (body, Some(Range { start: 12, end: 15 })));

        let links = run(name, ">\n\n<https://example.org>\n\n<https://a.co>\n\n---", &facts);
        assert_eq!(text(&links, FieldName::Title), "https://example.org/");
        assert_eq!(text(&links, body), "https://a.co/\n\n———");
        assert_eq!(links.field(body).unwrap().links, [Range { start: 0, end: 13 }]);
        let owners: Vec<_> = links
            .changes
            .iter()
            .filter(|c| matches!(c.feature, Feature::Link | Feature::ThematicBreak))
            .map(|c| (c.feature, c.field))
            .collect();
        assert_eq!(owners, [(Feature::Link, FieldName::Title), (Feature::Link, body), (Feature::ThematicBreak, body)]);
    }
}

#[test]
fn split_link_keeps_its_destination_at_and_over_the_body_limit() {
    for (name, facts, body) in title_targets() {
        let (unit, limit) =
            if body == FieldName::Description { (Unit::Utf8Bytes, 5000) } else { (Unit::Utf16CodeUnits, 4000) };
        for weight in [limit, limit + 1] {
            let base = "https://example.com/";
            let url = format!("{base}{}", "x".repeat(weight - base.len() - 2));
            for label in ["[**Trip**\n]", ">\n\n[**Trip**\n]", "[\nTrip\n]", "[\r\nTrip\r\n]"] {
                let projection = run(name, &format!("{label}({url})"), &facts);
                let field = projection.field(body).unwrap();
                assert_eq!(text(&projection, FieldName::Title), "Trip");
                assert_eq!(field.text, format!("({url})"));
                assert_eq!(field.links, [Range { start: 1, end: u32::try_from(url.len() + 1).unwrap() }]);
                let measured = projection.measurements.iter().find(|m| m.field == body && m.unit == unit).unwrap();
                assert_eq!((measured.value, measured.maximum), (weight, Some(limit)));
                let blocked = projection.changes.iter().find(|c| c.class == Class::Blocked);
                assert_eq!(blocked.map(|c| c.field), (weight > limit).then_some(body));
                assert_eq!(blocked.and_then(Change::code).as_deref(), (weight > limit).then_some("TEXT_TOO_LONG"));
            }
            if weight == limit {
                for (label, tail, dropped) in [
                    ("**Trip**\n", "\n\nBody", Some("Body")),
                    ("**Trip**\n", "Next", Some("Next")),
                    ("**Trip**\n", "[B](https://a.co)", Some("[B](https://a.co)")),
                    ("Trip\nmore", "", Some("more")),
                    ("Trip  \nmore", "", Some("more")),
                    ("Trip\n**more**", "", Some("**more**")),
                    ("Trip\n&#32;", "\n\nNext", Some("Next")),
                    ("Trip  \n\u{a0}", "Next", Some("Next")),
                    ("Trip\nmore", "\n\nNext", None),
                ] {
                    let document = parse(&format!("[{label}]({url}){tail}"), &[]).unwrap();
                    let projection = project(&document, target(name).unwrap(), &facts);
                    assert!(!projection.is_blocked(), "{label}");
                    assert_eq!(text(&projection, FieldName::Title), "Trip");
                    assert_eq!(text(&projection, body), format!("({url})"));
                    let cut = caused(&projection, "text_truncated")[0];
                    assert_eq!(cut.truncated.unwrap().exact, dropped.is_some());
                    if let Some(expected) = dropped {
                        assert_eq!(document.source(cut.range.unwrap()), expected);
                    }
                }
            }
        }

        let link = format!("[B](https://example.com/{})", "x".repeat(limit - 23));
        for separator in ["\n", "  \r\n", "\n\n", "\n  "] {
            let document = parse(&format!("Trip{separator}{link}"), &[]).unwrap();
            let projection = project(&document, target(name).unwrap(), &facts);
            assert!(!projection.is_blocked());
            assert_eq!(text(&projection, body), "");
            let cut = caused(&projection, "text_truncated")[0];
            assert_eq!(document.source(cut.range.unwrap()), link);
        }
    }
}

#[test]
fn extracted_table_separator_selects_the_table() {
    for (name, facts, body) in title_targets() {
        for (table, expected, owner) in
            [("| | |\n|---|---|\n| A | B |", "A | B\n\nBody", body), ("|||\n|-|-|", "Body", FieldName::Title)]
        {
            let input = format!(">\n\n{table}\n\nBody");
            let document = parse(&input, &[]).unwrap();
            let projection = project(&document, target(name).unwrap(), &facts);
            assert_eq!(text(&projection, FieldName::Title), "|");
            assert_eq!(text(&projection, body), expected);
            let title = caused(&projection, "first_line_became_title")[0];
            assert_eq!(document.source(title.range.unwrap()), table);
            let change = caused(&projection, "table_as_text")[0];
            assert_eq!(change.field, owner);
        }
    }
}

#[test]
fn fitting_the_body_preserves_title_changes() {
    let document = parse(&format!(">\n\nTrip\n**#{}**", "x".repeat(5050)), &[]).unwrap();
    let lengths = [(Unit::Utf8Bytes, 3), (Unit::Utf16CodeUnits, 1)];
    for ((name, facts, body), (unit, length)) in title_targets().into_iter().zip(lengths) {
        let projection = project(&document, target(name).unwrap(), &facts);
        assert_eq!(text(&projection, FieldName::Title), "Trip");
        assert_eq!(text(&projection, body), "…");
        let strong = projection.changes.iter().find(|c| c.feature == Feature::Strong).unwrap();
        assert_eq!((strong.field, strong.range), (body, Some(Range { start: 8, end: 5063 })));
        let cut = caused(&projection, "text_truncated")[0];
        assert_eq!((cut.field, cut.range), (body, Some(Range { start: 10, end: 5063 })));
        assert_eq!(cut.truncated.unwrap().value, 5051);
        let measured = projection.measurements.iter().find(|m| m.field == body && m.unit == unit).unwrap();
        assert_eq!(measured.value, length);

        let tag = format!("#{}", "x".repeat(5050));
        for (prefix, title, rest) in [
            ("Trip\n", "Trip", "…"),
            ("&#10;Trip.\n", "Trip.", "…"),
            ("  Trip.\r\n", "Trip.", "…"),
            (">\n\nTrip.\n", "Trip.", "…"),
            (">\n\nTrip<.\r\n", "Trip<.", "…"),
            ("> \u{feff}\n> Trip<.\n> ", "Trip<.", "› …"),
        ] {
            let document = parse(&format!("{prefix}{tag}"), &[]).unwrap();
            let projection = project(&document, target(name).unwrap(), &facts);
            let expected = if name == "youtube-plain" { title.replace('<', "‹") } else { title.to_owned() };
            assert_eq!(text(&projection, FieldName::Title), expected);
            assert_eq!(text(&projection, body), rest);
            let cut = caused(&projection, "text_truncated")[0];
            assert_eq!(document.source(cut.range.unwrap()), tag);
            assert!(cut.truncated.unwrap().exact);
            if title.contains('<') && name == "youtube-plain" {
                assert_eq!(caused(&projection, "angle_brackets_replaced")[0].field, FieldName::Title);
            }
        }

        let code = run(name, &format!(">\n\n~~~\nTrip\n{}\n~~~", "x".repeat(5050)), &facts);
        assert_eq!(text(&code, FieldName::Title), "Trip");
        assert!(text(&code, body).starts_with('x'));
        assert!(text(&code, body).ends_with('…'));

        for next in ["`q`", "\\*"] {
            let input = format!("Trip\n{next} {}", "x".repeat(5010));
            let projection = run(name, &input, &facts);
            assert_eq!(text(&projection, FieldName::Title), "Trip");
            assert!(text(&projection, body).starts_with(['q', '*']));
            assert_eq!(caused(&projection, "text_truncated").len(), 1);
        }

        for size in [1, 5050] {
            let destination = format!("[body](https://example.com/{})", "x".repeat(size));
            let document = parse(&format!(">\n\n<https://example.net>\n\n{destination}"), &[]).unwrap();
            let projection = project(&document, target(name).unwrap(), &facts);
            assert_eq!(text(&projection, FieldName::Title), "https://example.net/");
            let link =
                projection.changes.iter().find(|c| c.feature == Feature::Link && c.field == FieldName::Title).unwrap();
            assert_eq!((link.reason, link.range), ("link_bare_url", Some(Range { start: 3, end: 24 })));
            if size == 5050 {
                assert_eq!(text(&projection, body), "");
                let cut = caused(&projection, "text_truncated")[0];
                assert_eq!((cut.field, document.source(cut.range.unwrap())), (body, destination.as_str()));
            }
        }
    }

    let discarded = format!("Trip<.\n#{}>", "x".repeat(5050));
    let (title, body) = (FieldName::Title, FieldName::Description);
    for (input, expected) in [
        (discarded.as_str(), &[(title, 0, 5059)][..]),
        ("Trip<.\nBody", &[(title, 0, 11)]),
        ("Trip.\nBody>", &[(body, 0, 11)]),
        ("Trip<.\nBody>", &[(title, 0, 12), (body, 0, 12)]),
        ("A < B\nC > D", &[(title, 0, 11), (body, 0, 11)]),
        ("A < B&#10;C > D", &[(title, 0, 15), (body, 0, 15)]),
        ("A < B  \nC > D", &[(title, 0, 5), (body, 8, 13)]),
        ("A < B > C\nD > E < F", &[(title, 0, 19), (body, 0, 19)]),
    ] {
        let projection = run("youtube-plain", input, &Facts::default());
        assert_eq!(angle_replacements(&projection), expected, "{input}");
    }
}

fn angle_replacements(projection: &Projection) -> Vec<(FieldName, u32, u32)> {
    caused(projection, "angle_brackets_replaced")
        .into_iter()
        .map(|change| {
            let Range { start, end } = change.range.unwrap();
            (change.field, start, end)
        })
        .collect()
}

#[test]
fn extracted_line_keeps_the_fitted_rest_of_its_block() {
    let document = parse(">\r\n\r\n**Trip**\r\n**abcdefghij**", &[]).unwrap();
    let options = Options { maximum: Some(7), search: None };
    let projection = project_with(&document, target("youtube-plain").unwrap(), &Facts::default(), &options);
    assert_eq!(text(&projection, FieldName::Title), "Trip");
    assert_eq!(text(&projection, FieldName::Description), "abcd…");
    let strong: Vec<_> = projection.changes.iter().filter(|c| c.feature == Feature::Strong).map(|c| c.field).collect();
    assert_eq!(strong, [FieldName::Title, FieldName::Description]);
}

#[test]
fn youtube_keeps_layout_out_of_the_title_at_the_hashtag_limit() {
    for count in [59, 60, 61] {
        let tags = "#x ".repeat(count);
        let projection = run("youtube-plain", &format!("> Trip\n\n{tags}"), &Facts::default());
        let description = if count == 61 { format!("{}x", "#x ".repeat(60)) } else { tags.trim_end().to_owned() };
        assert_eq!(text(&projection, FieldName::Title), "Trip");
        assert_eq!(text(&projection, FieldName::Description), description);
        let title = caused(&projection, "first_line_became_title")[0];
        assert_eq!((title.field, title.range), (FieldName::Title, Some(Range { start: 0, end: 6 })));
        let cap = projection.changes.iter().find(|c| c.reason == "hashtag_limit_exceeded");
        assert_eq!(
            cap.map(|c| (c.field, c.truncated.unwrap().value)),
            (count == 61).then_some((FieldName::Description, 61))
        );
        let measured =
            projection.measurements.iter().find(|m| m.field == FieldName::Title && m.unit == Unit::CodePoints).unwrap();
        assert_eq!((measured.value, measured.maximum), (4, Some(100)));

        for blank in ['\u{feff}', '\u{200b}'] {
            let input = format!("> {blank}\n\nTrip\n\n{tags}");
            let projection = run("youtube-plain", &input, &Facts::default());
            assert_eq!(text(&projection, FieldName::Title), "Trip");
            assert_eq!(caused(&projection, "first_line_became_title")[0].range, Some(Range { start: 5, end: 9 }));
            assert!(!projection.is_blocked());
        }
        let input = format!("> \u{feff}#trip\n\n{tags}");
        let projection = run("youtube-plain", &input, &Facts::default());
        assert_eq!(text(&projection, FieldName::Title), "#trip");
        assert_eq!(measure_markers(text(&projection, FieldName::Description)), 59);
        let cap = projection.changes.iter().find(|c| c.reason == "hashtag_limit_exceeded");
        assert_eq!(
            cap.map(|c| (c.field, c.truncated.unwrap().value)),
            (count > 59).then_some((FieldName::Description, u32::try_from(count + 1).unwrap()))
        );
    }
}

#[test]
fn youtube_keeps_the_first_line_for_supplied_and_shortened_titles() {
    let long = "x".repeat(101);
    let input = format!("> {long}\n\nBody");
    for (title, expected) in [(Some("Custom"), "Custom".to_owned()), (None, format!("{}…", "x".repeat(99)))] {
        let projection = run("youtube-plain", &input, &Facts { title, ..Facts::default() });
        assert_eq!(text(&projection, FieldName::Title), expected);
        assert_eq!(text(&projection, FieldName::Description), format!("› {long}\n\nBody"));
        assert!(!projection.changes.iter().any(|c| c.reason == "first_line_became_title"));
    }

    let (title, body) = (FieldName::Title, FieldName::Description);
    for (input, expected) in [
        (format!("A < B {}\nC > D", "x".repeat(95)), &[(title, 0, 107), (body, 0, 107)][..]),
        (format!("{}<yyyyy", "x".repeat(98)), &[(title, 0, 104), (body, 0, 104)]),
        (format!("{}<yyyyy", "x".repeat(99)), &[(body, 0, 105)]),
        (format!("‹ {} <", "x".repeat(101)), &[(body, 0, 105)]),
        (
            format!(">\n\n- A{}< B **C > D** {} <", " ".repeat(111), "x".repeat(101)),
            &[(title, 5, 121), (body, 5, 121), (title, 123, 128), (body, 123, 128), (body, 130, 234)],
        ),
    ] {
        let projection = run("youtube-plain", &input, &Facts::default());
        assert!(text(&projection, title).ends_with('…'));
        assert!(!projection.changes.iter().any(|c| c.reason == "first_line_became_title"));
        assert_eq!(angle_replacements(&projection), expected, "{input}");
    }
}

#[test]
fn first_line_title_preserves_body_links_and_attributes_title_changes() {
    let document = parse("**Lead**\n\nVisit https://example.com/a and [site](https://example.com/b).", &[]).unwrap();
    let projection = project(&document, target("youtube-plain").unwrap(), &Facts::default());
    let description = projection.field(FieldName::Description).unwrap();
    assert!(!description.links.is_empty(), "description links must not be cleared");
    assert!(
        projection.changes.iter().any(|c| c.feature == Feature::Strong && c.field == FieldName::Title),
        "first-line rendering changes belong to title: {:?}",
        projection.changes
    );

    let ruled = run("youtube-plain", "Lead\n\n---\n\n**More**", &Facts::default());
    let rule = ruled.changes.iter().find(|c| c.feature == Feature::ThematicBreak).unwrap();
    assert_eq!(rule.field, FieldName::Description);

    let media = [gsx_core::document::Media { id: "a", cover: None }];
    let long = parse(&format!("::media{{id=\"a\"}}\n\n{}", "word ".repeat(40)), &media).unwrap();
    let projection = project(&long, target("youtube-plain").unwrap(), &Facts::default());
    let truncated = projection.changes.iter().find(|c| c.field == FieldName::Title && c.truncated.is_some()).unwrap();
    assert_eq!(truncated.range.map(|range| range.start), Some(17));
}

#[test]
fn story_placement_does_not_leak_onto_non_story_targets() {
    for name in ["x-plain", "mastodon-plain", "threads-entities", "discord-markdown"] {
        let tgt = target(name).unwrap();
        assert!(!tgt.facts().contains(&"placement"), "{name} should not advertise placement");
    }
    let document = parse("Hello\n\n::media{id=\"a\"}", &[gsx_core::document::Media { id: "a", cover: None }]).unwrap();
    let items = [MediaFact { id: "a", format: Format::Image, alt: None, spoiler: true, inline: false }];
    let facts = Facts {
        media: Some(MediaKind::Image),
        media_count: 1,
        placement: Some(Placement::Story),
        items: Some(&items),
        ..Facts::default()
    };
    let mastodon = project(&document, target("mastodon-plain").unwrap(), &facts);
    assert!(mastodon.items[0].spoiler);
    assert!(!mastodon.changes.iter().any(|c| c.reason == "media_spoiler_omitted"));

    let vk = project(
        &parse("one\n\n\n\ntwo", &[]).unwrap(),
        target("vk-plain").unwrap(),
        &Facts { media: Some(MediaKind::Video), media_count: 1, ..Facts::default() },
    );
    assert!(!vk.changes.iter().any(|c| c.field == FieldName::Title && c.reason == "blank_lines_collapsed"));

    let handle_doc = parse("hi @alice-smith.bsky.social end", &[]).unwrap();
    let cut = project_with(
        &handle_doc,
        target("bluesky-entities").unwrap(),
        &Facts::default(),
        &Options { search: None, maximum: Some(15) },
    );
    assert_eq!(cut.fields[0].text, "hi…");
}

#[test]
fn threads_reserves_a_link_slot_only_for_an_accepted_target_url() {
    let links = (0..5).map(|i| format!("[l{i}](https://e{i}.example/)")).collect::<Vec<_>>().join(" ");
    let document = parse(&links, &[]).unwrap();
    let threads = target("threads-entities").unwrap();
    let unwrapped = |url| {
        let facts = Facts { target_url: Some(url), ..Facts::default() };
        project(&document, threads, &facts).changes.iter().filter(|c| c.reason == "link_limit_exceeded").count()
    };
    assert_eq!(unwrapped("notaurl"), 0);
    assert_eq!(unwrapped("https://"), 0);
    assert_eq!(unwrapped("https://:pw@example.com"), 0);
    assert_eq!(unwrapped("https://:@EXAMPLE.com"), 1);
    assert_eq!(unwrapped("https://example.com/post"), 1);
}

#[test]
fn threads_counts_explicit_destinations_in_each_post() {
    let links = (0..6).map(|index| format!("[{index}](https://docs.music/{index})")).collect::<Vec<_>>().join(" ");
    let projection = run("threads-entities", &links, &Facts::default());
    assert_eq!(projection.fields[0].links.len(), 5);
    let measured = |measurements: &[gsx_core::project::Measurement]| {
        measurements.iter().find(|measure| measure.unit == Unit::Links).map(|measure| (measure.value, measure.maximum))
    };
    assert_eq!(measured(&projection.measurements), Some((5, Some(5))));
    let excess = caused(&projection, "link_limit_exceeded");
    let [excess] = excess.as_slice() else { panic!("expected one unwrapped link: {excess:?}") };
    assert_eq!(excess.class, Class::Unwrapped);
    assert_eq!(source(&links, excess.range.unwrap()), "[5](https://docs.music/5)");

    let omitted_url = format!("https://docs.music/{}", "x".repeat(500));
    for (repeat, target_url, expected) in [
        ("", None, [(5, 5), (1, 1), (0, 0)]),
        ("[again](https://docs.music/0) ", None, [(6, 5), (1, 1), (0, 0)]),
        ("[again](https://docs.music/0) ", Some("https://docs.music/page"), [(6, 5), (2, 2), (0, 0)]),
        ("[again](https://docs.music/0) ", Some("https://docs.music/0"), [(7, 5), (1, 1), (0, 0)]),
        ("[again](https://docs.music/0) ", Some(omitted_url.as_str()), [(5, 4), (2, 2), (0, 0)]),
    ] {
        let markdown = format!("{repeat}{links}\n\n{}", "b".repeat(490));
        let facts = Facts { overflow: Overflow::Thread, target_url, ..Facts::default() };
        let projection = run("threads-entities", &markdown, &facts);
        let parts: Vec<_> = projection
            .parts
            .iter()
            .map(|part| (part.fields[0].links.len(), measured(&part.measurements).unwrap().0))
            .collect();
        assert_eq!(parts, expected);
        assert_eq!(projection.fields, projection.parts[0].fields);
        assert_eq!(projection.measurements, projection.parts[0].measurements);
        assert!(projection.changes.iter().all(|change| change.reason != "link_limit_exceeded"));
        if let Some(url) = target_url {
            if url == omitted_url {
                assert!(!projection.parts[0].fields[0].text.contains(url));
                assert!(projection.changes.iter().any(|change| change.reason == "target_url_omitted"));
            } else {
                assert!(projection.parts[0].fields[0].text.ends_with(url));
            }
            assert!(projection.parts[1..].iter().all(|part| !part.fields[0].text.contains(url)));
        }
    }
}

#[test]
fn threads_unwraps_matching_url_labels_at_the_link_limit() {
    for (host, expected_links, blocked) in [("docs.music", 5, false), ("example.com", 6, true)] {
        let urls: Vec<_> = (0..6).map(|index| format!("https://{host}/song{index}")).collect();
        let prefix = urls[..5]
            .iter()
            .enumerate()
            .map(|(index, url)| format!("[Track {index}]({url}) "))
            .collect::<Vec<_>>()
            .concat();
        let url = &urls[5];
        let bare = run("threads-entities", &format!("{prefix}{url}"), &Facts::default());
        for (last, has_title) in [
            (format!("[{url}]({url})"), false),
            (format!("<{url}>"), false),
            (format!("[{url}]({url} \"Track title\")"), true),
        ] {
            let markdown = format!("{prefix}{last}");
            let projection = run("threads-entities", &markdown, &Facts::default());
            assert_eq!(projection.fields[0].text, bare.fields[0].text);
            assert_eq!(projection.fields[0].links.len(), 5);
            let measured = projection.measurements.iter().find(|measure| measure.unit == Unit::Links).unwrap();
            assert_eq!((measured.value, measured.maximum), (expected_links, Some(5)));
            assert_eq!(projection.is_blocked(), blocked);
            let excess = caused(&projection, "link_limit_exceeded");
            assert_eq!(excess.len(), 1 + usize::from(blocked));
            let unwrapped = excess.iter().find(|change| change.class == Class::Unwrapped).unwrap();
            assert_eq!(source(&markdown, unwrapped.range.unwrap()), last);
            assert_eq!(excess.iter().any(|change| change.class == Class::Blocked && change.range.is_none()), blocked);
            assert_eq!(projection.changes.iter().any(|change| change.reason == "link_title_omitted"), has_title);
        }
    }
}

#[test]
fn threads_reports_changes_of_published_markup_when_target_url_replaces_blank_text() {
    let url = "https://example.org/notes";
    let body = "b".repeat(499);
    let markdown = format!("**\u{200b}**\n\n**{body}**");
    let facts = Facts { overflow: Overflow::Thread, target_url: Some(url), ..Facts::default() };
    let projection = run("threads-entities", &markdown, &facts);
    let [first, second] = projection.parts.as_slice() else { panic!("expected two posts") };
    assert_eq!(first.fields[0].text, url);
    assert_eq!(second.fields[0].text, body);
    let strong = caused(&projection, "strong_unwrapped");
    let [strong] = strong.as_slice() else { panic!("expected one published strong span: {strong:?}") };
    assert_eq!(strong.range, Some(Range { start: 7, end: 510 }));
}

#[test]
fn threads_discards_blank_markup_before_a_generated_part() {
    let url = "https://e.co/";
    let prose = "The doors open at noon. ".repeat(22);
    let facts = Facts { overflow: Overflow::Thread, target_url: Some(url), ..Facts::default() };
    for blanks in ["", "\n\n#", "\n\n#\n\n##"] {
        for (body, strong) in [(prose.trim_end().to_owned(), false), (format!("**{}**", prose.trim_end()), true)] {
            let markdown = format!("**\u{200b}**{blanks}\n\n---\n{body}");
            let projection = run("threads-entities", &markdown, &facts);
            assert_eq!(projection.parts[0].fields[0].text, url);
            assert!(projection.parts[1].fields[0].text.starts_with("———"));
            assert_eq!(source(&markdown, projection.parts[1].range).lines().next(), Some("---"));
            let reported: Vec<_> = caused(&projection, "strong_unwrapped")
                .into_iter()
                .map(|change| source(&markdown, change.range.unwrap()))
                .collect();
            let expected: Vec<_> = strong.then_some(body.as_str()).into_iter().collect();
            assert_eq!(reported, expected);
            assert!(projection.changes.iter().all(|change| change.reason != "heading_as_text"));
            let divider = projection.changes.iter().find(|change| change.feature == Feature::ThematicBreak).unwrap();
            assert_eq!(source(&markdown, divider.range.unwrap()), "---");
        }
    }
}

#[test]
fn threads_discards_blank_markup_before_a_link_part() {
    let target_url = "https://example.org/notes";
    let link = "https://example.org/calendar";
    let prose = "b".repeat(499);
    let strong = format!("**{prose}**");
    let facts = Facts { overflow: Overflow::Thread, target_url: Some(target_url), ..Facts::default() };
    for (body, expected) in [(&prose, vec![]), (&strong, vec![strong.as_str()])] {
        let markdown = format!("**\u{200b}**\r\n\r\n<{link}> {body}");
        let projection = run("threads-entities", &markdown, &facts);
        let [first, second, third] = projection.parts.as_slice() else { panic!("expected three posts") };
        assert_eq!(first.fields[0].text, target_url);
        assert_eq!(second.fields[0].text, link);
        assert_eq!(third.fields[0].text, prose);
        let reported: Vec<_> = caused(&projection, "strong_unwrapped")
            .into_iter()
            .map(|change| source(&markdown, change.range.unwrap()))
            .collect();
        assert_eq!(reported, expected);
        let bare = projection.changes.iter().find(|change| change.reason == "link_bare_url").unwrap();
        assert_eq!(bare.range, Some(Range { start: 9, end: 39 }));
        assert_eq!(second.range, bare.range.unwrap());
    }
}
