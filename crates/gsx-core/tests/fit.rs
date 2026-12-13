mod support;

use gsx_core::document::{Document, Media, Range, parse};
use gsx_core::project::{
    Block, Change, Class, Facts, Feature, Field, FieldName, Format, Item, Measurement, MediaFact, MediaKind, Options,
    Overflow, Placement, Projection, Search, Target, Truncated, Unit, project_with,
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

fn title_targets() -> [(&'static str, Facts<'static>, FieldName, Unit, usize); 2] {
    let photo = Facts { media: Some(MediaKind::Image), media_count: 1, ..Facts::default() };
    [
        ("youtube-plain", Facts::default(), FieldName::Description, Unit::Utf8Bytes, 5000),
        ("tiktok-plain", photo, FieldName::Text, Unit::Utf16CodeUnits, 4000),
    ]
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
        let stem = "a".repeat(prefix - "e\u{301} ".len());
        let markdown = format!("{stem}e**\u{301} bcd**");
        let document = parse(&markdown, &[]).unwrap();
        for (room, suffix, value, kept) in [(2, "…", 1, 0), (3, "e\u{301}…", 3, 4)] {
            let maximum = stem.len() + room;
            let result = fit(&document, "facebook-plain", &Facts::default(), Some(maximum));
            assert_eq!(result.field(FieldName::Text).unwrap().text, format!("{stem}{suffix}"));
            assert_measurement(&result, FieldName::Text, Unit::CodePoints, stem.len() + value, maximum);
            let cut = text_cut(&result);
            let start = (stem.len() + kept) as u32;
            assert_eq!(cut.range, Some(Range { start, end: markdown.encode_utf16().count() as u32 }));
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

const FIT_CASES: [(usize, &str); 4] = [(5_000, "word, …"), (10_000, "word, …"), (20_000, "word, …"), (40_000, "word…")];
const FIT_PHRASE: &str = "word, https://example.com/x 12 ";
const FIT_SEARCHES: [Search; 2] = [Search::Monotone, Search::Exhaustive];

fn fit(document: &Document, name: &str, facts: &Facts, maximum: Option<usize>) -> Projection {
    let target = target(name).unwrap();
    let [monotone, exhaustive] =
        FIT_SEARCHES.map(|search| project_with(document, target, facts, &Options { search: Some(search), maximum }));
    assert_eq!(monotone, exhaustive, "{name} maximum {maximum:?}");
    monotone
}

fn text_cut(result: &Projection) -> &Change {
    result.changes.iter().find(|change| change.reason == "text_truncated").unwrap()
}

fn assert_measurement(result: &Projection, field: FieldName, unit: Unit, value: usize, maximum: usize) {
    assert!(
        result.measurements.contains(&Measurement {
            field,
            unit,
            value,
            maximum: Some(maximum),
            item: None,
            block: None,
        }),
        "{:?}",
        result.measurements
    );
}

#[test]
fn one_over_the_limit_drops_the_whole_final_hashtag() {
    let document = parse(&format!("p #{}", "x".repeat(45)), &[]).unwrap();
    let result = fit(&document, "facebook-plain", &Facts::default(), Some(47));
    assert_eq!(result.field(FieldName::Text).unwrap().text, "p…");
    assert_eq!(result.changes[0].range, Some(Range { start: 1, end: 48 }));
    assert_measurement(&result, FieldName::Text, Unit::CodePoints, 2, 47);
}

#[test]
fn fitting_keeps_a_leading_bare_link_that_is_shorter_than_its_parts() {
    let document = parse("1. [https://example.com](https://example.com) ~~gone~~", &[]).unwrap();
    let result = fit(&document, "discord-markdown", &Facts::default(), Some(25));
    assert_eq!(result.field(FieldName::Text).unwrap().text, "1. https://example.com/ …");
    assert_eq!(result.measurements[0].value, 25);
    assert!(result.changes.iter().all(|change| change.class != Class::Blocked));
}

#[test]
fn one_unit_over_keeps_the_separator_after_an_address_whose_grapheme_holds_a_space() {
    let long = format!("{} mail://a.com/\u{600} ...", "\u{1000}".repeat(262));
    for (input, maximum, expected, value, start) in [
        ("[https://a.com/](https://a.com/)\u{600} . x", 27, "https://a.com/\u{600} …", 27, 34),
        ("*x* mail://a.com/\u{600} ...", 19, "x mail://a.com/\u{600} …", 19, 19),
        (&long, 280, &*long.replace("...", "…"), 280, 278),
    ] {
        let document = parse(input, &[]).unwrap();
        let facts = Facts { max_characters: Some(maximum), ..Facts::default() };
        let result = fit(&document, "x-plain", &facts, None);
        assert_eq!(result.field(FieldName::Text).unwrap().text, expected);
        assert_measurement(&result, FieldName::Text, Unit::XWeighted, value, maximum as usize);
        let cut = text_cut(&result);
        assert_eq!(cut.range.unwrap().start, start);
        assert!(!result.is_blocked());
    }
}

#[test]
fn trimming_after_a_bare_link_keeps_the_single_encoded_destination() {
    let [youtube, tiktok] = title_targets();
    let url = "https://a.com/\u{600}";
    let plain = format!("[{url}]({url})");
    let styled = format!("[{url}**\u{600}**]({url}\u{600})");
    let single = "https://a.com/%D8%80";
    let double = "https://a.com/%D8%80%D8%80";
    let accent = format!("` a{}`", "\u{301}".repeat(30));
    for (&(name, ref facts, field, unit, maximum), link, address, length, tail, value, original) in [
        (&youtube, &plain, single, 4976, "` abcdef`", 5000, 5004),
        (&tiktok, &plain, single, 3978, "` abcdef`", 4000, 4006),
        (&youtube, &plain, single, 4950, accent.as_str(), 4974, 5033),
        (&youtube, &styled, double, 4970, "` abcdef`", 5000, 5004),
        (&tiktok, &styled, double, 3972, "` abcdef`", 4000, 4006),
        (&youtube, &styled, double, 4940, accent.as_str(), 4970, 5029),
    ] {
        let stem = "x".repeat(length);
        let prefix = format!(">\n\nTrip\n{stem} {link}");
        let input = format!("{prefix}{tail}");
        let document = parse(&input, &[]).unwrap();
        let result = fit(&document, name, facts, None);
        assert!(result.changes.iter().all(|change| change.class != Class::Blocked));
        assert_eq!(result.field(FieldName::Title).unwrap().text, "Trip");
        let body = result.field(field).unwrap();
        let start = length as u32 + 1;
        assert_eq!(body.links, [Range { start, end: start + address.len() as u32 }]);
        assert_eq!(body.text, format!("{stem} {address}…"));
        assert_measurement(&result, field, unit, value, maximum);
        let cut = text_cut(&result);
        assert_eq!(cut.field, field);
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum: maximum as u32, value: original, exact: false }));
        let range = cut.range.unwrap();
        assert_eq!(
            range,
            Range { start: prefix.encode_utf16().count() as u32, end: input.encode_utf16().count() as u32 }
        );
        assert_eq!(document.source(range), tail);
    }
}

#[test]
fn trimming_markdown_after_a_bare_link_keeps_the_destination() {
    let stem = "x".repeat(1976);
    let url = "https://a.com/\u{600}";
    let input = format!("{stem} [{url}]({url})` abcdef`");
    let document = parse(&input, &[]).unwrap();
    let result = fit(&document, "discord-markdown", &Facts::default(), None);
    assert!(!result.is_blocked());
    let body = result.field(FieldName::Text).unwrap();
    assert_eq!(body.links, []);
    assert_eq!(body.text, format!("{stem} https://a.com/%D8%80`…`"));
    assert_measurement(&result, FieldName::Text, Unit::CodePoints, 2000, 2000);
    let cut = result.changes.iter().find(|change| change.truncated.is_some()).unwrap();
    assert_eq!(cut.range, Some(Range { start: 2011, end: 2020 }));
    assert_eq!(document.source(cut.range.unwrap()), "` abcdef`");
    assert_eq!(cut.truncated, Some(Truncated { unit: Unit::CodePoints, maximum: 2000, value: 2006, exact: false }));
}

