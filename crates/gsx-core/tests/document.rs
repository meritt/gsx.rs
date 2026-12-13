mod support;

use gsx_core::document::{Code, Details, Error, Kind, Limit, MarkerKind, Provenance, Range, Scheme, Severity, parse};
use support::bench::{BENCH_SCALE_DIVISORS, Bench};

use support::timing::relative_cost;

fn too_complex(text: &str) -> Option<(Limit, u32, u32)> {
    match parse(text, &[]) {
        Err(Error { code: Code::MarkdownTooComplex, range: Some(range), details: Details::Limit(limit) }) => {
            Some((limit, range.start, range.end))
        }
        _ => None,
    }
}

#[test]
fn rejects_control_characters() {
    let error = parse("😀\r\n\u{0}b", &[]).unwrap_err();
    assert_eq!(
        (error.code, error.range, error.details),
        (Code::MarkdownInvalidText, Some(Range { start: 4, end: 5 }), Details::CodePoint(0))
    );
}

#[test]
fn skips_a_leading_bom_but_counts_it() {
    let document = parse("\u{feff}# Hi", &[]).unwrap();
    assert_eq!(
        (document.children()[0].kind.clone(), document.children()[0].range),
        (Kind::Heading { depth: 1 }, Range { start: 1, end: 5 })
    );
}

