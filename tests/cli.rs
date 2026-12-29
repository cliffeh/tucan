//! End-to-end tests that run the `tucan` binary.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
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
