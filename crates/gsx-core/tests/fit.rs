mod support;

use gsx_core::document::{Document, Media, Range, parse};
use gsx_core::project::{
    Block, Change, Class, Facts, Feature, Field, FieldName, Format, Item, Measurement, MediaFact, MediaKind, Options,
    Projection, Search, Target, Truncated, Unit, project_with,
};
use gsx_core::targets::{TARGETS, target};
use support::LONE_SURROGATE;

const MAXIMA: [usize; 4] = [6, 17, 40, 120];

const FRAGMENTS: [&str; 32] = [
    "word",
    "another",
    "x",
    "é",
    "e\u{301}",
    "👩‍👩‍👧",
    "🇺🇦",
    "漢字かな",
    "مرحبا",
    "https://example.com/path?q=1",
    "www.example.org",
    "mail@example.net",
    "@alice@social.example",
    "#hashtag",
    "`code`",
    "**strong text**",
    "_emphasis_",
    "~~gone~~",
    "[label](https://example.com/a)",
    "[https://example.com](https://example.com)",
    "a-very-long-hyphenated-compound-word-that-exceeds-thirty-two",
    "end.",
    "(paren)",
    "\u{feff}",
    "1234567",
    "...",
    "—",
    "<angle>",
    "&amp",
    "\\*",
    "\"quote\"",
    "?!",
];

const STARTS: [&str; 8] = ["", "", "", "- ", "1. ", "> ", "# ", "- [ ] "];

struct Random(u64);

impl Random {
    fn next(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % bound as u64) as usize
    }
}

fn generated(seed: u64) -> String {
    let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut out = String::new();
    for line in 0..=random.next(8) {
        if line > 0 {
            out.push_str(if random.next(3) == 0 { "\n\n" } else { "\n" });
        }
        out.push_str(STARTS[random.next(STARTS.len())]);
        for word in 0..=random.next(12) {
            if word > 0 {
                out.push_str(if random.next(6) == 0 { "" } else { " " });
            }
            out.push_str(FRAGMENTS[random.next(FRAGMENTS.len())]);
        }
    }
    out
}

fn corpus() -> Vec<Document> {
    support::records("document.jsonl")
        .iter()
        .filter_map(|case| {
            let markdown = case.get("markdown").str()?;
            if markdown.len() > 1000 || markdown.contains(LONE_SURROGATE) {
                return None;
            }
            parse(markdown, &support::media(case)).ok()
        })
        .collect()
}

fn agree(document: &Document, label: &str) {
    let image = Facts { media: Some(MediaKind::Image), media_count: 1, ..Facts::default() };
    let entities = Facts { entities_allowed: true, caption_limit: Some(1024), ..Facts::default() };
    for facts in [Facts::default(), image, entities] {
        let applies = |target: &&&Target| {
            if facts.media.is_some() {
                target.name == "tiktok-plain"
            } else {
                !facts.entities_allowed || target.form.entities().is_some()
            }
        };
        for target in TARGETS.iter().filter(applies) {
            for maximum in MAXIMA {
                let options = |search| Options { search: Some(search), maximum: Some(maximum) };
                let monotone = project_with(document, target, &facts, &options(Search::Monotone));
                let exhaustive = project_with(document, target, &facts, &options(Search::Exhaustive));
                assert_eq!(monotone, exhaustive, "{label} {} maximum {maximum} {:?}", target.name, document.text());
            }
        }
    }
}

#[test]
fn monotone_search_matches_exhaustive_on_corpus() {
    for (index, document) in corpus().iter().enumerate() {
        agree(document, &format!("corpus {index}"));
    }
}

#[test]
fn monotone_search_matches_exhaustive_where_a_cluster_spans_leaves_at_a_chunk_end() {
    for prefix in [511, 512, 513, 600] {
        for tail in ["\u{600}` b` c", "x\u{600}**\u{301} b** c"] {
            let markdown = format!("{}{tail}", "a".repeat(prefix));
            agree(&parse(&markdown, &[]).unwrap(), &format!("prefix {prefix}"));
        }
    }
}

#[test]
fn monotone_search_matches_exhaustive_on_generated_inputs() {
    for seed in 0..600 {
        let markdown = generated(seed);
        if let Ok(document) = parse(&markdown, &[]) {
            agree(&document, &format!("seed {seed}"));
        }
    }
}

const FIT_SIZES: [usize; 4] = [5_000, 10_000, 20_000, 40_000];
const FIT_SEARCHES: [Search; 2] = [Search::Monotone, Search::Exhaustive];

#[test]
fn one_over_the_limit_drops_the_whole_final_hashtag() {
    let document = parse(&format!("p #{}", "x".repeat(45)), &[]).unwrap();
    let target = target("facebook-plain").unwrap();
    for search in FIT_SEARCHES {
        let options = Options { search: Some(search), maximum: Some(47) };
        let result = project_with(&document, target, &Facts::default(), &options);
        assert_eq!(result.field(FieldName::Text).unwrap().text, "p…");
        assert_eq!(result.changes[0].range, Some(Range { start: 1, end: 48 }));
    }
}

