use super::{closing_bidi, label, language, math_block, media, omit_link_title, spelled, underlined, wrapper};
use crate::document::{Kind, Node};
use crate::project::links::{self, bluesky::visible};
use crate::project::{CELL, Class, Context, Feature, QUOTE, Renderer, Style, When, date_refusal, href, marker};

pub const RENDERER: Renderer = Renderer { blocks, inline };

pub fn blocks(context: &mut Context, nodes: &[Node]) {
    let mut after = None;
    for node in nodes {
        if media(node) {
            context.report_media(node);
            continue;
        }
        if context.stop_before(node) {
            continue;
        }
        if after.is_some() {
            context.break_before(after, node);
        }
        after = Some(node.range.end);
        let mark = context.writer().mark();
        block(context, node);
        context.finish_title_node(mark, node);
    }
}

fn block(context: &mut Context, node: &Node) {
    match &node.kind {
        Kind::Paragraph => inline(context, &node.children),
        Kind::Heading { .. } => {
            context.report(Feature::Heading, node.range);
            match context.heading() {
                Some(style) => {
                    context.styled(style, None, Feature::Heading, node, |context| inline(context, &node.children));
                }
                None => inline(context, &node.children),
            }
        }
        Kind::ThematicBreak => {
            context.report(Feature::ThematicBreak, node.range);
            context.thematic_break(node.range);
        }
        Kind::Code { lang, meta, value } => {
            if math_block(lang.as_deref()) {
                context.report(Feature::Math, node.range);
            }
            let Some(style) = context.native(Feature::CodeBlock) else {
                context.report(Feature::CodeBlock, node.range);
                return context.leaf(node, value);
            };
            if context.inside(Style::Blockquote) {
                context.report_when(Feature::Blockquote, Some(node.range), Some(When::Code));
            }
            let language = language(lang.as_deref());
            if meta.is_some() || lang.is_some() && language.is_empty() {
                context.report_when(Feature::CodeBlock, Some(node.range), Some(When::Info));
            }
            let info = (!language.is_empty()).then(|| language.to_owned());
            context.styled(style, info, Feature::CodeBlock, node, |context| {
                context.writer().verbatim(true);
                context.leaf(node, value);
                context.writer().verbatim(false);
            });
        }
        Kind::Blockquote => match context.native(Feature::Blockquote) {
            Some(_) if context.inside(Style::Blockquote) => {
                context.report_when(Feature::Blockquote, Some(node.range), Some(When::Nested));
                blocks(context, &node.children);
            }
            Some(style) => {
                context.writer().flush();
                context.styled(style, None, Feature::Blockquote, node, |context| blocks(context, &node.children));
            }
            None => {
                context.report(Feature::Blockquote, node.range);
                context.writer().source(node.range);
                context.writer().open_quote(QUOTE);
                blocks(context, &node.children);
                context.writer().close();
            }
        },
        Kind::List { ordered, start, .. } => {
            context.report(if *ordered { Feature::OrderedList } else { Feature::BulletList }, node.range);
            if node.children.iter().any(|item| item.children.len() > 1) {
                context.report(Feature::CompoundList, node.range);
            }
            if node.children.iter().any(|item| matches!(item.kind, Kind::ListItem { checked: Some(_), .. })) {
                context.report(Feature::TaskList, node.range);
            }
            for (index, item) in node.children.iter().enumerate() {
                if context.stop_before(item) {
                    break;
                }
                if index > 0 {
                    let after = Some(node.children[index - 1].range.end);
                    context.break_before(after, item);
                }
                let checked = match item.kind {
                    Kind::ListItem { checked, .. } => checked,
                    _ => None,
                };
                context.writer().source(item.range);
                context.writer().open_item(marker(*ordered, *start, index, checked));
                blocks(context, &item.children);
                context.writer().close();
            }
        }
        Kind::Table { .. } => {
            context.report(Feature::Table, node.range);
            for (index, row) in node.children.iter().enumerate() {
                if context.stop_before(row) {
                    break;
                }
                if index > 0 {
                    context.line_break(node.children[index - 1].range.end, row.range.start, 1);
                }
                for (index, cell) in row.children.iter().enumerate() {
                    if index > 0 {
                        context.writer().push(CELL);
                    }
                    if !context.done() {
                        inline(context, &cell.children);
                    }
                }
            }
        }
        _ => inline(context, std::slice::from_ref(node)),
    }
}

