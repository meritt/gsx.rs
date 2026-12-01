use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{self, BufRead, BufReader, BufWriter, Write as _};
use std::path::{Path, PathBuf};

use gsx_core::document::{MEDIA_GROUP_MAX, MEDIA_GROUP_MIN, MEDIA_ID_MAX_BYTES, MEDIA_ID_PATTERN, Media, is_media_id};
use gsx_core::project::{
    FACT_MAX_ITEMS, FACT_MAX_UNITS, Facts, Format, MediaFact, MediaKind, Overflow, Placement, Target,
};
use gsx_core::source::Limit;
use gsx_core::targets::{TARGETS, target};
use gsx_core::wire;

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
    id: String,
    expected: String,
    well_formed: bool,
    operation: Operation,
}

impl Case {
    fn write(&self, writer: &mut BufWriter<File>) -> io::Result<()> {
        serde_json::to_writer(&mut *writer, &(&self.id, self.operation as usize, self.well_formed))?;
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
            let place = value.get("source").string().unwrap_or(location);
            let target = match value.get("target").string() {
                Some(name) => Some(target(&name).ok_or_else(|| format!("{place}: no target {name}"))?),
                None => None,
            };
            let operations: &[Operation] = match target {
                Some(_) => &[Operation::Project],
                None => &[Operation::Parse, Operation::Serialize],
            };
            let id = format!("{place} ({})", value.get("id").string().unwrap_or_default());
            let well_formed = value.get("markdown").units().is_some_and(|units| String::from_utf16(units).is_ok());
            for &operation in operations {
                let expected = outcome(&value, value.get("facts"), target, operation, &place)?;
                Case { id: id.clone(), expected, well_formed, operation }
                    .write(&mut writer)
                    .map_err(at(out.display()))?;
            }
        }
        if declared.map(|value| value as usize) != Some(count) {
            return Err(format!("{}: header cases {declared:?}, found {count} records", file.display()));
        }
    }
    writer.flush().map_err(at(out.display()))
}

fn media_case(value: &Json) -> Option<Case> {
    if let Json::Bool(true) = value.get("targets") {
        let id = value.get("id").string().unwrap_or_default();
        return Some(Case { id, expected: wire::targets(), well_formed: true, operation: Operation::Targets });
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
    let id = value.get("id").string().unwrap_or_default();
    Some(Case { id, expected, well_formed: true, operation: Operation::Media })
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
            let value = parse_input(&line, &place)?;
            lines.push(with_expected(&line, &outcome(&value, &NULL, None, Operation::Parse, &place)?));
            inputs.insert(value.get("id").string().unwrap_or_default(), value);
        }
        write_lines(&file, lines)?;
    }
    for file in target_files(&dir.join("targets"))? {
        let (first, rows) = corpus_rows(&file)?;
        let header = parse_record(&first, &format!("{}:1", file.display()))?;
        let name = header.get("target").string().unwrap_or_default();
        let target = target(&name).ok_or_else(|| format!("{}: no target {name}", file.display()))?;
        let mut lines = vec![first];
        for row in rows {
            let (number, line) = row?;
            let place = format!("{}:{number}", file.display());
            let record = parse_input(&line, &place)?;
            let input = target_input(&inputs, &record, &place)?;
            let facts = effective_facts(&header, &record);
            lines.push(with_expected(&line, &outcome(input, facts, Some(target), Operation::Project, &place)?));
        }
        write_lines(&file, lines)?;
    }
    Ok(())
}

fn with_expected(line: &str, expected: &str) -> String {
    let input = case_input(line);
    format!("{input},\"expected\":{expected}}}")
}

fn case_input(line: &str) -> &str {
    line.find(",\"expected\":").map_or_else(|| line.strip_suffix('}').unwrap_or(line), |end| &line[..end])
}

fn parse_input(line: &str, place: &str) -> Result<Json> {
    let input = format!("{}}}", case_input(line));
    parse_record(&input, place)
}

