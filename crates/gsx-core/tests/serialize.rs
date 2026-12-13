mod support;

use std::collections::HashSet;

use gsx_core::document::{Code, Document, Kind, Media, Node, Provenance, parse};
use gsx_core::serialize::{canonical, serialize};
use proptest::prelude::*;
use support::bench::{BENCH_SCALE_DIVISORS, Bench, typical};
use support::markup::markup;
use support::timing::relative_cost;
use support::{LONE_SURROGATE, records};

struct Case {
    id: String,
    markdown: String,
    media: Vec<(String, Option<String>)>,
}

fn corpus(file: &str) -> Vec<Case> {
    records(file)
        .iter()
        .map(|record| Case {
            id: record.get("id").str().expect("corpus case id").into(),
            markdown: record.get("markdown").str().expect("corpus case markdown").into(),
            media: record
                .get("media")
                .array()
                .iter()
                .map(|item| (item.get("id").str().unwrap().into(), item.get("cover").str().map(Into::into)))
                .collect(),
        })
        .collect()
}

fn cases() -> Vec<Case> {
    let mut cases = corpus("document.jsonl");
    cases.extend(corpus("diagnostics.jsonl"));
    for (index, markdown) in typical().into_iter().enumerate() {
        cases.push(Case { id: format!("bench:typical:{index}"), markdown, media: vec![] });
    }
    let bench = Bench::load();
    for case in &bench.cases {
        if matches!(case.group.as_str(), "typical" | "long") {
            cases.push(Case { id: format!("bench:{}", case.id), markdown: bench.markdown(case, 16), media: vec![] });
        }
    }
    cases
}

fn merged(nodes: &[Node]) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::with_capacity(nodes.len());
    for node in nodes {
        if let (Some(last), Kind::Text { value }) = (out.last_mut(), &node.kind)
            && node.provenance == Provenance::Authored
            && last.provenance == Provenance::Authored
            && let Kind::Text { value: previous } = &mut last.kind
        {
            previous.push_str(value);
            continue;
        }
        out.push(node.clone());
    }
    out
}

fn difference(path: &str, expected: &[Node], actual: &[Node]) -> Option<String> {
    let (expected, actual) = (&merged(expected), &merged(actual));
    if expected.len() != actual.len() {
        return Some(format!("{path}: {} children, reparsed {}", expected.len(), actual.len()));
    }
    for (index, (expected, actual)) in expected.iter().zip(actual).enumerate() {
        let path = format!("{path}/{index}");
        if expected.kind != actual.kind || expected.provenance != actual.provenance {
            return Some(format!(
                "{path}: {:?} {:?}, reparsed {:?} {:?}",
                expected.kind, expected.provenance, actual.kind, actual.provenance
            ));
        }
        if expected.gap_before != actual.gap_before {
            return Some(format!("{path}: gap {:?}, reparsed {:?}", expected.gap_before, actual.gap_before));
        }
        if let Some(difference) = difference(&path, &expected.children, &actual.children) {
            return Some(difference);
        }
    }
    None
}

fn round_trip(case: &Case, require_canonical: bool) -> Result<(), String> {
    let media: Vec<Media> = case.media.iter().map(|(id, cover)| Media { id, cover: cover.as_deref() }).collect();
    let Ok(document) = parse(&case.markdown, &media) else { return Ok(()) };
    round_trip_document(case, &document, &media, require_canonical)
}

fn round_trip_document(
    case: &Case,
    document: &Document,
    media: &[Media],
    require_canonical: bool,
) -> Result<(), String> {
    if require_canonical && canonical(document).is_none() {
        return Err(format!("{}: falls back to the source\n  source {:?}", case.id, case.markdown));
    }
    let serialized = serialize(document);
    let reparsed: Document =
        parse(&serialized, media).map_err(|error| format!("{}: reparse failed {error}\n{serialized:?}", case.id))?;
    if let Some(difference) = difference("", document.children(), reparsed.children()) {
        return Err(format!("{}: {difference}\n  source {:?}\n  serialized {serialized:?}", case.id, case.markdown));
    }
    let again = serialize(&reparsed);
    if again != serialized {
        return Err(format!("{}: not idempotent\n  first {serialized:?}\n  second {again:?}", case.id));
    }
    Ok(())
}

