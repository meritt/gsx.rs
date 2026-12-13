use super::{label, language, math_block, media, omit_link_title, spelled, underlined, wrapper};
use crate::document::{Align, Kind, Node, Range};
use crate::measure::{self, Field, Placement};
use crate::project::{
    CELL, Change, Class, Context, Feature, FieldName, Format, HtmlBlocks, HtmlForm, RULE, Renderer, Slot, Truncated,
    When, blank, date_refusal, href, marker, placed, references, shortened, time_format,
};

pub const RENDERER: Renderer = Renderer { blocks: render, inline: render_inline };

struct Element {
    start: String,
    end: String,
    feature: Option<Feature>,
    range: Range,
    exclusive: bool,
}

#[derive(Default)]
struct Counted {
    blocks: usize,
    blocks_reported: bool,
    depth_reported: bool,
    columns_reported: bool,
}

struct Html {
    form: &'static HtmlForm,
    open: Vec<Element>,
    inline_depth: usize,
    anchor_text: bool,
    quoted: u32,
    segment: Option<usize>,
    counted: Counted,
    media: Vec<Medium>,
    figures: Vec<Figure>,
}

struct Medium {
    id: String,
    format: Format,
    alt: Option<String>,
    spoiler: bool,
}

struct Figure {
    start: usize,
    end: usize,
    group: bool,
    cut: bool,
    range: Option<Range>,
    indices: Vec<usize>,
}

fn form(context: &Context) -> &'static HtmlForm {
    context.target.form.html().expect("the html renderer runs html targets")
}

fn render(context: &mut Context, nodes: &[Node]) {
    let mut html = Html::new(form(context));
    match html.form.blocks {
        HtmlBlocks::Message => html.blocks(context, nodes),
        HtmlBlocks::Rich => {
            html.load(context, nodes);
            html.rich(context, nodes, 1);
            html.captions(context);
        }
    }
    html.finish(context);
}

fn render_inline(context: &mut Context, nodes: &[Node]) {
    let mut html = Html::new(form(context));
    html.inline(context, nodes);
    html.finish(context);
}

fn attribute(value: &str) -> String {
    escape(value).replace('"', "&quot;")
}

pub(super) fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn formula(context: &mut Context, node: &Node, value: &str, tag: &str) -> bool {
    let cut = context.cut_at(node);
    let kept = cut.is_none_or(|cut| cut.after_atomic);
    if kept {
        let writer = context.writer();
        writer.source(node.range);
        writer.raw(&format!("<{tag}>"));
        writer.verbatim(true);
        writer.push(value);
        writer.verbatim(false);
        writer.raw(&format!("</{tag}>"));
    }
    if cut.is_some() {
        context.leaf(node, "");
    }
    kept
}

fn tag_name(tag: &str) -> &str {
    tag.split([' ', '>']).next().unwrap_or_default()
}

fn without_empty(form: &HtmlForm, text: &str) -> String {
    let removable = |name: &str| form.tags.iter().any(|&(feature, tag)| tag == name && feature != Feature::InlineCode);
    let mut out = String::with_capacity(text.len());
    let mut open = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find('<') {
        out.push_str(&rest[..at]);
        let end = rest[at..].find('>').map_or(rest.len(), |end| at + end + 1);
        let tag = &rest[at..end];
        rest = &rest[end..];
        let closing = tag.starts_with("</");
        if !removable(tag_name(&tag[1 + usize::from(closing)..])) {
            out.push_str(tag);
        } else if closing {
            match open.pop() {
                Some((start, after)) if out.len() == after => out.truncate(start),
                _ => out.push_str(tag),
            }
        } else {
            open.push((out.len(), out.len() + tag.len()));
            out.push_str(tag);
        }
    }
    out.push_str(rest);
    out
}

impl Html {
    fn new(form: &'static HtmlForm) -> Self {
        Html {
            form,
            open: vec![],
            inline_depth: 0,
            anchor_text: false,
            quoted: 0,
            segment: None,
            counted: Counted::default(),
            media: vec![],
            figures: vec![],
        }
    }

    fn finish(&self, context: &mut Context) {
        let form = self.form;
        context.writer().edit(|text| {
            if form.empty_removed {
                *text = without_empty(form, text);
            }
            if form.trim {
                let end = text.trim_end_matches(blank).len();
                text.truncate(end);
                let lead = text.len() - text.trim_start_matches(blank).len();
                text.replace_range(..lead, "");
            }
        });
    }

