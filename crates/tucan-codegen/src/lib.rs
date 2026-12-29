//! Turns a directory of static files into routes, and routes into the source
//! of a program that serves them (see [`generate_code`] and [`compile_code`]).

use quote::quote;
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;
use tempfile::NamedTempFile;
use thiserror::Error;
use walkdir::WalkDir;

/// The default `main` for generated programs: it parses their command line and
/// serves `ROUTE_MAP`.
pub const MAIN_TEMPLATE: &str = include_str!("../assets/main.template.rs");

/// A route to serve, with its body (if any) still on disk at `data_path`.
pub struct RouteEntry {
    pub uri: String,
    pub status_code: Option<u16>,
    pub headers: Vec<(String, String)>,
    pub data_path: Option<String>,
}

impl RouteEntry {
    /// A route that serves the contents of a file.
    pub fn file(uri: String, data_path: String) -> Self {
        RouteEntry {
            uri,
            status_code: Some(200),
            headers: vec![],
            data_path: Some(data_path),
        }
    }

    /// A route that permanently redirects to `location`.
    pub fn redirect(uri: String, location: String) -> Self {
        RouteEntry {
            uri,
            status_code: Some(301),
            headers: vec![("Location".into(), location)],
            data_path: None,
        }
    }
}

/// Walks `path`, yielding a route for every file in it, plus a route and a
/// redirect for each directory's `index.html`.
pub fn walk_files(path: &Path) -> impl Iterator<Item = Result<RouteEntry, TucanError>> {
    WalkDir::new(path)
        .into_iter()
        .flat_map(|res| -> Vec<Result<RouteEntry, TucanError>> {
            let entry = match res {
                Ok(entry) if entry.file_type().is_file() => entry,
                Ok(_entry) => return vec![],
                Err(e) => return vec![Err(TucanError::from(e))],
            };

            let data_path = match entry.path().canonicalize() {
                Ok(canonical_path) => format!("{}", canonical_path.display()),
                Err(e) => return vec![Err(TucanError::from(e))],
            };

            let uri = format!("/{}", entry.relative_path().display());
            let mut routes = Vec::with_capacity(3);

            // serve index pages at their directory's URI as well, and redirect
            // the directory's URI without a trailing slash to it, e.g.:
            //   /index.html     -> /
            //   /foo/index.html -> /foo/ (and /foo redirects to /foo/)
            if entry.file_name() == "index.html" {
                if let Some(dir_uri) = uri.strip_suffix("index.html") {
                    if let Some(bare_uri) = dir_uri.strip_suffix('/').filter(|u| !u.is_empty()) {
                        routes.push(Ok(RouteEntry::redirect(bare_uri.into(), dir_uri.into())));
                    }
                    routes.push(Ok(RouteEntry::file(dir_uri.into(), data_path.clone())));
                }
            }

            routes.push(Ok(RouteEntry::file(uri, data_path)));
            routes
        })
}