fn contains_entity(nodes: &[Node]) -> bool {
    nodes.iter().any(|node| {
        matches!(node.kind, Kind::Link { .. } | Kind::InlineCode { .. } | Kind::Datetime { .. })
            || contains_entity(&node.children)
    })
}

pub fn inline(context: &mut Context, nodes: &[Node]) {
    for node in nodes {
        if context.stop_before(node) {
            break;
        }
        match &node.kind {
            Kind::Text { value } => context.leaf(node, value),
            Kind::InlineCode { value } => {
                if let Some(style) = context.native(Feature::InlineCode) {
                    context.styled(style, None, Feature::InlineCode, node, |context| context.leaf(node, value));
                } else {
                    context.report(Feature::InlineCode, node.range);
                    context.leaf(node, value);
                }
            }
            Kind::Math { value } => {
                context.report(Feature::Math, node.range);
                context.leaf_with(node, value, spelled);
            }
            Kind::Break => context.line_break(node.range.start, node.range.end, 1),
            Kind::Link { url, title, .. } => {
                let href = href(url);
                let mut text = String::new();
                label(&node.children, &mut text, false);
                let bare = !context.contains_cut(node) && links::accepted(&text).is_some_and(|label| label == href);
                if context.declared(Feature::Link) {
                    omit_link_title(context, title.as_deref(), node.range);
                    let mark = context.writer().mark();
                    context.within_link(|context| inline(context, &node.children));
                    match context.native(Feature::Link) {
                        Some(style) if visible(context.writer().since(mark)) => {
                            if let Some(underline) = context.native(Feature::Underline)
                                && !context.inside(Style::Underline)
                                && !underlined(&node.children)
                            {
                                context.writer().decorate(underline, mark);
                            }
                            context.writer().style(style, Some(href), None, mark, Some((Feature::Link, node.range)));
                        }
                        Some(_) => context.report_when(Feature::Link, Some(node.range), Some(When::LabelInvisible)),
                        None => context.report(Feature::Link, node.range),
                    }
                    continue;
                }
                let admitted = context.admit(&href);
                let when = if admitted { bare.then_some(When::LabelIsHref) } else { Some(When::Count) };
                context.report_when(Feature::Link, Some(node.range), when);
                omit_link_title(context, title.as_deref(), node.range);
                if !admitted {
                    context.within_link(|context| inline(context, &node.children));
                    continue;
                }
                if bare {
                    context.bare_link(&href, node.range);
                    continue;
                }
                let mark = context.writer().mark();
                context.within_link(|context| inline(context, &node.children));
                let closing = closing_bidi(context.writer().since(mark));
                let destination = context.writer().mark();
                context.writer().source(node.range);
                context.writer().push(&closing);
                context.writer().push(" (");
                context.writer().link(&href);
                context.writer().push(")");
                context.link_suffix_origin(destination, node.range);
                context.group(mark);
            }
            Kind::Datetime { unix, format, .. } => {
                let Some(style) = context.native(Feature::Datetime) else {
                    context.report(Feature::Datetime, node.range);
                    inline(context, &node.children);
                    continue;
                };
                let format = context.time_format(*format);
                let mut text = String::new();
                label(&node.children, &mut text, false);
                let when = if context.nested() || contains_entity(&node.children) {
                    Some(When::Nested)
                } else {
                    date_refusal(&text, *unix, format.is_some())
                };
                if let Some(when) = when {
                    context.report_when(Feature::Datetime, Some(node.range), Some(when));
                    inline(context, &node.children);
                } else {
                    let value = Some(unix.to_string());
                    context.formatted(style, value, format, Feature::Datetime, node, |context| {
                        inline(context, &node.children);
                    });
                }
            }
            kind => match wrapper(kind) {
                Some(feature) if let Some(style) = context.native(feature) => {
                    context.styled(style, None, feature, node, |context| inline(context, &node.children));
                }
                Some(feature) => {
                    let mark = context.writer().mark();
                    context.report(feature, node.range);
                    if context.class(feature) != Class::Omitted {
                        inline(context, &node.children);
                    }
                    context.finish_title_node(mark, node);
                }
                None => inline(context, &node.children),
            },
        }
    }
}