    fn blocks(&mut self, context: &mut Context, nodes: &[Node]) {
        let mut after = None;
        for node in nodes {
            if media(node) {
                context.report_media(node);
                continue;
            }
            if context.done() {
                continue;
            }
            if after.is_some() {
                context.break_before(after, node);
            }
            after = Some(node.range.end);
            self.block(context, node);
        }
    }

    fn block(&mut self, context: &mut Context, node: &Node) {
        match &node.kind {
            Kind::Paragraph => self.inline(context, &node.children),
            Kind::Heading { .. } => {
                context.report(Feature::Heading, node.range);
                self.heading(context, node);
            }
            Kind::ThematicBreak => {
                context.report(Feature::ThematicBreak, node.range);
                context.writer().push(RULE);
            }
            Kind::Code { lang, meta, value } => self.code_block(context, node, lang.as_deref(), meta.is_some(), value),
            Kind::Blockquote => self.blockquote(context, node),
            Kind::List { ordered, start, .. } => {
                context.report(if *ordered { Feature::OrderedList } else { Feature::BulletList }, node.range);
                if node.children.iter().any(|item| item.children.len() > 1) {
                    context.report(Feature::CompoundList, node.range);
                }
                if node.children.iter().any(|item| matches!(item.kind, Kind::ListItem { checked: Some(_), .. })) {
                    context.report(Feature::TaskList, node.range);
                }
                for (index, item) in node.children.iter().enumerate() {
                    if context.done() {
                        break;
                    }
                    if index > 0 {
                        context.break_before(Some(node.children[index - 1].range.end), item);
                    }
                    let checked = match item.kind {
                        Kind::ListItem { checked, .. } => checked,
                        _ => None,
                    };
                    context.writer().open_item(marker(*ordered, *start, index, checked));
                    self.blocks(context, &item.children);
                    context.writer().close();
                }
            }
            Kind::Table { .. } => {
                context.report(Feature::Table, node.range);
                for (index, row) in node.children.iter().enumerate() {
                    if context.done() {
                        break;
                    }
                    if index > 0 {
                        context.writer().push("\n");
                    }
                    for (index, cell) in row.children.iter().enumerate() {
                        if index > 0 {
                            context.writer().push(CELL);
                        }
                        if !context.done() {
                            self.inline(context, &cell.children);
                        }
                    }
                }
            }
            _ => self.inline(context, std::slice::from_ref(node)),
        }
    }

    fn heading(&mut self, context: &mut Context, node: &Node) {
        let Some(tag) = self.form.tag(Feature::Heading) else {
            return self.inline(context, &node.children);
        };
        let (start, end) = (format!("<{tag}>"), format!("</{tag}>"));
        let element = Element { start, end, feature: None, range: node.range, exclusive: false };
        self.wrapped(context, element, &node.children);
    }

    fn blockquote(&mut self, context: &mut Context, node: &Node) {
        if self.quoted > 0 && !self.form.quote_nests {
            context.report_when(Feature::Blockquote, Some(node.range), Some(When::Nested));
            self.quoted += 1;
            self.blocks(context, &node.children);
            self.quoted -= 1;
            return;
        }
        self.quoted += 1;
        if self.form.quote_contains_code {
            context.writer().raw("<blockquote>");
            self.blocks(context, &node.children);
            context.writer().raw("</blockquote>");
        } else {
            context.writer().markers();
            self.segment = Some(context.writer().mark());
            self.blocks(context, &node.children);
            self.close_segment(context);
        }
        self.quoted -= 1;
    }

    fn close_segment(&mut self, context: &mut Context) {
        let Some(start) = self.segment.take() else { return };
        let writer = context.writer();
        let written = writer.since(start);
        let Some(lead) = written.find(|char| !blank(char)) else { return };
        let trail = written.trim_end_matches(blank).len();
        writer.insert(start + trail, "</blockquote>");
        writer.insert(start + lead, "<blockquote>");
    }

