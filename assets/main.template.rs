fn main() {
    let mut bind_addr = String::from(DEFAULT_BIND_ADDR);

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-b" | "--bind" => match args.next() {
                Some(addr) => bind_addr = addr,
                None => exit_with_usage(&format!("missing address for {}", arg)),
            },
            "-h" | "--help" => {
                println!("{}", usage());
                return;
            }
            _ => exit_with_usage(&format!("unexpected argument: {}", arg)),
        }
    }

    if let Err(e) = serve(&ROUTE_MAP, &bind_addr) {
        eprintln!("error listening on {}: {}", bind_addr, e);
        std::process::exit(1);
    }
}

fn exit_with_usage(message: &str) -> ! {
    eprintln!("{}\n{}", message, usage());
    std::process::exit(2);
}

fn usage() -> String {
    // the name the binary was run as, without its directory (e.g. "site")
    let arg0 = std::env::args().next().unwrap_or_default();
    let name = std::path::Path::new(&arg0)
        .file_name()
        .map_or(arg0.clone(), |name| name.to_string_lossy().into_owned());

    format!(
        "usage: {} [-b|--bind ADDRESS] (default: {})",
        name, DEFAULT_BIND_ADDR
    )
}
