use std::collections::HashMap;

pub struct Route {
    path: &'static str,
    data: &'static [u8],
}

pub fn serve(route_map: &HashMap<&'static str, &'static Route>) {
    for route in route_map.iter() {
        println!(
            "Path: {}, Route.path: {}, Data Length: {}",
            route.0,
            route.1.path,
            route.1.data.len()
        );
    }
}
