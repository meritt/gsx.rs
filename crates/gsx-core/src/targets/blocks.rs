use super::limits::{Alt, CodePoints, Limit, Text, limit};
use super::markdown::{DISCORD_FORM, DISCORD_RULES, SLACK_FORM, SLACK_RULES};
use super::plain::BODY;
use super::{
    ALT_REFUSED, ALT_TRUNCATED, MEDIA_COUNT, MEDIA_CUT, MEDIA_DUPLICATE, MEDIA_MISSING, MEDIA_SPLIT, Rules,
    SPOILER_OMITTED, rule,
};
use crate::document::Layout;
use crate::forms::blocks::RENDERER;
use crate::measure::Placement;
use crate::project::Class::{Approximated, Blocked, TextualFallback};
use crate::project::{
    BlocksForm, Ceiling, Condition, Feature, Form, Format, Normalization, Rule, Search, Spoilers, Target, Unplaced,
    When,
};

const fn blocks(
    name: &'static str,
    rules: &'static [Rule],
    form: &'static BlocksForm,
    limits: &'static [Limit],
) -> Target {
    Target {
        name,
        rules,
        form: Form::Blocks(form),
        fields: BODY,
        search: Search::Monotone,
        normalization: Normalization::None,
        renderer: RENDERER,
        limits,
        spoilers: Spoilers::None,
        alt: form.formats,
        alt_placements: Placement::ALL,
    }
}

const fn media(unplaced: &'static str) -> Rule {
    Rule {
        feature: Feature::Media,
        class: Approximated,
        reason: unplaced,
        conditions: &[
            MEDIA_SPLIT,
            MEDIA_CUT,
            ALT_TRUNCATED,
            ALT_REFUSED,
            SPOILER_OMITTED,
            MEDIA_COUNT,
            MEDIA_MISSING,
            Condition { when: When::Blocks, class: Blocked, reason: "blocks_too_many" },
            MEDIA_DUPLICATE,
        ],
    }
}

static DISCORD_FORM_BLOCKS: BlocksForm = BlocksForm {
    text: &DISCORD_FORM,
    formats: &[Format::Image, Format::Gif, Format::Video],
    group: Some((Layout::Collage, 10)),
    items: Some(10),
    ceiling: Some(Ceiling { blocks: 40, per_item: false }),
    spoiler: true,
    separator: true,
    unplaced: Unplaced::File,
    unplaced_alt: None,
};

pub static DISCORD: Target = blocks(
    "discord-blocks",
    rules!(DISCORD_FORM_BLOCKS.text => Rules { media: media("media_as_file"), ..DISCORD_RULES }),
    &DISCORD_FORM_BLOCKS,
    &[limit(Text, CodePoints, 4000), limit(Alt, CodePoints, 1024)],
);

static SLACK_FORM_BLOCKS: BlocksForm = BlocksForm {
    text: &SLACK_FORM,
    formats: &[Format::Image, Format::Gif],
    group: Some((Layout::Slideshow, 10)),
    items: None,
    ceiling: Some(Ceiling { blocks: 50, per_item: true }),
    spoiler: false,
    separator: false,
    unplaced: Unplaced::Attach,
    unplaced_alt: Some(limit(Alt, CodePoints, 1000)),
};

pub static SLACK: Target = blocks(
    "slack-blocks",
    rules!(SLACK_FORM_BLOCKS.text => Rules { media: media("media_attached"), ..SLACK_RULES }),
    &SLACK_FORM_BLOCKS,
    &[limit(Text, CodePoints, 12000), limit(Alt, CodePoints, 2000)],
);
