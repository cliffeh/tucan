use clap::{Parser, Subcommand};
use quote::quote;
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::Command;
use tempfile::NamedTempFile;
use thiserror::Error;
use tucan::{Route, create_route_map, dump_routes, serve};
use walkdir::WalkDir;

const MAIN_TEMPLATE: &str = include_str!("../assets/main.template.rs");
const SERVE_TEMPLATE: &str = include_str!("../src/lib.rs");

const DEFAULT_BINARY_NAME: &str = "site";
const DEFAULT_CRATE_NAME: &str = "site";

#[derive(Parser)]
#[command(version, about, long_about = None)]
struct Args {
    /// Crate name for the generated code
    #[arg(short, long, default_value = DEFAULT_CRATE_NAME)]
    crate_name: String,

    /// Output path for the results (note: automatically appends a .rs extension for source builds)
    #[arg(short, long, default_value = DEFAULT_BINARY_NAME)]
    output: PathBuf,

    /// Specify a code generation template to use instead of the built-in template (EXPERTS ONLY)
    #[arg(long, hide = true)]
    template: Option<PathBuf>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Builds a binary capable of serving your static content
    Build {
        /// Path containing the static files to embed
        path: PathBuf,
    },
    /// Starts a development server
    Serve {
        /// Path containing the static files to serve
        path: PathBuf,

        /// Address to listen on
        #[arg(short, long, default_value = tucan::DEFAULT_BIND_ADDR)]
        bind: String,
    },
    /// Prints the routes that would be served, then exits
    Dump {
        /// Path containing the static files to list
        path: PathBuf,
    },
    /// Outputs source code without compiling it (for debugging)
    Source {
        /// Path containing the static files to embed
        path: PathBuf,
    },
}

struct RouteEntry {
    uri: String,
    status_code: Option<u16>,
    headers: Vec<(String, String)>,
    data_path: Option<String>,
}

impl RouteEntry {
    /// A route that serves the contents of a file.
    fn file(uri: String, data_path: String) -> Self {
        RouteEntry {
            uri,
            status_code: Some(200),
            headers: vec![],
            data_path: Some(data_path),
        }
    }

    /// A route that permanently redirects to `location`.
    fn redirect(uri: String, location: String) -> Self {
        RouteEntry {
            uri,
            status_code: Some(301),
            headers: vec![("Location".into(), location)],
            data_path: None,
        }
    }
}

fn walk_files(path: &PathBuf) -> impl Iterator<Item = Result<RouteEntry, TucanError>> {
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

fn generate_code(path: &PathBuf, main_template: &str) -> Result<String, TucanError> {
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
        top_matter, SERVE_TEMPLATE, main_template, all_routes
    ))
}

fn compile_code(code: String, crate_name: String, output: PathBuf) -> Result<(), TucanError> {
    let mut tmp = NamedTempFile::new()?;
    tmp.write_all(&code.into_bytes())?;

    let status = Command::new("rustc")
        .arg("--crate-name")
        .arg(crate_name)
        .arg("-o")
        .arg(&output)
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

/// Loads the routes for the files in `path` and passes them to `f`.
fn with_routes(
    path: &PathBuf,
    f: impl FnOnce(&HashMap<&str, &Route>) -> Result<(), TucanError>,
) -> Result<(), TucanError> {
    // TODO add an option to allow the user to skip/warn on errors
    let entries = walk_files(path).collect::<Result<Vec<_>, _>>()?;

    // NB Route borrows its headers, so they need to live somewhere for as long
    // as the routes do
    let headers: Vec<Vec<(&str, &str)>> = entries
        .iter()
        .map(|entry| {
            entry
                .headers
                .iter()
                .map(|(name, value)| (name.as_str(), value.as_str()))
                .collect()
        })
        .collect();

    let mut routes: Vec<Route> = Vec::with_capacity(entries.len());
    for (entry, headers) in entries.iter().zip(&headers) {
        routes.push(Route {
            uri: Cow::Borrowed(&entry.uri),
            status_code: entry.status_code,
            headers,
            data: match &entry.data_path {
                Some(data_path) => Some(Cow::Owned(fs::read(data_path)?)),
                None => None,
            },
        });
    }

    f(&create_route_map(&routes))
}

fn main() -> Result<(), TucanError> {
    let args = Args::parse();

    let template: String = if let Some(template) = args.template {
        fs::read_to_string(template)?
    } else {
        MAIN_TEMPLATE.into()
    };

    let mut output = args.output;

    match args.command {
        Commands::Build { path } => {
            let code = generate_code(&path, &template)?;
            compile_code(code, args.crate_name, output)
        }
        Commands::Serve { path, bind } => {
            with_routes(&path, |route_map| Ok(serve(route_map, &bind)?))
        }
        Commands::Dump { path } => with_routes(&path, |route_map| {
            // NB errors (e.g. a closed pipe from `| head`) are deliberately ignored
            let _ = dump_routes(route_map, &mut io::stdout().lock());
            Ok(())
        }),
        Commands::Source { path } => {
            output.add_extension("rs");
            let code = generate_code(&path, &template)?;
            fs::write(output, code)?;
            Ok(())
        }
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
        let mut routes = walk_files(&dir.to_path_buf())
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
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
        let code = generate_code(&dir.path().to_path_buf(), MAIN_TEMPLATE).unwrap();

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
        let code = generate_code(&dir.path().to_path_buf(), MAIN_TEMPLATE).unwrap();

        assert!(code.contains(
            "uri : Cow :: Borrowed (\"/docs\") , status_code : Some (301u16) , \
             headers : & [(\"Location\" , \"/docs/\")] , data : None"
        ));
    }

    #[test]
    fn generated_code_includes_server_and_template() {
        let dir = site(&[]);
        let template = "fn main() { /* custom template */ }";
        let code = generate_code(&dir.path().to_path_buf(), template).unwrap();

        assert!(code.contains(SERVE_TEMPLATE));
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
