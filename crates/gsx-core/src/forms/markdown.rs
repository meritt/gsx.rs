use std::borrow::Cow;

use super::{closing_bidi, language, math_block, media, omit_link_title, spelled, underlined, wrapper};
use crate::document::{Align, Kind, Node, Provenance, TimeFormat};
use crate::project::links::accepted;
use crate::project::{
    CELL, Class, Context, Feature, LineStart, MarkdownForm, RULE, Renderer, Style, When, href, time_format,
};
use crate::syntax::TAB_SIZE;

pub const RENDERER: Renderer = Renderer { blocks, inline };

const QUOTE: &str = "> ";

fn form(context: &Context) -> &'static MarkdownForm {
    context.target.form.markdown().expect("a markdown renderer runs on a markdown form")
}

pub fn blocks(context: &mut Context, nodes: &[Node]) {
    blocks_at(context, nodes, 0);
}

fn blocks_at(context: &mut Context, nodes: &[Node], depth: u32) {
    let mut previous: Option<&Node> = None;
    for node in nodes {
        if media(node) {
            context.report_media(node);
            continue;
        }
        if context.done() {
            continue;
        }
        if let Some(previous) = previous {
            let gap = context.gap(Some(previous.range.end), node, node.gap_before.unwrap_or(1));
            separate(context, previous, node, gap);
        }
        previous = Some(node);
        block(context, node, depth);
    }
}

pub(crate) fn separate(context: &mut Context, previous: &Node, next: &Node, gap: u32) {
    let form = form(context);
    if gap != 1 || form.line_break == "\n" {
        context.writer().newlines(gap);
        return;
    }
    let rule = matches!(next.kind, Kind::ThematicBreak);
    let interrupts = matches!(next.kind, Kind::Code { .. } | Kind::Blockquote | Kind::List { .. } | Kind::Table { .. });
    match previous.kind {
        Kind::ThematicBreak | Kind::Code { .. } => context.writer().push("\n"),
        Kind::Blockquote | Kind::List { .. } | Kind::Table { .. } if rule || interrupts => context.writer().push("\n"),
        Kind::Blockquote | Kind::List { .. } | Kind::Table { .. } => context.writer().newlines(2),
        _ if rule => context.writer().newlines(2),
        _ if interrupts => context.writer().push("\n"),
        _ => context.writer().push(form.line_break),
    }
}

pub(crate) fn block(context: &mut Context, node: &Node, depth: u32) {
    let form = form(context);
    match &node.kind {
        Kind::Paragraph => {
            let mark = context.writer().mark();
            inline_at(context, &node.children, false);
            neutralise(context, mark);
        }
        Kind::Heading { .. } => {
            context.report(Feature::Heading, node.range);
            let delimiter = form.delimiter(Feature::Strong).unwrap_or("");
            let mark = context.writer().mark();
            context.writer().source(node.range);
            context.writer().push(delimiter);
            inline_at(context, &node.children, false);
            context.writer().push(delimiter);
            neutralise(context, mark);
        }
        Kind::ThematicBreak => {
            context.writer().source(node.range);
            if form.native(Feature::ThematicBreak) {
                context.writer().push("---");
            } else {
                context.report(Feature::ThematicBreak, node.range);
                context.writer().push(RULE);
            }
        }
        Kind::Code { lang, meta, value } => {
            if math_block(lang.as_deref()) {
                context.report(Feature::Math, node.range);
            }
            let language = language(lang.as_deref());
            if meta.is_some() || lang.is_some() && language.is_empty() {
                context.report_when(Feature::CodeBlock, Some(node.range), Some(When::Info));
            }
            let fence = "`".repeat(3.max(longest_run(&code(form, context.rendered(node, value), false)) + 1));
            context.writer().source(node.range);
            context.writer().push(&fence);
            context.writer().push(language);
            context.writer().push("\n");
            context.leaf_with(node, value, |piece, _| code(form, piece, false));
            context.writer().push("\n");
            context.writer().push(&fence);
        }
        Kind::Blockquote => {
            if form.quote_depth.is_some_and(|maximum| depth >= maximum) {
                context.report_when(Feature::Blockquote, Some(node.range), Some(When::Nested));
                blocks_at(context, &node.children, depth + 1);
            } else {
                context.writer().source(node.range);
                context.writer().open_quote(QUOTE);
                blocks_at(context, &node.children, depth + 1);
                context.writer().close();
            }
        }
        Kind::List { ordered, start, .. } => list(context, node, *ordered, *start, depth),
        Kind::Table { align } => table(context, node, align),
        _ => inline_at(context, std::slice::from_ref(node), false),
    }
}