fn parse_record(line: &str, place: &str) -> Result<Json> {
    Parser { bytes: line.as_bytes(), at: 0 }.value().ok_or_else(|| format!("{place}: not JSON"))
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

fn target_input<'a>(inputs: &'a HashMap<String, Json>, record: &'a Json, place: &str) -> Result<&'a Json> {
    if matches!(record.get("markdown"), Json::String(_)) {
        return Ok(record);
    }
    let id = record.get("id").string().unwrap_or_default();
    inputs.get(&id).ok_or_else(|| format!("{place}: no input {id}"))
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
                other => return Err(format!("{place}: no media format {other:?}")),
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
            Some(other) => return Err(format!("{place}: no media kind {other}")),
        },
        media_count: limit("mediaCount").unwrap_or(0) as usize,
        placement: match facts.get("placement").string().as_deref() {
            None => None,
            Some("post") => Some(Placement::Post),
            Some("reel") => Some(Placement::Reel),
            Some("story") => Some(Placement::Story),
            Some(other) => return Err(format!("{place}: no placement {other}")),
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
            Some(other) => return Err(format!("{place}: no overflow {other}")),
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
            let key = parse_record(&facts, id)?.encoded();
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
        let target = target(&name).ok_or_else(|| format!("{path}: no target {name}"))?;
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
        serde_json::from_str(first).map_err(at(out.display()))?;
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

pub fn compare(binding: &str, expected: &Path, out: &Path, skips_ill_formed: bool) -> Result {
    let expected_rows = BufReader::new(File::open(expected).map_err(at(expected.display()))?).lines();
    let mut actual_rows = BufReader::new(File::open(out).map_err(at(out.display()))?).lines();
    let mut counts = [0; 5];
    let mut skipped = 0;
    let mut cases = 0;
    let mut lines = 0;
    let mut failures = 0;
    let mut shown = Vec::new();
    for row in expected_rows {
        cases += 1;
        let row = row.map_err(at(expected.display()))?;
        let (metadata, wire) =
            row.split_once('\t').ok_or_else(|| format!("{}:{cases}: missing wire output", expected.display()))?;
        let (id, operation, well_formed): (String, usize, bool) =
            serde_json::from_str(metadata).map_err(|error| format!("{}:{cases}: {error}", expected.display()))?;
        let count = counts
            .get_mut(operation)
            .ok_or_else(|| format!("{}:{cases}: unknown operation {operation}", expected.display()))?;
        let skip = skips_ill_formed && !well_formed;
        let want = if skip { "-" } else { wire };
        let actual = actual_rows.next().transpose().map_err(at(out.display()))?;
        lines += usize::from(actual.is_some());
        if actual.as_deref() == Some(want) {
            if skip {
                skipped += 1;
            } else {
                *count += 1;
            }
        } else {
            failures += 1;
            if shown.len() < 10 {
                let actual = actual.as_deref().unwrap_or("<missing line>");
                shown.push(format!("{id}:\n  rust   {want}\n  {binding:<6} {actual}"));
            }
        }
    }
    for extra in actual_rows {
        let extra = extra.map_err(at(out.display()))?;
        lines += 1;
        failures += 1;
        if shown.len() < 10 {
            shown.push(format!("{binding}:{lines}: extra line {extra}"));
        }
    }
    if failures != 0 {
        return Err(format!(
            "{binding}: {lines} lines for {cases} cases, mismatch count {failures}:\n{}",
            shown.join("\n")
        ));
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
}

impl Parser<'_> {
    fn space(&mut self) {
        while self.bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
            self.at += 1;
        }
    }

    fn next(&mut self) -> Option<u8> {
        self.space();
        let byte = *self.bytes.get(self.at)?;
        self.at += 1;
        Some(byte)
    }

    fn value(&mut self) -> Option<Json> {
        match self.next()? {
            b'{' => {
                let mut entries = Vec::new();
                self.space();
                if self.bytes.get(self.at) == Some(&b'}') {
                    self.at += 1;
                    return Some(Json::Object(entries));
                }
                loop {
                    let Json::String(key) = self.value()? else { return None };
                    (self.next()? == b':').then_some(())?;
                    entries.push((key, self.value()?));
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
                    items.push(self.value()?);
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
    use crate::{TempDir, capture};
    use serde_json::{Value, json};
    use std::process::Command;

    fn temp_dir() -> Result<TempDir> {
        let template = std::env::temp_dir().join("gsx-corpus.XXXXXXXX");
        Ok(TempDir(capture(Command::new("mktemp").arg("-d").arg(template))?.into()))
    }

    #[test]
    fn counts_every_difference_and_checks_swift_skips() -> Result {
        let dir = temp_dir()?;
        let expected = dir.0.join("expected.tsv");
        let actual = dir.0.join("actual.jsonl");
        let mut writer = BufWriter::new(File::create(&expected).map_err(at(expected.display()))?);
        for index in 1..=11 {
            Case {
                id: format!("case-{index}"),
                expected: "true".to_owned(),
                well_formed: index != 11,
                operation: Operation::Parse,
            }
            .write(&mut writer)
            .map_err(at(expected.display()))?;
        }
        writer.flush().map_err(at(expected.display()))?;
        let check = |text: &str, skip| {
            crate::write(&actual, text)?;
            compare("test", &expected, &actual, skip)
        };
        let ten = "true\n".repeat(10);
        check(&format!("{ten}true\n"), false)?;
        check(&format!("{ten}-\n"), true)?;
        let missing = check(&ten, false).unwrap_err();
        assert!(missing.contains("10 lines for 11 cases, mismatch count 1:") && missing.contains("case-11:"));
        let extra = check(&format!("{ten}true\nextra\n"), false).unwrap_err();
        assert!(extra.contains("12 lines for 11 cases, mismatch count 1:") && extra.contains("extra line extra"));
        let mismatched = check(&"false\n".repeat(11), false).unwrap_err();
        assert!(
            mismatched.contains("mismatch count 11:")
                && mismatched.contains("case-10:")
                && !mismatched.contains("case-11:")
        );
        let misplaced = check(&format!("-\n{ten}"), true).unwrap_err();
        assert!(
            misplaced.contains("mismatch count 2:") && misplaced.contains("case-1:") && misplaced.contains("case-11:")
        );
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
                writeln!(fixture, "{}}}", case_input(&line)).unwrap();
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
