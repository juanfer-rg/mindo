//! Prepares every image of a folder and reports time, CPU, memory and space.
//!
//! ```text
//! cargo run --release --example measure_cache -- FOLDER CACHE_DIR THREADS LIMIT_MIB TARGET...
//! ```
//!
//! A target is a monitor size, such as `1920x1080`, or a thumbnail, such as `t512`.

use std::{
    env, fs,
    path::Path,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use mindo_core::{
    Cache, Library, Target,
    cache::{Job, Worker},
};

fn main() {
    let args: Vec<_> = env::args().skip(1).collect();
    let [folder, dir, threads, limit, targets @ ..] = &args[..] else {
        panic!("usage: measure_cache FOLDER CACHE_DIR THREADS LIMIT_MIB TARGET...");
    };
    let targets: Vec<_> = targets.iter().map(|text| parse_target(text)).collect();

    let start = Instant::now();
    let library = Library::scan(&[folder.into()]);
    println!("scan: {} images in {:.1?}", library.images().len(), start.elapsed());

    let start = Instant::now();
    let cache = Arc::new(Cache::open(Path::new(dir), limit.parse::<u64>().unwrap() << 20).unwrap());
    println!("open: {:.1?}, {}", start.elapsed(), memory("VmRSS"));

    let failures = Arc::new(Mutex::new(Vec::new()));
    let worker = Worker::new(Arc::clone(&cache), threads.parse().unwrap(), {
        let failures = Arc::clone(&failures);
        move |report| {
            if let Err(error) = report.result {
                failures.lock().unwrap().push(error.to_string());
            }
        }
    })
    .unwrap();

    let start = Instant::now();
    worker.fill(
        library.images().iter().map(|image| Job { image: image.clone(), targets: targets.clone() }),
    );
    while worker.pending() > 0 {
        thread::sleep(Duration::from_millis(5));
    }
    let elapsed = start.elapsed();
    println!(
        "fill: {elapsed:.1?}, {:.1} ms per image, CPU {:.1} s, peak {}",
        elapsed.as_secs_f64() * 1000.0 / library.images().len() as f64,
        cpu_seconds(),
        memory("VmHWM")
    );
    thread::sleep(Duration::from_millis(200));
    println!("idle: {}", memory("VmRSS"));
    println!("{:?}", cache.stats());

    let start = Instant::now();
    let found = library
        .images()
        .iter()
        .filter(|image| targets.iter().all(|&t| matches!(cache.lookup(image, t), Ok(Some(_)))))
        .count();
    println!("lookup: {found} images complete in {:.1?}", start.elapsed());
    for failure in failures.lock().unwrap().iter() {
        println!("failed: {failure}");
    }
}

fn parse_target(text: &str) -> Target {
    if let Some(size) = text.strip_prefix('t') {
        return Target::Thumbnail { size: size.parse().unwrap() };
    }
    let (width, height) = text.split_once('x').expect("a size such as 1920x1080");
    Target::Wallpaper { width: width.parse().unwrap(), height: height.parse().unwrap() }
}

fn memory(field: &str) -> String {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|line| line.starts_with(field)).unwrap();
    let kib: f64 = line.split_whitespace().nth(1).unwrap().parse().unwrap();
    format!("{field} {:.1} MiB", kib / 1024.0)
}

/// User and system time of the whole process.
fn cpu_seconds() -> f64 {
    let stat = fs::read_to_string("/proc/self/stat").unwrap();
    let fields: Vec<_> = stat.rsplit(')').next().unwrap().split_whitespace().collect();
    let ticks = fields[11].parse::<f64>().unwrap() + fields[12].parse::<f64>().unwrap();
    ticks / 100.0
}