fn list(context: &mut Context, node: &Node, ordered: bool, start: Option<u32>, depth: u32) {
    let form = form(context);
    let feature = if ordered { Feature::OrderedList } else { Feature::BulletList };
    let checks = [
        (feature, true),
        (Feature::CompoundList, node.children.iter().any(|item| item.children.len() > 1)),
        (
            Feature::TaskList,
            node.children.iter().any(|item| matches!(item.kind, Kind::ListItem { checked: Some(_), .. })),
        ),
    ];
    for (feature, present) in checks {
        if present && !form.native(feature) {
            context.report(feature, node.range);
        }
    }
    for (index, item) in node.children.iter().enumerate() {
        if context.done() {
            break;
        }
        if index > 0 {
            let after = Some(node.children[index - 1].range.end);
            context.break_before(after, item);
        }
        let marker =
            if ordered { format!("{}. ", u64::from(start.unwrap_or(1)) + index as u64) } else { "- ".to_owned() };
        context.writer().source(item.range);
        context.writer().open_item(marker);
        match item.kind {
            Kind::ListItem { checked: Some(true), .. } => context.writer().push("[x] "),
            Kind::ListItem { checked: Some(false), .. } => context.writer().push("[ ] "),
            _ => {}
        }
        blocks_at(context, &item.children, depth);
        context.writer().close();
    }
}

fn table(context: &mut Context, node: &Node, align: &[Align]) {
    let pipes = form(context).native(Feature::Table);
    if !pipes {
        context.report(Feature::Table, node.range);
    }
    let mark = context.writer().mark();
    for (index, row) in node.children.iter().enumerate() {
        if context.done() && index > 0 {
            break;
        }
        if index > 0 {
            context.writer().push("\n");
        }
        if pipes {
            context.writer().push("| ");
        }
        for (column, cell) in row.children.iter().enumerate() {
            if column > 0 {
                context.writer().push(CELL);
            }
            if !context.done() {
                inline_at(context, &cell.children, pipes);
            }
        }
        if pipes {
            context.writer().push(" |");
            if index == 0 {
                let divider: Vec<_> = align
                    .iter()
                    .map(|align| match align {
                        Align::Right => "---:",
                        Align::Center => ":---:",
                        Align::None | Align::Left => ":---",
                    })
                    .collect();
                context.writer().push(&format!("\n| {} |", divider.join(CELL)));
            }
        }
    }
    if !pipes {
        neutralise(context, mark);
    }
}

pub fn inline(context: &mut Context, nodes: &[Node]) {
    inline_at(context, nodes, false);
}

