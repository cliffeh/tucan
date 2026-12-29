//! End-to-end tests that run the `tucan` binary.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};
use tempfile::TempDir;

fn tucan(args: &[&str], cwd: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tucan"))
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap()
}

fn fixture_site() -> String {
    format!("{}/tests/site", env!("CARGO_MANIFEST_DIR"))
}

/// Creates a temporary site with an index page, a nested index page and an asset.
fn index_site() -> TempDir {
    let dir = TempDir::new().unwrap();
    fs::create_dir_all(dir.path().join("docs")).unwrap();
    fs::write(dir.path().join("index.html"), "tucan-test-home-page").unwrap();
    fs::write(dir.path().join("docs/index.html"), "tucan-test-docs-page").unwrap();
    fs::write(dir.path().join("logo.txt"), "tucan-test-logo").unwrap();
    dir
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

/// A server process that is killed when dropped, even if the test panics.
struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts `program` with `args`, then waits until it accepts connections on `addr`.
fn start_server(program: &Path, args: &[&str], addr: &str) -> Server {
    let server = Server(
        Command::new(program)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while TcpStream::connect(addr).is_err() {
        assert!(
            Instant::now() < deadline,
            "server never listened on {}",
            addr
        );
        thread::sleep(Duration::from_millis(20));
    }
    server
}

/// An address on a port that was free a moment ago.
fn free_addr() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().to_string()
}

fn http_get(addr: &str, path: &str) -> String {
    let mut stream = TcpStream::connect(addr).unwrap();
    write!(stream, "GET {} HTTP/1.1\r\nHost: localhost\r\n\r\n", path).unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

// --- source ---

#[test]
fn source_writes_rust_file_with_rs_extension() {
    let out = TempDir::new().unwrap();
    let output = tucan(&["-o", "mysite", "source", &fixture_site()], out.path());

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!out.path().join("mysite").exists());

    let code = fs::read_to_string(out.path().join("mysite.rs")).unwrap();
    assert!(code.contains("\"/sample-minimal.html\""));
    assert!(code.contains("\"/hello/world.txt\""));
    assert!(code.contains("fn main ()") || code.contains("fn main()"));
}

#[test]
fn source_defaults_to_site_rs() {
    let out = TempDir::new().unwrap();
    let output = tucan(&["source", &fixture_site()], out.path());

    assert!(output.status.success(), "{}", stderr(&output));
    assert!(out.path().join("site.rs").is_file());
}

#[test]
fn source_includes_index_routes_and_redirects() {
    let site = index_site();
    let out = TempDir::new().unwrap();
    let site_path = site.path().to_str().unwrap();
    let output = tucan(&["source", site_path], out.path());

    assert!(output.status.success(), "{}", stderr(&output));
    let code = fs::read_to_string(out.path().join("site.rs")).unwrap();
    for uri in [
        "/",
        "/index.html",
        "/docs",
        "/docs/",
        "/docs/index.html",
        "/logo.txt",
    ] {
        assert!(
            code.contains(&format!("\"{}\"", uri)),
            "missing route {}",
            uri
        );
    }
    assert!(code.contains("(\"Location\" , \"/docs/\")"));
}

#[test]
fn custom_template_replaces_main() {
    let out = TempDir::new().unwrap();
    let template = out.path().join("template.rs");
    fs::write(&template, "fn main() { /* tucan-custom-template */ }").unwrap();

    let output = tucan(
        &[
            "--template",
            template.to_str().unwrap(),
            "source",
            &fixture_site(),
        ],
        out.path(),
    );

    assert!(output.status.success(), "{}", stderr(&output));
    let code = fs::read_to_string(out.path().join("site.rs")).unwrap();
    assert!(code.contains("tucan-custom-template"));
    assert!(!code.contains("serve(&ROUTE_MAP)"));
}

// --- build ---

#[test]
fn build_compiles_binary_with_embedded_content() {
    let site = index_site();
    let out = TempDir::new().unwrap();
    let binary: PathBuf = out.path().join("server");

    let output = tucan(
        &[
            "-o",
            binary.to_str().unwrap(),
            "build",
            site.path().to_str().unwrap(),
        ],
        out.path(),
    );

    assert!(output.status.success(), "{}", stderr(&output));
    let bytes = fs::read(&binary).unwrap();
    for content in [
        "tucan-test-home-page",
        "tucan-test-docs-page",
        "tucan-test-logo",
    ] {
        assert!(contains(&bytes, content), "binary is missing {:?}", content);
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&binary).unwrap().permissions().mode();
        assert_ne!(mode & 0o111, 0, "binary is not executable");
    }
}