/// Generates the source of a program that serves the files in `path`, using
/// `main_template` (e.g. [`MAIN_TEMPLATE`]) as its `main`.
pub fn generate_code(path: &Path, main_template: &str) -> Result<String, TucanError> {
    let mut routes = Vec::new();

    let top_matter = quote! {
        use std::sync::LazyLock;

        static ROUTE_MAP: LazyLock<HashMap<&str, &Route>> = LazyLock::new(|| create_route_map(ROUTES));
    };

    for entry in walk_files(path) {
        // TODO add an option to allow the user to skip/warn on errors
        let entry = entry?;
        let uri = entry.uri;
        let status_code = match entry.status_code {
            Some(code) => quote! { Some(#code) },
            None => quote! { None },
        };
        let headers = entry
            .headers
            .iter()
            .map(|(name, value)| quote! { (#name, #value) });
        let data = match entry.data_path {
            Some(data_path) => quote! { Some(Cow::Borrowed(include_bytes!(#data_path))) },
            None => quote! { None },
        };

        routes.push(quote! {
            Route {
                uri: Cow::Borrowed(#uri),
                status_code: #status_code,
                headers: &[#(#headers),*],
                data: #data,
            }
        });
    }

    let route_count = routes.len();

    let all_routes = quote! {
        static ROUTES: &[Route; #route_count] = &[
        #(#routes),*
        ];
    };

    Ok(format!(
        "{}\n{}\n{}\n{}\n",
        top_matter,
        tucan_runtime::SOURCE,
        main_template,
        all_routes
    ))
}

/// Compiles `code` (from [`generate_code`]) with `rustc` into `output`.
pub fn compile_code(code: &str, crate_name: &str, output: &Path) -> Result<(), TucanError> {
    let mut tmp = NamedTempFile::new()?;
    tmp.write_all(code.as_bytes())?;

    let status = Command::new("rustc")
        .arg("--crate-name")
        .arg(crate_name)
        .arg("-o")
        .arg(output)
        .arg(tmp.path())
        .status()?;

    if status.success() {
        Ok(())
    } else if let Some(code) = status.code() {
        Err(TucanError::CompileError(code.to_string()))
    } else {
        Err(TucanError::CompileError("unknown".into()))
    }
}

#[derive(Error, Debug)]
pub enum TucanError {
    #[error("error compiling code: {0}")]
    CompileError(String),
    #[error("IO error encountered: {0}")]
    IoError(#[from] io::Error),
    #[error("error walking directory tree: {0}")]
    WalkdirError(#[from] walkdir::Error),
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use tempfile::TempDir;

    /// Creates a temporary site containing the given (relative path, contents) files.
    fn site(files: &[(&str, &str)]) -> TempDir {
        let dir = TempDir::new().unwrap();
        for (path, contents) in files {
            let path = dir.path().join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        }
        dir
    }

    /// Walks `dir`, returning its routes sorted by URI.
    fn routes(dir: &Path) -> Vec<RouteEntry> {
        let mut routes = walk_files(dir).collect::<Result<Vec<_>, _>>().unwrap();
        routes.sort_by(|a, b| a.uri.cmp(&b.uri));
        routes
    }

    fn uris(routes: &[RouteEntry]) -> Vec<&str> {
        routes.iter().map(|r| r.uri.as_str()).collect()
    }

    fn canonical(dir: &Path, path: &str) -> String {
        format!("{}", dir.join(path).canonicalize().unwrap().display())
    }

    // --- walk_files ---

    #[test]
    fn files_become_routes() {
        let dir = site(&[("a.html", "a"), ("css/site.css", "b"), ("x/y/z.txt", "c")]);
        let routes = routes(dir.path());

        assert_eq!(uris(&routes), ["/a.html", "/css/site.css", "/x/y/z.txt"]);
        for route in &routes {
            assert_eq!(route.status_code, Some(200));
            assert!(route.headers.is_empty());
        }
    }

    #[test]
    fn file_routes_point_at_canonical_paths() {
        let dir = site(&[("sub/page.html", "page")]);
        let routes = routes(dir.path());

        let data_path = routes[0].data_path.as_deref().unwrap();
        assert_eq!(data_path, canonical(dir.path(), "sub/page.html"));
        assert!(Path::new(data_path).is_absolute());
    }

    #[test]
    fn directories_are_not_routes() {
        let dir = site(&[("a/b/c.txt", "c")]);
        fs::create_dir(dir.path().join("empty")).unwrap();

        assert_eq!(uris(&routes(dir.path())), ["/a/b/c.txt"]);
    }

    #[test]
    fn empty_site_has_no_routes() {
        let dir = site(&[]);
        assert!(routes(dir.path()).is_empty());
    }

    #[test]
    fn root_index_is_served_at_root_without_redirect() {
        let dir = site(&[("index.html", "home")]);
        let routes = routes(dir.path());

        assert_eq!(uris(&routes), ["/", "/index.html"]);
        let expected = canonical(dir.path(), "index.html");
        for route in &routes {
            assert_eq!(route.status_code, Some(200));
            assert_eq!(route.data_path.as_deref(), Some(expected.as_str()));
        }
    }

    #[test]
    fn nested_index_is_served_at_directory_and_redirected_to() {
        let dir = site(&[("foo/bar/index.html", "bar")]);
        let routes = routes(dir.path());

        assert_eq!(
            uris(&routes),
            ["/foo/bar", "/foo/bar/", "/foo/bar/index.html"]
        );

        let redirect = &routes[0];
        assert_eq!(redirect.status_code, Some(301));
        assert_eq!(
            redirect.headers,
            [("Location".to_string(), "/foo/bar/".to_string())]
        );
        assert_eq!(redirect.data_path, None);

        let expected = canonical(dir.path(), "foo/bar/index.html");
        for route in &routes[1..] {
            assert_eq!(route.status_code, Some(200));
            assert_eq!(route.data_path.as_deref(), Some(expected.as_str()));
        }
    }

    #[test]
    fn only_files_named_exactly_index_html_are_index_pages() {
        let dir = site(&[
            ("a/myindex.html", ""),
            ("b/index.htm", ""),
            ("c/Index.html", ""),
            ("d/index.html.bak", ""),
        ]);

        assert_eq!(
            uris(&routes(dir.path())),
            [
                "/a/myindex.html",
                "/b/index.htm",
                "/c/Index.html",
                "/d/index.html.bak"
            ]
        );
    }

    #[test]
    fn missing_directory_is_an_error() {
        let dir = site(&[]);
        let missing = dir.path().join("missing");
        let results: Vec<_> = walk_files(&missing).collect();

        assert_eq!(results.len(), 1);
        assert!(matches!(results[0], Err(TucanError::WalkdirError(_))));
    }

    // --- generate_code ---

    #[test]
    fn generated_code_embeds_every_route() {
        let dir = site(&[("index.html", "home"), ("docs/index.html", "docs")]);
        let code = generate_code(dir.path(), MAIN_TEMPLATE).unwrap();

        assert!(code.contains("static ROUTES : & [Route ; 5usize]"));
        for uri in ["/", "/index.html", "/docs", "/docs/", "/docs/index.html"] {
            assert!(
                code.contains(&format!("uri : Cow :: Borrowed (\"{}\")", uri)),
                "missing route {}",
                uri
            );
        }
        for file in ["index.html", "docs/index.html"] {
            let include = format!("include_bytes ! (\"{}\")", canonical(dir.path(), file));
            assert!(code.contains(&include), "missing {}", include);
        }
    }

    #[test]
    fn generated_code_includes_redirects() {
        let dir = site(&[("docs/index.html", "docs")]);
        let code = generate_code(dir.path(), MAIN_TEMPLATE).unwrap();

        assert!(code.contains(
            "uri : Cow :: Borrowed (\"/docs\") , status_code : Some (301u16) , \
             headers : & [(\"Location\" , \"/docs/\")] , data : None"
        ));
    }

    #[test]
    fn generated_code_includes_server_and_template() {
        let dir = site(&[]);
        let template = "fn main() { /* custom template */ }";
        let code = generate_code(dir.path(), template).unwrap();

        assert!(code.contains(tucan_runtime::SOURCE));
        assert!(code.contains(template));
        assert!(code.contains("static ROUTES : & [Route ; 0usize] = & []"));
    }

    #[test]
    fn generate_code_fails_for_missing_directory() {
        let dir = site(&[]);
        let result = generate_code(&dir.path().join("missing"), MAIN_TEMPLATE);

        assert!(matches!(result, Err(TucanError::WalkdirError(_))));
    }
}
