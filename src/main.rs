use clap::{Parser, Subcommand};
use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use tucan_codegen::{MAIN_TEMPLATE, TucanError, compile_code, generate_code, walk_files};
use tucan_runtime::{Route, create_route_map, dump_routes, serve};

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
        #[arg(short, long, default_value = tucan_runtime::DEFAULT_BIND_ADDR)]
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

/// Loads the routes for the files in `path` and passes them to `f`.
fn with_routes(
    path: &Path,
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
            compile_code(&code, &args.crate_name, &output)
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