#[test]
fn trimming_a_cluster_after_a_destination_starts_at_the_first_outside_leaf() {
    let url = "https://a.com/\u{600}";
    let one = format!("[{url}]({url})");
    let two = "[a\u{600}](https://a.com/)[\u{600}](https://b.com/)";
    for (length, input, suffix, links, weight, start) in [
        (4974, one.as_str(), "https://a.com/%D8%80 …", vec![Range { start: 4975, end: 4995 }], 4999, 5019),
        (
            4955,
            two,
            "a\u{600} (https://a.com/)\u{600} (https://b.com/)…",
            vec![Range { start: 4960, end: 4974 }, Range { start: 4978, end: 4992 }],
            4998,
            5005,
        ),
    ] {
        let stem = "x".repeat(length);
        let input = format!(">\n\nTrip\n{stem} {input}**\u{600}**, abcdef");
        let document = parse(&input, &[]).unwrap();
        let result = fit(&document, "youtube-plain", &Facts::default(), None);
        assert!(!result.is_blocked());
        assert_eq!(result.field(FieldName::Title).unwrap().text, "Trip");
        let body = result.field(FieldName::Description).unwrap();
        assert_eq!(body.links, links);
        assert_eq!(body.text, format!("{stem} {suffix}"));
        assert_measurement(&result, FieldName::Description, Unit::Utf8Bytes, weight, 5000);
        let cut = result.changes.iter().find(|change| change.truncated.is_some()).unwrap();
        assert_eq!(cut.range, Some(Range { start, end: start + 11 }));
        assert_eq!(document.source(cut.range.unwrap()), "\u{600}**, abcdef");
        assert_eq!(cut.truncated, Some(Truncated { unit: Unit::Utf8Bytes, maximum: 5000, value: 5005, exact: true }));
    }
}

#[test]
fn a_cut_inside_a_link_excludes_the_retained_destination() {
    let document = parse("[red blue](https://a.com/)", &[]).unwrap();
    let result = fit(&document, "facebook-plain", &Facts::default(), Some(21));
    let field = result.field(FieldName::Text).unwrap();
    assert_eq!(field.text, "red… (https://a.com/)");
    assert_eq!(field.links, [Range { start: 6, end: 20 }]);
    assert_measurement(&result, FieldName::Text, Unit::CodePoints, 21, 21);
    let cut = result.changes.iter().find(|change| change.truncated.is_some()).unwrap();
    assert!(cut.truncated.unwrap().exact);
    assert_eq!(document.source(cut.range.unwrap()), " blue");
}

#[test]
fn telegram_keeps_the_address_on_either_side_of_inline_code() {
    let link = format!("[ab `z` {}](https://a.com/)", "x".repeat(4100));
    let open = "<u><a href=\"https://a.com/\">";
    let expected = format!("{open}ab </a></u><code>z</code>{open} {}…</a></u>", "x".repeat(4090));
    for (suffix, end, exact) in [("", 4108, true), (" after", 4131, false)] {
        let input = format!("{link}{suffix}");
        let result = fit(&parse(&input, &[]).unwrap(), "telegram-html", &Facts::default(), None);
        assert!(!result.is_blocked());
        assert_eq!(result.field(FieldName::Text).unwrap().text, expected);
        assert_measurement(&result, FieldName::Text, Unit::CodePoints, 4096, 4096);
        let cut = result.changes.iter().find(|change| change.truncated.is_some()).unwrap();
        assert_eq!(cut.range, Some(Range { start: 4098, end }));
        assert_eq!(cut.truncated.unwrap().exact, exact);
    }
}

#[test]
fn telegram_removes_only_empty_anchor_segments_at_the_cut() {
    for (label, expected, dropped, exact) in [
        ("`z`**abcdefgh**", "<code>z</code><u><a href=\"https://a.co/\"><b>abcd…</b></a></u>", "efgh**", true),
        ("a`abcdefgh`", "<u><a href=\"https://a.co/\">a</a></u><code>abcd…</code>", "`abcdefgh`](https://a.co)", false),
        ("**`abcdefgh`**", "<code>abcde…</code>", "`abcdefgh`**](https://a.co)", false),
    ] {
        let document = parse(&format!("[{label}](https://a.co)"), &[]).unwrap();
        let result = fit(&document, "telegram-html", &Facts::default(), Some(6));
        assert_eq!(result.field(FieldName::Text).unwrap().text, expected);
        let cut = result.changes.iter().find(|change| change.truncated.is_some()).unwrap();
        assert_eq!(document.source(cut.range.unwrap()), dropped);
        assert_eq!(cut.truncated.unwrap().exact, exact);
    }
}

#[test]
fn telegram_skips_the_link_inside_a_split_time_label() {
    let document = parse("::time[[ab `z`abcdef](https://a.co)]{unix=3}", &[]).unwrap();
    let result = fit(&document, "telegram-html", &Facts::default(), Some(6));
    assert_eq!(
        result.field(FieldName::Text).unwrap().text,
        "<tg-time unix=\"3\">ab </tg-time><code>z</code><tg-time unix=\"3\">a…</tg-time>"
    );
    let cut = result.changes.iter().find(|change| change.truncated.is_some()).unwrap();
    assert!(cut.truncated.unwrap().exact);
    assert_eq!(document.source(cut.range.unwrap()), "bcdef](https://a.co)]{unix=3}");
}

#[test]
fn a_cut_between_two_retained_destinations_is_inexact() {
    let input = "[a ::time[[red blue](https://b.co)]{unix=3} tail](https://a.co)";
    let document = parse(input, &[]).unwrap();
    let facts = Facts { max_characters: Some(59), ..Facts::default() };
    let result = fit(&document, "x-plain", &facts, None);
    assert!(!result.is_blocked());
    let field = result.field(FieldName::Text).unwrap();
    assert_eq!(field.text, "a red… (https://b.co/) (https://a.co/)");
    assert_eq!(field.links, [Range { start: 8, end: 21 }, Range { start: 24, end: 37 }]);
    assert_measurement(&result, FieldName::Text, Unit::XWeighted, 59, 59);
    let cut = result.changes.iter().find(|change| change.truncated.is_some()).unwrap();
    assert_eq!(document.source(cut.range.unwrap()), " blue](https://b.co)]{unix=3} tail");
    assert!(!cut.truncated.unwrap().exact);
}

#[test]
fn a_thread_cut_uses_the_final_part_end_and_excludes_a_trailing_destination() {
    let facts = Facts { overflow: Overflow::Thread, ..Facts::default() };
    let label = "a".repeat(4098);
    let link = format!("[{label}](https://a.co)");
    let blank = "\n\n\u{200b}";
    for (heading, tail, dropped, exact) in [
        (&label, blank, "aaa\n\n\u{200b}", true),
        (&link, "", "aaa", true),
        (&link, blank, "aaa](https://a.co)\n\n\u{200b}", false),
    ] {
        let input = format!("Begin\n\n# {heading}{tail}");
        let document = parse(&input, &[]).unwrap();
        let result = fit(&document, "telegram-html", &facts, None);
        assert!(!result.is_blocked());
        let part = &result.parts[1];
        assert_eq!(part.range, Range { start: 7, end: input.encode_utf16().count() as u32 });
        let cut = result.changes.iter().find(|change| change.truncated.is_some()).unwrap();
        assert_eq!(document.source(cut.range.unwrap()), dropped);
        assert_eq!(cut.truncated.unwrap().exact, exact);
    }
}

#[test]
fn a_native_link_changes_the_discarded_range_only_if_retained() {
    let document = parse("[red blue](https://a.com/)", &[]).unwrap();
    for (entities_allowed, dropped) in [(true, " blue"), (false, " blue](https://a.com/)")] {
        let facts = Facts { entities_allowed, caption_limit: Some(4), ..Facts::default() };
        let result = fit(&document, "telegram-entities", &facts, None);
        let field = result.field(FieldName::Text).unwrap();
        assert_eq!(field.text, "red…");
        assert_eq!(field.entities.iter().any(|e| e.value.as_deref() == Some("https://a.com/")), entities_allowed);
        let cut = result.changes.iter().find(|change| change.truncated.is_some()).unwrap();
        assert!(cut.truncated.unwrap().exact);
        assert_eq!(document.source(cut.range.unwrap()), dropped);
    }
}

#[test]
fn a_shortened_autolink_shares_its_source_with_the_retained_address() {
    let document = parse("<https://a.com/>", &[]).unwrap();
    let facts = Facts { entities_allowed: true, caption_limit: Some(4), ..Facts::default() };
    let result = fit(&document, "telegram-entities", &facts, None);
    let field = result.field(FieldName::Text).unwrap();
    assert_eq!(field.entities.last().unwrap().value.as_deref(), Some("https://a.com/"));
    let cut = result.changes.iter().find(|change| change.truncated.is_some()).unwrap();
    assert!(!cut.truncated.unwrap().exact);
}

