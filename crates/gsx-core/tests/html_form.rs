use gsx_core::document::{Media, Range, parse};
use gsx_core::measure::Unit;
use gsx_core::project::{
    Facts, FieldName, Format, MediaFact, MediaKind, Options, Projection, Search, Slot, project, project_with,
};
use gsx_core::targets::target;

fn run(name: &str, markdown: &str) -> Projection {
    project(&parse(markdown, &[]).unwrap(), target(name).unwrap(), &Facts::default())
}

fn text(projection: &Projection) -> &str {
    &projection.field(FieldName::Text).unwrap().text
}

fn changes(projection: &Projection) -> Vec<(&str, &str, &str)> {
    projection.changes.iter().map(|change| (change.feature.name(), change.class.name(), change.reason)).collect()
}

#[test]
fn rich_formula_fits_at_the_paragraph_boundary() {
    let target = target("telegram-html-rich").unwrap();
    for (length, options) in [
        (32_761, Options::default()),
        (4, Options { maximum: Some(11), search: Some(Search::Monotone) }),
        (4, Options { maximum: Some(11), search: Some(Search::Exhaustive) }),
    ] {
        for fits in [true, false] {
            let prefix = "x".repeat(length + usize::from(!fits));
            let markdown = format!("{prefix} $E=mc²$\n\nfollowing following.");
            let document = parse(&markdown, &[]).unwrap();
            let projection = project_with(&document, target, &Facts::default(), &options);
            let (suffix, measured, dropped) = if fits {
                (" <tg-math>E=mc²</tg-math>…", length + 7, length + 8)
            } else {
                (" …", length + 3, length + 2)
            };
            assert_eq!(projection.measurements[0].unit, Unit::CodePoints);
            assert_eq!(projection.measurements[0].value, measured);
            assert_eq!(text(&projection), format!("{prefix}{suffix}"));
            assert_eq!(changes(&projection), [("text", "approximated", "text_truncated")]);
            assert_eq!(
                projection.changes[0].range,
                Some(Range { start: dropped as u32, end: markdown.encode_utf16().count() as u32 })
            );
        }
    }
}

#[test]
fn rich_fitting_keeps_graphemes_across_math_edges() {
    let target = target("telegram-html-rich").unwrap();
    for (source, maximum, expected, dropped) in [
        ("$x$\u{301}yz", 2, "…", 0),
        ("$🇺$🇦!", 2, "…", 0),
        ("$👩$\u{200d}💻yz", 3, "…", 0),
        ("🇺$🇦x$!", 2, "…", 0),
        ("$x$\u{301}yz", 3, "<tg-math>x</tg-math>\u{301}…", 4),
        ("$xy$z!", 3, "<tg-math>xy</tg-math>…", 4),
        ("$https://a.b$𝄞XYZ", 12, "<tg-math>https://a.b</tg-math>…", 13),
    ] {
        let document = parse(source, &[]).unwrap();
        for search in [Search::Exhaustive, Search::Monotone] {
            let options = Options { maximum: Some(maximum), search: Some(search) };
            let projection = project_with(&document, target, &Facts::default(), &options);
            assert_eq!(text(&projection), expected, "{source:?} {search:?}");
            assert_eq!(projection.changes[0].range, Some(Range { start: dropped, end: document.end().offset }));
        }
    }
}

#[test]
fn rich_fitting_closes_escaped_formulas_before_the_ellipsis() {
    for (source, expected, measured) in [
        ("$a<&b$", "<tg-math>a&lt;&amp;b</tg-math>…", 5),
        ("```math\na<&b\n```", "<tg-math-block>a&lt;&amp;b</tg-math-block>…", 6),
    ] {
        let document = parse(&format!("{source}\n\nnext paragraph"), &[]).unwrap();
        let target = target("telegram-html-rich").unwrap();
        let options = Options { maximum: Some(measured), ..Options::default() };
        let projection = project_with(&document, target, &Facts::default(), &options);
        assert_eq!(text(&projection), expected);
        assert_eq!(projection.measurements[0].value, measured);
        let smaller = Options { maximum: Some(measured - 1), ..options };
        assert_eq!(text(&project_with(&document, target, &Facts::default(), &smaller)), "…");
    }
}

