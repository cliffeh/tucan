use clap::Parser;
use quote::quote;
use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use thiserror::Error;
use walkdir::WalkDir;

const DEFAULT_TEMPLATE: &'static str = include_str!("../assets/main.template.rs");

#[derive(Parser)]
#[command(version, about, long_about = None)]
struct Args {
    /// Output path for the results
    #[arg(short, long, default_value = "site")]
    output: PathBuf,

    /// Output source code without compiling (for debugging purposes)
    #[arg(short = 'S', long)]
    source_only: bool,

    /// Specify a code generation template to use instead of the built-in template (EXPERTS ONLY)
    #[arg(long, hide = true)]
    template: Option<PathBuf>,

    /// Path containing the static files to embed
    path: PathBuf,
}

fn generate_code(path: &PathBuf, template: &str) -> Result<String, TucanError> {
    let mut routes = Vec::new();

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
        fn populate_routes() -> HashMap<&'static str, &'static [u8]> {
            let mut routes = HashMap::with_capacity(#route_count);
            for route in ROUTES {
                routes.insert(route.path, route.data);
            }
            routes
        }
    };

    Ok(format!(
        "{}\n{}\n{}\n",
        template, all_routes, populate_routes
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
    }

    Ok(())
}

fn main() -> Result<(), TucanError> {
    let args = Args::parse();

    let template: String = if let Some(template) = args.template {
        fs::read_to_string(template)?
    } else {
        DEFAULT_TEMPLATE.into()
    };

    let code = generate_code(&args.path, &template)?;

    let mut output = args.output;

    if args.source_only {
        output.add_extension("rs");
        fs::write(output, code)?;
        Ok(())
    } else {
        compile_code(code, output)
    }
}

#[derive(Error, Debug)]
pub enum TucanError {
    #[error("IO error encountered: {0}")]
    Disconnect(#[from] io::Error),
    #[error("error walking directory tree: {0}")]
    WalkdirError(#[from] walkdir::Error),
}
