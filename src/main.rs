use clap::Parser;
use quote::quote;
use std::path::PathBuf;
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

    // let mut route_expressions = Vec::new();
    let mut routes = Vec::new();

    for entry in WalkDir::new(&cli.path) {
        let entry = entry?;
        if entry.file_type().is_file() {
            // route_count += 1;
            let path = format!("/{}", entry.relative_path().display());
            let data_path = format!("{}", entry.path().display());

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

    println!("{}", MAIN_TEMPLATE);
    println!("{}", all_routes);
    println!("{}", populate_routes);
    Ok(())
}
