//! End-to-end tests that run the `tucan` binary.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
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

/// Lets the server choose a free port; it reports which in its first line of output.
const ANY_PORT: &str = "127.0.0.1:0";

/// Starts `program` with `args` (which should bind to `ANY_PORT`) and returns
/// it along with the address it's listening on.
///
/// NB letting the server pick the port avoids racing other tests for one.
fn start_server(program: &Path, args: &[&str]) -> (Server, String) {
    let mut child = Command::new(program)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let server = Server(child);

    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    let addr = line
        .trim()
        .strip_prefix("listening on http://")
        .unwrap_or_else(|| panic!("unexpected first line of output: {:?}", line))
        .to_string();

    // keep reading the request log, so the server never blocks on a full pipe
    thread::spawn(move || io::copy(&mut stdout, &mut io::sink()));

    (server, addr)
}

/// Every route `tucan dump` lists for the fixture site in tests/site.
const FIXTURE_DUMP: &str = "\
200 / (408 bytes)
200 /.well-known/security.txt (71 bytes)
301 /about [Location: /about/]
200 /about/ (302 bytes)
200 /about/index.html (302 bytes)
301 /blog [Location: /blog/]
200 /blog/ (184 bytes)
301 /blog/first-post [Location: /blog/first-post/]
200 /blog/first-post/ (228 bytes)
200 /blog/first-post/index.html (228 bytes)
200 /blog/index.html (184 bytes)
200 /css/style.css (77 bytes)
200 /data/empty.txt (0 bytes)
200 /hello/world.txt (7 bytes)
200 /images/logo.png (73 bytes)
200 /index.html (408 bytes)
200 /js/app.js (99 bytes)
200 /sample-minimal.html (189 bytes)
";

/// Returns the raw response's status line, headers (as one string) and body.
fn http_get_raw(addr: &str, path: &str) -> (String, Vec<u8>) {
    let mut stream = TcpStream::connect(addr).unwrap();
    write!(stream, "GET {} HTTP/1.1\r\nHost: localhost\r\n\r\n", path).unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();

    let split = response
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("response has no end of headers");
    let head = String::from_utf8(response[..split].to_vec()).unwrap();
    (head, response[split + 4..].to_vec())
}

/// Checks that the server at `addr` serves every file in the fixture site
/// byte for byte, including directory index pages and their redirects.
fn assert_serves_fixture_site(addr: &str) {
    let site = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/site");
    for file in [
        ".well-known/security.txt",
        "about/index.html",
        "blog/first-post/index.html",
        "blog/index.html",
        "css/style.css",
        "data/empty.txt",
        "hello/world.txt",
        "images/logo.png",
        "index.html",
        "js/app.js",
        "sample-minimal.html",
    ] {
        let expected = fs::read(site.join(file)).unwrap();
        let (head, body) = http_get_raw(addr, &format!("/{}", file));
        assert!(head.starts_with("HTTP/1.1 200 OK"), "/{}: {}", file, head);
        assert!(
            head.contains(&format!("Content-Length: {}", expected.len())),
            "/{}: {}",
            file,
            head
        );
        assert_eq!(body, expected, "/{}", file);
    }

    let home = fs::read(site.join("index.html")).unwrap();
    assert_eq!(http_get_raw(addr, "/").1, home);

    for dir in ["/about", "/blog", "/blog/first-post"] {
        let index = fs::read(site.join(&dir[1..]).join("index.html")).unwrap();
        assert_eq!(
            http_get_raw(addr, &format!("{}/", dir)).1,
            index,
            "{}/",
            dir
        );

        let (head, body) = http_get_raw(addr, dir);
        assert!(
            head.starts_with("HTTP/1.1 301 Moved Permanently"),
            "{}: {}",
            dir,
            head
        );
        assert!(
            head.contains(&format!("Location: {}/", dir)),
            "{}: {}",
            dir,
            head
        );
        assert!(body.is_empty());
    }

    let (head, _) = http_get_raw(addr, "/hello");
    assert!(
        head.starts_with("HTTP/1.1 404 Not Found"),
        "/hello: {}",
        head
    );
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

// --- dump ---

#[test]
fn dump_lists_routes() {
    let out = TempDir::new().unwrap();
    let output = tucan(&["dump", &fixture_site()], out.path());

    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(String::from_utf8_lossy(&output.stdout), FIXTURE_DUMP);
}

// --- serving ---

#[test]
fn serve_serves_fixture_site() {
    let (_server, addr) = start_server(
        Path::new(env!("CARGO_BIN_EXE_tucan")),
        &["serve", "--bind", ANY_PORT, &fixture_site()],
    );
    assert_serves_fixture_site(&addr);
}

#[test]
fn built_binary_serves_and_dumps_fixture_site() {
    let out = TempDir::new().unwrap();
    let binary = out.path().join("server");
    let output = tucan(
        &["-o", binary.to_str().unwrap(), "build", &fixture_site()],
        out.path(),
    );
    assert!(output.status.success(), "{}", stderr(&output));

    let dump = Command::new(&binary).arg("--dump").output().unwrap();
    assert!(dump.status.success());
    assert_eq!(String::from_utf8_lossy(&dump.stdout), FIXTURE_DUMP);

    let (_server, addr) = start_server(&binary, &["--bind", ANY_PORT]);
    assert_serves_fixture_site(&addr);
}

#[test]
fn serve_listens_on_bind_address() {
    let site = index_site();
    let (_server, addr) = start_server(
        Path::new(env!("CARGO_BIN_EXE_tucan")),
        &["serve", "--bind", ANY_PORT, site.path().to_str().unwrap()],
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
        let (_server, addr) = start_server(&binary, &[flag, ANY_PORT]);
        assert!(http_get(&addr, "/").ends_with("\r\n\r\ntucan-test-home-page"));
        assert!(http_get(&addr, "/docs").contains("\r\nLocation: /docs/\r\n"));
    }

    // --dump lists the routes and exits without serving
    let dump = Command::new(&binary).arg("--dump").output().unwrap();
    assert!(dump.status.success());
    assert_eq!(
        String::from_utf8_lossy(&dump.stdout),
        "200 / (20 bytes)\n\
         301 /docs [Location: /docs/]\n\
         200 /docs/ (20 bytes)\n\
         200 /docs/index.html (20 bytes)\n\
         200 /index.html (20 bytes)\n\
         200 /logo.txt (15 bytes)\n"
    );

    // --help prints usage
    let help = Command::new(&binary).arg("--help").output().unwrap();
    assert!(help.status.success());
    let help = String::from_utf8_lossy(&help.stdout);
    assert!(help.starts_with("usage: server [-b|--bind ADDRESS] [-d|--dump]"));
    assert!(help.contains("--dump"));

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

    for command in ["source", "build", "serve", "dump"] {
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
