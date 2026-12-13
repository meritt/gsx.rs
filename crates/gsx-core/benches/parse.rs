#![allow(unsafe_code)]

#[allow(dead_code)]
#[path = "../tests/support/bench.rs"]
mod bench;

#[path = "../tests/support/heap.rs"]
mod heap;

use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};
use std::{env, fs};

use bench::{Bench, Case, typical, units};
use criterion::{Criterion, SamplingMode};
use gsx_core::document::{Document, parse};
use gsx_core::project::{Facts, MediaKind, Overflow, Target, project};
use gsx_core::serialize::serialize;
use gsx_core::targets::{TARGETS, target};
use serde_json::{Map, Value, json};

const GROUPS: [&str; 4] = ["long", "budget", "unbounded", "reject"];
const WARM_UP: Duration = Duration::from_secs(1);
const UNBOUNDED_WARM_UP: Duration = Duration::from_millis(100);
const PROJECT_WARM_UP: Duration = Duration::from_millis(200);
const MEASUREMENT: Duration = Duration::from_secs(3);

struct Projected {
    id: String,
    target: &'static Target,
    facts: Facts<'static>,
}

fn projected() -> Vec<Projected> {
    let mut all: Vec<Projected> = TARGETS
        .iter()
        .map(|&target| Projected { id: target.name.to_owned(), target, facts: Facts::default() })
        .collect();
    all.push(Projected {
        id: "tiktok-plain-photo".to_owned(),
        target: target("tiktok-plain").expect("tiktok-plain is a target"),
        facts: Facts { media: Some(MediaKind::Image), media_count: 1, ..Facts::default() },
    });
    all.extend(TARGETS.iter().filter(|target| target.threads()).map(|&target| Projected {
        id: format!("{}-thread", target.name),
        target,
        facts: Facts { overflow: Overflow::Thread, ..Facts::default() },
    }));
    all
}

fn projections(home: &Path, case: &Case, document: &Document, projected: &[Projected], quick: bool) -> Value {
    let group = format!("project-{}", case.id);
    let entries = projected.iter().map(|projected| {
        let mut stats = stats(home, &group, &projected.id, "projection", quick);
        let (projection, memory) = heap(|| project(document, projected.target, &projected.facts));
        stats["memory"] = memory;
        stats["fitted"] = projection.changes.iter().any(|change| change.truncated.is_some()).into();
        (projected.id.clone(), stats)
    });
    Value::Object(entries.collect::<Map<_, _>>())
}

#[global_allocator]
static ALLOCATOR: heap::Counting = heap::Counting;

fn outcome(markdown: &str) -> &'static str {
    match parse(markdown, &[]) {
        Ok(_) => "accepted",
        Err(error) => error.code.as_str(),
    }
}

fn heap<T>(operation: impl FnOnce() -> T) -> (T, Value) {
    let (result, peak, allocations) = heap::measure(operation);
    (result, json!({ "peakRequestedBytes": peak, "deltaKiB": round(peak as f64 / 1024.0), "allocations": allocations }))
}

fn parse_heap(markdowns: &[&str]) -> Value {
    heap(|| {
        for markdown in markdowns {
            drop(black_box(parse(black_box(markdown), &[])));
        }
    })
    .1
}

fn fastest(markdown: &str) -> f64 {
    let started = Instant::now();
    let mut best = f64::INFINITY;
    let mut runs = 0;
    while runs < 3 || (started.elapsed() < Duration::from_millis(300) && runs < 50) {
        let start = Instant::now();
        drop(black_box(parse(black_box(markdown), &[])));
        best = best.min(start.elapsed().as_secs_f64() * 1e3);
        runs += 1;
    }
    best
}

fn scaling(bench: &Bench, case: &Case, markdown: &str) -> Value {
    let half = bench.markdown(case, 2);
    if units(&half) == units(markdown) {
        return Value::Null;
    }
    let (full_ms, half_ms) = (fastest(markdown), fastest(&half));
    let exponent = (outcome(&half) == outcome(markdown))
        .then(|| (full_ms / half_ms).ln() / (units(markdown) as f64 / units(&half) as f64).ln());
    json!({
        "halfUnits": units(&half),
        "halfOutcome": outcome(&half),
        "fullMs": round(full_ms),
        "halfMs": round(half_ms),
        "exponent": exponent.map(|exponent| (exponent * 100.0).round() / 100.0),
    })
}

