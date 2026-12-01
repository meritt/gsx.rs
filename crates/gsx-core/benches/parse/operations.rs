use std::hint::black_box;
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use std::{env, fs};

use gsx_core::document::parse;
use gsx_core::measure::{self, Unit};
use gsx_core::project::{Facts, MediaFact, Overflow, Projection, project};
use gsx_core::serialize::{canonical, serialize};
use gsx_core::targets::{TARGETS, target};
use gsx_core::wire;
use serde_json::{Value, json};

use super::{REALLOC_OVERLAP, count_heap, cpu, parse_batch, run};
use crate::bench::{Bench, typical, units};

struct Schedule {
    warmup_ms: u64,
    series: usize,
    samples: usize,
}

const STANDARD: Schedule = Schedule { warmup_ms: 200, series: 4, samples: 128 };
const HEAVY: Schedule = Schedule { warmup_ms: 500, series: 1, samples: 50 };

fn selection() -> &'static Option<String> {
    static SELECTION: OnceLock<Option<String>> = OnceLock::new();
    SELECTION.get_or_init(|| env::var("GSX_PROFILE_ROWS").ok())
}

fn percentiles(samples: &[u64]) -> (u64, u64) {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let n = sorted.len();
    (u64::midpoint(sorted[(n - 1) / 2], sorted[n / 2]), sorted[(95 * n).div_ceil(100) - 1])
}

fn profile<T>(results: &mut Vec<Value>, workload: &str, operation: &str, call: impl Fn() -> T) {
    if selection()
        .as_ref()
        .is_some_and(|rows| !rows.split(',').any(|row| row.split_once(':') == Some((workload, operation))))
    {
        return;
    }
    let call = || drop(black_box(call()));
    let heavy = matches!(workload, "definition-references" | "reference-parentheses");
    let Schedule { warmup_ms, series, samples } = if heavy { HEAVY } else { STANDARD };
    let mut times = Vec::with_capacity(series * samples);
    let series: Vec<_> = (0..series)
        .map(|_| {
            let began = Instant::now();
            let mut warmup_calls = 0;
            while began.elapsed() < Duration::from_millis(warmup_ms) {
                call();
                warmup_calls += 1;
            }
            let warmup_ns = began.elapsed().as_nanos() as u64;
            let from = times.len();
            for _ in 0..samples {
                let start = Instant::now();
                call();
                times.push(start.elapsed().as_nanos() as u64);
            }
            let observations = &times[from..];
            let (median, p95) = percentiles(observations);
            json!({ "warmupCalls": warmup_calls, "warmupNs": warmup_ns,
                "medianNs": median, "p95Ns": p95, "samplesNs": observations })
        })
        .collect();
    let (median, p95) = percentiles(&times);
    let (peak, allocations, live_after) = count_heap(call);
    results.push(json!({
        "workload": workload,
        "operation": operation,
        "medianNs": median,
        "p95Ns": p95,
        "series": series,
        "peakLiveBytes": peak,
        "allocationCalls": allocations,
        "liveAfterBytes": live_after,
    }));
}

fn document_operations(results: &mut Vec<Value>, name: &str, markdown: &str) -> Value {
    let parsed = parse(markdown, &[]);
    let document = parsed.as_ref().expect("document workload parses");
    let text = serialize(document);
    let canonical_first_pass = canonical(document).is_some_and(|canonical| canonical == text);
    let wire_parse = wire::parse(markdown.as_bytes(), &[]);
    assert_eq!(wire_parse, wire::result(&parsed));

    profile(results, name, "parse", || parse(black_box(markdown), &[]));
    profile(results, name, "serialize", || serialize(black_box(document)));
    if !canonical_first_pass {
        profile(results, name, "canonical-first-attempt", || canonical(black_box(document)));
    }
    profile(results, name, "reparse-serialized", || parse(black_box(&text), &[]));
    profile(results, name, "wire-parse", || wire::parse(black_box(markdown.as_bytes()), &[]));
    profile(results, name, "wire-document-json", || wire::result(black_box(&parsed)));
    profile(results, name, "wire-serialize", || wire::serialize(black_box(markdown.as_bytes()), &[]));
    json!({
        "inputBytes": markdown.len(), "inputUtf16Units": units(markdown),
        "serializedBytes": text.len(), "canonicalFirstPass": canonical_first_pass,
        "wireParseBytes": wire_parse.len(), "wireSerializeBytes": wire::serialize(markdown.as_bytes(), &[]).len(),
        "topLevelNodes": document.children().len(), "diagnostics": document.diagnostics().len(),
    })
}