#[test]
fn leading_bom_keeps_media_placement() {
    use gsx_core::document::{Layout, Media, Node};

    fn shift(range: &mut Range) {
        range.start += 1;
        range.end += 1;
    }

    fn shift_nodes(nodes: &mut [Node]) {
        for node in nodes {
            shift(&mut node.range);
            shift_nodes(&mut node.children);
        }
    }

    let media = ["a", "b"].map(|id| Media { id, cover: None });
    for (directive, kind) in [
        (r#"::media{id="a"}"#, Kind::MediaReference { id: "a".into() }),
        (
            r#"::media{ids="a,b" layout="collage"}"#,
            Kind::MediaGroup { ids: vec!["a".into(), "b".into()], layout: Layout::Collage },
        ),
    ] {
        for suffix in ["", "\r\n\r\n😀"] {
            for spaces in 0..=4 {
                let text = format!("{}{directive}{suffix}", " ".repeat(spaces));
                let plain = parse(&text, &media).unwrap();
                let prefixed = parse(&format!("\u{feff}{text}"), &media).unwrap();
                assert!(plain.diagnostics().is_empty(), "{text:?}");
                assert_eq!(prefixed.diagnostics(), plain.diagnostics(), "{text:?}");
                let mut nodes = plain.children().to_vec();
                shift_nodes(&mut nodes);
                assert_eq!(prefixed.children(), nodes, "{text:?}");
                if spaces == 4 {
                    assert!(matches!(nodes[0].kind, Kind::Code { .. }));
                    assert_eq!(prefixed.markers(), []);
                } else {
                    assert_eq!(nodes[0].kind, kind);
                    assert_eq!(prefixed.source(nodes[0].range), directive);
                    let mut markers = plain.markers().to_vec();
                    for marker in &mut markers {
                        shift(&mut marker.range);
                    }
                    assert_eq!(prefixed.markers(), markers);
                    assert_eq!(markers[0].kind, MarkerKind::Media);
                    assert_eq!(markers[0].range, nodes[0].range);
                }
            }
        }
        let interior = parse(&format!("😀\r\n\r\n\u{feff}{directive}"), &media).unwrap();
        let literal = &interior.children()[1].children[1];
        assert_eq!(literal.provenance, Provenance::Literal);
        assert_eq!(interior.source(literal.range), directive);
        assert_eq!(interior.diagnostics()[0].code, Code::MediaReferenceContextUnsupported);
        assert_eq!(interior.diagnostics()[0].range, literal.range);
        assert_eq!(interior.markers()[0].range, literal.range);
    }
}

#[test]
fn excludes_paired_markers_from_flanking_punctuation() {
    for (text, inner) in [
        ("a*~~b~~*c", Kind::Delete),
        ("a*==b==*c", Kind::Highlight),
        ("a*++b++*c", Kind::Underline),
        ("a*||b||*c", Kind::Spoiler),
    ] {
        let document = parse(text, &[]).unwrap();
        let emphasis = &document.children()[0].children[1];
        assert_eq!((&emphasis.kind, &emphasis.children[0].kind), (&Kind::Emphasis, &inner), "{text}");
    }
}

#[test]
fn flanks_on_unicode_punctuation_and_symbols() {
    let data = include_str!("syntax/punctuation.txt");
    let mut lines = data.lines();
    assert_eq!(lines.next(), Some(gsx_core::measure::UNICODE_VERSION));
    let listed: Vec<(u32, u32)> = lines
        .map(|line| {
            let (start, end) = line.split_once("..").unwrap_or((line, line));
            (u32::from_str_radix(start, 16).unwrap(), u32::from_str_radix(end, 16).unwrap())
        })
        .collect();
    let punctuation = |char: char| {
        let code = u32::from(char);
        listed.get(listed.partition_point(|&(_, end)| end < code)).is_some_and(|&(start, _)| start <= code)
    };
    let chars: Vec<char> = ('\u{80}'..'\u{40000}')
        .filter(|&char| !char.is_whitespace() && !char.is_control() && char != '\u{feff}')
        .collect();
    for chunk in chars.chunks(8000) {
        let text: String = chunk.iter().flat_map(|&char| ['a', '*', char, 'b', '*', '\n', '\n']).collect();
        let document = parse(&text, &[]).unwrap();
        assert_eq!(document.children().len(), chunk.len());
        for (&char, paragraph) in chunk.iter().zip(document.children()) {
            let emphasis = paragraph.children.iter().any(|node| node.kind == Kind::Emphasis);
            assert_eq!(emphasis, !punctuation(char), "{:X}", u32::from(char));
        }
    }
}

#[test]
fn links_to_the_serialized_href() {
    for (text, url, source) in [
        ("[a](https://EXAMPLE.com)", "https://example.com/", "https://EXAMPLE.com"),
        ("[a](https://example.com\\\\a)", "https://example.com/a", "https://example.com\\\\a"),
        ("<https://Example.com/a>", "https://example.com/a", "https://Example.com/a"),
        ("<https://:@EXAMPLE.com>", "https://example.com/", "https://:@EXAMPLE.com"),
    ] {
        let document = parse(text, &[]).unwrap();
        let link = &document.children()[0].children[0];
        let expected = Kind::Link { url: url.into(), source: source.into(), title: None };
        assert_eq!((&link.kind, link.provenance), (&expected, Provenance::Authored), "{text}");
        assert!(document.diagnostics().is_empty(), "{text}");
    }
}

#[test]
fn literalizes_refused_links_with_a_warning() {
    for (text, scheme) in [
        ("<foo@bar.example.com>", Scheme::Unsupported),
        ("<irc://foo.bar:2233/baz>", Scheme::Unsupported),
        ("[t](\u{2068}http://localhost:3000/privacy\u{2069})", Scheme::Relative),
        ("[t](https://user@example.com)", Scheme::Https),
        ("[t](https://)", Scheme::Https),
        ("<https://:pw@example.com>", Scheme::Https),
    ] {
        let document = parse(text, &[]).unwrap();
        assert_eq!(document.children()[0].children[0].provenance, Provenance::Literal, "{text}");
        let [diagnostic] = document.diagnostics() else { panic!("{text}: {:?}", document.diagnostics()) };
        assert_eq!((diagnostic.code, &diagnostic.details), (Code::LinkLiteralized, &Details::Scheme(scheme)), "{text}");
    }
}

#[test]
fn binds_math_literals_before_other_inline_constructs() {
    for text in ["*a $b* c$", "$a *b$ c*", "$a `b$ c`", "[a $b](https://example.com) c$", "$a ::time[b$ c]{unix=\"1\"}"]
    {
        let document = parse(text, &[]).unwrap();
        let math: Vec<&str> = document.children()[0]
            .children
            .iter()
            .filter(|node| matches!(node.kind, Kind::Math { .. }))
            .map(|node| document.source(node.range))
            .collect();
        let start = text.find('$').unwrap();
        let end = text[start + 1..].find('$').unwrap() + start + 2;
        assert_eq!(math, [&text[start..end]], "{text}");
    }
}

#[test]
fn keeps_math_state_out_of_labels_and_links() {
    for (text, rest) in
        [("$[][]", "[][]"), ("$x$[][]", "[][]"), ("$x$ https://", " https://"), ("$x$ http://.", " http://.")]
    {
        let document = parse(text, &[]).unwrap();
        let last = document.children()[0].children.last().unwrap();
        assert_eq!(document.source(last.range), rest, "{text}");
        assert!(matches!(last.kind, Kind::Text { .. }), "{text}");
    }
}

#[test]
fn escapes_one_character() {
    let document = parse("x \\||a\\|| y ||z||", &[]).unwrap();
    let kinds: Vec<(&str, Provenance)> =
        document.children()[0].children.iter().map(|node| (document.source(node.range), node.provenance)).collect();
    assert_eq!(
        kinds,
        [
            ("x ", Provenance::Authored),
            ("\\|", Provenance::Literal),
            ("|a", Provenance::Authored),
            ("\\|", Provenance::Literal),
            ("| y ", Provenance::Authored),
            ("||z||", Provenance::Authored),
        ]
    );
}

#[test]
fn keeps_malformed_times_as_literal_text_with_an_error() {
    for (text, code, literal) in [
        ("a ::time[x]{unix=\"x\"} b", Code::DatetimeInvalid, "::time[x]{unix=\"x\"}"),
        (
            "a ::time[x]{datetime=\"2026-01-01T12:00\"} b",
            Code::DatetimeTimezoneRequired,
            "::time[x]{datetime=\"2026-01-01T12:00\"}",
        ),
        ("a ::time[ ]{unix=\"1\"} b", Code::DatetimeInvalid, "::time[ ]{unix=\"1\"}"),
        ("a ::time b", Code::MarkdownMalformed, "::time"),
    ] {
        let document = parse(text, &[]).unwrap();
        let literals: Vec<&str> = document.children()[0]
            .children
            .iter()
            .filter(|node| node.provenance == Provenance::Literal)
            .map(|node| document.source(node.range))
            .collect();
        assert_eq!(literals, [literal], "{text}");
        let [diagnostic] = document.diagnostics() else { panic!("{text}: {:?}", document.diagnostics()) };
        assert_eq!((diagnostic.code, diagnostic.severity), (code, Severity::Error), "{text}");
    }
}

#[test]
fn normalizes_line_endings() {
    let document = parse("a\r\nb\rc", &[]).unwrap();
    assert_eq!(document.text(), "a\nb\nc");
    assert_eq!((document.end().line, document.end().column, document.end().offset), (3, 2, 6));
}

#[test]
fn source_slices_each_half_of_crlf() {
    let document = parse("a\r\nb", &[]).unwrap();
    assert_eq!(document.source(Range { start: 1, end: 2 }), "\r");
    assert_eq!(document.source(Range { start: 2, end: 3 }), "\n");
    assert_eq!(document.source(Range { start: 1, end: 3 }), "\r\n");
    assert_eq!(document.source(Range { start: 3, end: 2 }), "");
    assert_eq!(document.source(Range { start: 3, end: 20 }), "b");
}

#[test]
fn source_matches_original_scalar_boundaries() {
    use gsx_core::document::Media;

    let media = [Media { id: "a", cover: None }];
    for input in ["a\n😀", "\ra\r", "é\r\n\r\n😀\r\n", "\u{feff}::media{id=\"a\"}\r\n\r\n😀"] {
        let document = parse(input, &media).unwrap();
        let boundaries: Vec<_> = (0..=input.len())
            .filter(|&byte| input.is_char_boundary(byte))
            .map(|byte| (input[..byte].encode_utf16().count() as u32, byte))
            .collect();
        for &(start, from) in &boundaries {
            for &(end, to) in &boundaries {
                assert_eq!(document.source(Range { start, end }), &input[from.min(to)..to], "{input:?} {start}..{end}");
            }
        }
    }
}

#[test]
fn source_rounds_surrogate_interiors_forward() {
    for input in ["😀\n", "😀\r", "😀\r\n"] {
        let document = parse(input, &[]).unwrap();
        assert_eq!(document.source(Range { start: 0, end: 1 }), "😀");
        assert_eq!(document.source(Range { start: 1, end: 2 }), "");
        assert_eq!(document.source(Range { start: 1, end: u32::MAX }), &input["😀".len()..]);
    }
}

#[test]
fn reports_offsets_in_the_input() {
    for (text, start) in [("a\r\n\r\n**b**\r\nc\rd", 5), ("a\r\r**b**\rc\nd", 3), ("a\n\r\n**b**\r\nc\r\nd", 4)] {
        let document = parse(text, &[]).unwrap();
        let paragraph = &document.children()[1];
        let strong = &paragraph.children[0];
        assert_eq!(strong.range, Range { start, end: start + 5 }, "{text:?}");
        assert_eq!(document.source(strong.range), "**b**", "{text:?}");
        assert_eq!(document.source(paragraph.range), &text[start as usize..], "{text:?}");
        assert_eq!((document.point(start).line, document.point(start).column), (3, 1), "{text:?}");
        assert_eq!(document.end().offset, text.len() as u32, "{text:?}");
        let marker = document.markers().iter().find(|marker| marker.kind == MarkerKind::Strong).unwrap();
        assert_eq!(marker.range, Range { start, end: start + 2 }, "{text:?}");
    }
    for (text, end) in [("a\r\n=", 4), ("a\r\n-", 4), ("a\r\n=\r\n", 6)] {
        let document = parse(text, &[]).unwrap();
        assert_eq!(document.markers()[0].range, Range { start: 3, end: 4 }, "{text:?}");
        assert_eq!(document.end().offset, end, "{text:?}");
    }
    let document = parse("x\r\n[t](ftp://a)", &[]).unwrap();
    assert_eq!(document.diagnostics()[0].range, Range { start: 3, end: 15 });
    let error = parse(&"a\r\n".repeat(16_384), &[]).unwrap_err();
    assert_eq!(error.range, Some(Range { start: 49_152, end: 49_152 }));
}

#[test]
fn enforces_budgets_where_exceeded() {
    let table = |row: &str, rows: usize| format!("| a | b |\n| - | - |\n{}", row.repeat(rows));
    for (text, expected) in [
        (format!("{} a", ">".repeat(33)), Some((Limit::ContainerDepth, 32, 34))),
        (format!("{} a", ">".repeat(32)), None),
        ("a\n".repeat(16_384), Some((Limit::DocumentLines, 32_768, 32_768))),
        ("a\n".repeat(16_383), None),
        ("$a=b$ ".repeat(1025), Some((Limit::DocumentMathLiterals, 6144, 6149))),
        ("$".repeat(5000), None),
        ("\\*".repeat(4097), Some((Limit::DocumentEscapes, 8192, 8194))),
        ("||a|| ".repeat(1025), Some((Limit::DocumentPairedDelimiters, 6144, 6146))),
        ("||".repeat(5000), None),
        (format!("a{}", "*".repeat(1025)), Some((Limit::BlockDelimiters, 1, 1026))),
        ("a*".repeat(1200) + "a", Some((Limit::BlockDelimiters, 2049, 2050))),
        ("*a*\n\n".repeat(600), None),
        ("[a ".repeat(4097), Some((Limit::BlockLabels, 12_288, 12_289))),
        ("a]".repeat(257), Some((Limit::BlockLabelEnds, 513, 514))),
        ("- a\n".repeat(8193), Some((Limit::DocumentListItems, 32_768, 32_770))),
        ("a  \n".repeat(1025) + "a", Some((Limit::DocumentHardBreaks, 4097, 4099))),
        (table("| a | b |\n", 4095), None),
        (table("| a | b |\n", 4096), Some((Limit::DocumentTableCells, 40_970, 40_979))),
        (table("| a |\n", 4096), Some((Limit::DocumentTableCells, 24_590, 24_595))),
        (format!("{}a{}", "*".repeat(32), "*".repeat(32)), None),
        (format!("{}a{}", "*".repeat(34), "*".repeat(34)), Some((Limit::InlineDepth, 32, 37))),
        (format!("{}a{}", "::x[".repeat(17), "]".repeat(17)), Some((Limit::InlineDepth, 64, 70))),
        ("a".repeat(262_144), None),
        ("a".repeat(262_145), Some((Limit::DocumentUnits, 262_144, 262_145))),
        ("é".repeat(262_144), None),
        (format!("{}😀", "a".repeat(262_143)), Some((Limit::DocumentUnits, 262_143, 262_145))),
    ] {
        assert_eq!(too_complex(&text), expected, "{}", &text[..text.len().min(40)]);
    }
}

#[test]
fn counts_delimiters_separately_in_each_directive_label() {
    let label = "a*".repeat(300) + "a";
    let directive = format!(r#"::time[{label}]{{unix="0"}}"#);
    let document = parse(&directive.repeat(4), &[]).unwrap();
    assert_eq!(document.diagnostics(), []);
    let nodes = &document.children()[0].children;
    assert_eq!(nodes.len(), 4);
    let width = directive.encode_utf16().count() as u32;
    for (index, node) in nodes.iter().enumerate() {
        let start = index as u32 * width;
        assert!(matches!(node.kind, Kind::Datetime { unix: 0, .. }));
        assert!(node.children.iter().any(|child| child.kind == Kind::Emphasis));
        assert_eq!(node.range, Range { start, end: start + width });
        assert_eq!(document.source(node.range), directive);
    }
}

#[test]
fn uses_utf16_coordinates() {
    let document = parse("😀 **a**\n\n||b||", &[]).unwrap();
    let paragraph = &document.children()[0];
    let strong = &paragraph.children[1];
    assert_eq!(strong.kind, Kind::Strong);
    assert_eq!(strong.range, Range { start: 3, end: 8 });
    let point = document.point(strong.range.start);
    assert_eq!((point.line, point.column), (1, 4));
    assert_eq!(document.source(strong.range), "**a**");
    assert_eq!(document.children()[1].gap_before, Some(2));
}

#[test]
fn marks_literal_provenance() {
    let document = parse("<b>x</b> [a](/b)", &[]).unwrap();
    let children = &document.children()[0].children;
    let literals: Vec<&str> = children
        .iter()
        .filter(|node| node.provenance == Provenance::Literal)
        .map(|node| document.source(node.range))
        .collect();
    assert_eq!(literals, ["<b>x</b>", "[a](/b)"]);
}

#[test]
fn validates_link_destinations_as_whatwg_urls() {
    let kinds = |text: &str| {
        let document = parse(text, &[]).unwrap();
        let node = document.children()[0].children[0].clone();
        (node.provenance, document.diagnostics().iter().map(|diagnostic| diagnostic.code).collect::<Vec<_>>())
    };
    assert_eq!(kinds("[a](https://example.com/a?b#c)"), (Provenance::Authored, vec![]));
    assert_eq!(kinds("[a](https://xn--bcher-kva.example/)"), (Provenance::Authored, vec![]));
    assert_eq!(kinds("[a](http://example.com:65536/)"), (Provenance::Literal, vec![Code::LinkLiteralized]));
    assert_eq!(kinds("[a](https://exa%00mple.com/)"), (Provenance::Literal, vec![Code::LinkLiteralized]));
}

#[test]
fn keeps_math_bodies_raw_across_nodes_without_container_prefixes() {
    let document = parse("> a $x `b\n> c` **d** \\{ &amp;$ e", &[]).unwrap();
    let paragraph = &document.children()[0].children[0];
    let math = paragraph.children.iter().find(|node| matches!(node.kind, Kind::Math { .. })).unwrap();
    assert_eq!(document.source(math.range), "$x `b\n> c` **d** \\{ &amp;$");
    assert_eq!(math.kind, Kind::Math { value: "x `b\nc` **d** \\{ &amp;".into() });
    assert_eq!(math.provenance, Provenance::Authored);
}

#[test]
fn drops_container_prefixes_from_code_spans() {
    let document = parse("> `a\n> b`\n\n- `c\n     d`", &[]).unwrap();
    let code = |node: &gsx_core::document::Node| node.children[0].children[0].kind.clone();
    assert_eq!(code(&document.children()[0]), Kind::InlineCode { value: "a b".into() });
    assert_eq!(code(&document.children()[1].children[0]), Kind::InlineCode { value: "c d".into() });
}

#[test]
fn exposes_marker_ranges() {
    let document = parse("||a|| ++b++ ==c== *d* `e`", &[]).unwrap();
    let markers: Vec<(MarkerKind, u32, u32)> =
        document.markers().iter().map(|marker| (marker.kind, marker.range.start, marker.range.end)).collect();
    assert_eq!(
        markers,
        [
            (MarkerKind::Spoiler, 0, 2),
            (MarkerKind::Spoiler, 3, 5),
            (MarkerKind::Underline, 6, 8),
            (MarkerKind::Underline, 9, 11),
            (MarkerKind::Highlight, 12, 14),
            (MarkerKind::Highlight, 15, 17),
            (MarkerKind::Emphasis, 18, 19),
            (MarkerKind::Emphasis, 20, 21),
            (MarkerKind::CodeText, 22, 23),
            (MarkerKind::CodeText, 24, 25),
        ]
    );
}

#[test]
fn survives_pathological_input() {
    for text in [
        "*".repeat(1000),
        "[".repeat(5000),
        "]".repeat(5000),
        "||".repeat(1000),
        "`".repeat(5000),
        "a_".repeat(500),
        "[a](".repeat(1000),
        "<".repeat(5000),
        "::time[".repeat(1000),
        "::media{".repeat(1000),
        "| a ".repeat(1000) + "\n" + &"|-".repeat(1000),
        "> - ".repeat(30) + "a",
        "::m{e=\"\"".into(),
        "::m{e=\"\"}".into(),
        "::time[10:30]{e='' f=\"x\"}".into(),
    ] {
        let _ = parse(&text, &[]);
    }
}

#[test]
fn parses_labels_across_lines_and_bare_references() {
    for (text, value) in [
        ("::x[|a|\n|-|\na＠b.c]", "::x[|a|\n|-|\na＠b.c]"),
        ("::x[|a|\n|-|\na@b.c]", "::x[|a|\n|-|\na@b.c]"),
        ("::x[\na]", "::x[\na]"),
        ("*::time[\r\n\u{feff}", "*::time[\n\u{feff}"),
        ("a::time[-->\n\u{feff}user@example.coma]{x}", "a::time[-->\n\u{feff}user@example.coma]{x}"),
        ("::x[a\na@b.com]", "::x[a\na@b.com]"),
        ("::x[\na\n  b]", "::x[\na\n  b]"),
        ("&#;\\", "&#;\\"),
        ("$a &#; = &#x; = &#12345678; = &#x110000;$", "a &#; = &#x; = &#12345678; = &#x110000;"),
    ] {
        let document = parse(text, &[]).unwrap_or_else(|error| panic!("{text:?}: {error}"));
        let values: String = document.children()[0]
            .children
            .iter()
            .map(|node| match &node.kind {
                Kind::Text { value } | Kind::Math { value } => value.as_str(),
                _ => "",
            })
            .collect();
        assert_eq!(values, value, "{text:?}");
    }
}

fn parse_growth(inputs: [&str; 2]) -> f64 {
    relative_cost(inputs.map(str::len), |side| parse(inputs[side], &[]).unwrap())
}

const UNMATCHED_PAIRS: [usize; 2] = [2000, 8000];

fn unmatched_pairs(times: usize) -> String {
    "==a ".repeat(times) + &"b|| ".repeat(times)
}

#[test]
fn keeps_unmatched_paired_sequences_literal() {
    for size in UNMATCHED_PAIRS {
        let markdown = unmatched_pairs(size);
        let document = parse(&markdown, &[]).unwrap();
        let [paragraph] = document.children() else { panic!("expected one paragraph at {size}") };
        assert_eq!(paragraph.kind, Kind::Paragraph);
        assert!(paragraph.children.iter().all(|node| matches!(node.kind, Kind::Text { .. })));
        assert_eq!(document.source(paragraph.range).trim_end(), markdown.trim_end());
        assert_eq!(document.markers(), []);
        assert_eq!(document.diagnostics(), []);
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_parses_unmatched_paired_sequences() {
    let inputs = UNMATCHED_PAIRS.map(unmatched_pairs);
    let growth = parse_growth(inputs.each_ref().map(String::as_str));
    assert!(growth <= 2.5, "unmatched pairs cost {growth:.1} times more per byte at four times the size");
}

const HTML_BLOCKS: [usize; 2] = [400, 1600];
const HTML_PAIRS: [&str; 2] = ["<a>\n\n</A>\n\n", "</a>\n\n</A>\n\n"];

fn mismatched_html_blocks(times: usize) -> String {
    "<a>\n\n<B>\n\n</c>\n\n</b>\n\n</c>\n\n".repeat(times)
}

fn html_before_media(pair: &str) -> String {
    pair.repeat(2000) + &"::media{id=\"x\"}\n".repeat(8000)
}

#[test]
fn keeps_html_blocks_and_media_sources() {
    for size in HTML_BLOCKS {
        let markdown = mismatched_html_blocks(size);
        let document = parse(&markdown, &[]).unwrap();
        assert!(document.diagnostics().is_empty(), "{size}");
        assert_eq!(document.children().first().unwrap().range.start, 0);
        assert_eq!(document.children().last().unwrap().range.end, markdown.trim_end().len() as u32);
    }
    for pair in HTML_PAIRS {
        let markdown = html_before_media(pair);
        let document = parse(&markdown, &[]).unwrap();
        let mut unknown = 0;
        let mut duplicates = 0;
        for diagnostic in document.diagnostics() {
            match diagnostic.code {
                Code::MediaReferenceUnknown => unknown += 1,
                Code::MediaReferenceDuplicate => duplicates += 1,
                code => panic!("unexpected {code:?} for {pair:?}"),
            }
            assert_eq!(document.source(diagnostic.range), MEDIA_DIRECTIVE);
        }
        assert_eq!((unknown, duplicates), (8000, 7999), "{pair:?}");
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_pairs_html_blocks() {
    let inputs = HTML_BLOCKS.map(mismatched_html_blocks);
    let growth = parse_growth(inputs.each_ref().map(String::as_str));
    assert!(growth <= 2.5, "pairing costs {growth:.1} times more per byte at four times the size");

    let [paired, unpaired] = HTML_PAIRS.map(html_before_media);
    let ratio = parse_growth([&unpaired, &paired]);
    assert!(ratio <= 2.0, "media directives after paired blocks cost {ratio:.1} times more per byte");
}

const MEDIA_LINES: [&str; 3] = ["joined", "separated", "after text"];
const MEDIA_LINE_SIZES: [usize; 2] = [4000, 16000];
const MEDIA_DIRECTIVE: &str = "::media{id=\"x\"}";
const INVALID_MEDIA_DIRECTIVE: &str = "::media{id=\"\"}";

fn media_line(name: &str, directive: &str, times: usize) -> String {
    match name {
        "joined" => directive.repeat(times),
        "separated" => format!("{directive} ").repeat(times),
        _ => "a ".repeat(times) + &directive.repeat(times / 2),
    }
}

#[test]
fn diagnoses_media_directives_on_one_line() {
    for name in MEDIA_LINES {
        for (directive, size, code) in [
            (MEDIA_DIRECTIVE, MEDIA_LINE_SIZES[0], Code::MediaReferenceContextUnsupported),
            (MEDIA_DIRECTIVE, MEDIA_LINE_SIZES[1], Code::MediaReferenceContextUnsupported),
            (INVALID_MEDIA_DIRECTIVE, MEDIA_LINE_SIZES[1], Code::MediaDirectiveInvalid),
        ] {
            let markdown = media_line(name, directive, size);
            let document = parse(&markdown, &[]).unwrap();
            assert_eq!(document.diagnostics().len(), markdown.matches("::").count(), "{name}");
            for diagnostic in document.diagnostics() {
                assert_eq!(diagnostic.code, code, "{name}");
                assert_eq!(document.source(diagnostic.range), directive, "{name}");
            }
        }
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_resolves_media_directives_on_one_line() {
    for name in MEDIA_LINES {
        let [small, large] = MEDIA_LINE_SIZES.map(|size| media_line(name, MEDIA_DIRECTIVE, size));
        let invalid = media_line(name, INVALID_MEDIA_DIRECTIVE, MEDIA_LINE_SIZES[1]);
        let growth = parse_growth([&small, &large]);
        let ratio = parse_growth([&invalid, &large]);
        assert!(growth <= 2.5, "{name} directives cost {growth:.1} times more per byte at four times the size");
        assert!(ratio <= 2.0, "{name} directives cost {ratio:.1} times more per byte than invalid ones");
    }
}

const LABEL_SHAPES: [&str; 3] = ["ending in code", "before unaligned text", "after unaligned text"];
const LABEL_SIZES: [usize; 2] = [1000, 4000];

fn label_shape(name: &str, times: usize, open: bool) -> String {
    match name {
        "ending in code" => "[`c`".repeat(times) + if open { "  `]`" } else { "][`]`" },
        "before unaligned text" => {
            "[`c`".repeat(times) + if open { "  x &#10;" } else { "][x]&#10;" } + &"a".repeat(times * 16)
        }
        _ => "&#10;[`c`".repeat(times) + if open { "  x " } else { "][x]" } + &"a".repeat(times * 16),
    }
}

#[test]
fn literalizes_labels_across_nodes() {
    for name in LABEL_SHAPES {
        for (size, open) in [(LABEL_SIZES[0], false), (LABEL_SIZES[1], false), (LABEL_SIZES[1], true)] {
            let markdown = label_shape(name, size, open);
            let document = parse(&markdown, &[]).unwrap();
            let first = &document.children()[0];
            assert_eq!(document.source(first.range), markdown, "{name}");
            assert_eq!(
                first
                    .children
                    .iter()
                    .filter(|node| matches!(&node.kind, Kind::InlineCode { value } if value == "c"))
                    .count(),
                size,
                "{name}"
            );
            assert!(first.children.iter().all(|node| !matches!(node.kind, Kind::Link { .. })), "{name}");
        }
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_literalizes_labels_across_nodes() {
    for name in LABEL_SHAPES {
        let [small, large] = LABEL_SIZES.map(|size| label_shape(name, size, false));
        let open = label_shape(name, LABEL_SIZES[1], true);
        let growth = parse_growth([&small, &large]);
        let ratio = parse_growth([&open, &large]);
        assert!(growth <= 2.5, "labels {name} cost {growth:.1} times more per byte at four times the size");
        assert!(ratio <= 2.0, "labels {name} cost {ratio:.1} times more per byte than unclosed ones");
    }
}

const TIME_FORMS: [&str; 4] = ["labels", "quoted labels", "attributes", "labels before text"];
const TIME_SIZES: [usize; 2] = [1000, 4000];

fn broken_directives(name: &str, form: &str, times: usize) -> String {
    match form {
        "labels" => format!("::{name}[a").repeat(times),
        "quoted labels" => format!("::{name}[' ").repeat(times),
        "attributes" => format!("::{name}[a]{{").repeat(times),
        _ => format!("::{name}[").repeat(times) + &"a".repeat(times * 16),
    }
}

#[test]
fn refuses_reserved_time_directives() {
    for form in TIME_FORMS {
        for size in TIME_SIZES {
            let markdown = broken_directives("time", form, size);
            let document = parse(&markdown, &[]).unwrap();
            assert_eq!(document.diagnostics().len(), size, "{form}");
            for diagnostic in document.diagnostics() {
                assert_eq!(diagnostic.code, Code::MarkdownMalformed, "{form}");
                assert_eq!(diagnostic.range.end, markdown.len() as u32, "{form}");
                assert!(document.source(diagnostic.range).starts_with("::time"), "{form}");
            }
        }
        let other = broken_directives("tame", form, TIME_SIZES[1]);
        assert!(parse(&other, &[]).unwrap().diagnostics().is_empty(), "{form}");
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_refuses_reserved_time_directives() {
    for form in TIME_FORMS {
        let [small, large] = TIME_SIZES.map(|size| broken_directives("time", form, size));
        let other = broken_directives("tame", form, TIME_SIZES[1]);
        let growth = parse_growth([&small, &large]);
        let ratio = parse_growth([&other, &large]);
        assert!(growth <= 2.5, "{form} cost {growth:.1} times more per byte at four times the size");
        assert!(ratio <= 2.0, "{form} cost {ratio:.1} times more per byte than other directives");
    }
}

const AUTOLINK_RUNS: [(&str, &str, &str); 3] =
    [("path", "http://a.b/", ","), ("domain", "http://a", "."), ("www", "www.a", ".")];
const AUTOLINK_SIZES: [usize; 2] = [2000, 8000];

fn autolink_run(prefix: &str, run: &str, times: usize) -> String {
    format!("{prefix}{}x", run.repeat(times))
}

#[test]
fn scans_autolink_literal_punctuation_runs() {
    let check = |markdown: &str, end: usize| {
        let document = parse(markdown, &[]).unwrap();
        let link = &document.children()[0].children[0];
        assert!(matches!(&link.kind, Kind::Text { value } if value == &markdown[..end]));
        assert_eq!(link.range, Range { start: 0, end: end as u32 });
    };
    for (_, prefix, run) in AUTOLINK_RUNS {
        let short = autolink_run(prefix, run, 8);
        check(&format!("{short} y"), short.len());
        check(&format!("{prefix}{} y", run.repeat(8)), prefix.len());
        for size in AUTOLINK_SIZES {
            let markdown = autolink_run(prefix, run, size);
            check(&markdown, markdown.len());
        }
        let letters = autolink_run(prefix, "a", AUTOLINK_SIZES[1]);
        check(&letters, letters.len());
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_scans_autolink_literal_punctuation_runs() {
    for (name, prefix, run) in AUTOLINK_RUNS {
        let [small, large] = AUTOLINK_SIZES.map(|size| autolink_run(prefix, run, size));
        let letters = autolink_run(prefix, "a", AUTOLINK_SIZES[1]);
        let growth = parse_growth([&small, &large]);
        let ratio = parse_growth([&letters, &large]);
        assert!(growth <= 2.5, "{name} runs cost {growth:.1} times more per byte at four times the size");
        assert!(ratio <= 3.0, "{name} runs cost {ratio:.1} times more per byte than letters");
    }
}

const DEFINITIONS: [(&str, &str, &str); 2] = [("definitions", "[a]: b\n", "[c]"), ("footnotes", "[^a]: b\n", "[^c]")];
const DEFINITION_SIZES: [usize; 2] = [1000, 4000];

fn definition_references(definition: &str, reference: &str, times: usize) -> String {
    definition.repeat(times) + &format!("\n{}\n", reference.repeat(255)).repeat(times / 20)
}

#[test]
fn keeps_unresolved_definition_references_literal() {
    let defined = parse("[a]: b\n\n[c] [A]", &[]).unwrap();
    let provenances: Vec<Provenance> = defined.children()[1].children.iter().map(|node| node.provenance).collect();
    assert_eq!(provenances, [Provenance::Authored, Provenance::Literal]);
    for (name, definition, reference) in DEFINITIONS {
        for size in DEFINITION_SIZES {
            let markdown = definition_references(definition, reference, size);
            let document = parse(&markdown, &[]).unwrap();
            let references = &document.children()[document.children().len() - size / 20..];
            let expected = reference.repeat(255);
            for paragraph in references {
                assert_eq!(paragraph.kind, Kind::Paragraph, "{name}");
                assert_eq!(document.source(paragraph.range), expected, "{name}");
                assert!(paragraph.children.iter().all(|node| matches!(node.kind, Kind::Text { .. })), "{name}");
            }
        }
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_looks_up_definitions() {
    for (name, definition, reference) in DEFINITIONS {
        let inputs = DEFINITION_SIZES.map(|size| definition_references(definition, reference, size));
        let growth = parse_growth(inputs.each_ref().map(String::as_str));
        assert!(growth <= 2.5, "{name} cost {growth:.1} times more per byte at four times the size");
    }
}

#[test]
fn counts_reference_label_bytes_across_lines() {
    for (prefix, suffix, defined, short) in [
        (998, " b", false, false),
        (997, "\r\nb", true, true),
        (997, "\r\n b", true, false),
        (998, "\r\nb", true, false),
        (996, "\né", true, true),
        (997, "\r\né", true, false),
        (998, "\né", false, false),
    ] {
        let label = format!("{}{suffix}", "a".repeat(prefix));
        let input = format!("[{label}]: b\n\n[full][{label}]\n\n[{label}][]\n\n[{label}]");
        let document = parse(&input, &[]).unwrap();
        let [definition, full, collapsed, shortcut] = document.children() else { panic!("{prefix} {suffix:?}") };
        assert_eq!(document.diagnostics(), []);
        assert_eq!(definition.provenance == Provenance::Literal, defined, "{prefix} {suffix:?}");
        let links = || document.markers().iter().filter(|m| m.kind == MarkerKind::Link);
        assert_eq!(links().any(|m| m.range.start == full.range.start), defined, "{prefix} {suffix:?}");
        assert_eq!(links().any(|m| m.range.end == collapsed.range.end), short, "{prefix} {suffix:?}");
        assert_eq!(links().any(|m| m.range.start == shortcut.range.start), short, "{prefix} {suffix:?}");
    }

    let a = "a".repeat(998);
    let input = format!("[{a}\nb]: b\n\n[full][{a}\n b]\n\n[full][{a} \nb]\n\n[full][{a} b]");
    let document = parse(&input, &[]).unwrap();
    let [definition, indented, trailing, single] = document.children() else { panic!() };
    assert_eq!(definition.provenance, Provenance::Literal);
    assert_eq!(document.diagnostics(), []);
    let linked = [indented, trailing, single]
        .map(|node| document.markers().iter().any(|m| m.kind == MarkerKind::Link && m.range.start == node.range.start));
    assert_eq!(linked, [true, false, false]);
}

const NESTED_LABEL_SIZES: [usize; 2] = [16384, 65536];

fn nested_labels(length: usize) -> String {
    let labels = (length / 1024).clamp(1, 255);
    format!("[a]: b\n\n{}{}{}", "[".repeat(labels), "a ".repeat(length / 2), "]".repeat(labels))
}

#[test]
fn normalizes_nested_labels() {
    let longest = format!("[{}]: b\n\n[{}]", "a".repeat(999), "A".repeat(999));
    assert_eq!(parse(&longest, &[]).unwrap().children()[1].children[0].provenance, Provenance::Literal);
    for size in NESTED_LABEL_SIZES {
        let markdown = nested_labels(size);
        let document = parse(&markdown, &[]).unwrap();
        let paragraph = &document.children()[1];
        assert_eq!(document.source(paragraph.range), &markdown[8..]);
        assert!(paragraph.children.iter().all(|node| matches!(node.kind, Kind::Text { .. })));
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_normalizes_nested_labels() {
    let inputs = NESTED_LABEL_SIZES.map(nested_labels);
    let growth = parse_growth(inputs.each_ref().map(String::as_str));
    assert!(growth <= 2.5, "nested labels cost {growth:.1} times more per byte at four times the size");
}

#[test]
fn accepts_and_rejects_bench_cases_at_their_limits() {
    let bench = Bench::load();
    for case in &bench.cases {
        if case.group == "reject" {
            assert_eq!(parse(&bench.markdown(case, 1), &[]).unwrap_err().code, Code::MarkdownTooComplex, "{}", case.id);
            continue;
        }
        for divisor in std::iter::once(1).chain(BENCH_SCALE_DIVISORS) {
            let markdown = bench.markdown(case, divisor);
            let document = parse(&markdown, &[]).unwrap_or_else(|error| panic!("{} / {divisor}: {error}", case.id));
            let units = markdown.encode_utf16().count() as u32;
            assert!(
                document.children().iter().all(|node| node.range.start < node.range.end && node.range.end <= units),
                "{} / {divisor}",
                case.id
            );
            assert_eq!(document.end().offset, units, "{} / {divisor}", case.id);
        }
    }
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_parses_bench_cases() {
    let bench = Bench::load();
    let mut failures = vec![];
    for case in bench.cases.iter().filter(|case| case.group != "reject") {
        let inputs = BENCH_SCALE_DIVISORS.map(|divisor| bench.markdown(case, divisor));
        let growth = parse_growth(inputs.each_ref().map(String::as_str));
        println!("parse {} {growth:.3}x per byte", case.id);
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

const UNCLOSED_ATTRIBUTES: [usize; 2] = [1000, 8000];
const UNCLOSED_CELL_MEDIA: [usize; 2] = [500, 4000];

fn unclosed_attributes(count: usize) -> String {
    "::a{#".repeat(count)
}

fn unclosed_cell_media(count: usize) -> String {
    format!("| {} | b |\n| - | - |", "::media{".repeat(count))
}

#[test]
fn parses_unclosed_directive_attributes_and_cell_media() {
    for count in UNCLOSED_ATTRIBUTES {
        let markdown = unclosed_attributes(count);
        let document = parse(&markdown, &[]).unwrap();
        assert_eq!(document.diagnostics(), []);
        assert_eq!(document.source(document.children()[0].range), markdown);
    }
    let dir_eq = unclosed_attributes(UNCLOSED_ATTRIBUTES[1]) + "=";
    assert_eq!(parse(&dir_eq, &[]).unwrap().diagnostics(), []);

    let valid_after = parse("::a{#::time[now]{unix=\"1794139200\"}", &[]).unwrap();
    assert!(matches!(
        valid_after.children()[0].children.last().map(|node| &node.kind),
        Some(Kind::Datetime { unix: 1_794_139_200, .. })
    ));

    for count in UNCLOSED_CELL_MEDIA {
        let markdown = unclosed_cell_media(count);
        let document = parse(&markdown, &[]).unwrap();
        let [diagnostic] = document.diagnostics() else { panic!("expected one cell diagnostic at {count}") };
        assert_eq!(diagnostic.code, Code::MediaDirectiveInvalid);
        assert!(document.source(diagnostic.range).ends_with("::media{"));
        assert_eq!(diagnostic.range.end as usize, 2 + count * "::media{".len());
    }

    let cell = parse("| ::media{foo | bar |\n| - | - |", &[]).unwrap();
    assert_eq!(cell.diagnostics().len(), 1);
    assert!(cell.source(cell.diagnostics()[0].range).contains("::media{foo"));
    assert!(!cell.source(cell.diagnostics()[0].range).contains("bar"));
}

#[test]
#[ignore = "run cargo test-scaling"]
fn timing_parses_unclosed_directive_attributes_and_cell_media() {
    let inputs = UNCLOSED_ATTRIBUTES.map(unclosed_attributes);
    let growth = parse_growth(inputs.each_ref().map(String::as_str));
    assert!(growth < 4.0, "unclosed directive attributes scaled {growth:.1}x per byte");

    let inputs = UNCLOSED_CELL_MEDIA.map(unclosed_cell_media);
    let growth = parse_growth(inputs.each_ref().map(String::as_str));
    assert!(growth < 4.0, "unclosed table media scaled {growth:.1}x per byte");
}

#[test]
fn preserves_explicit_link_sources_and_bounds_directive_labels() {
    for (input, expected) in [
        ("[![alt](https://img.example/a.png)](https://example.com)", "https://example.com"),
        ("[`a](b)`](https://example.com)", "https://example.com"),
        ("[a\\](b](https://example.com)", "https://example.com"),
        ("[a]( https://example.com )", "https://example.com"),
    ] {
        let doc = parse(input, &[]).unwrap();
        let link = &doc.children()[0].children[0];
        assert!(matches!(&link.kind, Kind::Link { source, .. } if source == expected), "{input}: got {:?}", link.kind);
    }

    let long_label = format!("::time[{}]{{unix=\"1794139200\"}}", "a".repeat(1001));
    let doc = parse(&long_label, &[]).unwrap();
    assert!(doc.diagnostics().iter().any(|d| d.code == Code::MarkdownMalformed));

    let math_quote = parse("> $x\n>$", &[]).unwrap();
    assert!(!matches!(math_quote.children()[0].children[0].children[0].kind, Kind::Math { .. }));

    let math_media = parse("$::media{id=\"a\"}$", &[]).unwrap();
    assert_eq!(math_media.diagnostics(), []);

    let self_close = parse("a <span/>*text*</span>", &[]).unwrap();
    assert!(self_close.children()[0].children.iter().any(|node| node.kind == Kind::Emphasis));
    let self_close_block = parse("<div/>\n\n*text*\n\n</div>", &[]).unwrap();
    assert_eq!(self_close_block.children().len(), 3);
    assert_eq!(self_close_block.children()[1].kind, Kind::Paragraph);

    let neg_zero = parse("::time[zero]{unix=\"-0\"}", &[]).unwrap();
    assert_eq!(neg_zero.diagnostics().len(), 1);
    assert_eq!(neg_zero.diagnostics()[0].code, Code::DatetimeInvalid);

    let triple_colon = parse(":::time[x]", &[]).unwrap();
    assert_eq!(triple_colon.diagnostics(), []);

    let two_bad = parse("::time[a] and ::time[b]", &[]).unwrap();
    assert_eq!(two_bad.diagnostics().len(), 2);

    let tab_fence = parse("  ```\n \tfoo\n  ```", &[]).unwrap();
    assert!(matches!(&tab_fence.children()[0].kind, Kind::Code { value, .. } if value == "  foo"));
}

#[test]
fn container_prefixes_and_tabs_do_not_leak_into_content() {
    let shape = |input: &str| {
        let doc = parse(input, &[]).unwrap();
        let item = &doc.children()[0].children[0].children[0];
        item.children.iter().map(|node| std::mem::discriminant(&node.kind)).collect::<Vec<_>>()
    };
    assert_eq!(shape(">\t- a\n>\n>     b"), shape(">   - a\n>\n>     b"));
    let fence = parse(">\t~~~\n>\t  x\n>\t~~~", &[]).unwrap();
    assert!(matches!(&fence.children()[0].children[0].kind, Kind::Code { value, .. } if value == "  x"));

    let label = parse("> ::time[x\n> ]{unix=\"0\"}", &[]).unwrap();
    let datetime = &label.children()[0].children[0].children[0];
    assert!(matches!(datetime.kind, Kind::Datetime { .. }));
    assert!(matches!(&datetime.children[0].kind, Kind::Text { value } if value == "x\n"), "{:?}", datetime.children);

    let underlined = |input: &str| {
        let doc = parse(input, &[]).unwrap();
        let paragraph = &doc.children()[0].children[0];
        let underline = paragraph.children.iter().find(|node| node.kind == Kind::Underline);
        underline.map(|node| node.children.iter().map(|child| child.kind.clone()).collect::<Vec<_>>())
    };
    assert_eq!(underlined(">++a ++\n>++b++"), underlined("> ++a ++\n> ++b++"));
}

#[test]
fn closed_html_fragment_keeps_following_blocks() {
    use gsx_core::document::{Marker, Media};

    let media = [Media { id: "x", cover: None }];
    for (fragment, closing) in [
        ("<div></div>", "</div>"),
        ("<div title='>' />", "</div>"),
        ("<b title=x/>", "</b>"),
        ("<div>text", "</div>"),
        ("<div data=x>text>", "</div>"),
        ("<div / title='>'>", "</div>"),
        ("<div =x>", "</div>"),
        (r#"<div title="x"tail>"#, "</div>"),
        ("<div data=x =y>", "</div>"),
        ("<div data=>", "</div>"),
        ("<div>", "</div \u{a0}>"),
    ] {
        let input = format!("{fragment}\n\n**x**\n\n{closing}");
        let document = parse(&input, &[]).unwrap();
        let [first, paragraph, last] = document.children() else { panic!("{input}") };
        assert_eq!(first.provenance, Provenance::Literal);
        assert_eq!(document.source(first.range), fragment);
        assert_eq!(last.provenance, Provenance::Literal);
        assert_eq!(document.source(last.range), closing);
        assert_eq!(paragraph.kind, Kind::Paragraph);
        assert_eq!(paragraph.children[0].kind, Kind::Strong);
        let start = first.range.end + 2;
        assert_eq!(
            document.markers(),
            [
                Marker { kind: MarkerKind::Strong, range: Range { start, end: start + 2 } },
                Marker { kind: MarkerKind::Strong, range: Range { start: start + 3, end: start + 5 } },
            ]
        );

        let input = format!("{fragment}\n\n{MEDIA_DIRECTIVE}\n\n{closing}");
        let document = parse(&input, &media).unwrap();
        assert_eq!(document.diagnostics(), [], "{input}");
        assert_eq!(document.children()[1].kind, Kind::MediaReference { id: "x".into() });
        assert_eq!(document.source(document.children()[1].range), MEDIA_DIRECTIVE);
        assert_eq!(document.markers(), [Marker { kind: MarkerKind::Media, range: document.children()[1].range }]);
    }
}

#[test]
fn paired_html_keeps_media_literal() {
    use gsx_core::document::{Marker, Media};

    let media = [Media { id: "x", cover: None }];
    for opener in [r#"<DiV title=">">"#, "<div title='>'>", "<div title=/>", "<div title=\u{a0}>"] {
        let input = format!("{opener}\n\n{MEDIA_DIRECTIVE}\n\n</DIV>");
        let document = parse(&input, &media).unwrap();
        let [literal] = document.children() else { panic!("{input}") };
        assert_eq!(literal.provenance, Provenance::Literal);
        assert_eq!(document.source(literal.range), input);
        let [diagnostic] = document.diagnostics() else { panic!("{input}") };
        assert_eq!(diagnostic.code, Code::MediaReferenceContextUnsupported);
        assert_eq!(document.source(diagnostic.range), MEDIA_DIRECTIVE);
        assert_eq!(document.markers(), [Marker { kind: MarkerKind::Media, range: diagnostic.range }]);
    }
}

#[test]
fn multiline_html_tag_in_a_quote_ignores_container_prefixes() {
    let input = "> <div title='/'\n> data-x='>'>\n>\n> **x**\n>\n> </DIV>";
    let document = parse(input, &[]).unwrap();
    let [quote] = document.children() else { panic!("{input}") };
    assert_eq!(quote.kind, Kind::Blockquote);
    let [literal] = quote.children.as_slice() else { panic!("{input}") };
    assert_eq!(literal.provenance, Provenance::Literal);
    assert_eq!(document.source(literal.range), &input[2..]);
}

#[test]
fn html_pairing_and_time_directives_follow_the_tokenizer() {
    for input in ["a <b title=/>*x*</b>", "a <b title=\">\">*x*</b>"] {
        let doc = parse(input, &[]).unwrap();
        assert!(!doc.children()[0].children.iter().any(|node| node.kind == Kind::Emphasis), "{input}");
    }

    let followed = parse("::time[x]{datetime=\"2024-01-01T00:00:00Z\"}{y}", &[]).unwrap();
    assert_eq!(followed.diagnostics(), []);
    assert!(matches!(followed.children()[0].children[0].kind, Kind::Datetime { .. }));

    assert_eq!(parse("::timeé-", &[]).unwrap().diagnostics(), []);

    let cell = parse("| ::time[a | b] |\n| - | - |", &[]).unwrap();
    assert_eq!(cell.diagnostics().len(), 1);
    assert!(!cell.source(cell.diagnostics()[0].range).contains('b'), "{:?}", cell.diagnostics());

    let multiline = parse("::time[a\nb]{unix=\"0\"\n\nnext", &[]).unwrap();
    assert_eq!(multiline.diagnostics().len(), 1);
    assert_eq!(multiline.source(multiline.diagnostics()[0].range), "::time[a\nb]{unix=\"0\"");
}
