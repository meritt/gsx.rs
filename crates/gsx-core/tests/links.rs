mod support;

use gsx_core::project::links::bluesky::{self, Autolink};
use gsx_core::project::links::mastodon::{self, Mention};
use gsx_core::project::links::{twitter, x_urls};
use support::Json;

#[test]
fn twitter_urls_scan_long_runs_linearly() {
    let text = format!("{}.{}", "字".repeat(24_000), "字".repeat(24_000));
    let units: Vec<u16> = text.encode_utf16().collect();
    assert_eq!(twitter::urls(&units), vec![]);
    let text = format!("{} example.com", "字".repeat(48_000));
    let units: Vec<u16> = text.encode_utf16().collect();
    assert_eq!(twitter::urls(&units), vec![48_001..48_012]);
    let text = "a.".repeat(24_000);
    let units: Vec<u16> = text.encode_utf16().collect();
    assert_eq!(twitter::urls(&units), vec![]);
    let text = format!("{}xn--a.{}", "a_".repeat(12_000), "a.".repeat(12_000));
    let units: Vec<u16> = text.encode_utf16().collect();
    assert_eq!(twitter::urls(&units), vec![]);
}

#[test]
fn x_urls_skip_sentence_periods_and_recognize_domains() {
    let prose = "First sentence. Second sentence.\n\n".repeat(2048);
    for introduction in [
        "",
        "The shipment weighs 1.2 tonnes. ",
        "The clerk said, “We received it.” ",
        "Choose a .com address. ",
        "The depot received the .zip archive. ",
        "a.unregistered ",
    ] {
        let text = format!("{introduction}{prose}");
        assert_eq!(x_urls(&text, None), Some(vec![]));
        assert_eq!(x_urls(&text, Some(0)), Some(vec![]));
    }
    let urls = ["https://example.com", "example.xn--p1ai", "https://example.中国"];
    for url in urls {
        let text = format!("{prose}{url}. The end.");
        let found = x_urls(&text, None).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0], prose.len()..prose.len() + url.len());
    }
}

#[test]
fn x_urls_keep_ranges_across_separators() {
    let first = "https://example.org/abc";
    let second = "https://example.中国/x";
    for separator in
        [' ', '\t', '\r', '\n', '\x0b', '\x0c', '\u{85}', '\u{a0}', '\u{202f}', '\u{3000}', '\\', '<', '>', '{', '}']
    {
        let text = format!("前文{separator}{first}{separator}.com{separator}{second}{separator}suffix");
        let start = text.find(first).unwrap();
        let next = text.find(second).unwrap();
        let expected = vec![start..start + first.len(), next..next + second.len()];
        assert_eq!(x_urls(&text, None), Some(expected));
    }
}

#[test]
fn x_urls_keep_greedy_ranges_in_unbroken_text() {
    let surrounding = "案内".repeat(12_000);
    let first = "https://a.co/x";
    let second = "https://b.co/y";
    for (open, close) in [("", ""), ("（", "）"), ("「", "」"), ("🧪", "！")] {
        let text = format!("{surrounding}{open}{first}{close}{surrounding}");
        let start = surrounding.len() + open.len();
        let expected = std::iter::once(start..start + first.len()).collect();
        assert_eq!(x_urls(&text, None), Some(expected));
    }
    let text = format!("{surrounding}{first}、{second}{surrounding}");
    let start = surrounding.len();
    let next = start + first.len() + '、'.len_utf8();
    assert_eq!(x_urls(&text, None), Some(vec![start..start + first.len(), next..next + second.len()]));

    let punctuation = ":".repeat(5000);
    let text = format!("{first}{punctuation}z{second}");
    assert_eq!(x_urls(&text, None), Some(vec![]));
    let text = format!("{first}{punctuation}　{second}");
    let next = text.len() - second.len();
    assert_eq!(x_urls(&text, None), Some(vec![0..first.len(), next..text.len()]));

    let text = "https://a.co。b.co";
    assert_eq!(x_urls(text, None), Some(std::iter::once(0..text.len()).collect()));

    let port = format!("https://a.co:{}", "1".repeat(4075));
    assert_eq!(x_urls(&port, None), Some(std::iter::once(0..port.len()).collect()));
    assert_eq!(x_urls(&format!("{port}1"), None), Some(vec![]));
}

fn byte(text: &str, unit: usize) -> usize {
    let mut units = 0;
    for (at, char) in text.char_indices() {
        if units >= unit {
            return at;
        }
        units += char.len_utf16();
    }
    text.len()
}