#[test]
fn trimming_keeps_the_protected_token_after_a_link() {
    let stem = "x".repeat(4977);
    for (extra, end) in [("", 5050), ("\u{301}", 5051)] {
        let input = format!(">\n\nTrip\n{stem} [https://a.com/](https://a.com/){extra}{}", "z".repeat(32));
        let document = parse(&input, &[]).unwrap();
        let result = fit(&document, "youtube-plain", &Facts::default(), None);
        let field = result.field(FieldName::Description).unwrap();
        assert_eq!(field.text, format!("{stem} … (https://a.com/)"));
        assert_measurement(&result, FieldName::Description, Unit::Utf8Bytes, 4998, 5000);
        let cut = result.changes.iter().find(|change| change.truncated.is_some()).unwrap();
        assert_eq!(cut.range, Some(Range { start: 4987, end }));
        assert!(!cut.truncated.unwrap().exact);
    }

    let stem = "x".repeat(4973);
    let input = format!(">\n\nTrip\n{stem} [abc\u{600}](https://a.com/)\u{301}{}", "z".repeat(32));
    let result = fit(&parse(&input, &[]).unwrap(), "youtube-plain", &Facts::default(), None);
    assert!(!result.is_blocked());
    assert_eq!(result.field(FieldName::Title).unwrap().text, "Trip");
    let field = result.field(FieldName::Description).unwrap();
    assert_eq!(field.text, format!("{stem} abc… (https://a.com/)"));
    assert_eq!(field.links, [Range { start: 4980, end: 4994 }]);
    assert_measurement(&result, FieldName::Description, Unit::Utf8Bytes, 4997, 5000);
    let cut = result.changes.iter().find(|change| change.truncated.is_some()).unwrap();
    assert_eq!(cut.range, Some(Range { start: 4986, end: 5037 }));
}

#[test]
fn trimming_preserves_continuous_urls_with_letters_or_combining_marks() {
    let [youtube, tiktok] = title_targets();
    let url = "https://a.com/\u{600}";
    for (&(name, ref facts, field, unit, maximum), length, accents, weight, original, range) in [
        (&youtube, 4975, "\u{301}", 4978, 5030, Range { start: 4983, end: 5051 }),
        (&tiktok, 3977, "\u{301}\u{301}", 3978, 4032, Range { start: 3985, end: 4054 }),
        (&youtube, 4975, "", 4978, 5028, Range { start: 4983, end: 5050 }),
        (&tiktok, 3977, "", 3978, 4030, Range { start: 3985, end: 4052 }),
    ] {
        let stem = "x".repeat(length);
        let tail = format!(" [{url}]({url}){accents}{}", "z".repeat(32));
        let document = parse(&format!(">\n\nTrip\n{stem}{tail}"), &[]).unwrap();
        let result = fit(&document, name, facts, None);
        assert!(!result.is_blocked());
        assert_eq!(result.field(FieldName::Title).unwrap().text, "Trip");
        let body = result.field(field).unwrap();
        assert_eq!(body.links, []);
        assert_eq!(body.text, format!("{stem}…"));
        assert_measurement(&result, field, unit, weight, maximum);
        let cut = text_cut(&result);
        assert_eq!((cut.field, cut.range), (field, Some(range)));
        assert_eq!(document.source(range), tail);
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum: maximum as u32, value: original, exact: true }));
    }
}

#[test]
fn trimming_respects_the_rendered_link_limit() {
    let links = (0..5).map(|i| format!("[{i}](https://a.com/{i})")).collect::<Vec<_>>().join(" ");
    let shown = (0..5).map(|i| format!("{i} (https://a.com/{i})")).collect::<Vec<_>>().join(" ");
    for (n, destination, ending) in [(395, 5, "abc…"), (377, 0, "abc\u{600} (https://a.com/0)…")] {
        let stem = "x".repeat(n);
        let input = format!("{stem} {links} [abc\u{600}](https://a.com/{destination})` abcdef`");
        let result = fit(&parse(&input, &[]).unwrap(), "threads-entities", &Facts::default(), None);
        assert!(!result.is_blocked());
        assert_eq!(result.field(FieldName::Text).unwrap().text, format!("{stem} {shown} {ending}"));
        assert_measurement(&result, FieldName::Text, Unit::ThreadsWeighted, 500, 500);
        assert_measurement(&result, FieldName::Text, Unit::Links, 5, 5);
        assert_eq!(result.changes.iter().any(|c| c.reason == "link_limit_exceeded"), destination == 5);
    }
    let stem = "x".repeat(371);
    let input = format!("{stem} {links} [Go](https://b.com)https://a.com/abcdefghijklmnop");
    let document = parse(&input, &[]).unwrap();
    let result = fit(&document, "threads-entities", &Facts::default(), None);
    assert_eq!(result.field(FieldName::Text).unwrap().text, format!("{stem} {shown} …"));
    assert_measurement(&result, FieldName::Text, Unit::ThreadsWeighted, 473, 500);
    assert_measurement(&result, FieldName::Text, Unit::Links, 5, 5);
    assert!(result.changes.iter().any(|c| c.reason == "link_limit_exceeded"));
    let cut = text_cut(&result);
    assert_eq!(cut.range, Some(Range { start: 478, end: 526 }));
    assert_eq!(cut.truncated, Some(Truncated { unit: Unit::ThreadsWeighted, maximum: 500, value: 504, exact: true }));
}

#[test]
fn empty_links_preserve_the_last_rendered_destination_boundary() {
    let stem = "x".repeat(392);
    let first = (0..4).map(|i| format!("[{i}](https://a.com/{i})")).collect::<Vec<_>>().join(" ");
    let shown = (0..4).map(|i| format!("{i} (https://a.com/{i})")).collect::<Vec<_>>().join(" ");
    let url = "https://a.com/abcdefghijklmnop";
    let unit = Unit::ThreadsWeighted;
    for (links, gap, start, weight, value, hidden) in [
        ("[`Go`](https://b.com)", "", 498, 493, 522, false),
        ("[`Go`](https://b.com)[](https://c.com)", "", 515, 493, 522, true),
        ("[`Go`](https://b.com)[](https://c.com)", " ", 516, 494, 523, true),
        ("Go[](https://b.com)", "", 496, 493, 522, false),
    ] {
        let input = format!("{stem} {first} {links}{gap}{url}");
        let document = parse(&input, &[]).unwrap();
        let result = fit(&document, "threads-entities", &Facts::default(), None);
        assert!(!result.is_blocked());
        let field = result.field(FieldName::Text).unwrap();
        assert_eq!(field.text, format!("{stem} {shown} Go (https://b.com/){gap}…"));
        assert_eq!(field.links.len(), 5);
        assert_eq!(field.links[4], Range { start: 477, end: 491 });
        assert_measurement(&result, FieldName::Text, unit, weight, 500);
        assert_measurement(&result, FieldName::Text, Unit::Links, 5, 5);
        let omitted = result.changes.iter().find(|change| change.reason == "link_limit_exceeded");
        assert_eq!(
            omitted.map(|c| (c.class, c.range)),
            hidden.then_some((Class::Unwrapped, Some(Range { start: 498, end: 515 })))
        );
        let cut = text_cut(&result);
        let range = Range { start, end: start + 30 };
        assert_eq!(cut.range, Some(range));
        assert_eq!(document.source(range), url);
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum: 500, value, exact: true }));
    }
}

#[test]
fn trimming_rechecks_the_weight_with_the_address_separator() {
    let unit = Unit::MastodonWeighted;
    for (tail, maximum, expected, weight, original, start, exact) in [
        ("\u{600}` abcdef`", 23, "…", 1, 30, 0, false),
        ("\u{600}` a`", 24, "…", 1, 25, 0, false),
        ("\u{600}` abcdef`", 25, "…", 1, 30, 0, false),
        (" abcdef", 25, "https://a.com/ …", 25, 30, 16, true),
    ] {
        let input = format!("`https://a.com/`{tail}");
        let document = parse(&input, &[]).unwrap();
        let facts = Facts { max_characters: Some(maximum), ..Facts::default() };
        let result = fit(&document, "mastodon-plain", &facts, None);
        assert!(!result.is_blocked());
        let field = result.field(FieldName::Text).unwrap();
        assert_eq!(field.text, expected);
        assert_eq!(field.links, []);
        assert_measurement(&result, FieldName::Text, unit, weight, maximum as usize);
        let cut = text_cut(&result);
        assert_eq!(cut.field, FieldName::Text);
        assert_eq!(cut.range, Some(Range { start, end: input.encode_utf16().count() as u32 }));
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum, value: original, exact }));
    }
}