    fn code_block(&mut self, context: &mut Context, node: &Node, lang: Option<&str>, meta: bool, value: &str) {
        if math_block(lang) {
            match self.form.math {
                Some(tags) => {
                    if meta {
                        context.report_when(Feature::CodeBlock, Some(node.range), Some(When::Info));
                    }
                    formula(context, node, value, tags.block);
                    return;
                }
                None => context.report(Feature::Math, node.range),
            }
        }
        let quoted = self.quoted > 0 && !self.form.quote_contains_code;
        if quoted {
            context.report(Feature::Blockquote, node.range);
            self.close_segment(context);
        }
        let language = language(lang);
        if meta || (lang.is_some() && (language.is_empty() || !self.form.code_info)) {
            context.report_when(Feature::CodeBlock, Some(node.range), Some(When::Info));
        }
        let open = if self.form.code_info && !language.is_empty() {
            format!("<pre><code class=\"language-{}\">", attribute(language))
        } else {
            "<pre>".to_owned()
        };
        let close = if open.len() > "<pre>".len() { "</code></pre>" } else { "</pre>" };
        context.writer().raw(&open);
        context.writer().verbatim(true);
        context.leaf(node, value);
        context.writer().verbatim(false);
        context.writer().raw(close);
        if quoted {
            self.segment = Some(context.writer().mark());
        }
    }

    fn inline(&mut self, context: &mut Context, nodes: &[Node]) {
        for node in nodes {
            if context.done() {
                break;
            }
            let before = context.writer().mark();
            match &node.kind {
                Kind::Text { value } => context.leaf(node, value),
                Kind::Break => context.writer().push("\n"),
                Kind::InlineCode { value } => self.code(context, node, value),
                Kind::Math { value } => {
                    if let Some(tags) = self.form.math {
                        if formula(context, node, value, tags.inline) {
                            self.count_inline();
                        }
                    } else {
                        context.report(Feature::Math, node.range);
                        context.leaf_with(node, value, spelled);
                    }
                }
                Kind::Link { url, title, .. } => {
                    omit_link_title(context, title.as_deref(), node.range);
                    let open = format!("<a href=\"{}\">", attribute(&href(url)));
                    self.element(context, node, Feature::Link, open);
                }
                Kind::Datetime { unix, format, .. } => {
                    let format = time_format(self.form.time_formats, *format);
                    let open = self.form.tag(Feature::Datetime).map(|tag| match format {
                        Some(format) => format!("<{tag} unix=\"{unix}\" format=\"{format}\">"),
                        None => format!("<{tag} unix=\"{unix}\">"),
                    });
                    let refusal = open.as_ref().and_then(|_| {
                        let mut text = String::new();
                        label(&node.children, &mut text, false);
                        date_refusal(&text, *unix, format.is_some())
                    });
                    match refusal {
                        Some(when) => {
                            context.report_when(Feature::Datetime, Some(node.range), Some(when));
                            self.inline(context, &node.children);
                        }
                        None => self.element_or_fallback(context, node, Feature::Datetime, open),
                    }
                }
                kind => match wrapper(kind) {
                    Some(feature) => {
                        let open = self.form.tag(feature).map(|tag| format!("<{tag}>"));
                        self.element_or_fallback(context, node, feature, open);
                    }
                    None => self.inline(context, &node.children),
                },
            }
            if matches!(node.kind, Kind::Text { .. } | Kind::Break | Kind::Math { .. })
                && context.writer().mark() > before
            {
                self.anchor_text = true;
            }
        }
    }

    fn element_or_fallback(&mut self, context: &mut Context, node: &Node, feature: Feature, start: Option<String>) {
        if let Some(start) = start {
            self.element(context, node, feature, start);
            return;
        }
        context.report(feature, node.range);
        if context.class(feature) != Class::Omitted {
            self.inline(context, &node.children);
        }
    }

