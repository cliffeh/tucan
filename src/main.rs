use clap::{Parser, Subcommand};
use quote::quote;
use std::borrow::Cow;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::Command;
use tempfile::NamedTempFile;
use thiserror::Error;
use tucan::{Route, create_route_map, serve};
use walkdir::WalkDir;

const MAIN_TEMPLATE: &str = include_str!("../assets/main.template.rs");
const SERVE_TEMPLATE: &str = include_str!("../src/lib.rs");
// TODO find a better way to handle this...
const DEFAULT_CRATE_NAME: &str = "default";

#[derive(Parser)]
#[command(version, about, long_about = None)]
struct Args {
    /// Output path for the results (note: automatically appends a .rs extension for source builds)
    #[arg(short, long, default_value = "site")]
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

fn compile_code(code: String, output: PathBuf) -> Result<(), TucanError> {
    let mut tmp = NamedTempFile::new()?;
    tmp.write_all(&code.into_bytes())?;

    let status = Command::new("rustc")
        .arg("--crate-name")
        .arg(DEFAULT_CRATE_NAME)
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
            compile_code(code, output)
        }
        Commands::Serve { path } => {
            // TODO add an option to allow the user to skip/warn on errors
            let entries = walk_files(&path).collect::<Result<Vec<_>, _>>()?;

            // NB Route borrows its headers, so they need to live somewhere for the
            // lifetime of the server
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

            let route_map = create_route_map(&routes);
            serve(&route_map);

            Ok(())
        }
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
