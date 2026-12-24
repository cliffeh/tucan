use std::{borrow::Cow, collections::HashMap, thread};

struct Route<'r> {
    uri: Cow<'r, str>,
    data: Cow<'r, [u8]>,
}

fn create_route_map<'r>(routes: &'r [Route]) -> HashMap<&'r str, &'r Route<'r>> {
    let mut route_map = HashMap::with_capacity(routes.len());
    for route in routes {
        route_map.insert(route.uri.as_ref(), route);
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
    for (uri, route) in route_map.iter() {
        println!(
            "URI: {}, Route.uri: {}, Data Length: {}",
            uri,
            route.uri,
            route.data.len()
        );
    }
}