fn inline_at(context: &mut Context, nodes: &[Node], cell: bool) {
    let form = form(context);
    for node in nodes {
        if context.done() {
            break;
        }
        match &node.kind {
            Kind::Text { value } => {
                let literal = node.provenance == Provenance::Literal;
                let live = form.owned && !context.linked();
                context.leaf_with(node, value, |piece, _| text(form, piece, literal, live, cell));
            }
            Kind::InlineCode { value } => {
                let shown = code(form, context.rendered(node, value), false);
                let fence = "`".repeat(longest_run(&shown) + 1);
                let padding = if padded(&shown) { " " } else { "" };
                context.writer().source(node.range);
                context.writer().push(&format!("{fence}{padding}"));
                context.leaf_with(node, value, |piece, _| code(form, piece, cell));
                context.writer().push(&format!("{padding}{fence}"));
            }
            Kind::Math { value } => {
                context.report(Feature::Math, node.range);
                context.leaf_with(node, value, |piece, kind| text(form, &spelled(piece, kind), true, false, cell));
            }
            Kind::Break => context.writer().push(form.line_break),
            Kind::Link { url, title, .. } => {
                omit_link_title(context, title.as_deref(), node.range);
                let href = href(url);
                if !form.url_labels {
                    let mut label = String::new();
                    super::label(&node.children, &mut label, true);
                    if let Some(label) = accepted(&label) {
                        let bare = !context.contains_cut(node) && label == href;
                        context.report_when(Feature::Link, Some(node.range), bare.then_some(When::LabelIsHref));
                        let mark = context.writer().mark();
                        if !bare {
                            inline_at(context, &node.children, cell);
                        }
                        let closing = closing_bidi(context.writer().since(mark));
                        context.writer().source(node.range);
                        let shown = raw(href, cell);
                        context.writer().push(&if bare { shown.into_owned() } else { format!("{closing} ({shown})") });
                        continue;
                    }
                }
                let underline = form
                    .delimiter(Feature::Underline)
                    .filter(|_| !context.inside(Style::Underline) && !underlined(&node.children))
                    .unwrap_or_default();
                context.writer().source(node.range);
                context.writer().push(&format!("{underline}["));
                context.within_link(|context| inline_at(context, &node.children, cell));
                context.writer().source(node.range);
                context.writer().push(&format!("]({}){underline}", raw(destination(&href), cell)));
            }
            Kind::Datetime { unix, format, .. } => datetime(context, node, *unix, *format, cell),
            kind => match wrapper(kind) {
                Some(Feature::Underline) if let Some(delimiter) = form.delimiter(Feature::Underline) => {
                    context.writer().source(node.range);
                    context.writer().push(delimiter);
                    context.within(Style::Underline, |context| inline_at(context, &node.children, cell));
                    context.writer().push(delimiter);
                }
                Some(feature) if let Some(delimiter) = form.delimiter(feature) => {
                    context.writer().source(node.range);
                    context.writer().push(delimiter);
                    inline_at(context, &node.children, cell);
                    context.writer().push(delimiter);
                }
                Some(feature) => {
                    context.report(feature, node.range);
                    if context.class(feature) != Class::Omitted {
                        inline_at(context, &node.children, cell);
                    }
                }
                None => inline_at(context, &node.children, cell),
            },
        }
    }
}

fn datetime(context: &mut Context, node: &Node, unix: i64, format: Option<TimeFormat>, cell: bool) {
    let cut = context.cut_at(node);
    if cut.is_some_and(|cut| !cut.after_atomic) {
        context.leaf(node, "");
        return;
    }
    let form = form(context);
    let format = time_format(form.time_formats, format).unwrap_or(form.time_format);
    let template = form.datetime.replace("$unix", &unix.to_string()).replace("$format", format);
    let Some((before, after)) = template.split_once("$label") else {
        if !node.children.is_empty() {
            context.report(Feature::Datetime, node.range);
        }
        context.writer().source(node.range);
        context.writer().push(&raw(template, cell));
        if cut.is_some() {
            context.leaf(node, "");
        }
        return;
    };
    let mut label = String::new();
    super::label(&node.children, &mut label, true);
    if label.contains(|char| form.separators.contains(char)) {
        context.report(Feature::Datetime, node.range);
        inline_at(context, &node.children, cell);
        return;
    }
    context.writer().source(node.range);
    context.writer().push(&raw(before, cell));
    flat(context, &node.children, cell);
    context.writer().source(node.range);
    context.writer().push(&raw(after, cell));
}

