use std::path::PathBuf;
use walkdir::WalkDir;

use clap::Parser;

const MAIN_TEMPLATE: &str = include_str!("../assets/main.template.rs");

#[derive(Parser)]
#[command(version, about, long_about = None)]
struct Cli {
    /// Path containing the static files to embed
    path: PathBuf,
}
fn main() -> Result<(), walkdir::Error> {
    let cli = Cli::parse();

    for entry in WalkDir::new(&cli.path) {
        let entry = entry?;
        if entry.file_type().is_file() {
            println!("/{}", entry.relative_path().display());
        }
    }
    Ok(())

    // print!("{}", MAIN_TEMPLATE);
}
