use std::{collections::HashMap, thread};

struct Route<'r> {
    uri: &'r str,
    data: &'r [u8],
}

fn create_route_map<'r>(routes: &'r [Route]) -> HashMap<&'r str, &'r Route<'r>> {
    let mut route_map = HashMap::with_capacity(routes.len());
    for route in routes {
        route_map.insert(route.uri, route);
    }
    route_map
}

fn serve<'r>(route_map: &'r HashMap<&'r str, &'r Route>) {
    thread::scope(|s| {
        s.spawn(|| handle_client(route_map));
    });
}

// TODO make this actually respond to HTTP calls
fn handle_client<'r>(route_map: &'r HashMap<&'r str, &'r Route>) {
    for route in route_map.iter() {
        println!(
            "Path: {}, Route.path: {}, Data Length: {}",
            route.0,
            route.1.uri,
            route.1.data.len()
        );
    }
}
