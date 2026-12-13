use gsx_core::document::{Layout, Media, parse};
use gsx_core::project::{
    Attachment, Block, Class, Facts, Feature, FieldName, Format, Item, MediaFact, MediaKind, Projection, Slot, Unit,
    project,
};
use gsx_core::targets::target;

fn image(id: &str) -> MediaFact<'_> {
    MediaFact { id, format: Format::Image, alt: None, spoiler: false, inline: true }
}

fn run(name: &str, markdown: &str, items: &[MediaFact]) -> Projection {
    let media: Vec<_> = items.iter().map(|item| Media { id: item.id, cover: None }).collect();
    let document = parse(markdown, &media).unwrap();
    let facts =
        Facts { media: Some(MediaKind::Image), media_count: items.len(), items: Some(items), ..Facts::default() };
    project(&document, target(name).unwrap(), &facts)
}

fn item(id: &str) -> Item {
    Item { reference: format!("media:{id}"), alt: None, spoiler: false }
}

fn single(id: &str) -> Block {
    Block::Media { items: vec![item(id)], layout: None }
}

fn text(value: &str) -> Block {
    Block::Text(value.to_owned())
}

const NONE: [(Class, Feature, &str); 0] = [];

fn reasons(projection: &Projection) -> Vec<(Class, Feature, &'static str)> {
    projection.changes.iter().map(|change| (change.class, change.feature, change.reason)).collect()
}

#[test]
fn text_blocks_have_no_line_breaks_at_their_edges() {
    let projection = run("discord-blocks", "a *b*\n\n::media{id=\"p\"}\n\nc", &[image("p")]);
    assert_eq!(projection.blocks, [text("a *b*"), single("p"), text("c")]);
    assert_eq!(projection.fields[0].text, "a *b*\n\nc");
    let measured = projection.measurements.iter().find(|measured| measured.field == FieldName::Text).unwrap();
    assert_eq!(measured.value, "a *b*\n\nc".chars().count());
    assert_eq!(measured.maximum, Some(4000));
    assert_eq!(reasons(&projection), NONE);
}

#[test]
fn rich_html_separates_paragraphs_with_line_breaks() {
    let rich = |markdown: &str, items: &[MediaFact]| run("telegram-html-rich", markdown, items).fields[0].text.clone();
    assert_eq!(rich("One.\n\nTwo.\n\nThree.", &[]), "One.<br><br>Two.<br><br>Three.");
    assert_eq!(rich("Line one\nline two.\n\nNext.", &[]), "Line one<br>line two.<br><br>Next.");
    assert_eq!(
        rich("Before.\n\n- one\n- two\n\nAfter.", &[]),
        "Before.<ul><li>one</li><li>two</li></ul><br><br>After."
    );
    assert_eq!(rich("1. one\n2. two\n## After", &[]), "<ol start=\"1\"><li>one</li><li>two</li></ol><br><b>After</b>");
    assert_eq!(
        rich("1. one\n\n   two\n2. three\n   - four\n\n   five", &[]),
        "<ol start=\"1\"><li>one<br><br>two</li><li>three<ul><li>four</li></ul><br><br>five</li></ol>"
    );
    assert_eq!(rich("- one\n- two\n\n- three", &[]), "<ul><li>one</li><li>two</li><li>three</li></ul>");
    assert_eq!(rich("## Heading\nText.", &[]), "<b>Heading</b><br>Text.");
    assert_eq!(rich("## Heading\n\nText.", &[]), "<b>Heading</b><br><br>Text.");
    assert_eq!(
        rich("Before.\n\n> Quote.\n>\n> More.\n\n```\ncode\n```\n\n---\n\nAfter.", &[]),
        "Before.<blockquote>Quote.<br><br>More.</blockquote><pre>code</pre><hr/>After."
    );
    assert_eq!(rich("Before.\n\n::media{id=\"p\"}\n\nAfter.", &[image("p")]), "Before.<img src=\"media:p\"/>After.");
    assert_eq!(rich("a\n\n::media{id=\"x\"}\n\nb", &[]), "a<br><br>b");
    assert_eq!(
        rich(
            "::media{ids=\"p,q\" layout=\"slideshow\"}",
            &[image("p"), MediaFact { format: Format::Video, ..image("q") }]
        ),
        "<img src=\"media:p\"/><video src=\"media:q\"></video>"
    );
}

