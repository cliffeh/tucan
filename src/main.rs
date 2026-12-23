use clap::{Parser, Subcommand};
use quote::quote;
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use thiserror::Error;
use walkdir::WalkDir;

const MAIN_TEMPLATE: &'static str = include_str!("../assets/main.template.rs");
const SERVE_TEMPLATE: &'static str = include_str!("../src/lib.rs");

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
    Compile {
        /// Path containing the static files to embed
        path: PathBuf,
    },
    /// Outputs source code without compiling it (for debugging)
    Source {
        /// Path containing the static files to embed
        path: PathBuf,
    },
}

fn generate_code(path: &PathBuf, main_template: &str) -> Result<String, TucanError> {
    let mut routes = Vec::new();

    let top_matter = quote! {
        use std::sync::LazyLock;

        static ROUTE_MAP: LazyLock<HashMap<&'static str, &'static Route>> = LazyLock::new(|| populate_routes());
    };

    for entry in WalkDir::new(path) {
        let entry = entry?;
        if entry.file_type().is_file() {
            // route_count += 1;
            let path = format!("/{}", entry.relative_path().display());
            let data_path = format!("{}", entry.path().canonicalize()?.display());

            routes.push(quote! {
                Route {
                    path: #path,
                    data: include_bytes!(#data_path),
                }
            });
        }
    }
    let route_count = routes.len();

    let all_routes = quote! {
        static ROUTES: &'static [Route; #route_count] = &[
        #(#routes),*
        ];
    };

    let populate_routes = quote! {
        fn populate_routes() -> HashMap<&'static str, &'static Route> {
            let mut routes = HashMap::with_capacity(#route_count);
            for route in ROUTES {
                routes.insert(route.path, route);
            }
            routes
        }
    };

    Ok(format!(
        "{}\n{}\n{}\n{}\n{}\n",
        top_matter, SERVE_TEMPLATE, main_template, all_routes, populate_routes
    ))
}

fn compile_code(code: String, output: PathBuf) -> Result<(), TucanError> {
    let mut cmd = Command::new("rustc")
        .arg("-o")
        .arg(output)
        .arg("-")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    if let Some(mut stdin) = cmd.stdin.take() {
        stdin.write_all(code.as_bytes())?;
    } else {
        return Err(TucanError::CompileError(
            "could not get stdin for rustcc!".into(),
        ));
    }

    if let Some(mut stdout) = cmd.stdout {
        let mut buf = String::new();
        stdout.read_to_string(&mut buf)?;
        for line in buf.lines() {
            println!("rustc (stderr): {}", line);
        }
    }

    if let Some(mut stderr) = cmd.stderr {
        let mut buf = String::new();
        stderr.read_to_string(&mut buf)?;
        for line in buf.lines() {
            eprintln!("rustc (stderr): {}", line);
        }
    }

    Ok(())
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
        Commands::Compile { path } => {
            let code = generate_code(&path, &template)?;
            compile_code(code, output)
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