    fn element(&mut self, context: &mut Context, node: &Node, feature: Feature, start: String) {
        let exclusive = self.form.exclusive.contains(&feature);
        if exclusive && self.open.iter().any(|element| element.exclusive) {
            context.report_when(feature, Some(node.range), Some(When::Nested));
            return self.inline(context, &node.children);
        }
        let before = context.writer().mark();
        let underline = self.form.tag(Feature::Underline).filter(|_| {
            feature == Feature::Link
                && !self.open.iter().any(|element| element.feature == Some(Feature::Underline))
                && !underlined(&node.children)
        });
        if let Some(tag) = underline {
            let start = format!("<{tag}>");
            context.writer().raw(&start);
            let end = format!("</{tag}>");
            self.open.push(Element { start, end, feature: None, range: node.range, exclusive: false });
        }
        let end = format!("</{}>", tag_name(&start[1..]));
        let element = Element { start, end, feature: Some(feature), range: node.range, exclusive };
        let previous_depth = self.inline_depth;
        if feature == Feature::Link {
            self.anchor_text = self.form.code_contained;
        }
        let visible = self.wrapped(context, element, &node.children);
        if underline.is_some() {
            let element = self.open.pop().expect("the underline pushed above");
            context.writer().raw(&element.end);
        }
        if feature != Feature::Link {
            return;
        }
        if !visible {
            let plain = context.target.form.visible(context.writer().since(before)).into_owned();
            context.writer().edit(|text| text.truncate(before));
            self.inline_depth = previous_depth;
            context.writer().push(&plain);
            context.report_when(feature, Some(node.range), Some(When::LabelInvisible));
        } else if context.done() && self.anchor_text {
            context.anchor(Some(node));
        }
    }

    fn count_inline(&mut self) {
        self.inline_depth = self.inline_depth.max(self.open.len() + 1);
    }

    fn wrapped(&mut self, context: &mut Context, element: Element, children: &[Node]) -> bool {
        self.count_inline();
        context.writer().raw(&element.start);
        let content = context.writer().mark();
        self.open.push(element);
        self.inline(context, children);
        let element = self.open.pop().expect("the element pushed above");
        let written = !context.target.form.visible_blank(context.writer().since(content), crate::measure::blank);
        context.writer().raw(&element.end);
        written
    }

    fn code(&mut self, context: &mut Context, node: &Node, value: &str) {
        let Some(tag) = self.form.tag(Feature::InlineCode) else {
            context.report(Feature::InlineCode, node.range);
            return context.leaf(node, value);
        };
        self.count_inline();
        let split = !self.form.code_contained && !self.open.is_empty();
        if split {
            for element in &self.open {
                if let Some(feature) = element.feature {
                    context.report(feature, element.range);
                }
            }
            for element in self.open.iter().rev() {
                context.writer().raw(&element.end);
            }
        }
        context.writer().raw(&format!("<{tag}>"));
        context.leaf(node, value);
        context.writer().raw(&format!("</{tag}>"));
        if split {
            for element in &self.open {
                context.writer().raw(&element.start);
            }
        }
    }

    fn count(&mut self, context: &mut Context, range: impl Into<Option<Range>>, depth: usize) {
        let Some(limits) = self.form.structure else { return };
        let range = range.into();
        self.counted.blocks += 1;
        if self.counted.blocks > limits.blocks && !self.counted.blocks_reported {
            self.counted.blocks_reported = true;
            context.report_when(Feature::Text, range, Some(When::Blocks));
        }
        if depth > limits.depth && !self.counted.depth_reported {
            self.counted.depth_reported = true;
            context.report_when(Feature::Text, range, Some(When::Depth));
        }
    }

    fn limit(&self) -> usize {
        self.form.item_limit()
    }

    fn load(&mut self, context: &mut Context, nodes: &[Node]) {
        self.media = context
            .items()
            .iter()
            .map(|fact| Medium {
                id: fact.id.to_owned(),
                format: fact.format,
                alt: fact.alt.map(str::to_owned),
                spoiler: fact.spoiler,
            })
            .collect();
        if self.media.len() > self.limit() {
            let ranges = references(nodes);
            for medium in self.media.iter().skip(self.limit()) {
                let range = ranges.get(medium.id.as_str()).map(|&top| nodes[top].range);
                context.report_when(Feature::Media, range, Some(When::Count));
            }
        }
    }

    fn resolve(&self, context: &mut Context, node: &Node, ids: &[&str]) -> Vec<usize> {
        let mut kept = vec![];
        let mut missing = false;
        for id in ids {
            match context.position(id) {
                Some(index) if index < self.limit() => kept.push(index),
                Some(_) => {}
                None => missing = true,
            }
        }
        if missing {
            context.report_when(Feature::Media, Some(node.range), Some(When::Missing));
        }
        kept
    }

