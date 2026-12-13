use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Write as _};
use std::ops::Range;
use std::path::{Path, PathBuf};

use gsx_core::document::{
    Code, MEDIA_GROUP_MAX, MEDIA_GROUP_MIN, MEDIA_ID_MAX_BYTES, MEDIA_ID_PATTERN, Media, is_media_id,
};
use gsx_core::project::{
    FACT_MAX_ITEMS, FACT_MAX_UNITS, Facts, Format, MediaFact, MediaKind, Overflow, Placement, Target,
};
use gsx_core::source::Limit;
use gsx_core::targets::{TARGETS, target};
use gsx_core::wire;
use serde_json::value::RawValue;

use crate::{Result, at};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Operation {
    Parse,
    Serialize,
    Project,
    Media,
    Targets,
}

#[derive(Debug)]
struct Case {
    target: Option<&'static str>,
    expected: String,
    well_formed: bool,
    operation: Operation,
}

impl Case {
    fn write(&self, writer: &mut BufWriter<File>) -> io::Result<()> {
        serde_json::to_writer(&mut *writer, &(self.target, self.operation as usize, self.well_formed))?;
        writeln!(writer, "\t{}", self.expected)
    }
}

pub fn expectations(files: &[impl AsRef<Path>], out: &Path) -> Result {
    let mut writer = BufWriter::new(File::create(out).map_err(at(out.display()))?);
    for file in files {
        let file = file.as_ref();
        let (header, rows) = corpus_rows(file)?;
        let declared = parse_record(&header, &format!("{}:1", file.display()))?.get("cases").number();
        let mut count = 0;
        for row in rows {
            let (number, line) = row?;
            count += 1;
            let location = format!("{}:{number}", file.display());
            let value = parse_input(&line, &location)?;
            if let Some(case) = media_case(&value) {
                case.write(&mut writer).map_err(at(out.display()))?;
                continue;
            }
            let target = match value.get("target").string() {
                Some(name) => Some(target(&name).ok_or_else(|| format!("{location}: unknown target"))?),
                None => None,
            };
            let operations: &[Operation] = match target {
                Some(_) => &[Operation::Project],
                None => &[Operation::Parse, Operation::Serialize],
            };
            let well_formed = value.get("markdown").units().is_some_and(|units| String::from_utf16(units).is_ok());
            for &operation in operations {
                let expected = outcome(&value, value.get("facts"), target, operation, &location)?;
                Case { target: target.map(|t| t.name), expected, well_formed, operation }
                    .write(&mut writer)
                    .map_err(at(out.display()))?;
            }
        }
        check_count(file, declared, count)?;
    }
    writer.flush().map_err(at(out.display()))
}

fn media_case(value: &Json) -> Option<Case> {
    if let Json::Bool(true) = value.get("targets") {
        return Some(Case {
            target: None,
            expected: wire::targets(),
            well_formed: true,
            operation: Operation::Targets,
        });
    }
    let expected = match (value.get("mediaRule"), value.get("mediaId").string()) {
        (Json::Bool(true), _) => format!(
            "{{\"mediaIdMaxBytes\":{MEDIA_ID_MAX_BYTES},\"mediaGroupMin\":{MEDIA_GROUP_MIN},\
             \"mediaGroupMax\":{MEDIA_GROUP_MAX},\"mediaIdPattern\":{}}}",
            json_text(MEDIA_ID_PATTERN)
        ),
        (_, Some(id)) => is_media_id(&id).to_string(),
        _ => return None,
    };
    Some(Case { target: None, expected, well_formed: true, operation: Operation::Media })
}

pub fn media(out: &Path) -> Result {
    let longest = "a".repeat(MEDIA_ID_MAX_BYTES);
    let samples = [
        "",
        "p",
        &longest,
        &format!("{longest}a"),
        ".a",
        "a.b",
        "_a",
        "a_b",
        ":a",
        "a:b",
        "-a",
        "a-b",
        "A",
        "z",
        "0",
        "AZaz09",
        "a b",
        "a\"b",
        "a,b",
        "a/b",
        "é",
        "aé",
        "a😀",
        "a\n",
        "a\0b",
    ];
    generated_rows(out, "gsx-media", samples.len() + 2, |rows| {
        writeln!(rows, "{{\"id\":\"media-rule\",\"mediaRule\":true}}")?;
        writeln!(rows, "{{\"id\":\"targets\",\"targets\":true}}")?;
        for (index, id) in samples.iter().enumerate() {
            writeln!(rows, "{{\"id\":\"media-id-{index}\",\"mediaId\":{}}}", json_text(id))?;
        }
        Ok(())
    })
}

pub fn sizes(out: &Path) -> Result {
    let units = Limit::DocumentUnits.maximum() as usize;
    let a = |count| "a".repeat(count).encode_utf16().collect::<Vec<_>>();
    let with = |count, tail: &[u16]| [a(count), tail.to_vec()].concat();
    let samples = [
        ("at-limit", a(units)),
        ("at-limit-pair", with(units - 2, &[0xd83d, 0xde00])),
        ("at-limit-three-bytes", "€".repeat(units).encode_utf16().collect()),
        ("over-limit", a(units + 1)),
        ("over-limit-pair-across", with(units - 1, &[0xd83d, 0xde00])),
        ("over-limit-pair-before", with(units - 2, &[0xd83d, 0xde00, 0x61])),
        ("over-limit-lone-surrogate", with(units - 1, &[0xd800, 0x61])),
        ("over-limit-lone-surrogate-after", with(units + 1, &[0xdc00])),
        ("lone-surrogate", with(1, &[0xd800, 0x61])),
    ];
    generated_rows(out, "gsx-sizes", samples.len() * 3, |rows| {
        for (id, markdown) in &samples {
            let markdown = json(markdown);
            writeln!(rows, "{{\"id\":\"size-{id}\",\"markdown\":{markdown},\"media\":[]}}")?;
            writeln!(
                rows,
                "{{\"id\":\"size-{id}-project\",\"markdown\":{markdown},\"media\":[],\"target\":\"x-plain\",\"facts\":{{}}}}"
            )?;
            writeln!(
                rows,
                "{{\"id\":\"size-{id}-refused\",\"markdown\":{markdown},\"media\":[],\"target\":\"x-plain\",\
                 \"facts\":{{\"items\":[{{\"id\":\"not an id\",\"format\":\"image\",\"spoiler\":false,\"inline\":true}}]}}}}"
            )?;
        }
        Ok(())
    })
}

