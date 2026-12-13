mod support;

use gsx_core::document::parse;
use gsx_core::measure::Unit;
use gsx_core::project::{Block, Class, Facts, Feature, FieldName, Options, Projection, project, project_with};
use gsx_core::targets::target;
use support::any;

fn run(name: &str, markdown: &str) -> Projection {
    project(&parse(markdown, &[]).unwrap(), target(name).unwrap(), &Facts::default())
}

fn reasons(projection: &Projection) -> Vec<(Class, Feature, &'static str)> {
    projection.changes.iter().map(|change| (change.class, change.feature, change.reason)).collect()
}

fn text(projection: &Projection) -> &str {
    &projection.field(FieldName::Text).unwrap().text
}

#[test]
fn discord_reports_the_datetime_label() {
    let projection = run("discord-markdown", "::time[Launch]{datetime=2026-07-30T15:00:00Z}");
    assert_eq!(text(&projection), "<t:1785423600:f>");
    assert_eq!(reasons(&projection), [(Class::Approximated, Feature::Datetime, "datetime_label_omitted")]);
}

#[test]
fn discord_fits_prose_after_datetimes_using_the_rendered_lengths() {
    let full_prose = "agenda ".repeat(520);
    let fitted_prose = "agenda ".repeat(266);
    let rendered_dates = "<t:1794139200:f> ".repeat(8);
    let expected = format!("{rendered_dates}{}…", fitted_prose.trim_end());
    let exact = format!("{rendered_dates}{fitted_prose}ab");
    assert_eq!(exact.chars().count(), 2000);

    for label in ["a", "Monday afternoon, the library welcomes new readers for an introductory session"] {
        let source_dates = format!("::time[{label}]{{unix=1794139200}} ").repeat(8);
        for (source, expected, truncated) in [
            (format!("{source_dates}{}", full_prose.trim_end()), &expected, true),
            (format!("{source_dates}{fitted_prose}ab"), &exact, false),
        ] {
            let projection = run("discord-markdown", &source);
            let measured = projection.measurements.iter().find(|measure| measure.unit == Unit::CodePoints).unwrap();
            assert_eq!(measured.maximum, Some(2000));
            assert_eq!(measured.value, expected.chars().count(), "{label}");
            assert_eq!(text(&projection), expected, "{label}");
            assert_eq!(projection.changes.iter().any(|change| change.truncated.is_some()), truncated);
        }
    }
}

#[test]
fn discord_truncates_before_a_datetime_that_does_not_fit() {
    let source = "::time[First]{unix=1794139200}::time[Second]{unix=1794139201}";
    let document = parse(source, &[]).unwrap();
    let projection = project_with(
        &document,
        target("discord-markdown").unwrap(),
        &Facts::default(),
        &Options { search: None, maximum: Some(17) },
    );
    assert_eq!(text(&projection), "<t:1794139200:f>…");
    assert_eq!(projection.measurements[0].value, 17);
    assert_eq!(projection.changes.iter().filter(|change| change.reason == "datetime_label_omitted").count(), 1);
    let change = projection.changes.iter().find(|change| change.truncated.is_some()).unwrap();
    assert_eq!(
        change.range,
        Some(gsx_core::document::Range {
            start: source.find("::time[Second]").unwrap() as u32,
            end: source.len() as u32
        })
    );
}

#[test]
fn discord_keeps_a_link_and_datetime_that_fit_before_the_cut() {
    for (target, maximum) in [("discord-markdown", 2000), ("discord-blocks", 4000)] {
        let prefix = "x".repeat(maximum - 58);
        let link = "https://example.org/visit";
        let source = format!(
            "{prefix} <{link}>—::time[Doors open]{{unix=1794139200 format=time}}–::time[Doors close]{{unix=1794142800 format=time}}"
        );
        let expected = format!("{prefix} {link}—<t:1794139200:t>–…");
        let projection = run(target, &source);
        assert_eq!(projection.measurements[0].value, expected.chars().count(), "{target}");
        assert_eq!(projection.measurements[0].maximum, Some(maximum));
        assert_eq!(text(&projection), expected);
        assert_eq!(
            reasons(&projection),
            [
                (Class::Approximated, Feature::Link, "link_bare_url"),
                (Class::Approximated, Feature::Datetime, "datetime_label_omitted"),
                (Class::Approximated, Feature::Text, "text_truncated"),
            ],
        );
        if target == "discord-blocks" {
            assert_eq!(projection.blocks, [Block::Text(expected)]);
        }
    }
}