#[test]
fn trimming_after_title_removal_drops_the_whole_grapheme() {
    let [youtube, tiktok] = title_targets();
    let punctuation = "\u{600}, abcdef";
    let url = " \u{600}https://a.com/abcdefghij";
    for (&(name, ref facts, field, unit, maximum), length, tail, measured, original, range) in [
        (&youtube, 4994, punctuation, 4997, 5004, Range { start: 5002, end: 5011 }),
        (&tiktok, 3997, punctuation, 3998, 4006, Range { start: 4005, end: 4014 }),
        (&youtube, 4993, url, 4996, 5020, Range { start: 5001, end: 5027 }),
        (&tiktok, 3996, url, 3997, 4022, Range { start: 4004, end: 4030 }),
        (&youtube, 4984, " \u{600}https://a.com/", 4987, 5001, Range { start: 4992, end: 5008 }),
    ] {
        let stem = "x".repeat(length);
        let document = parse(&format!(">\n\nTrip\n{stem}{tail}"), &[]).unwrap();
        let result = fit(&document, name, facts, None);
        assert!(!result.is_blocked());
        assert_eq!(result.field(FieldName::Title).unwrap().text, "Trip");
        let body = result.field(field).unwrap();
        assert_eq!(body.text, format!("{stem}…"));
        assert_eq!(body.links, []);
        assert_measurement(&result, field, unit, measured, maximum);
        let cut = text_cut(&result);
        assert_eq!((cut.field, cut.range), (field, Some(range)));
        assert_eq!(document.source(range), tail);
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum: maximum as u32, value: original, exact: true }));
    }
}

#[test]
fn fitting_protects_a_url_starting_inside_a_grapheme_across_leaves() {
    let facts = Facts { max_characters: Some(8), characters_reserved_per_url: Some(23), ..Facts::default() };
    let unit = Unit::MastodonWeighted;
    for (scheme, expected, start, end) in
        [("\u{600}https", "abc…", 3, 35), ("\u{600}**h**ttps", "abc…", 3, 39), ("https", "abc …", 4, 34)]
    {
        let input = format!("abc {scheme}://a.com/abcdefghijklmnop");
        let document = parse(&input, &[]).unwrap();
        let result = fit(&document, "mastodon-plain", &facts, None);
        assert!(!result.is_blocked());
        assert_eq!(result.field(FieldName::Text).unwrap().text, expected);
        assert_measurement(&result, FieldName::Text, unit, expected.chars().count(), 8);
        let cut = text_cut(&result);
        assert_eq!(cut.range, Some(Range { start, end }));
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum: 8, value: 27, exact: true }));
    }
}

#[test]
fn fitting_keeps_adjacent_hashtags_together_only_when_they_share_a_grapheme() {
    let unit = Unit::MastodonWeighted;
    for (input, maximum, expected, range, value) in [
        ("#abc#defghijklmnop", 5, "#abc…", Range { start: 4, end: 18 }, 18),
        ("#abc\u{d4e}#defghijklmnop", 5, "…", Range { start: 0, end: 19 }, 18),
        ("#abc\u{d4e}#def\u{d4e}#ghijklmnop", 10, "…", Range { start: 0, end: 21 }, 19),
    ] {
        let facts = Facts { max_characters: Some(maximum), ..Facts::default() };
        let result = fit(&parse(input, &[]).unwrap(), "mastodon-plain", &facts, None);
        assert!(!result.is_blocked());
        assert_eq!(result.field(FieldName::Text).unwrap().text, expected);
        assert_measurement(&result, FieldName::Text, unit, expected.chars().count(), maximum as usize);
        let cut = text_cut(&result);
        assert_eq!(cut.range, Some(range));
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum, value, exact: true }));
    }
}

#[test]
fn fitting_protects_urls_across_unwrapped_inline_code_after_title_removal() {
    let pair = "**h**ttps://a.com/\u{600}`\u{600}`https://b.com/abcdefghijklmnop";
    let code = "**h**ttps://a.com/`\u{600}`#fragment";
    let literal = "**h**ttps://a.com/\u{600}#fragment";
    let [youtube, tiktok] = title_targets();
    for (&(name, ref facts, field, unit, maximum), length, urls, measured, value, range) in [
        (&youtube, 4981, pair, 4985, 5030, Range { start: 4992, end: 5042 }),
        (&tiktok, 3983, pair, 3985, 4030, Range { start: 3994, end: 4044 }),
        (&youtube, 4979, code, 4983, 5005, Range { start: 4990, end: 5018 }),
        (&youtube, 4979, literal, 4983, 5005, Range { start: 4990, end: 5016 }),
        (&tiktok, 3982, code, 3984, 4007, Range { start: 3993, end: 4021 }),
        (&tiktok, 3982, literal, 3984, 4007, Range { start: 3993, end: 4019 }),
    ] {
        let stem = "x".repeat(length);
        let document = parse(&format!(">\n\nTrip\n{stem} {urls}"), &[]).unwrap();
        let result = fit(&document, name, facts, None);
        assert!(!result.is_blocked());
        assert_eq!(result.field(FieldName::Title).unwrap().text, "Trip");
        let body = result.field(field).unwrap();
        assert_eq!(body.text, format!("{stem} …"));
        assert_eq!(body.links, []);
        assert_measurement(&result, field, unit, measured, maximum);
        let cut = text_cut(&result);
        assert_eq!((cut.field, cut.range), (field, Some(range)));
        assert_eq!(document.source(range), urls.strip_prefix("**").unwrap());
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum: maximum as u32, value, exact: true }));
    }
}

#[test]
fn fitting_protects_unwrapped_inline_urls_but_respects_spaces_and_code_blocks() {
    let facts = Facts { max_characters: Some(8), characters_reserved_per_url: Some(23), ..Facts::default() };
    let unit = Unit::MastodonWeighted;
    for (input, expected, start, value, exact) in [
        ("abc \u{600}`h`ttps://a.com/abcdefghijklmnop", "abc…", 3, 27, true),
        ("abc `h`ttps://a.com/abcdefghijklmnop", "abc …", 4, 27, false),
        ("abc https://a.com/`a`bcdefghijklmnop", "abc …", 4, 27, true),
        ("abc `https://a.com/abcdefghijklmnop`", "abc …", 4, 27, false),
        ("abc \u{600}`https://a.com/abcdefghijklmnop`", "abc…", 3, 27, true),
        ("abc `h `ttps://a.com/abcdefghijklmnop", "abc h …", 8, 35, true),
        ("```\nh\n```\n\nttps://a.com/abcdefghijklmnop", "h\n\n…", 11, 32, true),
    ] {
        let result = fit(&parse(input, &[]).unwrap(), "mastodon-plain", &facts, None);
        assert!(!result.is_blocked());
        assert_eq!(result.field(FieldName::Text).unwrap().text, expected, "{input}");
        assert_measurement(&result, FieldName::Text, unit, expected.chars().count(), 8);
        let cut = text_cut(&result);
        assert_eq!(cut.range, Some(Range { start, end: input.encode_utf16().count() as u32 }));
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum: 8, value, exact }));
    }
}

#[test]
fn fitting_keeps_the_same_url_whole_in_plain_text_and_unwrapped_code() {
    let url = "https://a.com/abcdefghijklmnop";
    let unit = Unit::MastodonWeighted;
    for (input, end, exact) in
        [(url, 30, true), (&format!("`{url}`"), 32, false), (&format!("```\n{url}\n```"), 38, false)]
    {
        let document = parse(input, &[]).unwrap();
        for (maximum, expected, weight) in [(8, "…", 1), (80, url, 23)] {
            let facts =
                Facts { max_characters: Some(maximum), characters_reserved_per_url: Some(23), ..Facts::default() };
            let result = fit(&document, "mastodon-plain", &facts, None);
            assert!(!result.is_blocked());
            assert_eq!(result.field(FieldName::Text).unwrap().text, expected, "{input}");
            assert_measurement(&result, FieldName::Text, unit, weight, maximum as usize);
            let cut = result.changes.iter().find(|change| change.reason == "text_truncated");
            if maximum == 8 {
                let cut = cut.unwrap();
                assert_eq!(cut.range, Some(Range { start: 0, end }));
                assert_eq!(cut.truncated, Some(Truncated { unit, maximum, value: 23, exact }));
            } else {
                assert!(cut.is_none());
            }
        }
    }
}