fn flat(context: &mut Context, nodes: &[Node], cell: bool) {
    let form = form(context);
    for node in nodes {
        if context.done() {
            break;
        }
        match &node.kind {
            Kind::Text { value } | Kind::InlineCode { value } => {
                if matches!(node.kind, Kind::InlineCode { .. }) {
                    context.report(Feature::InlineCode, node.range);
                }
                context.leaf_with(node, value, |piece, _| code(form, piece, cell));
            }
            Kind::Math { value } => {
                context.report(Feature::Math, node.range);
                context.leaf_with(node, value, |piece, kind| code(form, &spelled(piece, kind), cell));
            }
            Kind::Break => context.writer().push("\n"),
            Kind::Link { url, title, .. } => {
                omit_link_title(context, title.as_deref(), node.range);
                let href = href(url);
                let mut label = String::new();
                super::label(&node.children, &mut label, true);
                let bare = !context.contains_cut(node) && accepted(&label).is_some_and(|label| label == href);
                context.report_when(Feature::Link, Some(node.range), bare.then_some(When::LabelIsHref));
                if bare {
                    context.writer().push(&code(form, &href, cell));
                } else {
                    let mark = context.writer().mark();
                    flat(context, &node.children, cell);
                    let closing = closing_bidi(context.writer().since(mark));
                    context.writer().push(&format!("{closing} ({})", code(form, &href, cell)));
                }
            }
            kind => {
                let datetime = matches!(kind, Kind::Datetime { .. }).then_some(Feature::Datetime);
                if let Some(feature) = wrapper(kind).or(datetime) {
                    context.report(feature, node.range);
                }
                flat(context, &node.children, cell);
            }
        }
    }
}

fn longest_run(value: &str) -> usize {
    crate::serialize::longest_run(value, '`')
}

fn padded(value: &str) -> bool {
    value.starts_with('`')
        || value.ends_with('`')
        || value.starts_with(' ') && value.ends_with(' ') && !value.trim().is_empty()
}

pub fn destination(href: &str) -> String {
    let mut out = String::with_capacity(href.len());
    for char in href.chars() {
        if matches!(char, '\\' | '(' | ')') {
            out.push('\\');
        }
        out.push(char);
    }
    out
}

fn code(form: &MarkdownForm, value: &str, cell: bool) -> String {
    let value = if form.html { super::html::escape(value) } else { value.to_owned() };
    raw(value, cell).into_owned()
}

fn raw<'a>(value: impl Into<Cow<'a, str>>, cell: bool) -> Cow<'a, str> {
    let value = value.into();
    if !cell || !value.contains('|') {
        return value;
    }
    let mut out = String::with_capacity(value.len() + 4);
    let mut chars = value.chars().peekable();
    while let Some(char) = chars.next() {
        match char {
            '\\' => {
                out.push('\\');
                out.extend(chars.next_if(|next| matches!(next, '\\' | '|')));
            }
            '|' => out.push_str("\\|"),
            char => out.push(char),
        }
    }
    Cow::Owned(out)
}

fn escaped(byte: u8, mask: u128) -> bool {
    byte.is_ascii() && (mask >> byte) & 1 == 1
}

fn escape(out: &mut String, value: &str, mask: u128) {
    let mut rest = value;
    while let Some(at) = rest.bytes().position(|byte| escaped(byte, mask)) {
        out.push_str(&rest[..at]);
        out.push('\\');
        out.push(char::from(rest.as_bytes()[at]));
        rest = &rest[at + 1..];
    }
    out.push_str(rest);
}

fn spans(out: &mut String, line: &str, mask: u128, live: bool, cell: bool) {
    if !live {
        escape(out, line, mask);
        return;
    }
    let mut cursor = 0;
    for (start, end) in owned(line) {
        escape(out, &line[cursor..start], mask);
        out.push_str(&raw(&line[start..end], cell));
        cursor = end;
    }
    escape(out, &line[cursor..], mask);
}

