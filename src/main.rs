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
    data_path: String,
}

fn walk_files(path: &PathBuf) -> impl Iterator<Item = Result<RouteEntry, TucanError>> {
    WalkDir::new(path).into_iter().filter_map(|res| match res {
        Ok(entry) if entry.file_type().is_file() => Some({
            match entry.path().canonicalize() {
                Ok(canonical_path) => Ok(RouteEntry {
                    uri: format!("/{}", entry.relative_path().display()),
                    data_path: format!("{}", canonical_path.display()),
                }),
                Err(e) => Err(TucanError::from(e)),
            }
        }),
        Ok(_entry) => None,
        Err(e) => Some(Err(TucanError::from(e))),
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
        let data_path = entry.data_path;

        routes.push(quote! {
            Route {
                uri: Cow::Borrowed(#uri),
                data: Cow::Borrowed(include_bytes!(#data_path)),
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
            let mut routes: Vec<Route> = vec![];
            for entry in walk_files(&path) {
                // TODO add an option to allow the user to skip/warn on errors
                let entry = entry?;

                routes.push(Route {
                    uri: Cow::Owned(entry.uri),
                    data: Cow::Owned(fs::read(entry.data_path)?),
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