pub fn ceilings(out: &Path) -> Result {
    const MARKDOWN: &str = "Before the photo.\n\n::media{id=\"a\"}\n\nAfter the photo.";
    let units = FACT_MAX_UNITS;
    let string = |count: usize| json(&[vec![0x61; count - 2], vec![0xd83d, 0xde00]].concat());
    let url = |count: usize| json_text(&format!("https://example.com/{}", "a".repeat(count - 20)));
    let item = |id: &str, alt: Option<&str>| match alt {
        Some(alt) => {
            format!("{{\"id\":\"{id}\",\"format\":\"image\",\"alt\":{alt},\"spoiler\":false,\"inline\":true}}")
        }
        None => format!("{{\"id\":\"{id}\",\"format\":\"image\",\"spoiler\":false,\"inline\":true}}"),
    };
    let many = |count: usize| {
        let items: Vec<String> = (0..count).map(|index| item(&format!("i{index}"), None)).collect();
        format!("[{},{}]", item("a", None), items[1..].join(","))
    };
    let mut samples = vec![];
    for (name, size) in [("at", units), ("over", units + 1)] {
        samples.push((format!("title-{name}"), format!("\"title\":{}", string(size))));
        samples.push((format!("target-url-{name}"), format!("\"targetUrl\":{}", url(size))));
        samples.push((format!("spoiler-text-{name}"), format!("\"spoilerText\":{}", string(size))));
        let alt = string(size);
        samples.push((format!("alt-{name}"), format!("\"items\":[{},{}]", item("a", None), item("b", Some(&alt)))));
    }
    samples.push(("items-at".to_owned(), format!("\"items\":{}", many(FACT_MAX_ITEMS))));
    samples.push(("items-over".to_owned(), format!("\"items\":{}", many(FACT_MAX_ITEMS + 1))));
    let over = string(units + 1);
    samples.push((
        "order".to_owned(),
        format!("\"title\":{over},\"items\":[{},{}]", item("a", Some(&over)), item("-b", None)),
    ));
    let markdown = json_text(MARKDOWN);
    generated_rows(out, "gsx-ceilings", TARGETS.len() * samples.len(), |rows| {
        for target in TARGETS {
            for (name, facts) in &samples {
                writeln!(
                    rows,
                    "{{\"id\":\"ceiling-{name}\",\"markdown\":{markdown},\"media\":[{{\"id\":\"a\"}}],\
                     \"target\":\"{}\",\"facts\":{{\"media\":\"image\",\"mediaCount\":1,{facts}}}}}",
                    target.name
                )?;
            }
        }
        Ok(())
    })
}

pub fn limits(out: &Path) -> Result {
    const MARKDOWN: &str = "# Heading\n\n\
        Read https://example.com/a and [docs](https://example.org/b \"t\") #one #two #three #four #five #six \
        @alice @bob.\n\n\
        ::media{id=\"a\"}\n\n\
        > Quote with `code`, **strong** and ||spoiler||\n\n\
        1. First\n2. Second ::time[today]{unix=\"1785423600\"}";
    const ITEMS: &str = r#"[{"id":"a","format":"image","alt":"An alt text","spoiler":false,"inline":true}]"#;
    const KEYS: [&str; 5] =
        ["maxCharacters", "charactersReservedPerUrl", "captionLimit", "descriptionLimit", "hashtagLimit"];
    const VARIANTS: [(&str, &str); 3] = [("truncate", "post"), ("thread", "post"), ("truncate", "story")];
    let markdown = json_text(MARKDOWN);
    generated_rows(out, "gsx-limits", TARGETS.len() * (KEYS.len() + 1) * 3 * VARIANTS.len(), |rows| {
        for target in TARGETS {
            let sets = KEYS.iter().map(|key| (*key, vec![*key])).chain([("all", KEYS.to_vec())]);
            for (name, keys) in sets {
                for value in [0, 1, u32::MAX] {
                    for (overflow, placement) in VARIANTS {
                        let limits = keys.iter().map(|key| format!("\"{key}\":{value}")).collect::<Vec<_>>().join(",");
                        writeln!(
                            rows,
                            "{{\"id\":\"limit-{name}-{value}-{overflow}-{placement}\",\"markdown\":{markdown},\
                             \"media\":[{{\"id\":\"a\"}}],\"target\":\"{}\",\"facts\":{{{limits},\"media\":\"image\",\
                             \"mediaCount\":1,\"placement\":\"{placement}\",\"title\":\"Title\",\
                             \"targetUrl\":\"https://example.com/t\",\"spoilerText\":\"CW\",\"overflow\":\"{overflow}\",\
                             \"entitiesAllowed\":true,\"items\":{ITEMS}}}}}",
                            target.name
                        )?;
                    }
                }
            }
        }
        Ok(())
    })
}

pub fn regenerate(dir: &Path) -> Result {
    let mut inputs = HashMap::new();
    for name in ["document.jsonl", "diagnostics.jsonl"] {
        let file = dir.join(name);
        let (header, rows) = corpus_rows(&file)?;
        let mut lines = vec![header];
        for row in rows {
            let (number, line) = row?;
            let place = format!("{}:{number}", file.display());
            let (value, previous) = case_input(&line, &place)?;
            let expected = outcome(&value, &NULL, None, Operation::Parse, &place)?;
            lines.push(with_expected(line, previous, &expected));
            inputs.insert(value.get("id").string().unwrap_or_default(), value);
        }
        write_lines(&file, lines)?;
    }
    for file in target_files(&dir.join("targets"))? {
        let (first, rows) = corpus_rows(&file)?;
        let header = parse_record(&first, &format!("{}:1", file.display()))?;
        let name = header.get("target").string().unwrap_or_default();
        let target = target(&name).ok_or_else(|| format!("{}:1: unknown target", file.display()))?;
        let mut lines = vec![first];
        for row in rows {
            let (number, line) = row?;
            let place = format!("{}:{number}", file.display());
            let (record, previous) = case_input(&line, &place)?;
            let input = target_input(&inputs, &record, &place)?;
            let facts = effective_facts(&header, &record);
            let expected = outcome(input, facts, Some(target), Operation::Project, &place)?;
            lines.push(with_expected(line, previous, &expected));
        }
        write_lines(&file, lines)?;
    }
    Ok(())
}