#[test]
fn telegram_closes_entities_around_inline_code() {
    let telegram = run("telegram-html", "**a `b` c**");
    assert_eq!(text(&telegram), "<b>a </b><code>b</code><b> c</b>");
    assert_eq!(changes(&telegram), [("strong", "unwrapped", "entity_cannot_contain_code")]);
    let max = run("max-html", "**a `b` c**");
    assert_eq!(text(&max), "<b>a <code>b</code> c</b>");
    assert_eq!(changes(&max), []);
}

#[test]
fn telegram_time_applies_the_date_entity_bounds() {
    let long = "a".repeat(128);
    let cases = [
        ("::time[x]{unix=\"0\"}".to_owned(), "<tg-time unix=\"0\">x</tg-time>".to_owned(), None),
        ("::time[x]{unix=\"2147483647\"}".to_owned(), "<tg-time unix=\"2147483647\">x</tg-time>".to_owned(), None),
        ("::time[x]{unix=\"-1\"}".to_owned(), "x".to_owned(), Some("datetime_out_of_range")),
        ("::time[x]{unix=\"2147483648\"}".to_owned(), "x".to_owned(), Some("datetime_out_of_range")),
        ("::time[x]{unix=\"9007199254740991\"}".to_owned(), "x".to_owned(), Some("datetime_out_of_range")),
        (
            format!("::time[{}]{{unix=\"1\"}}", &long[1..]),
            format!("<tg-time unix=\"1\">{}</tg-time>", &long[1..]),
            None,
        ),
        (format!("::time[{long}]{{unix=\"1\"}}"), long.clone(), Some("datetime_label_too_long")),
    ];
    for name in ["telegram-html", "telegram-html-rich"] {
        for (markdown, expected, reason) in &cases {
            let projection = run(name, markdown);
            assert_eq!(text(&projection), *expected, "{name}: {markdown}");
            let expected: Vec<_> = reason.iter().map(|reason| ("datetime", "unwrapped", *reason)).collect();
            assert_eq!(changes(&projection), expected, "{name}: {markdown}");
        }
    }
}

#[test]
fn code_language_follows_the_markdown_language_rule() {
    let hostile = "```\"><script>alert(1)</script>&amp;\u{202E}\nx\n```";
    let telegram = run("telegram-html", hostile);
    assert_eq!(text(&telegram), "<pre>x</pre>");
    assert_eq!(changes(&telegram), [("code_block", "omitted", "code_block_info_omitted")]);
    let rich = run("telegram-html-rich", hostile);
    assert_eq!(text(&rich), "<pre>x</pre>");
    assert_eq!(changes(&rich), [("code_block", "omitted", "code_block_info_omitted")]);
    let kept = run("telegram-html", "```c++\nx\n```");
    assert_eq!(text(&kept), "<pre><code class=\"language-c++\">x</code></pre>");
    assert_eq!(changes(&kept), []);
    let facts = Facts { entities_allowed: true, ..Facts::default() };
    let entities = target("telegram-entities").unwrap();
    for (markdown, value, reasons) in
        [(hostile, None, vec!["code_block_info_omitted"]), ("```c++\nx\n```", Some("c++"), vec![])]
    {
        let projection = project(&parse(markdown, &[]).unwrap(), entities, &facts);
        let field = projection.field(FieldName::Text).unwrap();
        assert_eq!(field.text, "x");
        assert_eq!(field.entities.iter().map(|entity| entity.value.as_deref()).collect::<Vec<_>>(), [value]);
        assert_eq!(projection.changes.iter().map(|change| change.reason).collect::<Vec<_>>(), reasons);
    }
}

#[test]
fn telegram_drops_entities_left_empty_by_a_code_split() {
    let telegram = run("telegram-html", "[`b`](https://example.com)");
    assert_eq!(text(&telegram), "<code>b</code>");
    assert_eq!(changes(&telegram), [("link", "unwrapped", "entity_cannot_contain_code")]);
}