    fn medium(&self, index: usize) -> String {
        let medium = &self.media[index];
        let src = attribute(&format!("media:{}", medium.id));
        let hidden = if medium.spoiler { " tg-spoiler" } else { "" };
        match medium.format {
            Format::Image => format!("<img src=\"{src}\"{hidden}/>"),
            Format::Gif | Format::Video => format!("<video src=\"{src}\"{hidden}></video>"),
            Format::Audio => format!("<audio src=\"{src}\"></audio>"),
        }
    }

    fn single(&mut self, context: &mut Context, index: usize, range: Option<Range>, level: usize) {
        self.count(context, range, level);
        let start = context.writer().mark();
        let markup = self.medium(index);
        context.writer().raw(&markup);
        let end = context.writer().mark();
        let indices = vec![index];
        self.figures.push(Figure { start, end, group: false, cut: context.done(), range, indices });
    }

    fn place(&mut self, context: &mut Context, node: &Node, indices: &[usize], level: usize) {
        if let Kind::MediaGroup { layout, .. } = node.kind
            && indices.len() > 1
        {
            let group = self
                .form
                .group(layout)
                .filter(|(_, formats)| indices.iter().all(|&index| formats.contains(&self.media[index].format)));
            if let Some((name, _)) = group {
                self.count(context, node.range, level);
                let start = context.writer().mark();
                context.writer().raw(&format!("<{name}>"));
                for &index in indices {
                    self.count(context, node.range, level + 1);
                    let markup = self.medium(index);
                    context.writer().raw(&markup);
                }
                let end = context.writer().mark();
                context.writer().raw(&format!("</{name}>"));
                self.figures.push(Figure {
                    start,
                    end,
                    group: true,
                    cut: context.done(),
                    range: Some(node.range),
                    indices: indices.to_vec(),
                });
                return;
            }
            context.report_when(Feature::Media, Some(node.range), Some(When::Group));
        }
        for &index in indices {
            self.single(context, index, Some(node.range), level);
        }
    }

    fn captions(&mut self, context: &mut Context) {
        if self.figures.is_empty() {
            return;
        }
        let facts = measure::Facts::default();
        let limit =
            context.target.applicable(Field::Text, measure::Context { placement: Placement::Post, media: None }).next();
        let cost = |text: &str| limit.map_or(0, |limit| limit.measure(text, &facts).value as usize);
        let maximum = limit.and_then(|limit| limit.maximum(&facts)).map_or(usize::MAX, |maximum| maximum as usize);
        let body = cost(&context.target.form.visible(context.writer().since(0)));
        let Some(mut remaining) = maximum.checked_sub(body) else { return };
        let cut = context.done();
        let additive = limit.is_some_and(|limit| limit.unit.max_bytes().is_some());
        let mut measured = (0, 0, None);
        let mut inserts = vec![];
        let mut kept = 0;
        for figure in std::mem::take(&mut self.figures) {
            let before = if cut && !figure.cut {
                let form = context.target.form;
                let (from, prefix, tail) = if additive && measured.0 <= figure.end { measured } else { (0, 0, None) };
                let visible = form.visible(&context.writer().since(0)[from..figure.end]);
                let joint = tail.is_some_and(|tail| tail != '\n') && !visible.is_empty();
                let total = prefix + cost(&visible) + if joint { cost("\n") } else { 0 };
                measured = (figure.end, total, visible.chars().next_back().or(tail));
                Some(total)
            } else {
                None
            };
            let mut lines = String::new();
            let mut collapsed = false;
            for (index, item) in figure.indices.into_iter().enumerate() {
                let Some(alt) = self.media[item].alt.as_deref().filter(|alt| !alt.trim().is_empty()) else { continue };
                let prefix = if figure.group { format!("{}. ", index + 1) } else { String::new() };
                let joint = lines.ends_with("\n\n");
                let overhead = cost(&prefix) + if joint { 0 } else { cost("\n") };
                let room = remaining.saturating_sub(overhead);
                let excess = alt.find("\n\n\n");
                let mut text = collapse_breaks(alt, "\n", "\n\n\n");
                let value = cost(&text);
                let whole = before.is_some_and(|before| {
                    before.saturating_add(kept).saturating_add(overhead).saturating_add(value) <= maximum
                });
                if !whole && value > room {
                    text =
                        if room == 0 { String::new() } else { shortened(&text, |candidate| cost(candidate) <= room) };
                    let when = if text.is_empty() { When::Empty } else { When::Truncated };
                    let unit = limit.map_or(measure::Unit::CodePoints, |limit| limit.unit);
                    let value = cost(alt) as u32;
                    context.record(Change {
                        truncated: Some(Truncated { unit, maximum: room as u32, value, exact: false }),
                        slot: Some(Slot { block: None, item: item as u32 }),
                        ..context.target.change(Feature::Media, Some(when), FieldName::Alt, figure.range)
                    });
                    context.published_alt(item, Some(text.clone()).filter(|text| !text.is_empty()));
                }
                if !text.is_empty() {
                    let spent = overhead + cost(&text);
                    remaining = remaining.saturating_sub(spent);
                    kept += spent;
                    collapsed |= joint || excess.is_some_and(|at| text.starts_with(&alt[..at + 2]));
                    if !lines.is_empty() && !joint {
                        lines.push('\n');
                    }
                    lines.push_str(&prefix);
                    lines.push_str(&text);
                }
            }
            if lines.is_empty() {
                continue;
            }
            if collapsed {
                context.report_when(Feature::Text, figure.range, Some(When::BlankLines));
            }
            let lines = escape(&lines).replace('\n', BREAK);
            let caption = format!("<figcaption>{lines}</figcaption>");
            if figure.group {
                inserts.push((figure.end, caption));
            } else {
                inserts.push((figure.start, "<figure>".to_owned()));
                inserts.push((figure.end, caption + "</figure>"));
            }
        }
        if inserts.is_empty() {
            return;
        }
        context.writer().edit(|text| {
            let extra = inserts.iter().map(|(_, markup)| markup.len()).sum::<usize>();
            let mut spliced = String::with_capacity(text.len() + extra);
            let mut last = 0;
            for (at, markup) in &inserts {
                debug_assert!(last <= *at, "figure inserts follow output order");
                spliced.push_str(&text[last..*at]);
                spliced.push_str(markup);
                last = *at;
            }
            spliced.push_str(&text[last..]);
            *text = spliced;
        });
    }