fn with_expected(mut line: String, previous: Option<Range<usize>>, expected: &str) -> String {
    if let Some(range) = previous {
        line.replace_range(range, expected);
    } else {
        let end = line.trim_end().len() - 1;
        let comma = if line[..end].trim_end().ends_with('{') { "" } else { "," };
        line.insert_str(end, &format!("{comma}\"expected\":{expected}"));
    }
    line
}

fn case_input(line: &str, place: &str) -> Result<(Json, Option<Range<usize>>)> {
    let mut parser = Parser::new(line);
    let input = parser.parse(place, true)?;
    Ok((input, parser.expected))
}

fn parse_input(line: &str, place: &str) -> Result<Json> {
    Ok(case_input(line, place)?.0)
}

fn parse_record(line: &str, place: &str) -> Result<Json> {
    Parser::new(line).parse(place, false)
}

fn corpus_rows(file: &Path) -> Result<(String, impl Iterator<Item = Result<(usize, String)>> + '_)> {
    let reader = BufReader::new(File::open(file).map_err(at(file.display()))?);
    let mut rows = reader.lines().enumerate().filter_map(move |(index, line)| match line {
        Ok(line) if line.is_empty() => None,
        Ok(line) => Some(Ok((index + 1, line))),
        Err(error) => Some(Err(format!("{}:{}: {error}", file.display(), index + 1))),
    });
    let (_, header) = rows.next().ok_or_else(|| format!("{}: no header", file.display()))??;
    Ok((header, rows))
}

fn check_count(file: &Path, declared: Option<u32>, count: usize) -> Result {
    if declared.map(|value| value as usize) != Some(count) {
        return Err(format!("{}: header cases {declared:?}, found {count} records", file.display()));
    }
    Ok(())
}

fn target_input<'a>(inputs: &'a HashMap<String, Json>, record: &'a Json, place: &str) -> Result<&'a Json> {
    if matches!(record.get("markdown"), Json::String(_)) {
        return Ok(record);
    }
    let id = record.get("id").string().unwrap_or_default();
    inputs.get(&id).ok_or_else(|| format!("{place}: unknown input id"))
}

fn effective_facts<'a>(header: &'a Json, record: &'a Json) -> &'a Json {
    match record.get("facts") {
        Json::Null => header.get("facts"),
        facts => facts,
    }
}

fn target_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = fs::read_dir(dir)
        .and_then(|entries| entries.map(|entry| entry.map(|entry| entry.path())).collect::<std::io::Result<Vec<_>>>())
        .map_err(at(dir.display()))?;
    files.sort();
    Ok(files)
}

fn outcome(
    input: &Json,
    facts: &Json,
    target: Option<&'static Target>,
    operation: Operation,
    place: &str,
) -> Result<String> {
    let units = input.get("markdown").units().ok_or_else(|| format!("{place}: no markdown"))?;
    let media: Vec<(String, Option<String>)> = input
        .get("media")
        .items()
        .iter()
        .map(|item| (item.get("id").string().unwrap_or_default(), item.get("cover").string()))
        .collect();
    let media: Vec<Media> = media.iter().map(|(id, cover)| Media { id, cover: cover.as_deref() }).collect();
    let described = facts
        .get("items")
        .items()
        .iter()
        .map(|item| {
            let format = match item.get("format").string().as_deref() {
                Some("image") => Format::Image,
                Some("gif") => Format::Gif,
                Some("video") => Format::Video,
                Some("audio") => Format::Audio,
                _ => return Err(format!("{place}: invalid media format")),
            };
            let flag = |key| matches!(item.get(key), Json::Bool(true));
            let id = item.get("id").string().unwrap_or_default();
            Ok((id, format, item.get("alt").string(), flag("spoiler"), flag("inline")))
        })
        .collect::<Result<Vec<_>>>()?;
    let items: Vec<MediaFact> = described
        .iter()
        .map(|(id, format, alt, spoiler, inline)| MediaFact {
            id,
            format: *format,
            alt: alt.as_deref(),
            spoiler: *spoiler,
            inline: *inline,
        })
        .collect();
    let title = facts.get("title").string();
    let target_url = facts.get("targetUrl").string();
    let spoiler_text = facts.get("spoilerText").string();
    let limit = |key| facts.get(key).number();
    let facts = Facts {
        media: match facts.get("media").string().as_deref() {
            None => None,
            Some("image") => Some(MediaKind::Image),
            Some("video") => Some(MediaKind::Video),
            Some("gif") => Some(MediaKind::Gif),
            Some("audio") => Some(MediaKind::Audio),
            Some(_) => return Err(format!("{place}: invalid media kind")),
        },
        media_count: limit("mediaCount").unwrap_or(0) as usize,
        placement: match facts.get("placement").string().as_deref() {
            None => None,
            Some("post") => Some(Placement::Post),
            Some("reel") => Some(Placement::Reel),
            Some("story") => Some(Placement::Story),
            Some(_) => return Err(format!("{place}: invalid placement")),
        },
        title: title.as_deref(),
        target_url: target_url.as_deref(),
        max_characters: limit("maxCharacters"),
        characters_reserved_per_url: limit("charactersReservedPerUrl"),
        caption_limit: limit("captionLimit"),
        description_limit: limit("descriptionLimit"),
        hashtag_limit: limit("hashtagLimit"),
        spoiler_text: spoiler_text.as_deref(),
        overflow: match facts.get("overflow").string().as_deref() {
            None | Some("truncate") => Overflow::Truncate,
            Some("thread") => Overflow::Thread,
            Some(_) => return Err(format!("{place}: invalid overflow")),
        },
        entities_allowed: matches!(facts.get("entitiesAllowed"), Json::Bool(true)),
        items: matches!(facts.get("items"), Json::Array(_)).then_some(&items[..]),
    };
    if let (Operation::Project, Some(refusal)) = (operation, wire::refused(&facts)) {
        return Ok(format!("{{\"refused\":{}}}", json_text(&refusal)));
    }
    Ok(match (String::from_utf16(units).ok(), operation, target) {
        (Some(text), Operation::Project, Some(target)) => wire::project(text.as_bytes(), &media, target, &facts),
        (Some(text), Operation::Serialize, _) => wire::serialize(text.as_bytes(), &media),
        (Some(text), _, _) => wire::parse(text.as_bytes(), &media),
        (None, _, _) => {
            let boundary = Limit::DocumentUnits.maximum() as usize - 1;
            let code_point = units.get(boundary..).and_then(|rest| char::decode_utf16(rest.iter().copied()).next());
            let code_point =
                code_point.map_or(0, |unit| unit.map_or_else(|lone| lone.unpaired_surrogate().into(), u32::from));
            wire::oversized(units.len() as u64, code_point).unwrap_or_else(|| {
                let at = first_lone_surrogate(units);
                wire::invalid_text(at, units.get(at as usize).copied().map(u32::from))
            })
        }
    })
}

