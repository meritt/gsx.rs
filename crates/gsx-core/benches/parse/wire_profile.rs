use std::hint::black_box;
use std::time::{Duration, Instant};
use std::{env, fs};

use gsx_core::project::{Facts, Overflow};
use gsx_core::targets::target;
use gsx_core::wire;

fn run(operation: &str, bytes: &[u8], limit: &str, overflow: &str) -> String {
    match operation {
        "parse" => wire::parse(bytes, &[]),
        "serialize" => wire::serialize(bytes, &[]),
        "project" => {
            let facts = Facts {
                max_characters: limit.parse().ok(),
                overflow: if overflow == "thread" { Overflow::Thread } else { Overflow::Truncate },
                ..Facts::default()
            };
            wire::project(bytes, &[], target("x-plain").unwrap(), &facts)
        }
        _ => panic!("unknown wire operation"),
    }
}

fn main() {
    let arguments = env::args().skip(1).collect::<Vec<_>>();
    let [operation, input, limit, overflow, schedule, output] = arguments.as_slice() else {
        panic!("expected operation, input, limit, overflow, schedule and output");
    };
    let input = fs::read(input).unwrap();
    let call = || run(operation, black_box(&input), limit, overflow);
    fs::write(output, call()).unwrap();

    let (warmup_ms, samples) = if schedule == "heavy" { (500, 50) } else { (200, 128) };
    let start = Instant::now();
    let mut warmup_calls = 0;
    while start.elapsed() < Duration::from_millis(warmup_ms) {
        drop(black_box(call()));
        warmup_calls += 1;
    }
    let warmup_ns = start.elapsed().as_nanos();
    let samples_ns = (0..samples)
        .map(|_| {
            let start = Instant::now();
            drop(black_box(call()));
            start.elapsed().as_nanos()
        })
        .collect::<Vec<_>>();
    println!(r#"[{{"warmupCalls":{warmup_calls},"warmupNs":{warmup_ns},"samplesNs":{samples_ns:?}}}]"#);
}