#[test]
fn bluesky_tags_take_precedence_over_contained_mentions() {
    use Autolink::{Link, Mention, Tag};

    assert_eq!(bluesky::autolinks("#tag(@a.bc)"), [Tag { range: 0..10, tag: "tag(@a.bc".into() }]);
    assert_eq!(bluesky::autolinks("Я #тег(@a.bc)!"), [Tag { range: 3..16, tag: "тег(@a.bc".into() }]);
    assert_eq!(bluesky::autolinks("＃tag(@a.bc)."), [Tag { range: 0..12, tag: "tag(@a.bc".into() }]);
    assert_eq!(
        bluesky::autolinks("#tag(@a.bc)(@d.ef) @g.hi"),
        [Tag { range: 0..17, tag: "tag(@a.bc)(@d.ef".into() }, Mention { range: 19..24, handle: "g.hi".into() }]
    );
    assert_eq!(
        bluesky::autolinks(&format!("#{}(@a.bc)", "x".repeat(59))),
        [Mention { range: 61..66, handle: "a.bc".into() }]
    );
    assert_eq!(
        bluesky::autolinks("#tag(https://example.com/(@a.bc))"),
        [Link { range: 5..33, uri: "https://example.com/(@a.bc))".into() }]
    );
}

fn assert_bluesky_autolinks(line: &str) {
    let case = Json::parse(line);
    let input = case.get("text").str().unwrap();
    let expected: Vec<_> = case
        .get("found")
        .array()
        .iter()
        .filter_map(|item| {
            let [Json::Number(start), Json::Number(end), Json::String(kind), Json::String(value)] = item.array() else {
                panic!("{line}");
            };
            let range = byte(input, *start as usize)..byte(input, *end as usize);
            match kind.as_str() {
                "link" => {
                    let url = url::Url::parse(value).ok()?;
                    (url.username().is_empty() && url.password().is_none())
                        .then(|| Autolink::Link { range, uri: url.into() })
                }
                "tag" => Some(Autolink::Tag { range, tag: value.clone() }),
                "mention" => Some(Autolink::Mention { range, handle: value.clone() }),
                _ => panic!("unknown Bluesky facet {kind:?} in {line}"),
            }
        })
        .collect();
    assert_eq!(bluesky::autolinks(input), expected, "{input:?}");
}

#[test]
fn bluesky_autolinks_match_reference() {
    let path = format!("{}/tests/project/bluesky-autolinks.jsonl", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).unwrap();
    for line in text.lines().skip(1) {
        assert_bluesky_autolinks(line);
    }
}

#[test]
fn bluesky_distinguishes_tags_and_mentions() {
    assert_bluesky_autolinks(r#"{"text":"💬 #a.bc @a.bc","found":[[3,8,"tag","a.bc"],[9,14,"mention","a.bc"]]}"#);
}

#[test]
fn twitter_urls_match_reference() {
    let path = format!("{}/tests/project/twitter-urls.jsonl", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).unwrap();
    let mut failures = vec![];
    for line in text.lines().skip(1) {
        let case = Json::parse(line);
        let input = case.get("text").str().unwrap();
        let expected: Vec<(usize, usize)> = case
            .get("urls")
            .array()
            .iter()
            .map(|pair| match pair.array() {
                [Json::Number(start), Json::Number(end)] => (*start as usize, *end as usize),
                _ => panic!("{line}"),
            })
            .collect();
        let units: Vec<u16> = input.encode_utf16().collect();
        let actual: Vec<(usize, usize)> =
            twitter::urls(&units).into_iter().map(|range| (range.start, range.end)).collect();
        if actual != expected {
            failures.push(format!("{input:?}: expected {expected:?}, got {actual:?}"));
        }
        let projected: Vec<_> = x_urls(input, None)
            .unwrap()
            .into_iter()
            .map(|range| (input[..range.start].encode_utf16().count(), input[..range.end].encode_utf16().count()))
            .collect();
        if projected != expected {
            failures.push(format!("{input:?}: expected {expected:?}, got {projected:?} through projection"));
        }
    }
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures[..failures.len().min(30)].join("\n"));
}

fn index(item: &Json) -> usize {
    match item {
        Json::Number(value) => *value as usize,
        _ => panic!("{item:?}"),
    }
}

#[test]
fn mastodon_entities_match_reference() {
    let path = format!("{}/tests/project/mastodon-entities.jsonl", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(path).unwrap();
    let mut failures = vec![];
    for line in text.lines().skip(1) {
        let case = Json::parse(line);
        let input = case.get("text").str().unwrap();
        let units: Vec<u16> = input.encode_utf16().collect();
        let urls: Vec<_> =
            case.get("urls").array().iter().map(|pair| index(&pair.array()[0])..index(&pair.array()[1])).collect();
        let mentions: Vec<_> = case
            .get("mentions")
            .array()
            .iter()
            .map(|item| {
                let start = index(&item.array()[0]);
                Mention { range: start..index(&item.array()[1]), local: start + index(&item.array()[2]) }
            })
            .collect();
        let (found, mentioned) = (mastodon::urls(&units), mastodon::mentions(&units));
        if found != urls || mentioned != mentions {
            failures.push(format!("{input:?}: expected {urls:?} {mentions:?}, got {found:?} {mentioned:?}"));
        }
    }
    assert!(failures.is_empty(), "{} failures:\n{}", failures.len(), failures[..failures.len().min(30)].join("\n"));
}