const FACTS: [&str; 2] = [
    "{}",
    r#"{"media":"image","mediaCount":1,"title":"Title","targetUrl":"https://example.com/t","maxCharacters":500,"charactersReservedPerUrl":23,"captionLimit":1024,"descriptionLimit":4,"hashtagLimit":3,"spoilerText":"CW","overflow":"thread","entitiesAllowed":true}"#,
];
const PLACEMENTS: [&str; 3] = ["post", "reel", "story"];

pub fn documents(original: &Path, editor: &Path, prefixes: &[&str], out: &Path) -> Result {
    let (header, rows) = corpus_rows(original)?;
    let declared = parse_record(&header, &format!("{}:1", original.display()))?.get("cases").number();
    let mut lines = vec![header];
    for row in rows {
        lines.push(row?.1);
    }
    check_count(original, declared, lines.len() - 1)?;

    let mut remaining: HashSet<_> = prefixes.iter().copied().collect();
    for row in corpus_rows(editor)?.1 {
        let (number, line) = row?;
        let input = parse_input(&line, &format!("{}:{number}", editor.display()))?;
        if input.get("markdown").string().is_some_and(|text| remaining.remove(text.as_str())) {
            lines.push(line);
        }
    }
    if !remaining.is_empty() {
        return Err(format!("{}: missing {} editor prefixes", editor.display(), remaining.len()));
    }
    write_lines(out, lines)
}

pub fn projection(inputs: &[impl AsRef<Path>], selection: &Path, out: &Path) -> Result {
    let mut sources = HashMap::new();
    let mut with_media = Vec::new();
    for file in inputs.iter().map(AsRef::as_ref) {
        for row in corpus_rows(file)?.1 {
            let (number, line) = row?;
            let value = parse_input(&line, &format!("{}:{number}", file.display()))?;
            let id = value.get("id").string().unwrap_or_default();
            if !value.get("media").items().is_empty() {
                with_media.push(id.clone());
            }
            sources.insert(id, value);
        }
    }

    let mut inputs = HashMap::new();
    let mut index = |input: &Json| {
        let next = inputs.len();
        *inputs.entry(input_fields(input)).or_insert(next)
    };
    let mut selected = Vec::new();
    let mut selected_ids = HashSet::new();
    for row in corpus_rows(selection)?.1 {
        let (number, line) = row?;
        let place = format!("{}:{number}", selection.display());
        let record = parse_input(&line, &place)?;
        let id = record.get("id").string().ok_or_else(|| format!("{place}: a case without an id"))?;
        let input = target_input(&sources, &record, &place)?;
        selected_ids.insert(id.clone());
        selected.push((id, index(input), items(input)));
    }
    for id in with_media {
        if selected_ids.insert(id.clone()) {
            let input = &sources[&id];
            selected.push((id, index(input), items(input)));
        }
    }

    let mut matrix_calls = HashSet::new();
    let mut matrix = Vec::new();
    for base in FACTS {
        for (position, (id, source, items)) in selected.iter().enumerate() {
            let facts = if base == "{}" {
                base.to_owned()
            } else {
                let given = base.strip_suffix('}').expect("facts object");
                let placement = PLACEMENTS[position % PLACEMENTS.len()];
                format!("{given},\"placement\":\"{placement}\",\"items\":[{items}]}}")
            };
            let key = parse_record(&facts, &format!("projection facts at position {}", position + 1))?.encoded();
            if matrix_calls.insert((*source, key)) {
                matrix.push((json_text(id), *source, facts));
            }
        }
    }

    let mut additional = Vec::new();
    let targets = selection.parent().ok_or("the projection selection has no directory")?;
    for file in target_files(targets)? {
        let path = file.strip_prefix(crate::root()).unwrap_or(&file).display();
        let (first, rows) = corpus_rows(&file)?;
        let header = parse_record(&first, &format!("{path}:1"))?;
        let name = header.get("target").string().ok_or_else(|| format!("{path}: no target"))?;
        let target = target(&name).ok_or_else(|| format!("{path}:1: unknown target"))?;
        let mut calls = HashSet::new();
        for row in rows {
            let (number, line) = row?;
            let place = format!("{path}:{number}");
            let record = parse_input(&line, &place)?;
            let source = index(target_input(&sources, &record, &place)?);
            let call = (source, replay_facts(effective_facts(&header, &record)));
            if matrix_calls.contains(&call) || !calls.insert(call.clone()) {
                continue;
            }
            let id = record.get("id").string().ok_or_else(|| format!("{place}: a case without an id"))?;
            additional.push((json_text(&id), json_text(&place), target.name, call));
        }
    }
    let mut texts = vec![""; inputs.len()];
    for (input, &index) in &inputs {
        texts[index] = input;
    }
    let count = TARGETS.len() * matrix.len() + additional.len();
    generated_rows(out, "gsx-projection", count, |rows| {
        for target in TARGETS {
            for (id, source, facts) in &matrix {
                let input = texts[*source];
                writeln!(rows, "{{\"id\":{id},{input},\"target\":\"{}\",\"facts\":{facts}}}", target.name)?;
            }
        }
        for (id, place, name, (source, facts)) in additional {
            let input = texts[source];
            writeln!(rows, "{{\"id\":{id},\"source\":{place},{input},\"target\":\"{name}\",\"facts\":{facts}}}")?;
        }
        Ok(())
    })
}