    fn rich(&mut self, context: &mut Context, nodes: &[Node], level: usize) {
        let mut after = None;
        let mut carry = 0;
        let mut previous = Previous::Block;
        if level == 1 {
            let placed_ids = references(nodes);
            let unplaced: Vec<usize> = (0..self.media.len().min(self.limit()))
                .filter(|&index| !placed_ids.contains_key(self.media[index].id.as_str()))
                .collect();
            for index in unplaced {
                self.single(context, index, None, level);
            }
        }
        for node in nodes {
            let ids = placed(node);
            if context.done() && ids.is_none() {
                continue;
            }
            let gap = carry.max(node.gap_before.unwrap_or(1));
            let indices = ids.map(|ids| self.resolve(context, node, &ids));
            if indices.as_ref().is_some_and(Vec::is_empty) {
                carry = gap;
                continue;
            }
            let gap = context.gap(after, node, gap);
            carry = 0;
            after = Some(node.range.end);
            if let Some(indices) = indices {
                if context.done() {
                    context.report_when(Feature::Media, Some(node.range), Some(When::Cut));
                }
                self.place(context, node, &indices, level);
                previous = Previous::Block;
            } else if let Some(next) = self.rich_block(context, node, level, previous.separator(gap)) {
                previous = next;
            }
        }
    }

    fn paragraph(&mut self, context: &mut Context, node: &Node, level: usize, separator: &str) -> bool {
        let heading = matches!(node.kind, Kind::Heading { .. });
        let children = match node.kind {
            Kind::Paragraph | Kind::Heading { .. } => &node.children[..],
            _ => std::slice::from_ref(node),
        };
        self.inline_depth = 0;
        let start = context.writer().mark();
        context.writer().raw(separator);
        let body = context.writer().mark();
        if heading {
            context.report(Feature::Heading, node.range);
            self.heading(context, node);
        } else {
            self.inline(context, children);
        }
        let form = context.target.form;
        let inner = context.writer().since(body);
        if form.visible_blank(inner, |part| part.chars().all(blank)) {
            context.writer().edit(|text| text.truncate(start));
            return false;
        }
        let trimmed = inner.trim_start_matches(BREAK).trim_end_matches(BREAK);
        let excess = trimmed.contains(EXCESS);
        let kept = (excess || trimmed.len() < inner.len()).then(|| collapse_breaks(trimmed, BREAK, EXCESS));
        self.count(context, node.range, level + self.inline_depth);
        if excess {
            context.report_when(Feature::Text, Some(node.range), Some(When::BlankLines));
        }
        if let Some(kept) = kept {
            context.writer().edit(|text| text.replace_range(body.., &kept));
        }
        true
    }