#[test]
fn telegram_quotes_around_preformatted_blocks() {
    let telegram = run("telegram-html", "> a\n>\n> ```\n> x\n> ```\n>\n> b");
    assert_eq!(text(&telegram), "<blockquote>a</blockquote>\n\n<pre>x</pre>\n\n<blockquote>b</blockquote>");
    assert_eq!(changes(&telegram), [("blockquote", "unwrapped", "code_block_cannot_be_quoted")]);
    let max = run("max-html", "> a\n>\n> ```\n> x\n> ```\n>\n> b");
    assert_eq!(text(&max), "<blockquote>a\n\n<pre>x</pre>\n\nb</blockquote>");
}

#[test]
fn telegram_flattens_nested_quotes() {
    let telegram = run("telegram-html", "> a\n>\n> > b");
    assert_eq!(text(&telegram), "<blockquote>a\n\nb</blockquote>");
    assert_eq!(changes(&telegram), [("blockquote", "unwrapped", "blockquote_cannot_nest")]);
    assert_eq!(text(&run("max-html", "> a\n>\n> > b")), "<blockquote>a\n\n<blockquote>b</blockquote></blockquote>");
}

#[test]
fn lost_code_info_is_reported() {
    let telegram = run("telegram-html", "```js title\nx\n```");
    assert_eq!(text(&telegram), "<pre><code class=\"language-js\">x</code></pre>");
    assert_eq!(changes(&telegram), [("code_block", "omitted", "code_block_info_omitted")]);
    assert_eq!(changes(&run("telegram-html", "```js\nx\n```")), []);
    let max = run("max-html", "```js\nx\n```");
    assert_eq!(text(&max), "<pre>x</pre>");
    assert_eq!(changes(&max), [("code_block", "omitted", "code_block_info_omitted")]);
}

#[test]
fn list_continuation_skips_preformatted_lines() {
    let telegram = run("telegram-html", "- a\n\n  ```\n  x\n  y\n  ```\n\n  b");
    assert_eq!(text(&telegram), "– a\n\n  <pre>x\ny</pre>\n\n  b");
}

#[test]
fn rich_blocks_keep_native_structure() {
    let rich = run("telegram-html-rich", "# t\npara\n\n- [x] a\n\n| h | i |\n| :- | -: |\n| 1 | 2 |");
    assert_eq!(
        text(&rich),
        "<b>t</b><br>para<ul><li><input type=\"checkbox\" checked>a</li></ul>\
         <table><tr><th align=\"left\">h</th><th align=\"right\">i</th></tr>\
         <tr><td align=\"left\">1</td><td align=\"right\">2</td></tr></table>"
    );
    assert_eq!(changes(&rich), [("heading", "textual_fallback", "heading_as_bold")]);
}

#[test]
fn rich_measures_breaks_as_one_code_point() {
    let rich = run("telegram-html-rich", "a &amp; b\\\nc");
    assert_eq!(text(&rich), "a &amp; b<br>c");
    assert_eq!(rich.measurements[0].value, 7);
}

fn blocked(projection: &Projection) -> Vec<String> {
    projection.changes.iter().filter_map(gsx_core::project::Change::code).collect()
}

#[test]
fn rich_blocks_over_the_limit_are_blocked() {
    assert_eq!(blocked(&run("telegram-html-rich", &"a\n\n***\n\n".repeat(250))), [] as [String; 0]);
    let over = run("telegram-html-rich", &format!("{}a", "a\n\n***\n\n".repeat(250)));
    assert_eq!(blocked(&over), ["BLOCK_LIMIT_EXCEEDED"]);

    let tail = "\n\nC".repeat(498);
    let with_middle = |middle: char| run("telegram-html-rich", &format!("A\n\n{middle}\n\nB{tail}"));
    assert_eq!(blocked(&with_middle('\u{feff}')), [] as [String; 0]);
    assert_eq!(blocked(&with_middle('\u{200b}')), ["BLOCK_LIMIT_EXCEEDED"]);
}