#[test]
fn rich_html_writes_at_most_two_line_breaks_in_a_row() {
    const COLLAPSED: (Class, Feature, &str) = (Class::Approximated, Feature::Text, "blank_lines_collapsed");
    let gaps = run("telegram-html-rich", "a\n\n\n\nb\n\n- c\n\n\n\nd", &[]);
    assert_eq!(gaps.fields[0].text, "a<br><br>b<ul><li>c</li></ul><br><br>d");
    assert_eq!(reasons(&gaps), [COLLAPSED, COLLAPSED]);
    let breaks = run("telegram-html-rich", "a\\\n\\\n\\\n\\\nb\\\n\\\nc", &[]);
    assert_eq!(breaks.fields[0].text, "a<br><br>b<br><br>c");
    assert_eq!(reasons(&breaks), [COLLAPSED]);
    let alt = MediaFact { alt: Some("x\n\n\n\ny\n\nz"), ..image("p") };
    let caption = run("telegram-html-rich", "::media{id=\"p\"}", &[alt]);
    assert_eq!(
        caption.fields[0].text,
        "<figure><img src=\"media:p\"/><figcaption>x<br><br>y<br><br>z</figcaption></figure>"
    );
}

#[test]
fn slack_segments_use_slack_markdown() {
    let projection = run("slack-blocks", "a.b\n\n***\n\n::media{id=\"p\"}", &[image("p")]);
    assert_eq!(projection.blocks, [text("a.b\n\n---"), single("p")]);
}

#[test]
fn native_group_layouts_stay_grouped() {
    let items = [image("p"), image("q")];
    let discord = run("discord-blocks", "::media{ids=\"p,q\" layout=\"collage\"}", &items);
    assert_eq!(discord.blocks, [Block::Media { items: vec![item("p"), item("q")], layout: Some(Layout::Collage) }]);
    let slack = run("slack-blocks", "::media{ids=\"p,q\" layout=\"slideshow\"}", &items);
    assert_eq!(slack.blocks, [Block::Media { items: vec![item("p"), item("q")], layout: Some(Layout::Slideshow) }]);
}

#[test]
fn repeated_selections_preserve_the_first_format_and_authored_group_order() {
    let p = MediaFact { alt: Some("First"), ..image("p") };
    let later = MediaFact { format: Format::Audio, inline: false, spoiler: true, alt: Some("Ignored"), ..p };
    let items = [p, later, image("q")];
    for (name, layout) in [("discord-blocks", Layout::Collage), ("slack-blocks", Layout::Slideshow)] {
        let markdown = format!("::media{{ids=\"q,p\" layout=\"{}\"}}", layout.as_str());
        let projection = run(name, &markdown, &items);
        let published = vec![item("q"), Item { alt: Some("First".into()), ..item("p") }];
        assert_eq!(projection.blocks, [Block::Media { items: published, layout: Some(layout) }]);
        assert_eq!(projection.items, []);
    }
}

#[test]
fn repeated_references_place_the_same_selection_twice() {
    let markdown = "::media{id=\"p\"}\n\nBetween\n\n::media{id=\"p\"}";
    let projection = run("discord-blocks", markdown, &[image("p")]);
    assert_eq!(projection.media, ["p", "p"]);
    assert_eq!(projection.blocks, [single("p"), text("Between"), single("p")]);
    assert_eq!(reasons(&projection), NONE);
}

#[test]
fn other_group_layouts_split_into_single_items() {
    let items = [image("p"), image("q")];
    let projection = run("discord-blocks", "::media{ids=\"p,q\" layout=\"slideshow\"}", &items);
    assert_eq!(projection.blocks, [single("p"), single("q")]);
    assert_eq!(reasons(&projection), [(Class::Approximated, Feature::Media, "media_group_split")]);
}

