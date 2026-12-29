//! How long a built site takes to answer requests. Each request uses a new
//! connection, since the server closes the connection after every response.

mod common;

use common::{build_site, http_get, start_server};
use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use std::fs;
use std::path::Path;
use std::thread;
use tempfile::TempDir;

/// Clients making requests at the same time, and requests each makes.
const CLIENTS: usize = 8;
const REQUESTS_PER_CLIENT: usize = 25;

fn serve(c: &mut Criterion) {
    // the fixture site, plus a 1 MB file
    let site = TempDir::new().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/site");
    copy_dir(&fixture, site.path());
    fs::write(site.path().join("large.bin"), vec![7u8; 1 << 20]).unwrap();

    let out = TempDir::new().unwrap();
    let binary = build_site(site.path(), out.path());
    let server = start_server(&binary, &[]);
    let addr = server.addr.as_str();

    let mut group = c.benchmark_group("serve");
    for (name, path, bytes) in [
        ("small page", "/index.html", 408),
        ("1MB file", "/large.bin", 1 << 20),
        ("redirect", "/about", 0),
        ("404", "/nope", 0),
    ] {
        // bytes per second for responses with a body, else requests per second
        group.throughput(match bytes {
            0 => Throughput::Elements(1),
            bytes => Throughput::Bytes(bytes),
        });
        group.bench_function(name, |b| b.iter(|| http_get(addr, path)));
    }

    group.throughput(Throughput::Elements((CLIENTS * REQUESTS_PER_CLIENT) as u64));
    group.bench_function(format!("{} concurrent clients, small page", CLIENTS), |b| {
        b.iter(|| {
            thread::scope(|s| {
                for _ in 0..CLIENTS {
                    s.spawn(|| {
                        for _ in 0..REQUESTS_PER_CLIENT {
                            http_get(addr, "/index.html");
                        }
                    });
                }
            })
        })
    });
    group.finish();
}

fn copy_dir(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            fs::create_dir_all(&target).unwrap();
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

criterion_group!(benches, serve);
criterion_main!(benches);