#[test]
fn fitting_keeps_a_leading_bare_link_that_is_shorter_than_its_parts() {
    let document = parse("1. [https://example.com](https://example.com) ~~gone~~", &[]).unwrap();
    let target = target("discord-markdown").unwrap();
    for search in FIT_SEARCHES {
        let options = Options { search: Some(search), maximum: Some(25) };
        let result = project_with(&document, target, &Facts::default(), &options);
        assert_eq!(result.field(FieldName::Text).unwrap().text, "1. https://example.com/ …");
        assert_eq!(result.measurements[0].value, 25);
        assert!(result.changes.iter().all(|change| change.class != Class::Blocked));
    }
}

#[test]
fn fitting_across_a_declared_image_preserves_its_block_and_alt() {
    let document = parse("ab\n\n::media{id=\"a\"}\n\npq rs tu", &[Media { id: "a", cover: None }]).unwrap();
    let items = [MediaFact { id: "a", format: Format::Image, alt: Some("Map"), spoiler: false, inline: true }];
    let facts = Facts { items: Some(&items), media: Some(MediaKind::Image), media_count: 1, ..Facts::default() };
    let target = target("slack-blocks").unwrap();
    let image = Block::Media {
        items: vec![Item { reference: "media:a".into(), alt: Some("Map".into()), spoiler: false }],
        layout: None,
    };
    for (maximum, text, start, blocks) in [
        (4, "a…", 1, vec![Block::Text("a…".into()), image.clone()]),
        (5, "ab\n\n…", 21, vec![Block::Text("ab".into()), image, Block::Text("…".into())]),
    ] {
        let [monotone, exhaustive] = FIT_SEARCHES.map(|search| {
            project_with(&document, target, &facts, &Options { search: Some(search), maximum: Some(maximum) })
        });
        assert_eq!(monotone, exhaustive, "maximum {maximum}");
        let mut changes = vec![Change {
            class: Class::Approximated,
            feature: Feature::Text,
            reason: "text_truncated",
            field: FieldName::Text,
            range: Some(Range { start, end: 29 }),
            truncated: Some(Truncated { unit: Unit::CodePoints, maximum: maximum as u32, value: 12, exact: true }),
            slot: None,
        }];
        if maximum == 4 {
            changes.push(Change {
                class: Class::Approximated,
                feature: Feature::Media,
                reason: "media_after_cut",
                field: FieldName::Text,
                range: Some(Range { start: 4, end: 19 }),
                truncated: None,
                slot: None,
            });
        }
        assert_eq!(
            monotone,
            Projection {
                fields: vec![Field { name: FieldName::Text, text: text.into(), links: vec![], entities: vec![] }],
                measurements: vec![
                    Measurement {
                        field: FieldName::Text,
                        unit: Unit::CodePoints,
                        value: text.chars().count(),
                        maximum: Some(maximum),
                        item: None,
                        block: None
                    },
                    Measurement {
                        field: FieldName::Alt,
                        unit: Unit::CodePoints,
                        value: 3,
                        maximum: Some(2000),
                        item: Some(0),
                        block: Some(1)
                    },
                ],
                changes,
                media: vec!["a".into()],
                blocks,
                items: vec![],
                parts: vec![],
            },
            "maximum {maximum}"
        );
    }
}

fn fitting_document(size: usize) -> Document {
    parse(&"word, https://example.com/x 12 ".repeat(size / 31), &[]).unwrap()
}

fn fitting_options(size: usize, search: Search) -> Options {
    Options { search: Some(search), maximum: Some(size / 2) }
}

#[test]
fn fitting_searches_agree_on_growing_inputs() {
    let target = target("tiktok-plain").unwrap();
    let video = Facts { media: Some(MediaKind::Video), media_count: 1, ..Facts::default() };
    for size in FIT_SIZES {
        let document = fitting_document(size);
        for facts in [Facts::default(), video] {
            let [monotone, exhaustive] =
                FIT_SEARCHES.map(|search| project_with(&document, target, &facts, &fitting_options(size, search)));
            assert_eq!(monotone, exhaustive, "{size}");
            let fitted = &monotone.field(FieldName::Text).unwrap().text;
            if facts.media.is_none() {
                assert_eq!(fitted, document.text().trim_end(), "{size}");
            } else {
                assert!(fitted.starts_with("word, https://example.com/x 12 ") && fitted.ends_with('…'), "{size}");
                let measured = monotone
                    .measurements
                    .iter()
                    .find(|measurement| measurement.field == FieldName::Text && measurement.maximum.is_some())
                    .unwrap();
                assert_eq!(measured.maximum, Some(size / 2), "{size}");
                assert!(measured.value <= size / 2, "{size}");
            }
        }
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_fitting_searches() {
    let target = target("tiktok-plain").unwrap();
    for size in FIT_SIZES {
        let document = fitting_document(size);
        for search in FIT_SEARCHES {
            let options = fitting_options(size, search);
            let start = std::time::Instant::now();
            let projection = project_with(&document, target, &Facts::default(), &options);
            println!("{size} {search:?} {:?} {}", start.elapsed(), projection.fields[0].text.len());
        }
    }
}
