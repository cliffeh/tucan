use clap::Parser;
use quote::quote;
use std::{fs, path::PathBuf};
use walkdir::WalkDir;

const MAIN_TEMPLATE: &'static str = include_str!("../assets/main.template.rs");

#[derive(Parser)]
#[command(version, about, long_about = None)]
struct Cli {
    /// Path containing the static files to embed
    path: PathBuf,
}
fn main() -> Result<(), walkdir::Error> {
    let cli = Cli::parse();

    let mut route_expressions = Vec::new();

    for entry in WalkDir::new(&cli.path) {
        let entry = entry?;
        if entry.file_type().is_file() {
            let path = format!("/{}", entry.relative_path().display());
            let data = fs::read(entry.path()).unwrap();

            route_expressions.push(quote! {
                let data: &'static [u8] = &[#(#data),*];
                routes.insert(#path, data);
            });
        }
    }

    let expanded = quote! {
        fn populate_routes() -> HashMap<&'static str, &'static [u8]> {
            let mut routes = HashMap::new();
            #(#route_expressions)*
            routes
        }
    };
    println!("{}", MAIN_TEMPLATE);
    println!("{}", expanded);
    Ok(())
}