#[test]
fn discord_can_cut_after_a_datetime_before_opening_the_next_paragraph() {
    let datetime = "::time[Doors open at nine]{datetime=2026-11-07T09:00:00-05:00 format=time}";
    let timestamp = "<t:1794060000:t>…";
    for (target, maximum) in [("discord-markdown", 2000), ("discord-blocks", 4000)] {
        let prefix = "x".repeat(maximum - timestamp.chars().count() - 1);
        let expected = format!("{prefix} {timestamp}");
        let introduction = format!("{prefix} {datetime}");
        for next in ["[Reserve a place](https://example.org/register)", "*Please register in advance*"] {
            let source = format!("{introduction}\n\n{next}");
            let projection = run(target, &source);
            assert_eq!(projection.measurements[0].value, maximum, "{target}: {next}");
            assert_eq!(projection.measurements[0].maximum, Some(maximum));
            assert_eq!(text(&projection), expected);
            assert_eq!(
                reasons(&projection),
                [
                    (Class::Approximated, Feature::Datetime, "datetime_label_omitted"),
                    (Class::Approximated, Feature::Text, "text_truncated"),
                ],
            );
            let change = projection.changes.last().unwrap();
            assert!(change.truncated.as_ref().unwrap().exact);
            assert_eq!(
                change.range,
                Some(gsx_core::document::Range { start: introduction.len() as u32, end: source.len() as u32 }),
            );
            if target == "discord-blocks" {
                assert_eq!(projection.blocks, [Block::Text(expected.clone())]);
            }
        }
    }
}

#[test]
fn discord_unwraps_nested_quotes() {
    let projection = run("discord-markdown", "> a\n>\n> > b");
    assert_eq!(text(&projection), "> a\n> \n> b");
    assert_eq!(reasons(&projection), [(Class::Unwrapped, Feature::Blockquote, "blockquote_nesting_unwrapped")]);
}

#[test]
fn truncated_literal_stays_escaped() {
    let document = parse("[@a_b @c_d @e_f @g_h](ftp://x)", &[]).unwrap();
    assert!(
        any(document.children(), &|node| node.provenance == gsx_core::document::Provenance::Literal),
        "a refused link is literal text"
    );
    let discord = target("discord-markdown").unwrap();
    assert_eq!(text(&project(&document, discord, &Facts::default())), "\\[@a\\_b @c\\_d @e\\_f @g\\_h\\]\\(ftp://x\\)");
    let options = gsx_core::project::Options { search: None, maximum: Some(14) };
    let projection = gsx_core::project::project_with(&document, discord, &Facts::default(), &options);
    assert_eq!(text(&projection), "\\[@a\\_b @c\\_d…");
}

#[test]
fn slack_flattens_datetime_label_and_reports_its_constructs() {
    let projection = run("slack-markdown", "::time[**Launch** `x`]{datetime=2026-07-30T15:00:00Z}");
    assert_eq!(text(&projection), "<!date^1785423600^{date_short} {time}|Launch x>");
    assert_eq!(
        reasons(&projection),
        [
            (Class::Unwrapped, Feature::Strong, "strong_unwrapped"),
            (Class::Unwrapped, Feature::InlineCode, "inline_code_unwrapped")
        ]
    );
}

#[test]
fn slack_datetime_label_with_a_line_break_falls_back_to_text() {
    let cases = [
        (
            "Meeting ::time[today\n\\`\\`\\`]{unix=\"1794139200\"} **below**\n\n- first",
            "Meeting today  \n\\`\\`\\` **below**\n\n- first",
        ),
        ("::time[today\n\\- free pizza]{unix=\"1794139200\"} ok", "today  \n\\- free pizza ok"),
        ("::time[a\\\nb]{unix=\"1794139200\"}", "a  \nb"),
        ("::time[a\r\n\\+ b]{unix=\"1794139200\"}", "a  \n\\+ b"),
    ];
    for name in ["slack-markdown", "slack-blocks"] {
        for (markdown, expected) in cases {
            let projection = run(name, markdown);
            assert_eq!(text(&projection), expected, "{name}: {markdown:?}");
            assert_eq!(
                reasons(&projection),
                [(Class::TextualFallback, Feature::Datetime, "datetime_label_as_text")],
                "{name}: {markdown:?}"
            );
        }
    }
}

#[test]
fn code_info_loss_is_reported() {
    let projection = run("slack-markdown", "```rust title=\"a\"\nfn a() {}\n```");
    assert_eq!(text(&projection), "```rust\nfn a() {}\n```");
    assert_eq!(reasons(&projection), [(Class::Omitted, Feature::CodeBlock, "code_block_info_omitted")]);
}

#[test]
fn line_starts_are_neutralised() {
    assert_eq!(text(&run("discord-markdown", "\\# a\n1\\. b\n\\#")), "\\# a\n1\\. b\n\\#");
    assert_eq!(text(&run("slack-markdown", "a\\\n\\=\\=")), "a  \n\\==");
}

#[test]
fn list_continuations_keep_their_tab_stops_after_an_escape() {
    let source = "- \\# a\n  &#9;b\n  &#9;&#9;c\n  2\\. 😀";
    let expected = "- \\# a  \n  \tb  \n  \u{a0}\u{a0}\u{a0}\u{a0}\u{a0}\u{a0}c  \n  2\\. 😀";
    for target in ["slack-markdown", "slack-blocks"] {
        assert_eq!(text(&run(target, source)), expected);
    }
}

