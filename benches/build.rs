//! How long `tucan source` (code generation) and `tucan build` (code
//! generation plus compiling with rustc) take, for sites of varying shape.
//!
//! These run the real `tucan` binary, so each measurement includes process
//! startup (see the `startup` benchmark for that baseline).

mod common;

use common::{generate_site, run_tucan};
use criterion::{BenchmarkId, Criterion, Throughput, criterion_group, criterion_main};
use std::time::Duration;
use tempfile::TempDir;

/// Many small files: (file count, file size).
const FILE_COUNTS: &[(usize, usize)] = &[(10, 1024), (100, 1024), (1_000, 1024), (10_000, 1024)];

/// One large file: (file count, file size).
const FILE_SIZES: &[(usize, usize)] = &[(1, 1 << 20), (1, 10 << 20), (1, 100 << 20)];

fn label(count: usize, size: usize) -> String {
    if size >= 1 << 20 {
        format!("{}x{}MB", count, size >> 20)
    } else {
        format!("{}x{}KB", count, size >> 10)
    }
}

/// Files per second for the `files` groups, bytes per second for `build/size`.
/// None for `codegen/size`: generated code only names each file's path, so
/// file size shouldn't matter (and these benchmarks check it doesn't).
fn throughput(group: &str, count: usize, size: usize) -> Option<Throughput> {
    match group {
        "codegen/size" => None,
        "build/size" => Some(Throughput::Bytes((count * size) as u64)),
        _ => Some(Throughput::Elements(count as u64)),
    }
}

fn startup(c: &mut Criterion) {
    c.bench_function("startup (tucan --version)", |b| {
        b.iter(|| run_tucan(&["--version"]))
    });
}

fn codegen(c: &mut Criterion) {
    let out = TempDir::new().unwrap();
    let output = out.path().join("site");
    let output = output.to_str().unwrap();

    for (name, shapes) in [("codegen/files", FILE_COUNTS), ("codegen/size", FILE_SIZES)] {
        let mut group = c.benchmark_group(name);
        for &(count, size) in shapes {
            let site = generate_site(count, size);
            let site = site.path().to_str().unwrap().to_string();
            if let Some(throughput) = throughput(name, count, size) {
                group.throughput(throughput);
            }
            group.bench_with_input(
                BenchmarkId::from_parameter(label(count, size)),
                &site,
                |b, site| b.iter(|| run_tucan(&["-o", output, "source", site])),
            );
        }
        group.finish();
    }
}

fn build(c: &mut Criterion) {
    let out = TempDir::new().unwrap();
    let output = out.path().join("site");
    let output = output.to_str().unwrap();

    for (name, shapes) in [("build/files", FILE_COUNTS), ("build/size", FILE_SIZES)] {
        let mut group = c.benchmark_group(name);
        // each build takes a few hundred milliseconds
        group.sample_size(10);
        group.measurement_time(Duration::from_secs(10));
        for &(count, size) in shapes {
            let site = generate_site(count, size);
            let site = site.path().to_str().unwrap().to_string();
            if let Some(throughput) = throughput(name, count, size) {
                group.throughput(throughput);
            }
            group.bench_with_input(
                BenchmarkId::from_parameter(label(count, size)),
                &site,
                |b, site| b.iter(|| run_tucan(&["-o", output, "build", site])),
            );
        }
        group.finish();
    }
}

criterion_group!(benches, startup, codegen, build);
criterion_main!(benches);