#[test]
fn fitting_counts_a_bare_url_once_when_code_contains_the_punctuation() {
    let unit = Unit::MastodonWeighted;
    for label in ["[https`://a.com/`](https://a.com/)", "[https`://a`.com/](https://a.com/)"] {
        for (n, maximum) in [
            (496, 26),
            (497, 26),
            (498, 26),
            (511, 26),
            (512, 26),
            (513, 26),
            (512, 27),
            (512, 30),
            (4082, 26),
            (4082, 30),
        ] {
            let letters = "x".repeat(n);
            let document = parse(&format!("{label}{letters} a more"), &[]).unwrap();
            let facts =
                Facts { max_characters: Some(maximum), characters_reserved_per_url: Some(23), ..Facts::default() };
            let result = fit(&document, "mastodon-plain", &facts, None);
            assert!(!result.is_blocked(), "{label} with {n} letters at {maximum}");
            let field = result.field(FieldName::Text).unwrap();
            let (suffix, weight) = if maximum == 30 { (" a more", 30) } else { (" a…", 26) };
            assert_eq!(field.text, format!("https://a.com/{letters}{suffix}"));
            assert_eq!(field.links, [Range { start: 0, end: 14 }]);
            assert_measurement(&result, FieldName::Text, unit, weight, maximum as usize);
            let cut = result.changes.iter().find(|change| change.reason == "text_truncated");
            if maximum == 30 {
                assert!(cut.is_none());
            } else {
                let cut = cut.unwrap();
                let range = Range { start: n as u32 + 36, end: n as u32 + 41 };
                assert_eq!(cut.range, Some(range));
                assert_eq!(document.source(range), " more");
                assert_eq!(cut.truncated, Some(Truncated { unit, maximum, value: 30, exact: true }));
            }
        }
    }
}

#[test]
fn fitting_rescans_after_a_long_protected_url() {
    let unit = Unit::MastodonWeighted;
    for label in ["[https`://a`.com/](https://a.com/)", "[https`://a.com/`](https://a.com/)"] {
        for (prefix, n, tail, maximum, expected, weight, value, start, exact) in [
            ("", 512, " a more", 25, " …", 25, 30, 546, true),
            ("", 512, " a more.", 25, " …", 25, 31, 546, true),
            ("", 512, " a `more`", 25, " …", 25, 30, 546, true),
            ("", 512, " a more.", 26, " a…", 26, 31, 548, true),
            ("", 512, " a `more`", 26, " a…", 26, 30, 548, true),
            ("", 512, " a `more`", 27, " a …", 27, 30, 549, false),
            ("", 512, " a more long sentence", 26, " a…", 26, 44, 548, true),
            ("", 497, " a `more`", 26, " a…", 26, 30, 533, true),
            ("", 4000, " a `more`", 26, " a…", 26, 30, 4036, true),
            ("", 4081, " a `more`", 25, " …", 25, 30, 4115, true),
            ("", 4081, " a `more`", 26, " a…", 26, 30, 4117, true),
            ("", 4081, " a more.", 26, " a…", 26, 31, 4117, true),
            ("", 4082, " a `more`", 25, " …", 25, 30, 4116, true),
            ("", 4082, " a `more`", 26, " a…", 26, 30, 4118, true),
            ("", 4082, " a more.", 26, " a…", 26, 31, 4118, true),
            ("", 4082, " a more long sentence", 26, " a…", 26, 44, 4118, true),
            ("", 4082, " a `more`", 27, " a …", 27, 30, 4119, false),
            ("A ", 512, " a more", 27, " …", 27, 32, 548, true),
            ("A ", 512, " a `more`", 28, " a…", 28, 32, 550, true),
        ] {
            let letters = "x".repeat(n);
            let input = format!("{prefix}{label}{letters}{tail}");
            let document = parse(&input, &[]).unwrap();
            let facts =
                Facts { max_characters: Some(maximum), characters_reserved_per_url: Some(23), ..Facts::default() };
            let result = fit(&document, "mastodon-plain", &facts, None);
            assert!(!result.is_blocked());
            let field = result.field(FieldName::Text).unwrap();
            assert_eq!(field.text, format!("{prefix}https://a.com/{letters}{expected}"));
            let offset = prefix.len() as u32;
            assert_eq!(field.links, [Range { start: offset, end: offset + 14 }]);
            assert_measurement(&result, FieldName::Text, unit, weight, maximum as usize);
            let cut = text_cut(&result);
            let range = Range { start, end: input.len() as u32 };
            assert_eq!(cut.range, Some(range));
            assert_eq!(document.source(range), &input[start as usize..]);
            assert_eq!(cut.truncated, Some(Truncated { unit, maximum, value, exact }));
        }
    }
}

#[test]
fn fitting_keeps_the_same_address_with_and_without_inline_code() {
    let unit = Unit::MastodonWeighted;
    for (source, explicit) in [
        ("[https://a.com/](https://a.com/)", true),
        ("[https`://a`.com/](https://a.com/)", true),
        ("https://a.com/", false),
        ("https`://a`.com/", false),
    ] {
        for n in [0, 4082] {
            let letters = "x".repeat(n);
            let input = format!("{source}{letters} a more");
            let document = parse(&input, &[]).unwrap();
            let links = if explicit { vec![Range { start: 0, end: 14 }] } else { vec![] };
            for maximum in 23..=26 {
                let facts =
                    Facts { max_characters: Some(maximum), characters_reserved_per_url: Some(23), ..Facts::default() };
                let result = fit(&document, "mastodon-plain", &facts, None);
                let field = result.field(FieldName::Text).unwrap();
                assert_eq!(field.links, links);
                if explicit && maximum < 25 {
                    assert!(result.is_blocked());
                    assert_eq!(field.text, format!("https://a.com/{letters} a more"));
                    assert_measurement(&result, FieldName::Text, unit, 30, maximum as usize);
                    assert!(result.changes.iter().any(|c| c.reason == "text_too_long" && c.class == Class::Blocked));
                    assert!(result.changes.iter().all(|c| c.truncated.is_none()));
                    continue;
                }
                assert!(!result.is_blocked());
                let (expected, weight, start) = match maximum {
                    25 => (format!("https://a.com/{letters} …"), 25, source.len() + n),
                    26 => (format!("https://a.com/{letters} a…"), 26, source.len() + n + 2),
                    _ => ("…".to_owned(), 1, 0),
                };
                assert_eq!(field.text, expected);
                assert_measurement(&result, FieldName::Text, unit, weight, maximum as usize);
                let cut = text_cut(&result);
                let range = Range { start: start as u32, end: input.len() as u32 };
                assert_eq!(cut.range, Some(range));
                assert_eq!(document.source(range), &input[start..]);
                assert_eq!(cut.truncated, Some(Truncated { unit, maximum, value: 30, exact: true }));
            }
        }
    }
}

#[test]
fn fitting_can_cut_before_a_link_that_needs_a_separator() {
    let unit = Unit::MastodonWeighted;
    for label in ["[https://a.com/](https://a.com/)", "[https`://a`.com/](https://a.com/)"] {
        for n in [0, 4082] {
            let input = format!("Hi {label}{} a more", "x".repeat(n));
            let document = parse(&input, &[]).unwrap();
            for maximum in 23..=26 {
                let facts =
                    Facts { max_characters: Some(maximum), characters_reserved_per_url: Some(23), ..Facts::default() };
                let result = fit(&document, "mastodon-plain", &facts, None);
                assert!(!result.is_blocked());
                let field = result.field(FieldName::Text).unwrap();
                assert_eq!(field.text, "Hi…");
                assert_eq!(field.links, []);
                assert_measurement(&result, FieldName::Text, unit, 3, maximum as usize);
                let cut = text_cut(&result);
                assert_eq!(cut.range, Some(Range { start: 2, end: input.len() as u32 }));
                assert_eq!(cut.truncated, Some(Truncated { unit, maximum, value: 33, exact: true }));
            }
        }
    }
}

#[test]
fn fitting_counts_an_address_separator_in_the_last_grapheme_once() {
    let stem = "က".repeat(262);
    for (source, expected, maximum, start) in [
        ("[https://a.com/](https://a.com/)\u{600} . x", "https://a.com/\u{600} …", Some(27), 34),
        ("[https`://a`.com/](https://a.com/)\u{600} . x", "https://a.com/\u{600} …", Some(27), 36),
        ("*x* mail://a.com/\u{600} ...", "x mail://a.com/\u{600} …", Some(19), 19),
        (&format!("{stem} mail://a.com/\u{600} ..."), &format!("{stem} mail://a.com/\u{600} …"), None, 278),
    ] {
        let document = parse(source, &[]).unwrap();
        let facts = Facts { max_characters: maximum, ..Facts::default() };
        let result = fit(&document, "x-plain", &facts, None);
        assert!(!result.is_blocked());
        let field = result.field(FieldName::Text).unwrap();
        assert_eq!(field.text, expected);
        if source.starts_with('[') {
            assert_eq!(field.links, [Range { start: 0, end: 14 }]);
        }
        let unit = Unit::XWeighted;
        let maximum = maximum.unwrap_or(280);
        assert_measurement(&result, FieldName::Text, unit, maximum as usize, maximum as usize);
        let cut = text_cut(&result);
        assert_eq!(cut.range, Some(Range { start, end: start + 3 }));
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum, value: maximum + 1, exact: true }));
    }
}

