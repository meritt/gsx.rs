use std::hint::black_box;
use std::time::Duration;

use cpu_time::ThreadTime;

const SAMPLES: usize = 5;
const SAMPLE_TIME: Duration = Duration::from_millis(if cfg!(windows) { 160 } else { 15 });
const POLL_INTERVAL: Duration = Duration::from_micros(500);

pub fn best<T>(mut run: impl FnMut() -> T) -> Duration {
    (0..SAMPLES)
        .map(|_| {
            let (elapsed, runs) = cpu_sample(&mut run);
            elapsed / runs
        })
        .min()
        .unwrap()
}

pub fn scales(short: Duration, long: Duration, factor: u32) -> bool {
    long < short.max(Duration::from_millis(2)) * factor
}

pub fn relative_cost<T>(units: [usize; 2], mut run: impl FnMut(usize) -> T) -> f64 {
    let mut ratios = [0.0; SAMPLES];
    for (sample, ratio) in ratios.iter_mut().enumerate() {
        let first = sample % 2;
        let mut costs = [0.0; 2];
        for side in [first, 1 - first] {
            let (elapsed, runs) = cpu_sample(|| run(side));
            costs[side] = elapsed.as_secs_f64() / f64::from(runs) / units[side] as f64;
        }
        *ratio = costs[1] / costs[0];
    }
    ratios.sort_by(f64::total_cmp);
    ratios[SAMPLES / 2]
}

fn cpu_sample<T>(mut run: impl FnMut() -> T) -> (Duration, u32) {
    let start = ThreadTime::now();
    let mut runs = 0;
    let mut batch = 1;
    let mut previous = Duration::ZERO;
    loop {
        for _ in 0..batch {
            black_box(run());
        }
        runs += batch;
        let elapsed = start.elapsed();
        if elapsed >= SAMPLE_TIME {
            return (elapsed, runs);
        }
        if elapsed.checked_sub(previous).expect("thread CPU clock moved backwards") < POLL_INTERVAL {
            batch *= 2;
        }
        previous = elapsed;
    }
}
