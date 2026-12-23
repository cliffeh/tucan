use std::collections::HashMap;
use std::sync::LazyLock;

static ROUTES: LazyLock<HashMap<&'static str, &'static [u8]>> = LazyLock::new(|| populate_routes());

fn main() {
    for route in ROUTES.iter() {
        println!("Route: {}, Data Length: {}", route.0, route.1.len());
    }
}