#[test]
fn round_trips_corpus_documents_and_editor_prefixes() {
    let documents = cases();
    let editor = corpus("editor.jsonl");
    let mut seen = HashSet::new();
    let failures: Vec<String> = documents
        .iter()
        .filter(|case| !case.markdown.contains(LONE_SURROGATE))
        .map(|case| (case, true))
        .chain(editor.iter().map(|case| (case, false)))
        .filter(|(case, _)| seen.insert((&case.markdown, &case.media)))
        .filter_map(|(case, require_canonical)| round_trip(case, require_canonical).err())
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} failed:\n{}",
        failures.len(),
        seen.len(),
        failures[..failures.len().min(25)].join("\n")
    );
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(2048) })]

    #[test]
    fn serialize_after_parse_round_trips_and_is_idempotent(markdown in markup()) {
        let media = vec![("a".into(), None), ("b".into(), Some("c".into()))];
        if let Err(failure) = round_trip(&Case { id: "property".into(), markdown, media }, false) {
            prop_assert!(false, "{failure}");
        }
    }
}

#[test]
fn round_trips_asterisk_before_table_with_indented_equals() {
    let media = [Media { id: "a", cover: None }, Media { id: "b", cover: Some("c") }];
    let document = parse("*| a | b |\n| --- | :-: |\n    ==", &media).unwrap();
    let serialized = serialize(&document);
    let reparsed = parse(&serialized, &media).unwrap();
    assert_eq!(difference("", document.children(), reparsed.children()), None, "{serialized:?}");
    assert_eq!(serialize(&reparsed), serialized);
}

#[test]
fn serializes_bench_cases_at_both_scales() {
    let bench = Bench::load();
    for case in bench.cases.iter().filter(|case| case.group != "reject") {
        for divisor in BENCH_SCALE_DIVISORS {
            let case =
                Case { id: format!("{} / {divisor}", case.id), markdown: bench.markdown(case, divisor), media: vec![] };
            let document = parse(&case.markdown, &[]).unwrap_or_else(|error| panic!("{}: {error}", case.id));
            round_trip_document(&case, &document, &[], false).unwrap();
        }
    }
}