fn generated_rows(
    out: &Path,
    corpus: &str,
    count: usize,
    write: impl FnOnce(&mut BufWriter<File>) -> io::Result<()>,
) -> Result {
    let mut writer = BufWriter::new(File::create(out).map_err(at(out.display()))?);
    writeln!(writer, "{{\"cases\":{count},\"corpus\":\"{corpus}\"}}")
        .and_then(|()| write(&mut writer))
        .and_then(|()| writer.flush())
        .map_err(at(out.display()))
}

fn input_fields(input: &Json) -> String {
    let markdown = json(input.get("markdown").units().unwrap_or_default());
    let media = match input.get("media") {
        media @ Json::Array(_) => media.encoded(),
        _ => "[]".to_owned(),
    };
    format!("\"markdown\":{markdown},\"media\":{media}")
}

fn replay_facts(facts: &Json) -> String {
    if matches!(facts, Json::Null) {
        return "{}".to_owned();
    }
    let mut facts = facts.clone();
    if let Some(Json::Array(items)) = facts.get_mut("items") {
        for item in items {
            if let Json::Object(entries) = item {
                for key in ["spoiler", "inline"] {
                    let key: Vec<_> = key.encode_utf16().collect();
                    if !entries.iter().any(|(name, _)| *name == key) {
                        entries.push((key, Json::Bool(false)));
                    }
                }
            }
        }
    }
    facts.encoded()
}

fn items(input: &Json) -> String {
    const FORMATS: [&str; 4] = ["image", "gif", "video", "audio"];
    let media = input.get("media").items();
    let items: Vec<String> = media
        .iter()
        .filter_map(|item| item.get("id").units())
        .enumerate()
        .map(|(index, id)| {
            let alt = if index % 2 == 0 { format!("\"Alt {index}\"") } else { "null".to_owned() };
            format!(
                "{{\"id\":{},\"format\":\"{}\",\"alt\":{alt},\"spoiler\":{},\"inline\":{}}}",
                json(id),
                FORMATS[index % 4],
                index % 3 == 1,
                index % 2 == 0
            )
        })
        .collect();
    items.join(",")
}

fn write_lines(out: &Path, mut lines: Vec<String>) -> Result {
    let (first, records) = lines.split_first_mut().ok_or_else(|| format!("{}: no header", out.display()))?;
    let mut header: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(first).map_err(|_| format!("{}:1: invalid header", out.display()))?;
    if let Some(declared) = header.get("cases").and_then(serde_json::Value::as_u64)
        && declared > records.len() as u64
    {
        return Err(format!("{}: header cases {declared}, found {} records", out.display(), records.len()));
    }
    header.insert("cases".to_owned(), records.len().into());
    *first = serde_json::to_string(&header).map_err(at(out.display()))?;
    fs::write(out, lines.join("\n") + "\n").map_err(at(out.display()))
}

fn json_text(text: &str) -> String {
    json(&text.encode_utf16().collect::<Vec<_>>())
}

fn json(units: &[u16]) -> String {
    let mut out = String::from("\"");
    for unit in char::decode_utf16(units.iter().copied()) {
        match unit {
            Ok('"') => out.push_str("\\\""),
            Ok('\\') => out.push_str("\\\\"),
            Ok(c) if c >= ' ' => out.push(c),
            Ok(c) => {
                let _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            Err(lone) => {
                let _ = write!(out, "\\u{:04x}", lone.unpaired_surrogate());
            }
        }
    }
    out.push('"');
    out
}

fn first_lone_surrogate(units: &[u16]) -> u32 {
    let mut at = 0;
    while at < units.len() {
        match units[at] {
            0xD800..=0xDBFF if units.get(at + 1).is_some_and(|low| (0xDC00..=0xDFFF).contains(low)) => at += 2,
            0xD800..=0xDFFF => return at as u32,
            _ => at += 1,
        }
    }
    units.len() as u32
}

fn category(row: &[u8]) -> &'static str {
    type Object<'a> = HashMap<String, &'a RawValue>;

    let Ok(text) = str::from_utf8(row) else {
        return "invalid UTF-8";
    };
    let text = text.trim_matches([' ', '\r', '\t', '\n']);
    match text {
        "-" => return "skip",
        "true" | "false" => return "predicate",
        _ => {}
    }
    let Ok(fields) = serde_json::from_str::<Object>(text) else {
        return if serde_json::from_str::<&RawValue>(text).is_ok() { "other" } else { "invalid JSON" };
    };
    if let Some(error) = fields.get("error") {
        let code = serde_json::from_str::<Object>(error.get())
            .ok()
            .and_then(|object| serde_json::from_str::<String>(object.get("code")?.get()).ok());
        return [Code::MarkdownTooComplex, Code::MarkdownInvalidText]
            .into_iter()
            .map(Code::as_str)
            .find(|&known| Some(known) == code.as_deref())
            .unwrap_or("error");
    }
    ["document", "serialized", "projection", "refused", "targets", "mediaIdMaxBytes"]
        .into_iter()
        .find(|key| fields.contains_key(*key))
        .unwrap_or("other")
}

const OPERATIONS: [Operation; 5] =
    [Operation::Parse, Operation::Serialize, Operation::Project, Operation::Media, Operation::Targets];

#[derive(Debug, Default)]
pub struct Comparison {
    counts: [usize; OPERATIONS.len()],
    skipped: usize,
    cases: usize,
    lines: usize,
    failures: usize,
}

impl Comparison {
    pub fn finish(&self, binding: &str) -> Result {
        let Self { counts, skipped, cases, lines, failures } = *self;
        if failures != 0 {
            return Err(format!("{binding}: {lines} lines for {cases} cases, mismatch count {failures}"));
        }
        println!(
            "{binding}: {} parse, {} serialize, {} projection, {} media rule and {} target listing cases byte-identical to \
             Rust{}",
            counts[Operation::Parse as usize],
            counts[Operation::Serialize as usize],
            counts[Operation::Project as usize],
            counts[Operation::Media as usize],
            counts[Operation::Targets as usize],
            if skipped > 0 { format!(", {skipped} ill-formed lines skipped") } else { String::new() }
        );
        Ok(())
    }
}