#[test]
fn fitting_keeps_the_separator_when_the_address_crosses_the_tail_window() {
    let marks = "\u{301}".repeat(254);
    for (space, last) in [(' ', 'x'), (' ', 'é'), ('\u{a0}', 'x'), ('\u{2003}', 'é')] {
        let input = format!("*x* https://a.com/\u{600}{space}. {last}{marks}");
        let document = parse(&input, &[]).unwrap();
        let facts = Facts { caption_limit: Some(274), ..Facts::default() };
        let result = fit(&document, "telegram-entities", &facts, None);
        assert_eq!(result.field(FieldName::Text).unwrap().text, format!("x https://a.com/\u{600}{space}…"));
        let unit = Unit::CodePoints;
        assert_measurement(&result, FieldName::Text, unit, 19, 274);
        let cut = text_cut(&result);
        assert_eq!(cut.range, Some(Range { start: 20, end: 277 }));
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum: 274, value: 275, exact: true }));
    }
}

#[test]
fn fitting_separates_only_an_address_at_the_visible_cut() {
    let unit = Unit::MastodonWeighted;
    for (input, maximum, expected, links, value, start, exact) in [
        ("https`:/`/a.com/example a more", 25, "https://a.com/example …", vec![], 30, 23, true),
        ("https`://a`.com/` a more`", 25, "https://a.com/ …", vec![], 30, 16, false),
        ("w`ww.`a.com/xyz a more", 15, "www.a.com/xyz …", vec![], 20, 15, true),
        ("https`://a`.com/e\u{301} a more", 25, "https://a.com/e\u{301} …", vec![], 30, 18, true),
        (
            "[https`://a`.com/](https://b.com) a more",
            50,
            "https://a.com/ (https://b.com/)…",
            vec![Range { start: 16, end: 30 }],
            56,
            33,
            true,
        ),
    ] {
        let document = parse(input, &[]).unwrap();
        let facts = Facts { max_characters: Some(maximum), characters_reserved_per_url: Some(23), ..Facts::default() };
        let result = fit(&document, "mastodon-plain", &facts, None);
        assert!(!result.is_blocked());
        let field = result.field(FieldName::Text).unwrap();
        assert_eq!(field.text, expected);
        assert_eq!(field.links, links);
        assert_measurement(&result, FieldName::Text, unit, maximum as usize, maximum as usize);
        let cut = text_cut(&result);
        assert_eq!(cut.range, Some(Range { start, end: input.encode_utf16().count() as u32 }));
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum, value, exact }));
    }
}

#[test]
fn fitting_preserves_clusters_at_native_code_and_math_boundaries() {
    let entities = Facts { entities_allowed: true, ..Facts::default() };
    for (target, input, maximum, expected, weight, start, exact) in [
        ("telegram-entities", "abc\u{600}`https://a.com/ abcdef`", 18, "abc\u{600}https://a.com…", 18, 4, false),
        ("telegram-entities", "`https://a.com/\u{600}`, abcdef", 17, "https://a.com/…", 15, 0, false),
        ("telegram-html-rich", "abc\u{600}$x$, abcdef", 7, "abc\u{600}<tg-math>x</tg-math>…", 6, 7, true),
        ("telegram-html-rich", "$x\u{600}$, abcdef", 4, "…", 1, 0, false),
    ] {
        let document = parse(input, &[]).unwrap();
        let result = fit(&document, target, &entities, Some(maximum));
        assert!(!result.is_blocked());
        assert_eq!(result.field(FieldName::Text).unwrap().text, expected);
        assert_measurement(&result, FieldName::Text, Unit::CodePoints, weight, maximum);
        let cut = text_cut(&result);
        assert_eq!(cut.range, Some(Range { start, end: input.encode_utf16().count() as u32 }));
        assert_eq!(cut.truncated.unwrap().exact, exact);
    }
}

#[test]
fn fitting_separates_the_ellipsis_after_a_link_when_math_disappears() {
    let unit = Unit::CodePoints;
    let link = r#"<u><a href="https://a.com/">https://a.com/</a></u>"#;
    for (input, suffix, start, value) in [
        ("[https://a.com/](https://a.com/)$long$ and more", " …", 32, 27),
        ("<https://a.com/>$long$ and more", " …", 16, 27),
        ("[https://a.com/](https://a.com/) $long$ and more", " …", 33, 28),
        ("[https://a.com/](https://a.com/)`long` and more", "<code>l…</code>", 32, 27),
    ] {
        let document = parse(input, &[]).unwrap();
        let result = fit(&document, "telegram-html-rich", &Facts::default(), Some(16));
        assert!(!result.is_blocked());
        assert_eq!(result.field(FieldName::Text).unwrap().text, format!("{link}{suffix}"));
        assert_measurement(&result, FieldName::Text, unit, 16, 16);
        let cut = text_cut(&result);
        let range = Range { start, end: input.len() as u32 };
        assert_eq!(cut.range, Some(range));
        assert_eq!(document.source(range), &input[start as usize..]);
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum: 16, value, exact: false }));
    }
}

#[test]
fn fitting_blocks_when_the_protected_address_alone_exceeds_the_limit() {
    let document = parse(&format!("[https`://a`.com/](https://a.com/){} a more", "x".repeat(512)), &[]).unwrap();
    let facts = Facts { max_characters: Some(22), characters_reserved_per_url: Some(23), ..Facts::default() };
    let result = fit(&document, "mastodon-plain", &facts, None);
    assert!(result.is_blocked());
    assert!(result.changes.iter().any(|c| c.reason == "text_too_long" && c.class == Class::Blocked));
    assert!(!result.changes.iter().any(|c| c.truncated.is_some()));
    assert_measurement(&result, FieldName::Text, Unit::MastodonWeighted, 30, 22);
}

#[test]
fn an_unwrapped_url_with_a_fragment_has_one_reserved_weight() {
    let document = parse("abc **h**ttps://a.com/`\u{600}`#fragment", &[]).unwrap();
    for reserved in [0, 11, 23] {
        let facts = Facts { max_characters: Some(80), characters_reserved_per_url: Some(reserved), ..Facts::default() };
        let result = fit(&document, "mastodon-plain", &facts, None);
        assert_eq!(result.field(FieldName::Text).unwrap().text, "abc https://a.com/\u{600}#fragment");
        assert_measurement(&result, FieldName::Text, Unit::MastodonWeighted, 4 + reserved as usize, 80);
    }
}

#[test]
fn only_native_code_entities_separate_tokens() {
    let inline = "abc `h`ttps://a.com/abcdefghijklmnop";
    let block = "```\nhttps://a.com/abcdefghijklmnop\n```";
    for (input, entities_allowed, expected, start, end, exact) in [
        (inline, true, "abc h…", 7, 36, true),
        (inline, false, "abc …", 4, 36, false),
        (block, true, "https:/…", 0, 38, false),
        (block, false, "…", 0, 38, false),
    ] {
        let document = parse(input, &[]).unwrap();
        let facts =
            Facts { entities_allowed, placement: Some(Placement::Story), caption_limit: Some(8), ..Facts::default() };
        let result = fit(&document, "telegram-entities", &facts, None);
        let field = result.field(FieldName::Text).unwrap();
        assert_eq!(field.text, expected);
        assert_eq!(field.entities.len(), usize::from(entities_allowed));
        let cut = text_cut(&result);
        assert_eq!(cut.range, Some(Range { start, end }));
        assert_eq!(cut.truncated.unwrap().exact, exact);
    }
}

#[test]
fn fitting_preserves_the_prefix_before_a_scheme_after_title_removal() {
    let [youtube, tiktok] = title_targets();
    let url = "https://a.com/abcdefghijklmnop";
    for ((name, facts, field, unit, maximum), length, weight, value, range) in [
        (youtube, 4980, 4985, 5012, Range { start: 4992, end: 5022 }),
        (tiktok, 3982, 3985, 4014, Range { start: 3994, end: 4024 }),
    ] {
        let stem = "x".repeat(length);
        let document = parse(&format!(">\n\nTrip\n{stem} `-`{url}"), &[]).unwrap();
        let result = fit(&document, name, &facts, None);
        assert!(!result.is_blocked());
        assert_eq!(result.field(FieldName::Title).unwrap().text, "Trip");
        assert_eq!(result.field(field).unwrap().text, format!("{stem} -…"));
        assert_measurement(&result, field, unit, weight, maximum);
        let cut = text_cut(&result);
        assert_eq!((cut.field, cut.range), (field, Some(range)));
        assert_eq!(document.source(range), url);
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum: maximum as u32, value, exact: true }));
    }
}