fn nested_list(depth: usize) -> String {
    (0..depth).map(|i| format!("{}- a", "  ".repeat(i))).collect::<Vec<_>>().join("\n")
}

#[test]
fn rich_nesting_over_the_limit_is_blocked() {
    assert_eq!(blocked(&run("telegram-html-rich", &nested_list(7).replace("- a", "- **a**"))), [] as [String; 0]);
    assert_eq!(blocked(&run("telegram-html-rich", &nested_list(8))), ["NESTING_LIMIT_EXCEEDED"]);
}

fn deep_table(left: &str, right: &str) -> String {
    format!("{}\n\n{indent}| {left} | {right} |\n{indent}| - | - |", nested_list(7), indent = "  ".repeat(7))
}

#[test]
fn rich_depth_ignores_only_the_markup_of_an_invisible_link() {
    let list = nested_list(7);
    let empty = "[](https://example.com)";
    let visible = "[b](https://example.com)";
    for suffix in [visible.to_owned(), format!("{visible} {empty}"), format!("{empty} {visible}")] {
        let rich = run("telegram-html-rich", &format!("{list} {suffix}"));
        assert!(text(&rich).contains(r#"<u><a href="https://example.com/">b</a></u>"#));
        assert!(rich.is_blocked());
        assert_eq!(blocked(&rich), ["NESTING_LIMIT_EXCEEDED"]);
    }
    let rich = run("telegram-html-rich", &format!("{list} {empty}"));
    assert_eq!(text(&rich), format!("{} {}", "<ul><li>a".repeat(7), "</li></ul>".repeat(7)));
    assert_eq!(changes(&rich), [("link", "omitted", "link_label_invisible")]);
    assert!(!rich.is_blocked());
}

#[test]
fn rich_depth_keeps_formatting_in_other_table_cells() {
    let empty = "[](https://example.com)";
    for (left, right) in [("**b**", empty), (empty, "**b**")] {
        let rich = run("telegram-html-rich", &deep_table(left, right));
        assert!(text(&rich).contains("<th><b>b</b></th>"));
        assert!(text(&rich).contains("<th></th>"));
        assert!(rich.is_blocked());
        assert_eq!(blocked(&rich), ["NESTING_LIMIT_EXCEEDED"]);
    }
    let rich = run("telegram-html-rich", &deep_table("a", empty));
    assert!(text(&rich).contains("<tr><th>a</th><th></th></tr>"));
    assert_eq!(changes(&rich), [("link", "omitted", "link_label_invisible")]);
    assert!(!rich.is_blocked());
}

#[test]
fn rich_depth_precedes_cell_changes_at_the_same_offset() {
    let table = format!(
        "{}\n\n{indent}[](https://example.com) | **b**\n{indent}--- | ---",
        nested_list(7),
        indent = "  ".repeat(7)
    );
    let rich = run("telegram-html-rich", &table);
    assert!(text(&rich).contains("<tr><th></th><th><b>b</b></th></tr>"));
    assert_eq!(
        changes(&rich),
        [("text", "blocked", "nesting_limit_exceeded"), ("link", "omitted", "link_label_invisible")]
    );
}

#[test]
fn rich_depth_stops_at_the_cut_in_paragraphs_and_tables() {
    let options = Options { maximum: Some(18), ..Options::default() };
    let fit = |input: &str| {
        let document = parse(input, &[]).unwrap();
        project_with(&document, target("telegram-html-rich").unwrap(), &Facts::default(), &options)
    };
    let list = nested_list(7);
    let retained = fit(&format!("{list} [longlabel](https://example.com)"));
    assert!(text(&retained).contains("…</a></u>"));
    assert!(retained.is_blocked());
    assert_eq!(blocked(&retained), ["NESTING_LIMIT_EXCEEDED"]);
    for input in [
        format!("{list}xxxxxxxx [b](https://example.com)"),
        deep_table("xxxxxxxx", "[b](https://example.com)"),
        deep_table("xxxxxxxx [b](https://example.com)", "a"),
    ] {
        let rich = fit(&input);
        assert!(text(&rich).contains('…'));
        assert!(!text(&rich).contains("<a "));
        assert!(!rich.is_blocked(), "{input}");
        assert_eq!(changes(&rich), [("text", "approximated", "text_truncated")]);
    }
}

#[test]
fn rich_columns_over_the_limit_are_blocked() {
    let table = |columns: usize| format!("{}|\n{}|\n", "| a ".repeat(columns), "| - ".repeat(columns));
    assert_eq!(blocked(&run("telegram-html-rich", &table(20))), [] as [String; 0]);
    assert_eq!(blocked(&run("telegram-html-rich", &table(21))), ["TABLE_COLUMNS_EXCEEDED"]);
}

#[test]
fn rich_markup_without_visible_text_is_empty() {
    assert_eq!(blocked(&run("telegram-html-rich", "***")), ["TEXT_EMPTY"]);
}

#[test]
fn telegram_captions_use_the_media_limit() {
    let document = parse(&"word ".repeat(300), &[]).unwrap();
    let facts = Facts { media: Some(MediaKind::Image), media_count: 1, ..Facts::default() };
    let projection = project(&document, target("telegram-html").unwrap(), &facts);
    assert_eq!(projection.measurements[0].maximum, Some(1024));
    assert!(projection.measurements[0].value <= 1024);
    assert!(text(&projection).ends_with('…'));
}

fn image<'a>(id: &'a str, alt: Option<&'a str>) -> MediaFact<'a> {
    MediaFact { id, format: Format::Image, alt, spoiler: false, inline: true }
}

fn rich(markdown: &str, items: &[MediaFact]) -> Projection {
    let media: Vec<_> = items.iter().map(|item| Media { id: item.id, cover: None }).collect();
    let document = parse(markdown, &media).unwrap();
    let facts =
        Facts { media: Some(MediaKind::Image), media_count: items.len(), items: Some(items), ..Facts::default() };
    project(&document, target("telegram-html-rich").unwrap(), &facts)
}

#[test]
fn rich_places_media_inline_with_unreferenced_items_first() {
    let items = [
        image("p", None),
        MediaFact { format: Format::Video, spoiler: true, ..image("v", None) },
        MediaFact { format: Format::Audio, spoiler: true, ..image("a", None) },
        MediaFact { format: Format::Gif, ..image("g", None) },
    ];
    let projection = rich("a\n\n::media{id=\"v\"}\n\nb\n\n::media{id=\"a\"}", &items);
    assert_eq!(
        text(&projection),
        "<img src=\"media:p\"/><video src=\"media:g\"></video>a\
         <video src=\"media:v\" tg-spoiler></video>b<audio src=\"media:a\"></audio>"
    );
    assert_eq!(changes(&projection), [("media", "omitted", "media_spoiler_omitted")]);
    assert_eq!(text(&rich("", &[image("p", None)])), "<img src=\"media:p\"/>");
    assert_eq!(blocked(&rich("", &[image("p", None)])), [] as [String; 0]);
}

#[test]
fn rich_groups_supported_kinds_and_splits_the_rest() {
    let items = [image("p", None), MediaFact { format: Format::Video, ..image("v", None) }];
    let collage = rich("::media{ids=\"p,v\" layout=\"collage\"}", &items);
    assert_eq!(text(&collage), "<tg-collage><img src=\"media:p\"/><video src=\"media:v\"></video></tg-collage>");
    assert_eq!(changes(&collage), []);
    let slideshow = rich("::media{ids=\"p,v\" layout=\"slideshow\"}", &items);
    assert_eq!(text(&slideshow), "<img src=\"media:p\"/><video src=\"media:v\"></video>");
    assert_eq!(changes(&slideshow), [("media", "approximated", "media_group_split")]);
}

#[test]
fn rich_media_count_beyond_fifty_is_omitted() {
    let ids: Vec<String> = (0..51).map(|index| format!("m{index}")).collect();
    let items: Vec<_> = ids.iter().map(|id| image(id, None)).collect();
    let projection = rich("a", &items);
    assert_eq!(changes(&projection), [("media", "omitted", "media_count_exceeded")]);
    assert!(!text(&projection).contains("media:m50"));
    assert!(text(&projection).contains("media:m49"));
}

#[test]
fn rich_missing_media_drop_their_anchor() {
    const MISSING: (&str, &str, &str) = ("media", "omitted", "media_missing");
    let middle = rich("a\n\n::media{id=\"x\"}\n\nb", &[]);
    assert_eq!(text(&middle), "a<br><br>b");
    assert_eq!(changes(&middle), [MISSING]);
    assert_eq!(text(&rich("::media{id=\"x\"}\n\na", &[])), "a");
    assert_eq!(text(&rich("a\n\n::media{id=\"x\"}", &[])), "a");
    let singleton = rich("::media{ids=\"p,x\" layout=\"collage\"}", &[image("p", None)]);
    assert_eq!(text(&singleton), "<img src=\"media:p\"/>");
    assert_eq!(changes(&singleton), [MISSING]);
    let empty = rich("a\n\n::media{ids=\"x,y\" layout=\"collage\"}\n\nb", &[]);
    assert_eq!(text(&empty), "a<br><br>b");
    assert_eq!(changes(&empty), [MISSING]);
    let all = rich("::media{id=\"x\"}\n\n::media{id=\"y\"}", &[]);
    assert_eq!(text(&all), "");
    assert_eq!(blocked(&all), ["TEXT_EMPTY"]);
    assert_eq!(changes(&all).iter().filter(|change| **change == MISSING).count(), 2);
}

#[test]
fn rich_alts_become_figcaptions() {
    let items = [image("p", Some("a < b")), image("q", Some("one\ntwo")), image("r", None), image("s", Some("s"))];
    let single = rich("::media{id=\"p\"}", &items[..1]);
    assert_eq!(text(&single), "<figure><img src=\"media:p\"/><figcaption>a &lt; b</figcaption></figure>");
    let group = rich("::media{ids=\"q,r,s\" layout=\"collage\"}", &items[1..]);
    assert_eq!(
        text(&group),
        "<tg-collage><img src=\"media:q\"/><img src=\"media:r\"/><img src=\"media:s\"/>\
         <figcaption>1. one<br>two<br>3. s</figcaption></tg-collage>"
    );
    assert_eq!(group.measurements[0].value, "1. one\ntwo\n3. s".chars().count());
}

#[test]
fn rich_counts_a_group_separator_only_when_it_survives() {
    let items = [image("p", Some("<\n\n")), image("q", Some("&"))];
    let group = "::media{ids=\"p,q\" layout=\"collage\"}";
    let prefix = "x".repeat(32_768 - "\n1. <\n\n2. &".len());
    let full = rich(&format!("{prefix}\n\n{group}"), &items);
    assert!(text(&full).ends_with("<figcaption>1. &lt;<br><br>2. &amp;</figcaption></tg-collage>"));
    assert_eq!(full.measurements[0].value, 32_768);
    assert_eq!(changes(&full), [("text", "approximated", "blank_lines_collapsed")]);
    assert_eq!(full.items[0].alt.as_deref(), items[0].alt);
    assert_eq!(full.items[1].alt.as_deref(), items[1].alt);

    let short = rich(&format!("{prefix}x\n\n{group}"), &items);
    assert!(text(&short).ends_with("<figcaption>1. &lt;<br><br></figcaption></tg-collage>"));
    assert_eq!(short.measurements[0].value, 32_765);
    assert_eq!(changes(&short), [("media", "omitted", "media_alt_omitted")]);
    assert_eq!(short.items[1].alt, None);
}

#[test]
fn rich_publishes_the_shortened_caption_with_collapsed_breaks() {
    let prefix = "x".repeat(32_762);
    let items = [image("p", Some("a\n\n\nb c d"))];
    let projection = rich(&format!("{prefix}\n\n::media{{id=\"p\"}}"), &items);
    assert!(text(&projection).ends_with("<figcaption>a<br><br>b…</figcaption></figure>"));
    assert_eq!(projection.measurements[0].value, 32_768);
    assert_eq!(projection.items[0].alt.as_deref(), Some("a\n\nb…"));
    assert_eq!(
        changes(&projection),
        [("media", "approximated", "media_alt_truncated"), ("text", "approximated", "blank_lines_collapsed")]
    );
}

#[test]
fn rich_reports_the_spoiler_it_cannot_put_on_audio() {
    let items = [
        MediaFact { format: Format::Audio, spoiler: true, ..image("a", None) },
        MediaFact { spoiler: true, ..image("p", None) },
    ];
    let projection = rich("::media{id=\"a\"}\n\n::media{id=\"p\"}", &items);
    assert_eq!(text(&projection), "<audio src=\"media:a\"></audio><img src=\"media:p\" tg-spoiler/>");
    let spoilers: Vec<_> = projection
        .changes
        .iter()
        .filter(|change| change.reason == "media_spoiler_omitted")
        .map(|change| (change.class.name(), change.slot))
        .collect();
    assert_eq!(spoilers, [("omitted", Some(Slot { block: None, item: 0 }))]);
}

#[test]
fn rich_alts_share_the_text_budget() {
    let body = "x".repeat(32_768 - 2 - 7 - 1);
    let items = [image("p", Some("abc def")), image("q", Some("long alt text")), image("r", Some("z"))];
    let projection =
        rich(&format!("{body}\n\n::media{{id=\"p\"}}\n\n::media{{id=\"q\"}}\n\n::media{{id=\"r\"}}"), &items);
    assert_eq!(projection.measurements[0].value, 32_768);
    assert!(text(&projection).contains("<figcaption>abc def</figcaption>"));
    assert_eq!(
        changes(&projection),
        [("media", "approximated", "media_alt_truncated"), ("media", "omitted", "media_alt_omitted")]
    );
    let truncated = projection.changes[0].truncated.unwrap();
    assert_eq!((truncated.maximum, truncated.value), (1, 13));
    let slots: Vec<_> = projection.changes.iter().map(|change| change.slot).collect();
    assert_eq!(slots, [Some(Slot { block: None, item: 1 }), Some(Slot { block: None, item: 2 })]);
    let alts: Vec<_> = projection.items.iter().map(|item| item.alt.as_deref()).collect();
    assert_eq!(alts, [Some("abc def"), Some("…"), None]);
}

#[test]
fn rich_repairs_only_the_selected_caption_before_fitting_the_next() {
    let markdown = format!("{}\n\n::media{{id=\"p\"}}\n\n::media{{id=\"q\"}}", "x".repeat(32_758));
    for first in ["Red blue\u{600}, asleep", "Red \u{600}, asleep"] {
        let projection = rich(&markdown, &[image("p", Some(first)), image("q", Some("ABCD"))]);
        let alts: Vec<_> = projection.items.iter().map(|item| item.alt.as_deref()).collect();
        assert_eq!(alts, [Some("Red…"), Some("ABCD")], "{first}");
        assert!(text(&projection).ends_with("<figcaption>ABCD</figcaption></figure>"));
        assert_eq!(changes(&projection), [("media", "approximated", "media_alt_truncated")]);
    }
}

#[test]
fn rich_keeps_captions_before_the_cut() {
    let markdown = format!("Intro\n\n::media{{id=\"a\"}}\n\n{}\n\n::media{{id=\"b\"}}", "word ".repeat(7000));
    let projection = rich(&markdown, &[image("a", Some("Described")), image("b", Some("Later"))]);
    assert!(text(&projection).contains("<figure><img src=\"media:a\"/><figcaption>Described</figcaption></figure>"));
    assert!((32_768 - "word ".len()..=32_768).contains(&projection.measurements[0].value));
    assert_eq!(projection.items[0].alt.as_deref(), Some("Described"));
    assert_ne!(projection.items[1].alt.as_deref(), Some("Later"));
    assert!(changes(&projection).contains(&("text", "approximated", "text_truncated")));
    let slots: Vec<_> = projection.changes.iter().filter_map(|change| change.slot).collect();
    assert_eq!(slots, [Slot { block: None, item: 1 }]);
}

#[test]
fn rich_counts_block_breaks_between_figures_before_keeping_a_caption_whole() {
    let ids: Vec<String> = (0..30).map(|index| format!("m{index}")).collect();
    let mut figures: Vec<String> =
        ids.iter().enumerate().map(|(index, id)| format!("p{index}\n\n::media{{id=\"{id}\"}}\n\n")).collect();
    figures.push("word ".repeat(7000));
    let markdown = figures.concat();
    let before = (0..30).map(|index| format!("p{index}").len()).sum::<usize>() + 29;
    let alt = "a".repeat(32_768 + 10 - 1 - before);
    let items: Vec<_> =
        ids.iter().enumerate().map(|(index, id)| image(id, (index == 29).then_some(alt.as_str()))).collect();
    let projection = rich(&markdown, &items);
    assert!(text(&projection).matches("word").count() > 6000);
    assert!(projection.measurements[0].value <= 32_768);
    assert_ne!(projection.items[29].alt.as_deref(), Some(alt.as_str()));
}

#[test]
fn rich_shares_the_rest_with_a_caption_too_long_to_keep_whole() {
    let alt = "described ".repeat(4000);
    let markdown = format!("Intro\n\n::media{{id=\"a\"}}\n\n{}", "word ".repeat(7000));
    let projection = rich(&markdown, &[image("a", Some(&alt))]);
    let body = text(&projection);
    assert!(body.matches("word").count() > 6000);
    assert!(projection.measurements[0].value <= 32_768);
    assert_ne!(projection.items[0].alt.as_deref(), Some(alt.as_str()));
    assert!(changes(&projection).contains(&("text", "approximated", "text_truncated")));
}

#[test]
fn rich_items_carry_the_alt_left_out_of_the_text_budget() {
    let body = format!("Ready.\n\n{}\n\n::media{{id=\"a\"}}", "x".repeat(32_760));
    let projection = rich(&body, &[image("a", Some("Described"))]);
    assert!(changes(&projection).contains(&("media", "omitted", "media_alt_omitted")));
    assert!(!text(&projection).contains("figcaption"));
    assert_eq!(projection.items[0].alt, None);
}

#[test]
fn fitting_counts_visible_text_and_keeps_markup_closed() {
    let document = parse("**bold words here** and `code & more`", &[]).unwrap();
    let options = Options { maximum: Some(12), ..Options::default() };
    let projection = project_with(&document, target("telegram-html").unwrap(), &Facts::default(), &options);
    assert_eq!(text(&projection), "<b>bold words…</b>");
    assert_eq!(projection.measurements[0].value, 11);
}

#[test]
fn invisible_html_links_omit_empty_anchor_tags() {
    for name in ["telegram-html", "telegram-html-rich", "max-html"] {
        for input in [
            "Hello [](https://example.com) world",
            "Hello [ ](https://example.com) world",
            "Hello [\u{200B}](https://example.com) world",
        ] {
            let document = parse(input, &[]).unwrap();
            let projection = project(&document, target(name).unwrap(), &Facts::default());
            assert!(!text(&projection).contains("<a "), "{name} {input:?}: {}", text(&projection));
            assert!(
                changes(&projection).contains(&("link", "omitted", "link_label_invisible")),
                "{name} {input:?}: {:?}",
                changes(&projection)
            );
        }
    }
    let broken = run("telegram-html-rich", "Hello [\n](https://example.com) world");
    assert_eq!(text(&broken), "Hello <br> world");
}

#[test]
fn rich_html_trims_items_over_fifty_and_reports_figcaption_blank_lines() {
    let ids: Vec<String> = (0..52).map(|index| format!("m{index}")).collect();
    let items: Vec<_> = ids.iter().map(|id| image(id, None)).collect();
    let projection = rich("Intro", &items);
    assert_eq!(projection.items.len(), 50);

    let caption = rich("Intro\n\n::media{id=\"a\"}", &[image("a", Some("one\n\n\ntwo"))]);
    assert!(changes(&caption).contains(&("text", "approximated", "blank_lines_collapsed")));
}