pub fn compare(
    binding: &str,
    expected: &Path,
    out: &Path,
    skips_ill_formed: bool,
    complete: bool,
) -> Result<Comparison> {
    let mut result = Comparison::default();
    compare_rows(binding, expected, out, skips_ill_formed, complete, &mut result)
        .map_err(|reason| format!("{} lines, mismatch count {}, {reason}", result.lines, result.failures))?;
    Ok(result)
}

fn compare_rows(
    binding: &str,
    expected: &Path,
    out: &Path,
    skips_ill_formed: bool,
    complete: bool,
    result: &mut Comparison,
) -> Result {
    let expected_rows = BufReader::new(File::open(expected).map_err(at("open expectations"))?).split(b'\n');
    let mut actual_rows = BufReader::new(File::open(out).map_err(at("open consumer output"))?).split(b'\n');
    for row in expected_rows {
        result.cases += 1;
        let case = result.cases;
        let row = row.map_err(|e| format!("case {case} reading expectations: {e}"))?;
        let invalid = || format!("case {case} invalid replay metadata");
        let mut fields = row.splitn(2, |&byte| byte == b'\t');
        let metadata = fields.next().ok_or_else(invalid)?;
        let wire = fields.next().ok_or_else(invalid)?;
        let (name, index, well_formed): (Option<&str>, usize, bool) =
            serde_json::from_slice(metadata).map_err(|_| invalid())?;
        let &operation = OPERATIONS.get(index).filter(|&&op| op as usize == index).ok_or_else(invalid)?;
        let target = match (operation, name) {
            (Operation::Project, Some(name)) => target(name).ok_or_else(invalid)?.name,
            (Operation::Project, None) | (_, Some(_)) => return Err(invalid()),
            (_, None) => "-",
        };
        let skip = skips_ill_formed && !well_formed;
        let want = if skip { b"-" } else { wire };
        let location = || format!("case {case} {operation:?} target {target}");
        let actual = actual_rows.next().transpose().map_err(|e| format!("{} reading output: {e}", location()))?;
        result.lines += usize::from(actual.is_some());
        if actual.as_deref() == Some(want) {
            if skip {
                result.skipped += 1;
            } else {
                result.counts[index] += 1;
            }
        } else {
            let label = location();
            if let Some(actual) = actual {
                let byte = want.iter().zip(&actual).take_while(|(a, b)| a == b).count();
                eprintln!("{binding} {label} byte {byte} expected {} got {}", category(want), category(&actual));
            } else if complete {
                eprintln!("{binding} {label} expected {} missing line", category(want));
            } else {
                return Err(format!("next {label}"));
            }
            result.failures += 1;
        }
    }
    for extra in actual_rows {
        let extra = extra.map_err(|e| format!("line {} reading output: {e}", result.lines + 1))?;
        result.lines += 1;
        result.failures += 1;
        eprintln!("{binding} line {} extra line, got {}", result.lines, category(&extra));
    }
    if !complete {
        return Err("end of consumer output".into());
    }
    Ok(())
}

#[derive(Clone)]
enum Json {
    Null,
    Bool(bool),
    Number(String),
    String(Vec<u16>),
    Array(Vec<Json>),
    Object(Vec<(Vec<u16>, Json)>),
}

const NULL: Json = Json::Null;

impl Json {
    fn get(&self, key: &str) -> &Json {
        let key: Vec<u16> = key.encode_utf16().collect();
        match self {
            Json::Object(entries) => entries.iter().find(|(k, _)| *k == key).map_or(&NULL, |(_, v)| v),
            _ => &NULL,
        }
    }

    fn get_mut(&mut self, key: &str) -> Option<&mut Json> {
        let key: Vec<u16> = key.encode_utf16().collect();
        match self {
            Json::Object(entries) => entries.iter_mut().find(|(name, _)| *name == key).map(|(_, value)| value),
            _ => None,
        }
    }

    fn units(&self) -> Option<&[u16]> {
        match self {
            Json::String(units) => Some(units),
            _ => None,
        }
    }

    fn number(&self) -> Option<u32> {
        match self {
            Json::Number(number) => number.parse().ok(),
            _ => None,
        }
    }

    fn string(&self) -> Option<String> {
        self.units().map(String::from_utf16_lossy)
    }

    fn items(&self) -> &[Json] {
        match self {
            Json::Array(items) => items,
            _ => &[],
        }
    }

    fn encoded(&self) -> String {
        let mut out = String::new();
        self.write_json(&mut out);
        out
    }

    fn write_json(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(value) => out.push_str(if *value { "true" } else { "false" }),
            Json::Number(number) => out.push_str(number),
            Json::String(units) => out.push_str(&json(units)),
            Json::Array(items) => {
                out.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index != 0 {
                        out.push(',');
                    }
                    item.write_json(out);
                }
                out.push(']');
            }
            Json::Object(entries) => {
                out.push('{');
                let mut sorted: Vec<_> = entries.iter().collect();
                sorted.sort_unstable_by_key(|(name, _)| name);
                for (index, (name, value)) in sorted.into_iter().enumerate() {
                    if index != 0 {
                        out.push(',');
                    }
                    out.push_str(&json(name));
                    out.push(':');
                    value.write_json(out);
                }
                out.push('}');
            }
        }
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    at: usize,
    expected: Option<Range<usize>>,
}

impl<'a> Parser<'a> {
    fn new(line: &'a str) -> Self {
        Self { bytes: line.as_bytes(), at: 0, expected: None }
    }

    fn parse(&mut self, place: &str, case: bool) -> Result<Json> {
        let value = self.value(case);
        self.space();
        value
            .filter(|v| self.at == self.bytes.len() && (!case || matches!(v, Json::Object(_))))
            .ok_or_else(|| format!("{place}: not JSON"))
    }

    fn space(&mut self) {
        while matches!(self.bytes.get(self.at), Some(b' ' | b'\t' | b'\r' | b'\n')) {
            self.at += 1;
        }
    }

    fn next(&mut self) -> Option<u8> {
        self.space();
        let byte = *self.bytes.get(self.at)?;
        self.at += 1;
        Some(byte)
    }