#[test]
fn fitting_protects_a_scheme_from_its_first_letter() {
    let unit = Unit::MastodonWeighted;
    let facts = Facts { max_characters: Some(10), characters_reserved_per_url: Some(23), ..Facts::default() };
    for (input, expected, start, value, exact) in [
        ("abc `-`https://a.com/abcdefghijklmnop", "abc -…", 7, 28, true),
        ("abc `.`https://a.com/abcdefghijklmnop", "abc .…", 7, 28, true),
        ("abc `+`https://a.com/abcdefghijklmnop", "abc +…", 7, 28, true),
        ("abc `1`https://a.com/abcdefghijklmnop", "abc 1…", 7, 35, true),
        ("abc `-` https://a.com/abcdefghijklmnop", "abc - …", 8, 29, true),
        ("abc -https://a.com/abcdefghijklmnop", "abc -…", 5, 28, true),
        ("abc `-h`ttps://a.com/abcdefghijklmnop", "abc -…", 4, 28, false),
        ("abc `-1.`a+2.b-c://host/pathlong", "abc -1.…", 9, 30, true),
        ("abc `1+-.`://host/pathlong", "abc 1+-.…", 10, 24, true),
    ] {
        let document = parse(input, &[]).unwrap();
        let result = fit(&document, "mastodon-plain", &facts, None);
        assert!(!result.is_blocked());
        assert_eq!(result.field(FieldName::Text).unwrap().text, expected, "{input}");
        assert_measurement(&result, FieldName::Text, unit, expected.chars().count(), 10);
        let cut = text_cut(&result);
        assert_eq!(cut.range, Some(Range { start, end: input.encode_utf16().count() as u32 }));
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum: 10, value, exact }));
    }
}

#[test]
fn fitting_starts_a_new_token_after_an_appended_destination() {
    let facts = Facts { max_characters: Some(31), characters_reserved_per_url: Some(23), ..Facts::default() };
    let unit = Unit::MastodonWeighted;
    let url = "https://a.com/abcdefghijklmnop";
    for (label, gap, expected, link, start, weight, value) in [
        ("`1`", "", "1 (https://b.com/)…", Range { start: 3, end: 17 }, 20, 28, 50),
        ("`Go`", "", "Go (https://b.com/)…", Range { start: 4, end: 18 }, 21, 29, 51),
        ("Go", "", "Go (https://b.com/)…", Range { start: 4, end: 18 }, 19, 29, 51),
        ("`Go`", " ", "Go (https://b.com/) …", Range { start: 4, end: 18 }, 22, 30, 52),
    ] {
        let document = parse(&format!("[{label}](https://b.com){gap}{url}"), &[]).unwrap();
        let result = fit(&document, "mastodon-plain", &facts, None);
        assert!(!result.is_blocked());
        let field = result.field(FieldName::Text).unwrap();
        assert_eq!(field.text, expected);
        assert_eq!(field.links, [link]);
        assert_measurement(&result, FieldName::Text, unit, weight, 31);
        let cut = text_cut(&result);
        let range = Range { start, end: start + 30 };
        assert_eq!(cut.range, Some(range));
        assert_eq!(document.source(range), url);
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum: 31, value, exact: true }));
    }
}

#[test]
fn fitting_keeps_the_token_continuous_under_a_native_link() {
    let facts =
        Facts { entities_allowed: true, placement: Some(Placement::Story), caption_limit: Some(8), ..Facts::default() };
    let document = parse("[Go](https://b.com)https://a.com/abcdefghijklmnop", &[]).unwrap();
    let result = fit(&document, "telegram-entities", &facts, None);
    let field = result.field(FieldName::Text).unwrap();
    assert_eq!(field.text, "…");
    let link = field.entities.last().unwrap();
    assert_eq!(link.value.as_deref(), Some("https://b.com/"));
    assert_eq!(link.range, Range { start: 0, end: 1 });
    assert_measurement(&result, FieldName::Text, Unit::CodePoints, 1, 8);
    let cut = text_cut(&result);
    assert_eq!(cut.range, Some(Range { start: 1, end: 49 }));
    assert_eq!(cut.truncated, Some(Truncated { unit: Unit::CodePoints, maximum: 8, value: 32, exact: false }));
}

#[test]
fn fitting_distinguishes_link_destinations_in_the_title_and_body() {
    let url = "https://a.com/abcdefghijklmnop";
    for (prefix, length, field, unit, maximum, weight, value, start) in [
        ("# ", 77, FieldName::Title, Unit::CodePoints, 100, 98, 127, 99),
        ("[https://b.com/](https://b.com/)\n", 4974, FieldName::Description, Unit::Utf8Bytes, 5000, 4997, 5024, 5027),
        ("", 474, FieldName::Text, Unit::ThreadsWeighted, 500, 495, 524, 494),
    ] {
        let stem = "x".repeat(length);
        let input = format!("{prefix}{stem} [Go](https://b.com){url}");
        let document = parse(&input, &[]).unwrap();
        let name = if field == FieldName::Text { "threads-entities" } else { "youtube-plain" };
        let result = fit(&document, name, &Facts::default(), None);
        assert_eq!(result.field(field).unwrap().text, format!("{stem} Go (https://b.com/)…"));
        assert_measurement(&result, field, unit, weight, maximum);
        let cut = text_cut(&result);
        let range = Range { start, end: start + 30 };
        assert_eq!(cut.range, Some(range));
        assert_eq!(document.source(range), url);
        assert_eq!(cut.truncated, Some(Truncated { unit, maximum: maximum as u32, value, exact: true }));
    }
}

#[test]
fn fitting_skips_media_when_cutting_after_a_link_split_by_the_title() {
    let input = "Trip [a\nb](https://a.com)\n\n::media{id=\"a\"}\n\nMore text";
    let document = parse(input, &[Media { id: "a", cover: None }]).unwrap();
    let link = "b (https://a.com/)";
    for (name, facts, field, unit, _) in title_targets() {
        let ellipsis = if unit == Unit::Utf8Bytes { 3 } else { 1 };
        for (maximum, expected, start) in [
            (link.len(), link.to_owned(), 44),
            (link.len() + 2, link.to_owned(), 44),
            (link.len() + 3 + ellipsis, format!("{link}\n\nM…"), 45),
        ] {
            let result = fit(&document, name, &facts, Some(maximum));
            assert_eq!(result.field(FieldName::Title).unwrap().text, "Trip a");
            assert_eq!(result.field(field).unwrap().text, expected, "{name} {maximum}");
            let cut = text_cut(&result);
            assert_eq!((cut.field, cut.range), (field, Some(Range { start, end: 53 })), "{name} {maximum}");
        }
    }
}

#[test]
fn trimming_respects_word_selection_and_protected_addresses() {
    for (markdown, maximum, expected, start) in [
        ("Red blue\u{600}, asleep", 9, "Red…", 3),
        ("Red blue\u{600}, asleep", 10, "Red blue…", 8),
        ("abc https://a.com/\u{600} abcdef", 21, "abc …", 4),
        ("abc https://a.com/\u{600}` abcdef`", 20, "abc …", 4),
        ("abc mail://a.com/\u{600}` abcdef`", 19, "abc…", 3),
    ] {
        let document = parse(markdown, &[]).unwrap();
        let result = fit(&document, "facebook-plain", &Facts::default(), Some(maximum));
        assert_eq!(result.field(FieldName::Text).unwrap().text, expected);
        assert_measurement(&result, FieldName::Text, Unit::CodePoints, expected.chars().count(), maximum);
        let cut = result.changes.iter().find(|change| change.truncated.is_some()).unwrap();
        assert_eq!(cut.range.unwrap().start, start);
    }
}

#[test]
fn trimming_at_the_tail_anchor_uses_the_whole_grapheme() {
    let stem = "x".repeat(512);
    for (tail, maximum) in [("\u{600} ab", 515), ("\u{600} \u{600},?!", 517)] {
        let document = parse(&format!("{stem}{tail}"), &[]).unwrap();
        let result = fit(&document, "facebook-plain", &Facts::default(), Some(maximum));
        assert_eq!(result.field(FieldName::Text).unwrap().text, format!("{stem}…"));
        assert_measurement(&result, FieldName::Text, Unit::CodePoints, 513, maximum);
        let cut = result.changes.iter().find(|change| change.truncated.is_some()).unwrap();
        assert_eq!(cut.range, Some(Range { start: 512, end: maximum as u32 + 1 }));
    }
}