fn truncated(output: &Projection) -> usize {
    output.changes.iter().filter(|change| change.truncated.is_some()).count()
}

fn projection_shape(output: &Projection) -> Value {
    json!({ "parts": output.parts.len(), "truncations": truncated(output), "blocked": output.is_blocked() })
}

fn projection_operations(results: &mut Vec<Value>, post: &str, publication: &str) -> Value {
    let x = target("x-plain").unwrap();
    let typical = parse(post, &[]).unwrap();
    let document = parse(publication, &[]).unwrap();
    let empty = Facts::default();
    let facts = Facts { max_characters: Some(500), overflow: Overflow::Thread, ..Facts::default() };

    profile(results, "typical", "project-x", || project(black_box(&typical), x, &empty));
    profile(results, "typical", "wire-project-x", || wire::project(black_box(post.as_bytes()), &[], x, &empty));
    profile(results, "publication", "project-x", || project(black_box(&document), x, &facts));
    profile(results, "publication", "project-all", || {
        TARGETS.iter().map(|&target| project(black_box(&document), target, &facts)).collect::<Vec<_>>()
    });
    profile(results, "publication", "wire-project-x", || {
        wire::project(black_box(publication.as_bytes()), &[], x, &facts)
    });
    let targets: Vec<_> = TARGETS
        .iter()
        .map(
            |&target| json!({ "target": target.name, "output": projection_shape(&project(&document, target, &facts)) }),
        )
        .collect();
    json!({
        "inputBytes": publication.len(), "inputUtf16Units": units(publication),
        "facts": { "maxCharacters": 500, "overflow": "thread" }, "targets": targets,
        "wireProjectXBytes": wire::project(publication.as_bytes(), &[], x, &facts).len(),
        "typicalWireProjectXBytes": wire::project(post.as_bytes(), &[], x, &empty).len(),
    })
}

fn url_operations(results: &mut Vec<Value>) -> Vec<Value> {
    let x = target("x-plain").unwrap();
    let render = Facts { max_characters: Some(1000), ..Facts::default() };
    let fit = Facts { max_characters: Some(80), ..Facts::default() };
    [16, 4000]
        .map(|path| {
            let name = format!("url-{path}");
            let url = format!("https://example.com/{}", "a".repeat(path));
            let markdown = format!("{}<{url}> {}", "word ".repeat(8), "word ".repeat(128).trim_end());
            let document = parse(&markdown, &[]).unwrap();
            let uncut = project(&document, x, &render);
            let cut = project(&document, x, &fit);
            assert_eq!(truncated(&uncut), 0, "{name} should fit the larger cap");
            assert_eq!(truncated(&cut), 1, "{name} should be truncated under the smaller cap");
            let text = &uncut.fields[0].text;
            assert!(text.contains(&url) && cut.fields[0].text.contains(&url), "{name} should keep the complete URL");
            let span = 40..(40 + url.len());
            let marked = measure::Facts { urls: std::slice::from_ref(&span), ..measure::Facts::default() };
            assert_eq!(measure::measure(Unit::XWeighted, text, &marked) as usize, uncut.measurements[0].value);
            profile(results, &name, "measure-x-full", || measure::measure(Unit::XWeighted, black_box(text), &marked));
            profile(results, &name, "project-uncut", || project(black_box(&document), x, &render));
            profile(results, &name, "project-fit", || project(black_box(&document), x, &fit));
            if path == 4000 && selection().is_some() {
                profile(results, &name, "wire-project-fit", || {
                    wire::project(black_box(markdown.as_bytes()), &[], x, &fit)
                });
            }
            json!({
                "name": name, "inputBytes": markdown.len(), "inputUtf16Units": units(&markdown),
                "urlBytes": url.len(), "renderedBytes": text.len(), "fittedBytes": cut.fields[0].text.len(),
                "annotatedUrl": [span.start, span.end], "maxCharacters": [1000, 80],
                "uncut": projection_shape(&uncut), "fit": projection_shape(&cut),
            })
        })
        .into()
}