    fn value(&mut self, case: bool) -> Option<Json> {
        match self.next()? {
            b'{' => {
                let mut entries = Vec::new();
                self.space();
                if self.bytes.get(self.at) == Some(&b'}') {
                    self.at += 1;
                    return Some(Json::Object(entries));
                }
                loop {
                    let Json::String(key) = self.value(false)? else { return None };
                    (self.next()? == b':').then_some(())?;
                    if case && key.iter().copied().eq("expected".encode_utf16()) {
                        self.space();
                        let start = self.at;
                        self.value(false)?;
                        self.expected = Some(start..self.at);
                    } else {
                        entries.push((key, self.value(false)?));
                    }
                    match self.next()? {
                        b',' => {}
                        b'}' => return Some(Json::Object(entries)),
                        _ => return None,
                    }
                }
            }
            b'[' => {
                let mut items = Vec::new();
                self.space();
                if self.bytes.get(self.at) == Some(&b']') {
                    self.at += 1;
                    return Some(Json::Array(items));
                }
                loop {
                    items.push(self.value(false)?);
                    match self.next()? {
                        b',' => {}
                        b']' => return Some(Json::Array(items)),
                        _ => return None,
                    }
                }
            }
            b'"' => self.string().map(Json::String),
            b'n' => self.word("ull").map(|()| Json::Null),
            b't' => self.word("rue").map(|()| Json::Bool(true)),
            b'f' => self.word("alse").map(|()| Json::Bool(false)),
            b'-' | b'0'..=b'9' => {
                let start = self.at - 1;
                while self.bytes.get(self.at).is_some_and(|byte| b"+-.eE0123456789".contains(byte)) {
                    self.at += 1;
                }
                let number = std::str::from_utf8(&self.bytes[start..self.at]).ok()?;
                Some(Json::Number(number.to_owned()))
            }
            _ => None,
        }
    }

    fn word(&mut self, rest: &str) -> Option<()> {
        self.bytes[self.at..].starts_with(rest.as_bytes()).then(|| self.at += rest.len())
    }