#[test]
fn trimming_preserves_graphemes_across_leaves() {
    for (markdown, expected, start) in [("abc\u{600}` abcdef`", "abc…", 3), ("abc` abcdef`", "abc a…", 3)] {
        let document = parse(markdown, &[]).unwrap();
        let result = fit(&document, "facebook-plain", &Facts::default(), Some(6));
        assert_eq!(result.field(FieldName::Text).unwrap().text, expected);
        assert_measurement(&result, FieldName::Text, Unit::CodePoints, expected.chars().count(), 6);
        let cut = result.changes.iter().find(|change| change.truncated.is_some()).unwrap();
        assert_eq!(cut.range.unwrap().start, start);
    }
}

#[test]
fn fitting_a_photo_title_keeps_the_emoji_whole_or_drops_it() {
    let facts = Facts { media: Some(MediaKind::Image), media_count: 1, ..Facts::default() };
    let stem = "x".repeat(88);
    for (tail, suffix, value) in [("😀", "😀", 90), ("😀z", "…", 89), ("😀z\n\nBody", "…", 89)] {
        let document = parse(&format!("# {stem}{tail}"), &[]).unwrap();
        let result = fit(&document, "tiktok-plain", &facts, None);
        assert_eq!(result.field(FieldName::Title).unwrap().text, format!("{stem}{suffix}"));
        assert_measurement(&result, FieldName::Title, Unit::Utf16CodeUnits, value, 90);
        if tail.ends_with("Body") {
            assert_eq!(result.field(FieldName::Text).unwrap().text, "Body");
            assert_measurement(&result, FieldName::Text, Unit::Utf16CodeUnits, 4, 4000);
        }
        let cut = result.changes.iter().find(|change| change.field == FieldName::Title && change.truncated.is_some());
        if tail == "😀" {
            assert!(cut.is_none());
        } else {
            assert_eq!(cut.unwrap().range, Some(Range { start: 90, end: 93 }));
        }
    }
}

#[test]
fn fitting_rich_text_counts_only_emitted_paragraph_gaps() {
    for (middle, expected, maximum) in
        [('\u{feff}', "A<br><br>BC…", 6), ('\u{200b}', "A<br><br>\u{200b}<br><br>BC…", 9)]
    {
        let document = parse(&format!("A\n\n{middle}\n\nBCDE"), &[]).unwrap();
        let result = fit(&document, "telegram-html-rich", &Facts::default(), Some(maximum));
        assert_eq!(result.field(FieldName::Text).unwrap().text, expected);
        assert_measurement(&result, FieldName::Text, Unit::CodePoints, maximum, maximum);
        let cut = text_cut(&result);
        assert_eq!(cut.range, Some(Range { start: 8, end: 10 }));
    }
}

#[test]
fn fitting_a_mixed_collage_counts_visible_numbered_captions() {
    let prefix = "x".repeat(32_768 - "\n1. <\n&\n2. ab…".chars().count());
    let markdown = format!("{prefix}\n\n::media{{ids=\"p,v\" layout=\"collage\"}}");
    let document = parse(&markdown, &[Media { id: "p", cover: None }, Media { id: "v", cover: None }]).unwrap();
    let items = [
        MediaFact { id: "p", format: Format::Image, alt: Some("<\n&"), spoiler: false, inline: true },
        MediaFact { id: "v", format: Format::Video, alt: Some("abcd"), spoiler: false, inline: true },
    ];
    let facts = Facts { media: Some(MediaKind::Image), media_count: 2, items: Some(&items), ..Facts::default() };
    let result = fit(&document, "telegram-html-rich", &facts, None);
    assert_eq!(
        result.field(FieldName::Text).unwrap().text.strip_prefix(&prefix),
        Some(
            "<tg-collage><img src=\"media:p\"/><video src=\"media:v\"></video>\
              <figcaption>1. &lt;<br>&amp;<br>2. ab…</figcaption></tg-collage>"
        )
    );
    assert_measurement(&result, FieldName::Text, Unit::CodePoints, 32_768, 32_768);
    assert_eq!(result.items[0].alt.as_deref(), Some("<\n&"));
    assert_eq!(result.items[1].alt.as_deref(), Some("ab…"));
}

#[test]
fn fitting_a_rich_caption_collapses_breaks_before_charging_the_budget() {
    let items = [MediaFact { id: "p", format: Format::Image, alt: Some("a\n\n\nb"), spoiler: false, inline: true }];
    let facts = Facts { media: Some(MediaKind::Image), media_count: 1, items: Some(&items), ..Facts::default() };
    for (length, caption, measured) in
        [(32_762, "a<br><br>b", 32_767), (32_763, "a<br><br>b", 32_768), (32_764, "a…", 32_767)]
    {
        let prefix = "x".repeat(length);
        let markdown = format!("{prefix}\n\n::media{{id=\"p\"}}");
        let document = parse(&markdown, &[Media { id: "p", cover: None }]).unwrap();
        let result = fit(&document, "telegram-html-rich", &facts, None);
        let figure = format!("<figure><img src=\"media:p\"/><figcaption>{caption}</figcaption></figure>");
        assert_eq!(result.field(FieldName::Text).unwrap().text.strip_prefix(&prefix), Some(figure.as_str()));
        assert_measurement(&result, FieldName::Text, Unit::CodePoints, measured, 32_768);
        let [change] = result.changes.as_slice() else { panic!("{:?}", result.changes) };
        if length == 32_764 {
            assert_eq!(change.reason, "media_alt_truncated");
            let truncated = change.truncated.unwrap();
            assert_eq!((truncated.maximum, truncated.value), (3, 5));
            assert_eq!(result.items[0].alt.as_deref(), Some("a…"));
        } else {
            assert_eq!(change.reason, "blank_lines_collapsed");
            assert!(change.truncated.is_none());
            assert_eq!(result.items[0].alt.as_deref(), items[0].alt);
        }
    }
}

#[test]
fn fitting_across_a_declared_image_preserves_its_block_and_alt() {
    let document = parse("ab\n\n::media{id=\"a\"}\n\npq rs tu", &[Media { id: "a", cover: None }]).unwrap();
    let items = [MediaFact { id: "a", format: Format::Image, alt: Some("Map"), spoiler: false, inline: true }];
    let facts = Facts { items: Some(&items), media: Some(MediaKind::Image), media_count: 1, ..Facts::default() };
    let image = Block::Media {
        items: vec![Item { reference: "media:a".into(), alt: Some("Map".into()), spoiler: false }],
        layout: None,
    };
    for (maximum, text, start, blocks) in [
        (4, "a…", 1, vec![Block::Text("a…".into()), image.clone()]),
        (5, "ab\n\n…", 21, vec![Block::Text("ab".into()), image, Block::Text("…".into())]),
    ] {
        let result = fit(&document, "slack-blocks", &facts, Some(maximum));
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
            result,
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
    parse(&FIT_PHRASE.repeat(size / FIT_PHRASE.len()), &[]).unwrap()
}

fn fitting_options(size: usize, search: Search) -> Options {
    Options { search: Some(search), maximum: Some(size / 2) }
}

#[test]
fn fitting_searches_agree_on_growing_inputs() {
    let target = target("tiktok-plain").unwrap();
    let video = Facts { media: Some(MediaKind::Video), media_count: 1, ..Facts::default() };
    for (size, suffix) in FIT_CASES {
        let document = fitting_document(size);
        for facts in [Facts::default(), video] {
            let [monotone, exhaustive] =
                FIT_SEARCHES.map(|search| project_with(&document, target, &facts, &fitting_options(size, search)));
            assert_eq!(monotone, exhaustive, "{size}");
            let fitted = &monotone.field(FieldName::Text).unwrap().text;
            if facts.media.is_none() {
                assert_eq!(fitted, document.text().trim_end(), "{size}");
            } else {
                let expected = FIT_PHRASE.repeat(size / 2 / FIT_PHRASE.len()) + suffix;
                assert_eq!(fitted, &expected, "{size}");
                let measured = monotone
                    .measurements
                    .iter()
                    .find(|measurement| measurement.field == FieldName::Text && measurement.maximum.is_some())
                    .unwrap();
                assert_eq!(measured.maximum, Some(size / 2), "{size}");
                assert!(measured.value <= size / 2, "{size}");
                assert_eq!(measured.unit, Unit::Utf16CodeUnits);
                assert_eq!(measured.value, expected.encode_utf16().count(), "{size}");
            }
        }
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_fitting_searches() {
    let target = target("tiktok-plain").unwrap();
    for (size, _) in FIT_CASES {
        let document = fitting_document(size);
        for search in FIT_SEARCHES {
            let options = fitting_options(size, search);
            let start = std::time::Instant::now();
            let projection = project_with(&document, target, &Facts::default(), &options);
            println!("{size} {search:?} {:?} {}", start.elapsed(), projection.fields[0].text.len());
        }
    }
}