fn thread_operations(results: &mut Vec<Value>) -> Vec<Value> {
    let x = target("x-plain").unwrap();
    let mut workloads = Vec::new();
    for repeats in [80, 320] {
        let markdown = "word ".repeat(repeats).trim_end().to_owned();
        let document = parse(&markdown, &[]).unwrap();
        for max in [2000, 80, 20] {
            let name = format!("thread-{repeats}-{max}");
            let facts = Facts { max_characters: Some(max), overflow: Overflow::Thread, ..Facts::default() };
            let output = project(&document, x, &facts);
            let expected = if max == 2000 { 0 } else { repeats.div_ceil(max as usize / 5) };
            assert_eq!(output.parts.len(), expected, "{name}");
            assert!(!output.is_blocked());
            profile(results, &name, "project-x", || project(black_box(&document), x, &facts));
            if repeats == 320 && max == 20 {
                profile(results, &name, "wire-project-x", || {
                    wire::project(black_box(markdown.as_bytes()), &[], x, &facts)
                });
            }
            workloads.push(json!({
                "name": name, "inputBytes": markdown.len(), "inputUtf16Units": units(&markdown),
                "facts": { "maxCharacters": max, "overflow": "thread" }, "output": projection_shape(&output),
            }));
        }
    }
    workloads
}

#[cfg(target_os = "macos")]
fn resident_bytes() -> Option<u64> {
    #[repr(C)]
    #[derive(Default)]
    struct RusageInfoV0 {
        uuid: [u8; 16],
        user_time: u64,
        system_time: u64,
        pkg_idle_wakeups: u64,
        interrupt_wakeups: u64,
        pageins: u64,
        wired_size: u64,
        resident_size: u64,
        physical_footprint: u64,
        start_time: u64,
        exit_time: u64,
    }
    unsafe extern "C" {
        fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut std::ffi::c_void) -> i32;
    }
    const RUSAGE_INFO_V0: i32 = 0;
    let mut usage = RusageInfoV0::default();
    // SAFETY: the output buffer has the C layout and size for RUSAGE_INFO_V0, and the PID is this process.
    let status = unsafe { proc_pid_rusage(std::process::id() as i32, RUSAGE_INFO_V0, (&raw mut usage).cast()) };
    (status == 0).then_some(usage.resident_size)
}

#[cfg(target_os = "linux")]
fn resident_bytes() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let kib: u64 =
        status.lines().find_map(|line| line.strip_prefix("VmRSS:"))?.split_whitespace().next()?.parse().ok()?;
    Some(kib * 1024)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn resident_bytes() -> Option<u64> {
    None
}

pub(super) fn retention() -> Value {
    const SMALL: &str = "See https://example.com/a now.";
    const SMALL_CALLS: usize = 64;
    REALLOC_OVERLAP.store(false, Relaxed);
    let bench = Bench::load();
    let large = format!("{SMALL}\n\n{}", bench.markdown(bench.case("long-128k"), 1));
    let x = target("x-plain").unwrap();
    let facts = Facts::default();
    let call = |text: &str| {
        let result = black_box(wire::project(black_box(text.as_bytes()), &[], x, &facts));
        assert!(result.starts_with("{\"projection\":"));
        result.len()
    };
    let before_rss = resident_bytes();
    let mut large_output_bytes = 0;
    let (large_peak, large_allocations, after_large) = count_heap(|| large_output_bytes = call(&large));
    let after_large_rss = resident_bytes();
    let mut small_output_bytes = 0;
    let (small_peak, small_allocations, small_delta) = count_heap(|| {
        for _ in 0..SMALL_CALLS {
            small_output_bytes = call(SMALL);
        }
    });
    let after_small_rss = resident_bytes();
    json!({
        "target": x.name, "facts": "defaults", "largeCalls": 1, "smallCalls": SMALL_CALLS,
        "largeInputBytes": large.len(), "largeInputUtf16Units": units(&large), "largeOutputBytes": large_output_bytes,
        "smallInputBytes": SMALL.len(), "smallInputUtf16Units": units(SMALL), "smallOutputBytes": small_output_bytes,
        "before": { "requestedLiveDeltaBytes": 0, "rssBytes": before_rss },
        "large": { "peakLiveAboveStartBytes": large_peak, "allocationCalls": large_allocations },
        "afterLargeDrop": { "requestedLiveDeltaBytes": after_large, "rssBytes": after_large_rss },
        "small": { "peakLiveAboveStartBytes": small_peak, "allocationCalls": small_allocations },
        "afterSmallDrops": { "requestedLiveDeltaBytes": after_large + small_delta, "rssBytes": after_small_rss },
    })
}