const SECOND_PARAGRAPH: &str = "\n\na";

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_serializes_bench_cases() {
    let bench = Bench::load();
    let mut failures = vec![];
    for case in bench.cases.iter().filter(|case| case.group != "reject") {
        let inputs = BENCH_SCALE_DIVISORS.map(|divisor| bench.markdown(case, divisor) + SECOND_PARAGRAPH);
        let documents = inputs.each_ref().map(|markdown| {
            parse(markdown, &[]).unwrap_or_else(|error| panic!("{} ({} input bytes): {error}", case.id, markdown.len()))
        });
        let growth = relative_cost(inputs.each_ref().map(String::len), |side| serialize(&documents[side]));
        println!("serialize {} {growth:.3}x per byte", case.id);
        if growth > 2.5 {
            failures.push(format!(
                "{} costs {growth:.1} times more per byte from {} to {} input bytes",
                case.id,
                inputs[0].len(),
                inputs[1].len()
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

const LONG_DOT_RUNS: [usize; 2] = [21_000, 84_000];

fn long_dot_run(count: usize) -> String {
    "a. ".repeat(count)
}

#[test]
fn preserves_dots_on_long_lines() {
    for count in LONG_DOT_RUNS {
        let markdown = long_dot_run(count);
        let serialized = canonically(&markdown);
        assert_eq!(serialized.matches('.').count(), count);
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_escapes_dots_on_a_long_line() {
    let inputs = LONG_DOT_RUNS.map(long_dot_run);
    let documents = inputs.each_ref().map(|markdown| parse(markdown, &[]).unwrap());
    let growth = relative_cost(inputs.each_ref().map(String::len), |side| serialize(&documents[side]));
    assert!(growth < 2.0, "costs {growth:.1} times more per byte at four times the size");
}

fn canonically(source: &str) -> String {
    let media = [Media { id: "a", cover: None }, Media { id: "b", cover: None }];
    let document = parse(source, &media).unwrap();
    let serialized = canonical(&document).expect("the canonical form reparses to the same document");
    let reparsed = parse(&serialized, &media).unwrap();
    assert_eq!(difference("", document.children(), reparsed.children()), None, "{serialized:?}");
    assert_eq!(serialize(&reparsed), serialized);
    serialized
}

#[test]
fn round_trips_gsx_constructs() {
    assert_eq!(
        canonically("++u++ ==h== ||s|| ::time[t]{datetime=\"2026-01-01T00:00:00Z\"} ::time[n]{unix=1}"),
        "++u++ ==h== ||s|| ::time[t]{datetime=\"2026-01-01T00:00:00Z\"} ::time[n]{unix=\"1\"}"
    );
    assert_eq!(canonically("At\\:::time[noon]{unix=\"1\"}"), "At\\:::time[noon]{unix=\"1\"}");
    assert_eq!(canonically("At&#58;::time[noon]{unix=\"1\"}"), "At&#58;::time[noon]{unix=\"1\"}");
    assert_eq!(canonically("std&#58;:vector at 10:30"), "std:&#58;vector at 10:30");
    assert_eq!(
        canonically("::media{id=\"a\"}\n\n::media{ids=\"a,b\" layout=\"slideshow\"}"),
        "::media{id=\"a\"}\n\n::media{ids=\"a,b\" layout=\"slideshow\"}"
    );
}

#[test]
fn writes_canonical_markdown() {
    assert_eq!(canonically("Title\n=====\n\n* a\n* b\n\n+ c"), "# Title\n\n- a\n- b\n\n* c");
    assert_eq!(canonically("_a_ __b__ ***c***"), "*a* **b** ***c***");
    assert_eq!(canonically("****foo*bar*b"), "****foo*bar*b");
    assert_eq!(canonically("3) x\n4) y"), "3. x\n4. y");
    assert_eq!(canonically("~~~js\n```\n~~~"), "````js\n```\n````");
    assert_eq!(canonically("a  \nb"), "a\\\nb");
    assert_eq!(canonically("|a|b|\n|:-|-:|\n|c|d|"), "| a | b |\n| :--- | ---: |\n| c | d |");
    assert_eq!(canonically("\\* not a list"), "\\* not a list");
    assert_eq!(canonically("&#42; not a list"), "&#42; not a list");
    assert_eq!(canonically("a <b>c</b> $x$ [y][z] ++d"), "a <b>c</b> $x$ [y][z] ++d");
    assert_eq!(canonically("&#9;a\\*b&#32;"), "&#9;a\\*b&#32;");
    assert_eq!(canonically("a&#32;&#9;\nb&#9; c"), "a&#32;&#9;\nb\t c");
    assert_eq!(canonically("a $5 and $10"), "a &#36;5 and &#36;10");
    assert_eq!(canonically("> a\n>\n> - b\n\n    c"), "> a\n>\n> - b\n\n```\nc\n```");
    assert_eq!(canonically("- [ ]   \n*$[a]: x\n  *$"), "- [ ]   \n*$[a]: x\n  *$");
}

#[test]
fn escapes_from_the_written_text_whatever_the_text_nodes() {
    for source in ["WWW..*<U", "www..", "wWw.*.", "1.*", "12)<"] {
        canonically(source);
    }
}

#[test]
fn falls_back_to_the_normalized_source() {
    let document = parse("+ &\r\n\r\n$__-->\r\n\\!}", &[]).unwrap();
    assert_eq!(canonical(&document), None);
    assert_eq!(serialize(&document), "+ &\n\n$__-->\n\\!}");
}

#[test]
fn fallback_is_idempotent_with_bom_and_media_diagnostics() {
    let expected = "\u{feff}+ &\n\n$__-->\n\\!}\n\n::media{id=\"a\"}";
    let crlf = expected.replace('\n', "\r\n");
    let media = [Media { id: "b", cover: Some("a") }];
    for input in [crlf.as_str(), expected] {
        let document = parse(input, &media).unwrap();
        assert_eq!(canonical(&document), None);
        assert_eq!(serialize(&document), expected);
        let diagnostics = document.diagnostics();
        assert_eq!(
            diagnostics.iter().map(|diagnostic| diagnostic.code).collect::<Vec<_>>(),
            [Code::MediaReferenceUnknown, Code::MediaReferenceCover,]
        );
        for diagnostic in diagnostics {
            assert_eq!(document.source(diagnostic.range), "::media{id=\"a\"}");
        }
    }
}
