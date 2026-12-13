mod support;
#[path = "support/schema.rs"]
mod validator;

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

use gsx_core::wire;
use serde_json::{Number, Value};
use support::{Json, corpus_lines};
use validator::{Schema, deep};

const CORPUS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../testdata/corpus");

fn value(json: &Json) -> Value {
    match json {
        Json::Null => Value::Null,
        Json::Bool(value) => Value::Bool(*value),
        Json::Number(value) if value.fract() == 0.0 && value.abs() < 2f64.powi(53) => Value::from(*value as i64),
        Json::Number(value) => Value::Number(Number::from_f64(*value).expect("JSON numbers are finite")),
        Json::String(value) => Value::String(value.clone()),
        Json::Array(items) => Value::Array(items.iter().map(value).collect()),
        Json::Object(map) => Value::Object(map.iter().map(|(key, item)| (key.clone(), value(item))).collect()),
    }
}

fn jsonl(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            jsonl(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "jsonl") {
            files.push(path);
        }
    }
}

fn expectations(schema: &Schema, file: &Path) -> (bool, Vec<String>) {
    let text = fs::read_to_string(file).unwrap();
    let (header, _) = corpus_lines(file, &text);
    let syntax = header.get("area").str() == Some("syntax");
    let mut failures = vec![];
    let mut checked = false;
    for (index, line) in text.lines().enumerate().skip(1).filter(|(_, line)| !line.is_empty()) {
        let Json::Object(case) = Json::parse(line) else {
            failures.push(format!("{}:{} expected a case object", file.display(), index + 1));
            continue;
        };
        let Some(id) = case.get("id").and_then(Json::str) else {
            failures.push(format!("{}:{} missing or invalid id", file.display(), index + 1));
            continue;
        };
        let Some(expected) = case.get("expected") else {
            if !syntax {
                failures.push(format!("{}:{} {id} missing expected", file.display(), index + 1));
            }
            continue;
        };
        checked = true;
        if let Err(error) = schema.check(&value(expected)) {
            failures.push(format!("{}:{} {id} expected: {error}", file.display(), index + 1));
        }
    }
    (checked, failures)
}

#[test]
fn corpus_expectations_match_the_schema() {
    let schema = Schema::load();
    let mut files = vec![];
    jsonl(Path::new(CORPUS), &mut files);
    files.sort();
    let results: Vec<_> = thread::scope(|scope| {
        let schema = &schema;
        let workers: Vec<_> =
            files.iter().map(|file| scope.spawn(move || deep(|| expectations(schema, file)))).collect();
        workers.into_iter().map(|worker| worker.join().unwrap()).collect()
    });
    let failures: Vec<_> = results.iter().flat_map(|(_, failures)| failures).take(20).map(String::as_str).collect();
    assert!(failures.is_empty(), "invalid corpus expectations:\n{}", failures.join("\n"));
    assert!(results.iter().any(|(checked, _)| *checked), "no corpus expectations under {CORPUS}");
}

#[test]
fn targets_match_the_schema() {
    Schema::load().check_wire(&wire::targets()).unwrap();
}