fn text(form: &MarkdownForm, value: &str, literal: bool, live: bool, cell: bool) -> String {
    let mask = form.escaped.bytes().filter(u8::is_ascii).fold(0u128, |mask, byte| mask | (1 << byte));
    let newline = if form.line_break == "\n" { 0 } else { 1 << b'\n' };
    let pipe = if cell && live && !literal { 1 << b'|' } else { 0 };
    if !value.bytes().any(|byte| escaped(byte, mask | newline | pipe)) {
        return value.to_owned();
    }
    let mut out = String::with_capacity(value.len() + value.len() / 4 + 2);
    for (index, line) in value.split('\n').enumerate() {
        if index > 0 {
            out.push_str(form.line_break);
        }
        if literal {
            escape(&mut out, line, mask);
        } else if form.neutralised.contains(&LineStart::Ordered) && escaped_ordered(line) {
            out.push('\\');
            spans(&mut out, &line[1..], mask, live, cell);
        } else {
            spans(&mut out, line, mask, live, cell);
        }
    }
    out
}

fn escaped_ordered(line: &str) -> bool {
    let Some(rest) = line.strip_prefix('\\') else { return false };
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    digits > 0 && rest[digits..].strip_prefix('.').and_then(|rest| rest.chars().next()).is_some_and(space)
}

fn neutralise(context: &mut Context, mark: usize) {
    let form = form(context);
    let writer = context.writer();
    let text = writer.since(0);
    let mut edits = writer.content_lines(mark).filter_map(|line| {
        let bytes = &text.as_bytes()[line.clone()];
        if form.neutralised.contains(&LineStart::Indented)
            && let Some((length, spaces)) = indented(bytes, &text[..line.start])
        {
            return Some((line.start..line.start + length, spaces));
        }
        let at = line.start + neutral(form, bytes)?;
        Some((at..at, 0))
    });
    let Some(first) = edits.next() else { return };
    let start = first.0.start;
    let mut out = String::with_capacity((text.len() - start).min(512));
    let mut end = start;
    for (range, spaces) in std::iter::once(first).chain(edits) {
        out.push_str(&text[end..range.start]);
        if spaces == 0 {
            out.push('\\');
        } else {
            out.extend(std::iter::repeat_n('\u{a0}', spaces));
        }
        end = range.end;
    }
    writer.edit(|text| text.replace_range(start..end, &out));
}

fn indented(line: &[u8], before: &str) -> Option<(usize, usize)> {
    let length = line.iter().take_while(|&&byte| byte == b' ' || byte == b'\t').count();
    if length == 0 {
        return None;
    }
    let column = before[before.rfind('\n').map_or(0, |at| at + 1)..].chars().count();
    let end =
        line[..length].iter().fold(column, |at, &byte| at + if byte == b'\t' { TAB_SIZE - at % TAB_SIZE } else { 1 });
    let columns = end - column;
    (columns >= TAB_SIZE).then_some((length, columns))
}

fn neutral(form: &MarkdownForm, line: &[u8]) -> Option<usize> {
    let indent = line.iter().take(3).take_while(|&&byte| byte == b' ').count();
    let rest = &line[indent..];
    form.neutralised.iter().find_map(|rule| match rule {
        LineStart::Heading => {
            let hashes = rest.iter().take_while(|&&byte| byte == b'#').count();
            ((1..=6).contains(&hashes) && matches!(rest.get(hashes), Some(b' ' | b'\t') | None)).then_some(indent)
        }
        LineStart::Ordered => {
            let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
            ((1..=9).contains(&digits)
                && rest.get(digits) == Some(&b'.')
                && matches!(rest.get(digits + 1), Some(b' ' | b'\t') | None))
            .then_some(indent + digits)
        }
        LineStart::Setext => {
            let signs = rest.iter().take_while(|&&byte| byte == b'=').count();
            (signs > 0 && rest[signs..].iter().all(|&byte| byte == b' ' || byte == b'\t')).then_some(indent)
        }
        LineStart::Indented => None,
    })
}

fn space(char: char) -> bool {
    (char.is_whitespace() && char != '\u{85}') || char == '\u{feff}'
}

fn word(char: char) -> bool {
    char.is_alphabetic() || char.is_numeric()
}