    fn rich_block(&mut self, context: &mut Context, node: &Node, level: usize, separator: &str) -> Option<Previous> {
        match &node.kind {
            Kind::ThematicBreak => {
                self.count(context, node.range, level);
                context.writer().raw("<hr/>");
            }
            Kind::Blockquote => {
                self.count(context, node.range, level);
                context.writer().raw("<blockquote>");
                self.rich(context, &node.children, level + 1);
                context.writer().raw("</blockquote>");
            }
            Kind::Code { lang, meta, value } => {
                self.count(context, node.range, level);
                self.code_block(context, node, lang.as_deref(), meta.is_some(), value);
            }
            Kind::List { ordered, start, .. } => {
                self.count(context, node.range, level);
                let open = if *ordered { format!("<ol start=\"{}\">", start.unwrap_or(1)) } else { "<ul>".to_owned() };
                context.writer().raw(&open);
                for item in &node.children {
                    if context.done() {
                        break;
                    }
                    self.count(context, item.range, level + 1);
                    context.writer().raw("<li>");
                    match item.kind {
                        Kind::ListItem { checked: Some(true), .. } => {
                            context.writer().raw("<input type=\"checkbox\" checked>");
                        }
                        Kind::ListItem { checked: Some(false), .. } => {
                            context.writer().raw("<input type=\"checkbox\">");
                        }
                        _ => {}
                    }
                    self.rich(context, &item.children, level + 2);
                    context.writer().raw("</li>");
                }
                context.writer().raw(if *ordered { "</ol>" } else { "</ul>" });
                return Some(Previous::Flow);
            }
            Kind::Table { align } => {
                self.count(context, node.range, level);
                context.writer().raw("<table>");
                for (index, row) in node.children.iter().enumerate() {
                    if context.done() {
                        break;
                    }
                    let row_start = context.pending_changes().len();
                    self.inline_depth = 0;
                    let tag = if index == 0 { "th" } else { "td" };
                    context.writer().raw("<tr>");
                    for (column, cell) in row.children.iter().enumerate() {
                        let align = match align.get(column) {
                            Some(Align::Left) => " align=\"left\"",
                            Some(Align::Right) => " align=\"right\"",
                            Some(Align::Center) => " align=\"center\"",
                            _ => "",
                        };
                        context.writer().raw(&format!("<{tag}{align}>"));
                        if !context.done() {
                            self.inline(context, &cell.children);
                        }
                        context.writer().raw(&format!("</{tag}>"));
                    }
                    context.writer().raw("</tr>");
                    let cell_changes = context.pending_changes().len() - row_start;
                    self.count(context, row.range, level + 1 + self.inline_depth);
                    if let Some(limits) = self.form.structure
                        && row.children.len() > limits.columns
                        && !self.counted.columns_reported
                    {
                        self.counted.columns_reported = true;
                        context.report_when(Feature::Table, Some(node.range), Some(When::Columns));
                    }
                    context.pending_changes()[row_start..].rotate_left(cell_changes);
                }
                context.writer().raw("</table>");
            }
            _ => return self.paragraph(context, node, level, separator).then_some(Previous::Flow),
        }
        Some(Previous::Block)
    }
}

#[derive(Clone, Copy)]
enum Previous {
    Block,
    Flow,
}

impl Previous {
    fn separator(self, gap: u32) -> &'static str {
        match self {
            Previous::Block => "",
            Previous::Flow if gap > 1 => GAP,
            Previous::Flow => BREAK,
        }
    }
}

const BREAK: &str = "<br>";
const GAP: &str = "<br><br>";
const EXCESS: &str = "<br><br><br>";

fn collapse_breaks(text: &str, line_break: &str, excess: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(excess) {
        out.push_str(&rest[..at + 2 * line_break.len()]);
        rest = rest[at..].trim_start_matches(line_break);
    }
    out.push_str(rest);
    out
}
