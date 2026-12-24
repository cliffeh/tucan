use std::collections::HashMap;

struct Route<'r> {
    path: &'r str,
    data: &'r [u8],
}

fn serve<'r>(route_map: &'r HashMap<&'r str, &'r Route>) {
    for route in route_map.iter() {
        println!(
            "Path: {}, Route.path: {}, Data Length: {}",
            route.0,
            route.1.path,
            route.1.data.len()
        );
    }
}