pub(super) fn report(source: &str, path: &str) {
    assert!(source.len() == 40 && source.bytes().all(|byte| byte.is_ascii_hexdigit()), "use the full source commit");
    REALLOC_OVERLAP.store(false, Relaxed);
    let retention = if env::var("GSX_PROFILE_RETENTION").is_ok_and(|selection| selection == "0") {
        None
    } else {
        Some({
            let child = Command::new(env::current_exe().unwrap()).arg("--profile-retention").output().unwrap();
            assert!(child.status.success(), "retention process failed: {}", String::from_utf8_lossy(&child.stderr));
            serde_json::from_slice::<Value>(&child.stdout).unwrap()
        })
    };
    let bench = Bench::load();
    let posts = typical();
    let post = &posts[9];
    let batch: Vec<_> = posts.iter().map(String::as_str).collect();
    assert!(batch.iter().all(|text| parse(text, &[]).is_ok()));
    let references = bench.markdown(bench.case("definition-references"), 1);
    let control = references.replace("[c]", "(c)");
    let publication = bench.markdown(bench.case("long-4k"), 1);
    let mut results = Vec::new();

    profile(&mut results, "typical-batch", "parse", || parse_batch(&batch));
    let urls = url_operations(&mut results);
    let threads = thread_operations(&mut results);
    let mut typical = document_operations(&mut results, "typical", post);
    typical["markdown"] = json!(post);
    let reference = document_operations(&mut results, "definition-references", &references);
    profile(&mut results, "reference-parentheses", "parse", || parse(black_box(&control), &[]).unwrap());
    let publication = projection_operations(&mut results, post, &publication);
    if let Some(rows) = selection() {
        assert_eq!(results.len(), rows.split(',').count(), "unknown or duplicate operation in GSX_PROFILE_ROWS");
    }

    let report = json!({
        "sourceCommit": source,
        "environment": {
            "benchProfile": "bench", "rustc": run("rustc", &["-Vv"]), "cargo": run("cargo", &["-V"]),
            "platform": format!("{} {} {}", env::consts::OS, run("uname", &["-r"]), env::consts::ARCH),
            "osVersion": run("sw_vers", &["-productVersion"]), "cpu": cpu(),
            "date": run("date", &["-u", "+%Y-%m-%dT%H:%M:%SZ"]),
        },
        "method": {
            "version": 2, "heapCalls": 1,
            "standard": { "warmupMs": STANDARD.warmup_ms, "series": STANDARD.series, "callsPerSeries": STANDARD.samples },
            "heavy": { "warmupMs": HEAVY.warmup_ms, "series": HEAVY.series, "callsPerSeries": HEAVY.samples },
        },
        "coldRetention": retention,
        "mediaFactBytes": std::mem::size_of::<MediaFact<'_>>(),
        "workloads": {
            "typical": typical, "definition-references": reference,
            "typical-batch": { "documents": batch.len(), "inputBytes": batch.iter().map(|s| s.len()).sum::<usize>(),
                "inputUtf16Units": batch.iter().map(|s| units(s)).sum::<usize>() },
            "reference-parentheses": { "inputBytes": control.len(), "inputUtf16Units": units(&control) },
            "publication": publication, "urls": urls, "threads": threads,
        },
        "results": results,
    });
    fs::write(path, format!("{}\n", serde_json::to_string_pretty(&report).unwrap())).unwrap();
    eprintln!("operation profile: {path}");
}

pub(super) fn binding_cold() {
    let start = Instant::now();
    drop(black_box(wire::parse(b"**Hello**, [world](https://example.com)!", &[])));
    println!("{{\"firstParseNs\":{}}}", start.elapsed().as_nanos());
}
