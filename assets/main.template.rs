use std::collections::HashMap;
use std::sync::LazyLock;

struct Route {
    path: &'static str,
    data: &'static [u8],
}

static ROUTE_MAP: LazyLock<HashMap<&'static str, &'static [u8]>> =
    LazyLock::new(|| populate_routes());

fn main() {
    for route in ROUTE_MAP.iter() {
        println!("Route: {}, Data Length: {}", route.0, route.1.len());
    }
}
