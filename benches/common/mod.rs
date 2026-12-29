//! Helpers shared by the benchmarks.

#![allow(dead_code)] // not every benchmark uses every helper

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use tempfile::TempDir;

pub fn tucan() -> &'static str {
    env!("CARGO_BIN_EXE_tucan")
}

/// Creates a site of `count` files of `size` bytes each, spread over 10
/// directories (so walking it involves some nesting).
pub fn generate_site(count: usize, size: usize) -> TempDir {
    let dir = TempDir::new().unwrap();
    // NB file contents don't affect codegen or compile time, but avoid all-zero
    // data in case anything along the way special-cases it
    let data: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
    for i in 0..count {
        let sub = dir.path().join(format!("dir{}", i % 10));
        fs::create_dir_all(&sub).unwrap();
        fs::write(sub.join(format!("file{}.bin", i)), &data).unwrap();
    }
    dir
}

/// Runs `tucan` with `args`, panicking if it fails.
pub fn run_tucan(args: &[&str]) {
    let output = Command::new(tucan()).args(args).output().unwrap();
    assert!(
        output.status.success(),
        "tucan {:?} failed: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Builds `site` into a binary inside `out`, returning its path.
pub fn build_site(site: &Path, out: &Path) -> PathBuf {
    let binary = out.join("site");
    run_tucan(&[
        "-o",
        binary.to_str().unwrap(),
        "build",
        site.to_str().unwrap(),
    ]);
    binary
}

/// A server process that is killed when dropped.
pub struct Server {
    child: Child,
    pub addr: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Starts `program` with `args` plus `--bind 127.0.0.1:0`, and returns it once
/// it reports the address it's listening on.
pub fn start_server(program: &Path, args: &[&str]) -> Server {
    let mut child = Command::new(program)
        .args(args)
        .args(["--bind", "127.0.0.1:0"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());

    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    let addr = line
        .trim()
        .strip_prefix("listening on http://")
        .unwrap_or_else(|| panic!("unexpected first line of output: {:?}", line))
        .to_string();

    // keep reading the request log, so the server never blocks on a full pipe
    thread::spawn(move || io::copy(&mut stdout, &mut io::sink()));

    Server { child, addr }
}

/// Makes one request on a new connection and returns the whole response.
pub fn http_get(addr: &str, path: &str) -> Vec<u8> {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .write_all(format!("GET {} HTTP/1.1\r\nHost: localhost\r\n\r\n", path).as_bytes())
        .unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    response
}