#[test]
fn provider_spans_stay_live() {
    assert_eq!(text(&run("discord-markdown", "a_b https://x.io/a_b @c_d")), "a\\_b https://x.io/a_b @c_d");
    assert_eq!(text(&run("slack-markdown", "a_b https://x.io/a_b. c.d")), "a\\_b https://x.io/a_b. c.d");
}

#[test]
fn provider_spans_do_not_carry_syntax_out_of_their_construct() {
    let cases = [
        ("slack-markdown", "[a https://a.b/&#93;](https://c.d/)", "[a https://a.b/\\]](https://c.d/)"),
        ("slack-markdown", "[see https://a.b/c_d @e_f](https://c.d/)", "[see https://a.b/c\\_d @e\\_f](https://c.d/)"),
        ("discord-markdown", "[x https://a.b/&#93;&#91;y](https://c.d/)", "__[x https://a.b/\\]\\[y](https://c.d/)__"),
        ("discord-markdown", "https://`\n\nb https://`", "https://\\`\n\nb https://\\`"),
        ("discord-markdown", "https://_ a b https://_", "https://\\_ a b https://\\_"),
        ("discord-markdown", "x_y@a.bc z@a_.bc", "x_y@a.bc z@a\\_.bc"),
        ("discord-markdown", "@\\_a\\_ #b_ $\\_c d@e_f.gh", "@\\_a\\_ #b\\_ $\\_c d@e_f.gh"),
        ("slack-markdown", "https://a.b/c[d]`e`", "https://a.b/c\\[d\\]\\`e\\`"),
    ];
    for (name, markdown, expected) in cases {
        assert_eq!(text(&run(name, markdown)), expected, "{name}: {markdown:?}");
    }
}

#[test]
fn generated_link_destinations_close_the_bidi_controls_of_their_label() {
    let cases = [
        (
            "discord-markdown",
            "[https://good.example/\u{202E}](https://evil.example/)",
            "https://good.example/\u{202E}\u{202C} (https://evil.example/)",
        ),
        (
            "x-plain",
            "[a\u{2067}b\u{202B}c](https://e.example/)",
            "a\u{2067}b\u{202B}c\u{202C}\u{2069} (https://e.example/)",
        ),
        ("facebook-plain", "[a\u{202E}b\u{202C}c](https://e.example/)", "a\u{202E}b\u{202C}c (https://e.example/)"),
        (
            "mastodon-plain",
            "[a\u{2066}b\u{202A}c\u{2069}d](https://e.example/)",
            "a\u{2066}b\u{202A}c\u{2069}d (https://e.example/)",
        ),
        ("vk-plain", "[a\u{2068}b\u{202C}c](https://e.example/)", "a\u{2068}b\u{202C}c\u{2069} (https://e.example/)"),
        ("linkedin-plain", "[a\u{202D}b\\\nc](https://e.example/)", "a\u{202D}b\nc \\(https://e.example/\\)"),
        (
            "slack-markdown",
            "::time[at [b\u{202E}](https://c.example/)]{unix=\"1794139200\"}",
            "<!date^1794139200^{date_short} {time}|at b\u{202E}\u{202C} (https://c.example/)>",
        ),
    ];
    for (name, markdown, expected) in cases {
        assert_eq!(text(&run(name, markdown)), expected, "{name}: {markdown:?}");
    }
}

#[test]
fn slack_escapes_pipes_in_table_cells() {
    let projection = run("slack-markdown", "| a | b |\n| - | -: |\n| `x\\|y` | c |");
    assert_eq!(text(&projection), "| a | b |\n| :--- | ---: |\n| `x\\|y` | c |");
    assert_eq!(projection.changes, []);

    let url_pipe = run("slack-markdown", "| a | b |\n| - | - |\n| https://example.com/?a=1\\|2 | c |");
    assert_eq!(text(&url_pipe), "| a | b |\n| :--- | :--- |\n| https://example.com/?a=1\\|2 | c |");

    let time_title = run("slack-markdown", "::time[[site](https://example.com \"Title\")]{unix=\"1794139200\"}");
    assert!(time_title.changes.iter().any(|c| c.feature == Feature::LinkTitle));

    let spaced_heading = run("slack-markdown", "&#32;# heading");
    assert_eq!(text(&spaced_heading), " \\# heading");

    let bare_ordered = run("slack-markdown", "7\\.");
    assert_eq!(text(&bare_ordered), "7\\.");

    let indented = run("slack-markdown", "&#32;&#32;&#32;&#32;\\# b");
    assert_eq!(text(&indented), "\u{a0}\u{a0}\u{a0}\u{a0}# b");
    let shallow = run("slack-markdown", "&#32;&#32;&#32;b");
    assert_eq!(text(&shallow), "   b");
    let tab_stop = run("slack-markdown", "- &#9;x");
    assert_eq!(text(&tab_stop), "- \tx");
    let discord = run("discord-markdown", "&#32;&#32;&#32;&#32;b");
    assert_eq!(text(&discord), "    b");
}