    fn string(&mut self) -> Option<Vec<u16>> {
        let mut units = Vec::new();
        loop {
            let start = self.at;
            while !matches!(self.bytes.get(self.at)?, b'"' | b'\\') {
                self.at += 1;
            }
            units.extend(std::str::from_utf8(&self.bytes[start..self.at]).ok()?.encode_utf16());
            self.at += 1;
            if self.bytes[self.at - 1] == b'"' {
                return Some(units);
            }
            let escape = *self.bytes.get(self.at)?;
            self.at += 1;
            units.push(match escape {
                b'n' => 0x0a,
                b't' => 0x09,
                b'r' => 0x0d,
                b'b' => 0x08,
                b'f' => 0x0c,
                b'u' => {
                    let hex = std::str::from_utf8(self.bytes.get(self.at..self.at + 4)?).ok()?;
                    self.at += 4;
                    u16::from_str_radix(hex, 16).ok()?
                }
                other => u16::from(other),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TempDir;
    use serde_json::{Value, json};

    fn temp_dir() -> Result<TempDir> {
        TempDir::new(&std::env::temp_dir().join("gsx-corpus.XXXXXXXX"))
    }

    #[test]
    fn keeps_input_members_around_expected() -> Result {
        let place = "document.jsonl:2";
        let text = r#""id": "a", "markdown":"\uD800,}\"]""#;
        let facts = r#""facts": {"items":[],"expected":[1,{"expected":true}]}"#;
        let input = format!("{{{text},{facts}}}");
        let original = parse_record(&input, place)?;
        let old = r#"{"expected":"},\""}"#;
        for line in [
            format!(r#"{{{text},"expected":{old},{facts}}}"#),
            format!(r#"{{"expected":{old},{text},{facts}}}"#),
            format!(r#" {{ {text},{facts}, "exp\u0065cted" : {old} }} "#),
        ] {
            let (value, previous) = case_input(&line, place)?;
            assert_eq!(value.encoded(), original.encoded());
            assert_eq!(value.get("markdown").units().unwrap()[0], 0xd800);
            let replaced = line.replace(old, "null");
            let updated = with_expected(line, previous, "null");
            assert_eq!(updated, replaced);
            assert_eq!(parse_input(&updated, place)?.encoded(), original.encoded());
        }
        let invalid = r#"{"id":"a","expected":null} trailing"#;
        assert_eq!(parse_input(invalid, place).err(), Some(format!("{place}: not JSON")));
        Ok(())
    }

    #[test]
    fn regenerates_added_input_and_each_target_call_in_order() -> Result {
        let dir = temp_dir()?;
        let document = dir.0.join("document.jsonl");
        let selection = dir.0.join("targets/x-plain.jsonl");
        let mut added = json!({ "id": "new", "sources": ["scenario:new"], "markdown": "hello", "media": [] });
        crate::write(&document, &format!("{{\"cases\":0}}\n{added}\n"))?;
        crate::write(&dir.0.join("diagnostics.jsonl"), "{\"cases\":0}\n")?;
        let header = json!({ "cases": 2, "facts": { "maxCharacters": 3 }, "target": "x-plain" });
        let mut inherited = json!({ "id": "new", "facts": null, "sources": ["inherited"] });
        let mut explicit = json!({ "id": "new", "expected": null, "facts": {}, "sources": ["explicit"] });
        crate::write(&selection, &format!("{header}\n{inherited}\n{explicit}\n"))?;

        regenerate(&dir.0)?;

        let rows =
            |text: &str| text.lines().map(|line| serde_json::from_str::<Value>(line).unwrap()).collect::<Vec<_>>();
        added["expected"] = serde_json::from_str(&wire::parse(b"hello", &[])).unwrap();
        assert_eq!(rows(&crate::read(&document)?), [json!({ "cases": 1 }), added]);
        let target = target("x-plain").unwrap();
        let project = |facts| serde_json::from_str(&wire::project(b"hello", &[], target, &facts)).unwrap();
        inherited["expected"] = project(Facts { max_characters: Some(3), ..Facts::default() });
        explicit["expected"] = project(Facts::default());
        let generated = crate::read(&selection)?;
        assert_eq!(rows(&generated), [header, inherited, explicit]);

        let (truncated, _) = generated.trim_end().rsplit_once('\n').unwrap();
        crate::write(&selection, truncated)?;
        let error = regenerate(&dir.0).unwrap_err();
        assert!(error.contains(&selection.display().to_string()), "{error}");
        assert_eq!(crate::read(&selection)?, truncated);
        Ok(())
    }

    #[test]
    fn counts_every_difference_and_checks_swift_skips() -> Result {
        let dir = temp_dir()?;
        let expected = dir.0.join("expected.tsv");
        let actual = dir.0.join("actual.jsonl");
        let mut writer = BufWriter::new(File::create(&expected).map_err(at(expected.display()))?);
        for index in 1..=11 {
            Case { target: None, expected: "true".to_owned(), well_formed: index != 11, operation: Operation::Parse }
                .write(&mut writer)
                .map_err(at(expected.display()))?;
        }
        writer.flush().map_err(at(expected.display()))?;
        let check = |text: &str, skip| {
            crate::write(&actual, text)?;
            compare("test", &expected, &actual, skip, true)
        };
        let ten = "true\n".repeat(10);
        let matched = check(&format!("{ten}true\n"), false)?;
        assert_eq!((matched.counts[Operation::Parse as usize], matched.skipped, matched.failures), (11, 0, 0));
        matched.finish("test")?;
        let skipped = check(&format!("{ten}-\n"), true)?;
        assert_eq!((skipped.counts[Operation::Parse as usize], skipped.skipped, skipped.failures), (10, 1, 0));
        skipped.finish("test")?;
        let missing = check(&ten, false)?;
        assert_eq!((missing.lines, missing.cases, missing.failures), (10, 11, 1));
        let extra = check(&format!("{ten}true\nextra\n"), false)?;
        assert_eq!((extra.lines, extra.cases, extra.failures), (12, 11, 1));
        let unequal = check(&"false\n".repeat(11), false)?;
        assert_eq!(unequal.failures, 11);
        let misplaced = check(&format!("-\n{ten}"), true)?;
        assert_eq!(misplaced.failures, 2);
        for failed in [missing, extra, unequal, misplaced] {
            assert!(failed.finish("test").is_err());
        }
        Ok(())
    }

    #[test]
    fn inherited_items_get_defaults_and_preserve_order() -> Result {
        let header = parse_record(r#"{"facts":{"items":[{"id":"b","inline":true},{"id":"a"}]}}"#, "header")?;
        let facts = parse_record(r#"{"facts":null}"#, "row")?;
        let expected =
            r#"{"items":[{"id":"b","inline":true,"spoiler":false},{"id":"a","inline":false,"spoiler":false}]}"#;
        assert_eq!(replay_facts(effective_facts(&header, &facts)), expected);
        let explicit = parse_record(
            r#"{"facts":{"items":[{"spoiler":false,"inline":true,"id":"b"},{"inline":false,"id":"a"}]}}"#,
            "row",
        )?;
        assert_eq!(replay_facts(effective_facts(&header, &explicit)), expected);
        Ok(())
    }

    #[test]
    fn replays_distinct_effective_calls_in_target_order() -> Result {
        let dir = temp_dir()?;
        let targets = dir.0.join("targets");
        fs::create_dir(&targets).map_err(at(targets.display()))?;
        let input = dir.0.join("document.jsonl");
        let id = "5b86f9a386c1cf8b";
        let text = "    a\ta\n    ὐ\ta\n";
        crate::write(&input, &format!("{{}}\n{}\n", json!({ "id": id, "markdown": text })))?;
        let selection = targets.join("x-plain.jsonl");
        let selected = json!({ "id": id });
        let trailing = json!({ "id": "trailing", "markdown": "trailing" });
        crate::write(&selection, &format!("{{\"target\":\"x-plain\"}}\n{selected}\n{selected}\n{trailing}\n"))?;

        let mut expected = Vec::new();
        for name in ["instagram-plain", "telegram-entities", "tiktok-plain"] {
            let relative = format!("testdata/corpus/targets/{name}.jsonl");
            let path = crate::root().join(relative);
            let (header, rows) = corpus_rows(&path)?;
            let mut fixture = format!("{header}\n");
            for row in rows {
                let (_, line) = row?;
                let record = parse_input(&line, name)?;
                match (name, record.get("id").string().as_deref()) {
                    ("instagram-plain", Some(case @ ("markers-capped" | "markers-at-cap"))) => {
                        expected.push(json!([name, case, record.get("markdown").string(), [], {}]));
                    }
                    (_, Some(case)) if case == id => {}
                    _ => continue,
                }
                writeln!(fixture, "{line}").unwrap();
            }
            if name == "tiktok-plain" {
                fixture.push_str(
                    r#"{"id":"override","markdown":"other","facts":{}}
{"id":"override","markdown":"other","facts":null}
{"id":"override","markdown":"other","facts":{"items":[]}}"#,
                );
            }
            crate::write(&targets.join(format!("{name}.jsonl")), &fixture)?;
        }
        assert_eq!(expected.len(), 2);
        expected.extend([
            json!(["telegram-entities", id, text, [], { "captionLimit": 1024, "entitiesAllowed": true }]),
            json!(["tiktok-plain", id, text, [], { "media": "video" }]),
            json!(["tiktok-plain", "override", "other", [], {}]),
            json!(["tiktok-plain", "override", "other", [], { "media": "video" }]),
            json!(["tiktok-plain", "override", "other", [], { "items": [] }]),
        ]);
        let out = dir.0.join("projection.jsonl");
        projection(&[input], &selection, &out)?;
        let (header, rows) = corpus_rows(&out)?;
        let mut actual = Vec::new();
        let mut placements = Vec::new();
        let mut count = 0;
        for row in rows {
            let (_, line) = row?;
            let r: Value = serde_json::from_str(&line).map_err(at(out.display()))?;
            count += 1;
            if r.get("source").is_some() {
                actual.push(json!([r["target"], r["id"], r["markdown"], r["media"], r["facts"]]));
            } else if r["target"] == "x-plain" && !r["facts"]["placement"].is_null() {
                placements.push(json!([r["id"], r["facts"]["placement"]]));
            }
        }
        assert_eq!(parse_record(&header, "header")?.get("cases").number(), Some(count));
        assert_eq!(actual, expected);
        assert_eq!(placements, [json!([id, "post"]), json!([id, "reel"]), json!(["trailing", "story"])]);
        Ok(())
    }
}
