use super::limits::{
    Alt, CodePoints, Fact, Graphemes, Limit, Links, Story, Text, ThreadsWeighted, Utf8Bytes, limit, resolved,
};
use super::plain::BODY;
use super::{
    ALT_OMITTED, ALT_REFUSED, ALT_TRUNCATED, DATE_BOUNDS, DEFAULT, LINK, MEDIA_DUPLICATE, MEDIA_MISSING, Rules,
    SPOILER_WIDENED, TELEGRAM_TIME_FORMATS, THREADED_TEXT, rule,
};
use crate::forms::plain::RENDERER;
use crate::measure::Placement;
use crate::project::Class::{Blocked, Omitted, TextualFallback, Unwrapped};
use crate::project::{
    Condition, Detection, EntityForm, Feature, Form, Format, Normalization, Offsets, Rule, Search, Spoilers, Style,
    Target, When,
};

const fn entities(
    name: &'static str,
    rules: &'static [Rule],
    form: &'static EntityForm,
    limits: &'static [Limit],
    alt: &'static [Format],
) -> Target {
    Target {
        name,
        rules,
        form: Form::Entities(form),
        fields: BODY,
        search: Search::Monotone,
        normalization: Normalization::None,
        renderer: RENDERER,
        limits,
        spoilers: Spoilers::None,
        alt,
        alt_placements: Placement::ALL,
    }
}

static BLUESKY_FORM: EntityForm = EntityForm {
    offsets: Offsets::Utf8,
    styles: &[(Feature::Link, Style::Link)],
    heading: None,
    gated: false,
    code_splits: false,
    detection: Detection::Bluesky,
    cap: None,
    links: None,
    trim: false,
    styled_suffix: true,
    time_formats: &[],
};

pub static BLUESKY: Target = entities(
    "bluesky-entities",
    rules!(Rules { link: rule(Feature::Link, Omitted, "link_label_invisible"), text: THREADED_TEXT, ..DEFAULT }),
    &BLUESKY_FORM,
    &[
        limit(Text, Graphemes, 300),
        limit(Text, Utf8Bytes, 3000),
        limit(Alt, Graphemes, 2000),
        limit(Alt, Utf8Bytes, 20000),
    ],
    &[Format::Image, Format::Gif, Format::Video],
);

const THREADS_LINKS: u32 = 5;

static THREADS_FORM: EntityForm = EntityForm {
    offsets: Offsets::Utf16,
    styles: &[(Feature::Spoiler, Style::Spoiler)],
    heading: None,
    gated: false,
    code_splits: false,
    detection: Detection::None,
    cap: Some(10),
    links: Some(THREADS_LINKS as usize),
    trim: false,
    styled_suffix: false,
    time_formats: &[],
};

const THREADS_LINK: [Condition; 3] = [
    LINK.conditions[0],
    Condition { when: When::Count, class: Unwrapped, reason: "link_limit_exceeded" },
    Condition { when: When::Overflow, class: Blocked, reason: "link_limit_exceeded" },
];

const THREADS_MEDIA: Rule = Rule {
    conditions: &[ALT_TRUNCATED, ALT_OMITTED, MEDIA_MISSING, SPOILER_WIDENED, ALT_REFUSED, MEDIA_DUPLICATE],
    ..DEFAULT.media
};

pub static THREADS: Target = Target {
    spoilers: Spoilers::Post,
    ..entities(
        "threads-entities",
        rules!(
            Rules {
                spoiler: rule(Feature::Spoiler, Unwrapped, "spoiler_limit"),
                link: Rule { conditions: &THREADS_LINK, ..LINK },
                text: THREADED_TEXT,
                media: THREADS_MEDIA,
                ..DEFAULT
            },
            Rule {
                feature: Feature::TargetUrl,
                class: TextualFallback,
                reason: "target_url_as_text",
                conditions: &[
                    Condition { when: When::Overflow, class: Omitted, reason: "target_url_omitted" },
                    Condition { when: When::Refused, class: Omitted, reason: "target_url_refused" },
                ],
            },
        ),
        &THREADS_FORM,
        &[limit(Text, ThreadsWeighted, 500), limit(Text, Links, THREADS_LINKS), limit(Alt, CodePoints, 1000)],
        &[Format::Image, Format::Video],
    )
};

static TELEGRAM_FORM: EntityForm = EntityForm {
    offsets: Offsets::Utf16,
    styles: &[
        (Feature::Strong, Style::Bold),
        (Feature::Emphasis, Style::Italic),
        (Feature::Underline, Style::Underline),
        (Feature::Strikethrough, Style::Strikethrough),
        (Feature::Spoiler, Style::Spoiler),
        (Feature::InlineCode, Style::Code),
        (Feature::Link, Style::Link),
        (Feature::CodeBlock, Style::Pre),
        (Feature::Blockquote, Style::Blockquote),
        (Feature::Datetime, Style::Date),
    ],
    heading: Some(Style::Bold),
    gated: true,
    code_splits: true,
    detection: Detection::None,
    cap: Some(100),
    links: None,
    trim: true,
    styled_suffix: true,
    time_formats: TELEGRAM_TIME_FORMATS,
};

const CAPPED: Condition = Condition { when: When::Capped, class: Unwrapped, reason: "entity_limit" };

const fn gated(feature: Feature) -> Rule {
    Rule { feature, class: Unwrapped, reason: "entities_unavailable", conditions: &[CAPPED] }
}

pub static TELEGRAM: Target = entities(
    "telegram-entities",
    rules!(Rules {
        heading: Rule {
            feature: Feature::Heading,
            class: TextualFallback,
            reason: "heading_as_text",
            conditions: &[CAPPED]
        },
        blockquote: Rule {
            feature: Feature::Blockquote,
            class: TextualFallback,
            reason: "blockquote_as_text",
            conditions: &[
                CAPPED,
                Condition { when: When::Nested, class: Unwrapped, reason: "blockquote_cannot_nest" },
                Condition { when: When::Code, class: Unwrapped, reason: "code_block_cannot_be_quoted" },
            ],
        },
        code_block: Rule {
            feature: Feature::CodeBlock,
            class: Unwrapped,
            reason: "entities_unavailable",
            conditions: &[CAPPED, Condition { when: When::Info, class: Omitted, reason: "code_block_info_omitted" }],
        },
        emphasis: gated(Feature::Emphasis),
        strong: gated(Feature::Strong),
        strikethrough: gated(Feature::Strikethrough),
        underline: gated(Feature::Underline),
        spoiler: gated(Feature::Spoiler),
        inline_code: gated(Feature::InlineCode),
        link: Rule {
            feature: Feature::Link,
            class: Unwrapped,
            reason: "entities_unavailable",
            conditions: &[
                Condition { when: When::LabelInvisible, class: Omitted, reason: "link_label_invisible" },
                CAPPED
            ],
        },
        datetime: Rule {
            feature: Feature::Datetime,
            class: Unwrapped,
            reason: "entities_unavailable",
            conditions: &[
                CAPPED,
                Condition { when: When::Nested, class: Unwrapped, reason: "entity_cannot_contain_entity" },
                DATE_BOUNDS[0],
                DATE_BOUNDS[1],
            ],
        },
        ..DEFAULT
    }),
    &TELEGRAM_FORM,
    &[resolved(Text, CodePoints, Fact::CaptionLimit, 200).on(&[Story])],
    &[],
);