fn round(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

fn stats(home: &Path, group: &str, id: &str, operation: &str, quick: bool) -> Value {
    let path = home.join(group).join(id).join("new/sample.json");
    let sample: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let iters = sample["iters"].as_array().unwrap();
    let mut times: Vec<f64> = sample["times"]
        .as_array()
        .unwrap()
        .iter()
        .zip(iters)
        .map(|(time, iters)| time.as_f64().unwrap() / iters.as_f64().unwrap() / 1e6)
        .collect();
    if quick && iters.len() == 2 && iters.iter().all(|n| n.as_f64() == Some(1.0)) {
        times.truncate(1);
    }
    times.sort_by(f64::total_cmp);
    let samples = times.len();
    let last = samples - 1;
    let index = |quantile: f64| ((quantile * samples as f64) as usize).min(last);
    let p95 = index(0.95);
    json!({
        "unit": "ms",
        "observation": format!("Criterion batch mean per {operation}"),
        "samples": samples,
        "median": round(times[index(0.5)]),
        "p95": round(times[p95]),
        "p95Index": p95,
        "p95IsMax": times[p95].total_cmp(&times[last]).is_eq(),
        "min": round(times[0]),
    })
}

fn run(program: &str, args: &[&str]) -> String {
    Command::new(program)
        .args(args)
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map_or_default(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn cpu_model() -> String {
    if cfg!(target_os = "macos") {
        return run("sysctl", &["-n", "machdep.cpu.brand_string"]);
    }
    fs::read_to_string("/proc/cpuinfo")
        .unwrap_or_default()
        .lines()
        .find_map(|line| {
            line.strip_prefix("model name")
                .and_then(|rest| rest.split_once(':'))
                .map(|(_, name)| name.trim().to_owned())
        })
        .unwrap_or_default()
}

fn reference() -> Value {
    let mut reference: Value = env::var("GSX_BENCH_REFERENCE")
        .map_or_else(|_| json!({"commit": null, "dirty": null}), |data| serde_json::from_str(&data).unwrap());
    let executable = fs::File::open(env::current_exe().unwrap()).unwrap();
    let sum = Command::new("sha256sum").stdin(executable).output().unwrap();
    assert!(sum.status.success());
    let hash = std::str::from_utf8(&sum.stdout).unwrap().split_whitespace().next().unwrap();
    reference["implementation"] = "gsx-native".into();
    reference["artifactsSha256"] = json!({"parse": hash});
    reference
}

fn report(out: &str, reference: Value, bench: &Bench, typical: &[String], projected: &[Projected]) {
    let quick = env::args_os().skip(1).any(|arg| arg == "--quick");
    let home =
        PathBuf::from(env::var("CRITERION_HOME").expect("CRITERION_HOME must name the Criterion output directory"));
    let typical: Vec<&str> = typical.iter().map(String::as_str).collect();
    let mut results = vec![json!({
        "id": "typical",
        "group": "typical",
        "documents": typical.len(),
        "units": typical.iter().map(|markdown| units(markdown)).sum::<usize>(),
        "outcome": typical.iter().map(|markdown| outcome(markdown)).find(|outcome| *outcome != "accepted").unwrap_or("accepted"),
        "parse": stats(&home, "typical", "typical", "full pass over all documents", quick),
        "memory": parse_heap(&typical),
    })];
    for group in GROUPS {
        for case in bench.cases.iter().filter(|case| case.group == group) {
            eprintln!("report: {}", case.id);
            let markdown = bench.markdown(case, 1);
            let mut memory = parse_heap(&[&markdown]);
            memory["outcome"] = outcome(&markdown).into();
            let mut result = json!({
                "id": case.id,
                "group": case.group,
                "documents": 1,
                "units": units(&markdown),
                "outcome": outcome(&markdown),
                "parse": stats(&home, group, &case.id, "parse", quick),
                "memory": memory,
                "scaling": scaling(bench, case, &markdown),
            });
            if group == "long" {
                let document = parse(&markdown, &[]).expect("long cases are accepted");
                result["projections"] = projections(&home, case, &document, projected, quick);
                let (serialized, memory) = heap(|| serialize(&document));
                let mut serialize = stats(&home, "serialize", &case.id, "serialization", quick);
                serialize["memory"] = memory;
                serialize["bytes"] = serialized.len().into();
                result["serialize"] = serialize;
            }
            results.push(result);
        }
    }
    let cpu = cpu_model();
    let report = json!({
        "reference": reference,
        "environment": {
            "rustc": reference["rustc"],
            "platform": format!("{} {} {}", env::consts::OS, run("uname", &["-r"]), env::consts::ARCH),
            "cpu": if cpu.is_empty() { "unavailable" } else { &cpu },
            "availableParallelism": std::thread::available_parallelism().ok(),
            "date": run("date", &["-u", "+%Y-%m-%dT%H:%M:%SZ"]),
        },
        "criterion": {
            "quick": quick,
            "hasOverrides": env::args_os().skip(1).any(|arg| arg != "--bench"),
            "defaultWarmUpMs": (!quick).then(|| json!({
                "default": WARM_UP.as_millis(),
                "unbounded": UNBOUNDED_WARM_UP.as_millis(),
                "project": PROJECT_WARM_UP.as_millis(),
            })),
            "defaultMeasurementMs": MEASUREMENT.as_millis(),
        },
        "memory": "Peak live requested bytes above the start of each operation. Successful allocations and reallocations count as one call each. Reallocations change the live total by their size difference.",
        "targets": projected.iter().map(|projected| projected.id.as_str()).collect::<Vec<_>>(),
        "results": results,
    });
    fs::write(out, format!("{}\n", serde_json::to_string_pretty(&report).unwrap())).unwrap();
    eprintln!("report: {out}");
}

fn main() {
    let output = env::var("GSX_BENCH_REPORT").ok().map(|out| (out, reference()));
    let bench = Bench::load();
    let typical = typical();
    let mut criterion = Criterion::default().warm_up_time(WARM_UP).measurement_time(MEASUREMENT).configure_from_args();

    let mut group = criterion.benchmark_group("typical");
    group.bench_function("typical", |bencher| {
        bencher.iter(|| {
            for markdown in &typical {
                drop(black_box(parse(black_box(markdown), &[])));
            }
        });
    });
    group.finish();

    for name in GROUPS {
        let mut group = criterion.benchmark_group(name);
        if name == "unbounded" {
            group.sample_size(10).sampling_mode(SamplingMode::Flat).warm_up_time(UNBOUNDED_WARM_UP);
        }
        for case in bench.cases.iter().filter(|case| case.group == name) {
            let markdown = bench.markdown(case, 1);
            group.bench_function(case.id.as_str(), |bencher| bencher.iter(|| parse(black_box(&markdown), &[])));
        }
        group.finish();
    }

    let projected = projected();
    for case in bench.cases.iter().filter(|case| case.group == "long") {
        let document = parse(&bench.markdown(case, 1), &[]).expect("long cases are accepted");
        let mut group = criterion.benchmark_group(format!("project-{}", case.id));
        group.sample_size(20).warm_up_time(PROJECT_WARM_UP);
        for projected in &projected {
            group.bench_function(projected.id.as_str(), |bencher| {
                bencher.iter(|| project(black_box(&document), projected.target, &projected.facts));
            });
        }
        group.finish();
    }

    let mut group = criterion.benchmark_group("serialize");
    for case in bench.cases.iter().filter(|case| case.group == "long") {
        let document = parse(&bench.markdown(case, 1), &[]).expect("long cases are accepted");
        group.bench_function(case.id.as_str(), |bencher| bencher.iter(|| serialize(black_box(&document))));
    }
    group.finish();
    criterion.final_summary();

    if let Some((out, reference)) = output {
        report(&out, reference, &bench, &typical, &projected);
    }
}