#[test]
fn unplaced_media_lead() {
    let projection = run("discord-blocks", "a\n\n::media{id=\"q\"}", &[image("p"), image("q")]);
    assert_eq!(projection.blocks, [single("p"), text("a"), single("q")]);
}

fn attachment(id: &str) -> Attachment {
    Attachment { reference: format!("media:{id}"), alt: None, spoiler: false }
}

#[test]
fn groups_with_zero_or_one_compatible_item_keep_each_file_once() {
    let a = MediaFact { format: Format::Audio, ..image("a") };
    let b = MediaFact { inline: false, ..image("b") };
    let items = [b, a, MediaFact { id: "d", ..b }, image("p"), MediaFact { id: "c", ..a }];
    let source = |layout: &str| {
        format!(
            "A\n\n::media{{ids=\"a,b\" layout=\"{layout}\"}}\n\nB\n\n::media{{ids=\"c,p,d\" layout=\"{layout}\"}}\n\nC"
        )
    };
    let discord = run("discord-blocks", &source("collage"), &items);
    let file = |id| Block::File(item(id));
    assert_eq!(
        discord.blocks,
        [text("A"), file("a"), file("b"), text("B"), single("p"), file("c"), file("d"), text("C")]
    );
    assert_eq!(discord.items, []);
    assert_eq!(reasons(&discord), [(Class::Approximated, Feature::Media, "media_as_file"); 2]);

    let slack = run("slack-blocks", &source("slideshow"), &items);
    assert_eq!(slack.blocks, [text("A\n\nB"), single("p"), text("C")]);
    assert_eq!(slack.items, [attachment("b"), attachment("a"), attachment("d"), attachment("c")]);
    assert_eq!(reasons(&slack), [(Class::Approximated, Feature::Media, "media_attached"); 2]);
    for (projection, layout) in [(&discord, "collage"), (&slack, "slideshow")] {
        let starts: Vec<_> = projection.changes.iter().map(|change| change.range.unwrap().start as usize).collect();
        let directives: Vec<_> = source(layout).match_indices("::media").map(|(start, _)| start).collect();
        assert_eq!(starts, directives);
    }
}

#[test]
fn mixed_groups_index_media_and_files_at_their_output_positions() {
    let a = MediaFact { format: Format::Audio, alt: Some("Sound"), ..image("a") };
    let b = MediaFact { inline: false, alt: Some("File"), spoiler: true, ..image("b") };
    let q = MediaFact { alt: Some("Last"), spoiler: true, ..image("q") };
    let items = [q, b, image("p"), a];
    let discord = run("discord-blocks", "A\n\n::media{ids=\"a,p,b,q\" layout=\"collage\"}\n\nB", &items);
    let slack = run("slack-blocks", "A\n\n::media{ids=\"a,p,b,q\" layout=\"slideshow\"}\n\nB", &items);
    let group = |layout, spoiler| Block::Media {
        items: vec![item("p"), Item { alt: Some("Last".into()), spoiler, ..item("q") }],
        layout: Some(layout),
    };
    let file = Block::File(Item { spoiler: true, ..item("b") });
    assert_eq!(discord.blocks, [text("A"), group(Layout::Collage, true), Block::File(item("a")), file, text("B")]);
    assert_eq!(discord.items, []);
    assert_eq!(slack.blocks, [text("A"), group(Layout::Slideshow, false), text("B")]);
    assert_eq!(slack.items, [Attachment { alt: Some("File".into()), ..attachment("b") }, attachment("a")]);
    for projection in [&discord, &slack] {
        assert_eq!(projection.fields[0].name, FieldName::Text);
        assert_eq!(projection.fields[0].text, "A\n\nB");
    }
    let changes = |projection: &Projection| {
        projection.changes.iter().map(|change| (change.reason, change.field, change.slot)).collect::<Vec<_>>()
    };
    assert_eq!(
        changes(&discord),
        [
            ("media_as_file", FieldName::Text, None),
            ("media_alt_omitted", FieldName::Alt, Some(Slot { block: Some(2), item: 0 })),
            ("media_alt_omitted", FieldName::Alt, Some(Slot { block: Some(3), item: 0 })),
        ]
    );
    assert_eq!(
        changes(&slack),
        [
            ("media_spoiler_omitted", FieldName::Text, Some(Slot { block: Some(1), item: 1 })),
            ("media_attached", FieldName::Text, None),
            ("media_spoiler_omitted", FieldName::Text, Some(Slot { block: None, item: 0 })),
            ("media_alt_omitted", FieldName::Alt, Some(Slot { block: None, item: 1 })),
        ]
    );
    let alts = |projection: &Projection| {
        projection
            .measurements
            .iter()
            .filter(|m| m.field == FieldName::Alt)
            .map(|m| (m.block, m.item))
            .collect::<Vec<_>>()
    };
    assert_eq!(alts(&discord), [(Some(1), Some(1))]);
    assert_eq!(alts(&slack), [(Some(1), Some(1)), (None, Some(0))]);
}