#[test]
fn build_reports_compile_errors() {
    let out = TempDir::new().unwrap();
    let template = out.path().join("broken.rs");
    fs::write(&template, "this is not rust").unwrap();

    let output = tucan(
        &[
            "--template",
            template.to_str().unwrap(),
            "build",
            &fixture_site(),
        ],
        out.path(),
    );

    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("CompileError"),
        "{}",
        stderr(&output)
    );
    assert!(!out.path().join("site").exists());
}

// --- serving ---

#[test]
fn serve_listens_on_bind_address() {
    let site = index_site();
    let addr = free_addr();
    let _server = start_server(
        Path::new(env!("CARGO_BIN_EXE_tucan")),
        &["serve", "--bind", &addr, site.path().to_str().unwrap()],
        &addr,
    );

    assert!(http_get(&addr, "/").ends_with("\r\n\r\ntucan-test-home-page"));
    assert!(http_get(&addr, "/docs/").ends_with("\r\n\r\ntucan-test-docs-page"));
    let redirect = http_get(&addr, "/docs");
    assert!(redirect.starts_with("HTTP/1.1 301 Moved Permanently\r\n"));
    assert!(redirect.contains("\r\nLocation: /docs/\r\n"));
    assert!(http_get(&addr, "/nope").starts_with("HTTP/1.1 404 Not Found\r\n"));
}

#[test]
fn serve_fails_when_address_is_in_use() {
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = taken.local_addr().unwrap().to_string();
    let out = TempDir::new().unwrap();

    let output = tucan(&["serve", "--bind", &addr, &fixture_site()], out.path());

    assert!(!output.status.success());
    assert!(stderr(&output).contains("IoError"), "{}", stderr(&output));
}

#[test]
fn built_binary_serves_on_bind_address() {
    let site = index_site();
    let out = TempDir::new().unwrap();
    let binary = out.path().join("server");
    let output = tucan(
        &[
            "-o",
            binary.to_str().unwrap(),
            "build",
            site.path().to_str().unwrap(),
        ],
        out.path(),
    );
    assert!(output.status.success(), "{}", stderr(&output));

    // serves on the given address, with either flag spelling
    for flag in ["--bind", "-b"] {
        let addr = free_addr();
        let _server = start_server(&binary, &[flag, &addr], &addr);
        assert!(http_get(&addr, "/").ends_with("\r\n\r\ntucan-test-home-page"));
        assert!(http_get(&addr, "/docs").contains("\r\nLocation: /docs/\r\n"));
    }

    // --help prints usage
    let help = Command::new(&binary).arg("--help").output().unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).starts_with("usage: server [-b|--bind ADDRESS]"));

    // bad arguments exit with usage
    for args in [&["--bind"][..], &["--nope"][..]] {
        let bad = Command::new(&binary).args(args).output().unwrap();
        assert_eq!(bad.status.code(), Some(2), "args {:?}", args);
        assert!(String::from_utf8_lossy(&bad.stderr).contains("usage: server "));
    }

    // an address that's in use is reported, not a panic
    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = taken.local_addr().unwrap().to_string();
    let in_use = Command::new(&binary)
        .args(["--bind", &addr])
        .output()
        .unwrap();
    assert_eq!(in_use.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&in_use.stderr).contains(&format!("error listening on {}", addr))
    );
}

// --- errors ---

#[test]
fn missing_site_directory_fails() {
    let out = TempDir::new().unwrap();

    for command in ["source", "build", "serve"] {
        let output = tucan(&[command, "does-not-exist"], out.path());
        assert!(!output.status.success(), "{} succeeded", command);
        assert!(
            stderr(&output).contains("WalkdirError"),
            "{}",
            stderr(&output)
        );
    }
}

#[test]
fn missing_template_fails() {
    let out = TempDir::new().unwrap();
    let output = tucan(
        &[
            "--template",
            "no-such-template.rs",
            "source",
            &fixture_site(),
        ],
        out.path(),
    );

    assert!(!output.status.success());
    assert!(stderr(&output).contains("IoError"), "{}", stderr(&output));
}

#[test]
fn missing_subcommand_prints_usage() {
    let out = TempDir::new().unwrap();
    let output = tucan(&[], out.path());

    assert_eq!(output.status.code(), Some(2));
    assert!(stderr(&output).contains("Usage"));
}