pub fn owned(line: &str) -> Vec<(usize, usize)> {
    let mut found = vec![];
    let mail = line.contains('@');
    let mut at = 0;
    while at < line.len() {
        if !mail {
            match line.as_bytes()[at..].iter().position(|byte| matches!(byte, b'h' | b'#' | b'$')) {
                Some(skip) => at += skip,
                None => break,
            }
        }
        let rest = &line[at..];
        match span(rest, mail) {
            Some((length, start, end)) => {
                if end > start {
                    found.push((at + start, at + end));
                }
                at += length;
            }
            None => at += rest.chars().next().map_or(1, char::len_utf8),
        }
    }
    found
}

fn span(rest: &str, mail: bool) -> Option<(usize, usize, usize)> {
    if let Some(length) = url(rest) {
        return Some((length, 0, rest[..length].trim_end_matches('\\').len()));
    }
    let length = mail.then(|| email(rest)).flatten().or_else(|| name(rest))?;
    let span = &rest[..length];
    let body = span.strip_prefix(['@', '#', '$']).unwrap_or(span);
    let start = if body.starts_with('_') { length - body.trim_start_matches('_').len() } else { 0 };
    Some((length, start, span.trim_end_matches('_').len()))
}

fn url(rest: &str) -> Option<usize> {
    let scheme = ["https://", "http://"].into_iter().find(|scheme| rest.starts_with(scheme))?.len();
    let (count, body) = rest[scheme..]
        .chars()
        .take_while(|&char| !space(char) && !matches!(char, '<' | '>' | '(' | ')' | '[' | ']' | '`'))
        .fold((0, 0), |(count, body), char| (count + 1, body + char.len_utf8()));
    (count > 1).then_some(scheme + body)
}

fn email(rest: &str) -> Option<usize> {
    let mut local = 0;
    let mut count = 0;
    for char in rest.chars() {
        if !(word(char) || matches!(char, '.' | '_' | '%' | '+' | '-')) {
            break;
        }
        count += 1;
        if count > 64 {
            return None;
        }
        local += char.len_utf8();
    }
    if count == 0 || !rest[local..].starts_with('@') {
        return None;
    }
    let domain = local + 1;
    let mut ends = vec![0];
    for char in rest[domain..].chars() {
        if ends.len() > 253 || !(word(char) || matches!(char, '.' | '-')) {
            break;
        }
        ends.push(ends[ends.len() - 1] + char.len_utf8());
    }
    for length in (1..ends.len()).rev() {
        let dot = domain + ends[length];
        if !rest[dot..].starts_with('.') {
            continue;
        }
        let letters: Vec<_> = rest[dot + 1..].chars().take_while(|char| char.is_alphabetic()).take(63).collect();
        if letters.len() >= 2 {
            return Some(dot + 1 + letters.iter().map(|char| char.len_utf8()).sum::<usize>());
        }
    }
    None
}

fn name(rest: &str) -> Option<usize> {
    let sigil = rest.chars().next().filter(|char| matches!(char, '@' | '#' | '$'))?;
    let body: usize = rest[1..].chars().take_while(|&char| word(char) || char == '_').map(char::len_utf8).sum();
    (body > 0).then_some(sigil.len_utf8() + body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owned_spans_cover_links_mentions_and_tags() {
        fn spans(line: &str) -> Vec<&str> {
            owned(line).into_iter().map(|(start, end)| &line[start..end]).collect()
        }
        assert_eq!(spans("see https://a.b/c_d) and"), ["https://a.b/c_d"]);
        assert_eq!(spans("mail a_b@ex-ample.co.uk!"), ["a_b@ex-ample.co.uk"]);
        assert_eq!(spans("@user_1 #tag $x"), ["@user_1", "#tag", "$x"]);
        assert_eq!(spans("@\\ x\\"), Vec::<&str>::new());
        assert_eq!(spans("#a\\\\"), ["#a"]);
        assert_eq!(spans("x@y"), ["@y"]);
        assert_eq!(spans("@__a_ x_y@a.bc https://_ https://ab]`"), ["a", "x_y@a.bc", "https://ab"]);
    }
}