#[test]
fn rich_html_checks_the_layout_against_all_selected_members() {
    let media = ["p", "v", "q"].map(|id| Media { id, cover: None });
    let rich = |layout: &str, items: Option<&[MediaFact]>| {
        let source = format!("A\n\n::media{{ids=\"p,v,q\" layout=\"{layout}\"}}\n\nB");
        let document = parse(&source, &media).unwrap();
        project(&document, target("telegram-html-rich").unwrap(), &Facts { items, ..Facts::default() })
    };
    let items = [image("q"), MediaFact { format: Format::Video, ..image("v") }, image("p")];
    let mixed = r#"<img src="media:p"/><video src="media:v"></video><img src="media:q"/>"#;
    let slides = rich("slideshow", Some(&items));
    assert_eq!(slides.fields[0].text, format!("A{mixed}B"));
    assert_eq!(reasons(&slides), [(Class::Approximated, Feature::Media, "media_group_split")]);
    let collage = rich("collage", Some(&items));
    assert_eq!(collage.fields[0].text, format!("A<tg-collage>{mixed}</tg-collage>B"));
    assert_eq!(reasons(&collage), NONE);
    let photos = rich("slideshow", Some(&[image("q"), image("p")]));
    assert_eq!(photos.fields[0].text, r#"A<tg-slideshow><img src="media:p"/><img src="media:q"/></tg-slideshow>B"#);
    assert_eq!(reasons(&photos), [(Class::Omitted, Feature::Media, "media_missing")]);
    let absent = rich("slideshow", None);
    assert_eq!(absent.fields[0].text, "A<br><br>B");
    assert_eq!(reasons(&absent), [(Class::Omitted, Feature::Media, "media_missing")]);
}

#[test]
fn slack_attaches_media_that_no_block_can_show() {
    let video = MediaFact { format: Format::Video, ..image("v") };
    let slack = run("slack-blocks", "Demo\n\n::media{id=\"v\"}", &[video]);
    assert_eq!(slack.blocks, [text("Demo")]);
    assert_eq!(slack.items, [attachment("v")]);
    assert_eq!(reasons(&slack), [(Class::Approximated, Feature::Media, "media_attached")]);
    let hidden = run("slack-blocks", "::media{id=\"p\"}", &[MediaFact { inline: false, ..image("p") }]);
    assert_eq!((hidden.blocks.len(), hidden.items.len()), (0, 1));
    let mixed = [image("p"), video, image("q")];
    let group = run("slack-blocks", "::media{ids=\"p,v,q\" layout=\"slideshow\"}", &mixed);
    assert_eq!(group.blocks, [Block::Media { items: vec![item("p"), item("q")], layout: Some(Layout::Slideshow) }]);
    assert_eq!(group.items, [attachment("v")]);
    assert_eq!(reasons(&group), [(Class::Approximated, Feature::Media, "media_attached")]);
    let marked = MediaFact { alt: Some("A demo"), spoiler: true, ..video };
    let slots: Vec<_> = run("slack-blocks", "::media{id=\"v\"}", &[marked])
        .changes
        .iter()
        .map(|change| (change.reason, change.field, change.slot))
        .collect();
    let slot = Some(Slot { block: None, item: 0 });
    assert_eq!(
        slots,
        [
            ("media_attached", FieldName::Text, None),
            ("media_spoiler_omitted", FieldName::Text, slot),
            ("media_alt_omitted", FieldName::Alt, slot)
        ]
    );
    let described =
        run("slack-blocks", "::media{id=\"p\"}", &[MediaFact { alt: Some("A pier"), inline: false, ..image("p") }]);
    assert_eq!(described.items, [Attachment { alt: Some("A pier".into()), ..attachment("p") }]);
}

#[test]
fn slack_fits_attached_image_alt_in_code_points() {
    let attach = |alt: &str| {
        run("slack-blocks", "::media{id=\"p\"}", &[MediaFact { alt: Some(alt), inline: false, ..image("p") }])
    };
    let prefix = "🦊".repeat(999);
    let full = format!("{prefix}e");
    let at_limit = attach(&full);
    assert_eq!(at_limit.items, [Attachment { alt: Some(full.clone()), ..attachment("p") }]);
    assert!(!at_limit.changes.iter().any(|change| change.field == FieldName::Alt));
    let measured = at_limit.measurements.iter().find(|m| m.field == FieldName::Alt).unwrap();
    assert_eq!((measured.unit, measured.value, measured.maximum), (Unit::CodePoints, 1000, Some(1000)));

    let over = attach(&format!("{full}\u{301}"));
    assert_eq!(over.items, [Attachment { alt: Some(format!("{prefix}…")), ..attachment("p") }]);
    let change = over.changes.iter().find(|change| change.field == FieldName::Alt).unwrap();
    assert_eq!(change.reason, "media_alt_truncated");
    assert_eq!(change.slot, Some(Slot { block: None, item: 0 }));
    let truncated = change.truncated.unwrap();
    assert_eq!((truncated.unit, truncated.value, truncated.maximum), (Unit::CodePoints, 1001, 1000));
}

#[test]
fn discord_shows_media_outside_galleries_as_files_in_place() {
    let audio = MediaFact { format: Format::Audio, alt: Some("Theme"), spoiler: true, ..image("a") };
    let discord = run("discord-blocks", "Listen\n\n::media{id=\"a\"}\n\nEnd", &[audio]);
    let file = Item { reference: "media:a".into(), alt: None, spoiler: true };
    assert_eq!(discord.blocks, [text("Listen"), Block::File(file), text("End")]);
    assert_eq!(discord.items, []);
    assert_eq!(
        reasons(&discord),
        [(Class::Approximated, Feature::Media, "media_as_file"), (Class::Omitted, Feature::Media, "media_alt_omitted")]
    );
    let video = MediaFact { format: Format::Video, ..image("v") };
    assert_eq!(reasons(&run("discord-blocks", "::media{id=\"v\"}", &[video])), NONE);
}

#[test]
fn alt_text_is_fitted_per_item() {
    let alt = "word ".repeat(220);
    let fact = MediaFact { alt: Some(&alt), ..image("p") };
    let projection = run("discord-blocks", "::media{id=\"p\"}", &[fact]);
    let Block::Media { items, .. } = &projection.blocks[0] else { panic!("media block") };
    let fitted = items[0].alt.as_deref().unwrap();
    assert!(fitted.ends_with('…') && fitted.chars().count() <= 1024, "{fitted:?}");
    let change = &projection.changes[0];
    assert_eq!(
        (change.class, change.feature, change.reason),
        (Class::Approximated, Feature::Media, "media_alt_truncated")
    );
    assert_eq!(change.field, FieldName::Alt);
    assert_eq!(change.slot, Some(Slot { block: Some(0), item: 0 }));
    assert_eq!(change.truncated.map(|truncated| (truncated.value, truncated.maximum)), Some((1100, 1024)));
    let measured = projection.measurements.iter().find(|measured| measured.field == FieldName::Alt).unwrap();
    assert_eq!((measured.value, measured.maximum), (fitted.chars().count(), Some(1024)));
    assert_eq!((measured.block, measured.item), (Some(0), Some(0)));
    let slack = run("slack-blocks", "::media{id=\"p\"}", &[fact]);
    assert!(slack.changes.is_empty(), "slack-blocks allows 2000 code points of alt text");
}

#[test]
fn alt_measurements_carry_the_block_and_item_index() {
    let items =
        [image("p"), MediaFact { alt: Some("q alt"), ..image("q") }, MediaFact { alt: Some("r alt"), ..image("r") }];
    let projection = run("discord-blocks", "a\n\n::media{ids=\"p,q\" layout=\"collage\"}\n\n::media{id=\"r\"}", &items);
    let slots: Vec<_> = projection
        .measurements
        .iter()
        .filter(|measured| measured.field == FieldName::Alt)
        .map(|measured| (measured.block, measured.item, measured.value))
        .collect();
    assert_eq!(slots, [(Some(1), Some(1), 5), (Some(2), Some(0), 5)]);
    let text = projection.measurements.iter().find(|measured| measured.field == FieldName::Text).unwrap();
    assert_eq!((text.block, text.item), (None, None));
}

#[test]
fn discord_keeps_ten_items() {
    let ids: Vec<String> = (0..11).map(|index| format!("m{index}")).collect();
    let items: Vec<_> = ids.iter().map(|id| image(id)).collect();
    let markdown = ids.iter().map(|id| format!("::media{{id=\"{id}\"}}")).collect::<Vec<_>>().join("\n\n");
    let projection = run("discord-blocks", &markdown, &items);
    assert_eq!(projection.blocks.len(), 10);
    assert_eq!(reasons(&projection), [(Class::Omitted, Feature::Media, "media_count_exceeded")]);
}

#[test]
fn repeated_selections_do_not_consume_discord_slots() {
    let ids: Vec<String> = (0..10).map(|i| format!("m{i}")).collect();
    let mut items: Vec<_> = ids.iter().map(|id| image(id)).collect();
    items.insert(1, items[0]);
    let projection = run("discord-blocks", "Before\n\n::media{id=\"m9\"}\n\nAfter", &items);
    let mut expected: Vec<_> = ids[..9].iter().map(|id| single(id)).collect();
    expected.extend([text("Before"), single("m9"), text("After")]);
    assert_eq!(projection.blocks, expected);
    assert!(projection.changes.iter().all(|c| c.reason != "media_count_exceeded"));
}

#[test]
fn media_dropped_by_the_item_limit_leave_the_text_whole() {
    let ids: Vec<String> = (0..11).map(|index| format!("m{index}")).collect();
    let items: Vec<_> = ids.iter().map(|id| image(id)).collect();
    let projection = run("discord-blocks", "a\n\n::media{id=\"m10\"}\n\nb", &items);
    let mut expected: Vec<_> = ids[..10].iter().map(|id| single(id)).collect();
    expected.push(text("a\n\nb"));
    assert_eq!(projection.blocks, expected);
    assert_eq!(reasons(&projection), [(Class::Omitted, Feature::Media, "media_count_exceeded")]);
}

#[test]
fn a_group_left_with_one_item_is_not_reported_as_split() {
    let ids: Vec<String> = (0..11).map(|index| format!("m{index}")).collect();
    let items: Vec<_> = ids.iter().map(|id| image(id)).collect();
    let projection = run("discord-blocks", "::media{ids=\"m9,m10\" layout=\"slideshow\"}", &items);
    let expected: Vec<_> = ids[..10].iter().map(|id| single(id)).collect();
    assert_eq!(projection.blocks, expected);
    assert_eq!(reasons(&projection), [(Class::Omitted, Feature::Media, "media_count_exceeded")]);
}

#[test]
fn missing_media_drop_their_anchor() {
    const MISSING: [(Class, Feature, &str); 1] = [(Class::Omitted, Feature::Media, "media_missing")];
    for name in ["discord-blocks", "slack-blocks"] {
        let middle = run(name, "a\n\n::media{id=\"x\"}\n\nb", &[]);
        assert_eq!(middle.blocks, [text("a\n\nb")]);
        assert_eq!(reasons(&middle), MISSING);
        assert_eq!(run(name, "::media{id=\"x\"}\n\na", &[]).blocks, [text("a")]);
        assert_eq!(run(name, "a\n\n::media{id=\"x\"}", &[]).blocks, [text("a")]);
        let layout = if name == "slack-blocks" { "slideshow" } else { "collage" };
        let singleton = run(name, &format!("a\n\n::media{{ids=\"p,x\" layout=\"{layout}\"}}"), &[image("p")]);
        assert_eq!(singleton.blocks, [text("a"), single("p")]);
        assert_eq!(reasons(&singleton), MISSING);
        let empty = run(name, &format!("a\n\n::media{{ids=\"x,y\" layout=\"{layout}\"}}\n\nb"), &[]);
        assert_eq!(empty.blocks, [text("a\n\nb")]);
        assert_eq!(reasons(&empty), MISSING);
        let all = run(name, "::media{id=\"x\"}\n\n::media{id=\"y\"}", &[]);
        assert_eq!(all.blocks, []);
        assert_eq!(reasons(&all), [MISSING[0], (Class::Blocked, Feature::Text, "text_empty"), MISSING[0]]);
    }
}

#[test]
fn slack_refuses_more_than_fifty_blocks() {
    let ids: Vec<String> = (0..26).map(|index| format!("m{index}")).collect();
    let items: Vec<_> = ids.iter().map(|id| image(id)).collect();
    let markdown = ids.iter().map(|id| format!("t\n\n::media{{id=\"{id}\"}}")).collect::<Vec<_>>().join("\n\n");
    let projection = run("slack-blocks", &markdown, &items);
    assert_eq!(projection.blocks.len(), 52);
    assert_eq!(reasons(&projection), [(Class::Blocked, Feature::Media, "blocks_too_many")]);
    let fewer = run("slack-blocks", &markdown[..markdown.rfind("\n\nt").unwrap()], &items[..25]);
    assert_eq!(reasons(&fewer), NONE);
}

#[test]
fn media_after_the_cut_follow_the_text() {
    let markdown = format!("{}\n\n::media{{id=\"p\"}}", "word ".repeat(1000));
    let projection = run("discord-blocks", &markdown, &[image("p")]);
    let [Block::Text(kept), media] = projection.blocks.as_slice() else { panic!("{:?}", projection.blocks) };
    assert!(kept.ends_with('…') && kept.chars().count() <= 4000);
    assert_eq!(media, &single("p"));
    let reasons = reasons(&projection);
    assert!(reasons.contains(&(Class::Approximated, Feature::Text, "text_truncated")));
    assert!(reasons.contains(&(Class::Approximated, Feature::Media, "media_after_cut")));
}

#[test]
fn slack_omits_spoilers() {
    let projection = run("slack-blocks", "::media{id=\"p\"}", &[MediaFact { spoiler: true, ..image("p") }]);
    assert_eq!(projection.blocks, [single("p")]);
    assert_eq!(reasons(&projection), [(Class::Omitted, Feature::Media, "media_spoiler_omitted")]);
    let discord = run("discord-blocks", "::media{id=\"p\"}", &[MediaFact { spoiler: true, ..image("p") }]);
    assert_eq!(discord.blocks, [Block::Media { items: vec![Item { spoiler: true, ..item("p") }], layout: None }]);
}

#[test]
fn slack_reports_each_omitted_spoiler_at_its_item() {
    let items = [MediaFact { spoiler: true, ..image("p") }, image("q"), MediaFact { spoiler: true, ..image("r") }];
    let grouped = run("slack-blocks", "Look\n\n::media{ids=\"p,q,r\" layout=\"slideshow\"}", &items);
    let slots: Vec<_> = grouped.changes.iter().map(|change| (change.reason, change.slot)).collect();
    assert_eq!(
        slots,
        [
            ("media_spoiler_omitted", Some(Slot { block: Some(1), item: 0 })),
            ("media_spoiler_omitted", Some(Slot { block: Some(1), item: 2 })),
        ]
    );
    let single = run("slack-blocks", "::media{id=\"p\"}\n\n::media{id=\"q\"}\n\n::media{id=\"r\"}", &items);
    let slots: Vec<_> = single.changes.iter().map(|change| change.slot).collect();
    assert_eq!(slots, [Some(Slot { block: Some(0), item: 0 }), Some(Slot { block: Some(2), item: 0 })]);
}
