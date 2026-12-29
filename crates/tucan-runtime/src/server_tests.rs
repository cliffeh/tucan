use super::*;
use std::net::Shutdown;
use std::time::Duration;

const PAGE: &[u8] = b"<h1>hello</h1>";

fn routes() -> Vec<Route<'static>> {
    vec![
        Route {
            uri: Cow::Borrowed("/page.html"),
            status_code: Some(200),
            headers: &[],
            data: Some(Cow::Borrowed(PAGE)),
        },
        Route {
            uri: Cow::Borrowed("/default-status"),
            status_code: None,
            headers: &[],
            data: Some(Cow::Borrowed(b"ok")),
        },
        Route {
            uri: Cow::Borrowed("/foo"),
            status_code: Some(301),
            headers: &[("Location", "/foo/")],
            data: None,
        },
        Route {
            uri: Cow::Borrowed("/multi"),
            status_code: Some(200),
            headers: &[("X-One", "1"), ("X-Two", "2")],
            data: Some(Cow::Borrowed(b"")),
        },
    ]
}

/// Sends `raw` to `handle_tcp_stream` over a real loopback socket and returns
/// the server's log entry along with everything the client received.
fn request(route_map: &HashMap<&str, &Route>, raw: &[u8]) -> (Log, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let raw = raw.to_vec();

    let client = thread::spawn(move || {
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.write_all(&raw).unwrap();
        stream.shutdown(Shutdown::Write).unwrap();
        let mut response = Vec::new();
        stream.read_to_end(&mut response).unwrap();
        String::from_utf8(response).unwrap()
    });

    let (mut stream, _) = listener.accept().unwrap();
    let log = handle_tcp_stream(&mut stream, route_map).unwrap();
    drop(stream);

    (log, client.join().unwrap())
}

fn get(path: &str) -> (Log, String) {
    let routes = routes();
    let route_map = create_route_map(&routes);
    request(&route_map, format!("GET {} HTTP/1.1\r\n", path).as_bytes())
}

// --- create_route_map ---

#[test]
fn route_map_indexes_routes_by_uri() {
    let routes = routes();
    let route_map = create_route_map(&routes);

    assert_eq!(route_map.len(), routes.len());
    for route in &routes {
        assert!(std::ptr::eq(route_map[route.uri.as_ref()], route));
    }
}

#[test]
fn route_map_of_no_routes_is_empty() {
    assert!(create_route_map(&[]).is_empty());
}

#[test]
fn route_map_last_duplicate_uri_wins() {
    let routes = [
        Route {
            uri: Cow::Borrowed("/dup"),
            status_code: Some(200),
            headers: &[],
            data: None,
        },
        Route {
            uri: Cow::Borrowed("/dup"),
            status_code: Some(301),
            headers: &[],
            data: None,
        },
    ];
    let route_map = create_route_map(&routes);

    assert_eq!(route_map.len(), 1);
    assert_eq!(route_map["/dup"].status_code, Some(301));
}

// --- dump_routes ---

#[test]
fn dump_lists_routes_sorted_by_uri() {
    let routes = routes();
    let route_map = create_route_map(&routes);
    let mut out = Vec::new();
    dump_routes(&route_map, &mut out).unwrap();

    assert_eq!(
        String::from_utf8(out).unwrap(),
        "200 /default-status (2 bytes)\n\
         301 /foo [Location: /foo/]\n\
         200 /multi (0 bytes) [X-One: 1] [X-Two: 2]\n\
         200 /page.html (14 bytes)\n"
    );
}

#[test]
fn dump_of_no_routes_is_empty() {
    let mut out = Vec::new();
    dump_routes(&create_route_map(&[]), &mut out).unwrap();
    assert!(out.is_empty());
}

// --- reason_phrase ---

#[test]
fn reason_phrases() {
    assert_eq!(reason_phrase(200), "OK");
    assert_eq!(reason_phrase(301), "Moved Permanently");
    assert_eq!(reason_phrase(302), "Found");
    assert_eq!(reason_phrase(404), "Not Found");
    assert_eq!(reason_phrase(418), "");
}

// --- handle_tcp_stream: successful responses ---

#[test]
fn get_serves_file() {
    let (log, response) = get("/page.html");

    assert_eq!(
        response,
        "HTTP/1.1 200 OK\r\nContent-Length: 14\r\n\r\n<h1>hello</h1>"
    );
    assert_eq!(log.status_code, 200);
    assert_eq!(log.response_size, Some(PAGE.len()));
    assert_eq!(log.request_line, "GET /page.html HTTP/1.1");
}

#[test]
fn missing_status_code_defaults_to_200() {
    let (log, response) = get("/default-status");

    assert_eq!(response, "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
    assert_eq!(log.status_code, 200);
}

#[test]
fn redirect_sends_location_and_empty_body() {
    let (log, response) = get("/foo");

    assert_eq!(
        response,
        "HTTP/1.1 301 Moved Permanently\r\nLocation: /foo/\r\nContent-Length: 0\r\n\r\n"
    );
    assert_eq!(log.status_code, 301);
    assert_eq!(log.response_size, Some(0));
}

#[test]
fn route_headers_are_sent_in_order() {
    let (_, response) = get("/multi");

    assert_eq!(
        response,
        "HTTP/1.1 200 OK\r\nX-One: 1\r\nX-Two: 2\r\nContent-Length: 0\r\n\r\n"
    );
}

#[test]
fn request_headers_after_request_line_are_ignored() {
    let routes = routes();
    let route_map = create_route_map(&routes);
    let (log, response) = request(
        &route_map,
        b"GET /page.html HTTP/1.1\r\nHost: localhost\r\nAccept: */*\r\n\r\n",
    );

    assert_eq!(log.status_code, 200);
    assert!(response.ends_with("\r\n\r\n<h1>hello</h1>"));
}

#[test]
fn bare_newline_line_ending_is_accepted() {
    let routes = routes();
    let route_map = create_route_map(&routes);
    let (log, _) = request(&route_map, b"GET /page.html HTTP/1.1\n");

    assert_eq!(log.status_code, 200);
    assert_eq!(log.request_line, "GET /page.html HTTP/1.1");
}

// --- handle_tcp_stream: error responses ---

#[test]
fn unknown_path_is_404() {
    let (log, response) = get("/nope");

    assert_eq!(
        response,
        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n"
    );
    assert_eq!(log.status_code, 404);
    assert_eq!(log.response_size, None);
}

#[test]
fn paths_are_case_sensitive() {
    assert_eq!(get("/PAGE.HTML").0.status_code, 404);
}

#[test]
fn query_string_is_part_of_the_lookup() {
    // documents current behavior: query strings aren't stripped before lookup
    assert_eq!(get("/page.html?x=1").0.status_code, 404);
}

#[test]
fn non_get_method_is_405() {
    let routes = routes();
    let route_map = create_route_map(&routes);

    for method in ["POST", "PUT", "DELETE", "HEAD", "get"] {
        let (log, response) = request(
            &route_map,
            format!("{} /page.html HTTP/1.1\r\n", method).as_bytes(),
        );
        assert_eq!(
            response, "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n",
            "method {}",
            method
        );
        assert_eq!(log.status_code, 405);
    }
}

#[test]
fn malformed_request_line_is_400() {
    let routes = routes();
    let route_map = create_route_map(&routes);

    for raw in [
        "\r\n",
        "GET\r\n",
        "GET /page.html\r\n",
        "GET /page.html HTTP/1.1 extra\r\n",
    ] {
        let (log, response) = request(&route_map, raw.as_bytes());
        assert_eq!(
            response, "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n",
            "request {:?}",
            raw
        );
        assert_eq!(log.status_code, 400);
    }
}

#[test]
fn closed_connection_sends_nothing() {
    let routes = routes();
    let route_map = create_route_map(&routes);
    let (log, response) = request(&route_map, b"");

    assert_eq!(response, "");
    assert_eq!(log.status_code, 0);
    assert_eq!(log.request_line, "");
}

// --- log format ---

/// A log entry for `request_line` from 127.0.0.1, `secs` after the epoch.
fn log_at(secs: u64, request_line: &str, status_code: u16, response_size: Option<usize>) -> Log {
    Log {
        client_ip: IpAddr::from([127, 0, 0, 1]),
        timestamp: UNIX_EPOCH + Duration::from_secs(secs),
        request_line: request_line.into(),
        status_code,
        response_size,
    }
}

#[test]
fn log_uses_common_log_format() {
    let log = log_at(1798585617, "GET / HTTP/1.1", 200, Some(408));
    assert_eq!(
        log.to_string(),
        r#"127.0.0.1 - - [29/Dec/2026:23:06:57 +0000] "GET / HTTP/1.1" 200 408"#
    );
}

#[test]
fn log_shows_missing_values_as_dashes() {
    let not_found = log_at(0, "GET /nope HTTP/1.1", 404, None);
    assert_eq!(
        not_found.to_string(),
        r#"127.0.0.1 - - [01/Jan/1970:00:00:00 +0000] "GET /nope HTTP/1.1" 404 -"#
    );

    // a client that closed the connection without sending a request
    let no_request = log_at(0, "", 0, None);
    assert_eq!(
        no_request.to_string(),
        r#"127.0.0.1 - - [01/Jan/1970:00:00:00 +0000] "-" - -"#
    );
}

#[test]
fn log_shows_ipv6_clients() {
    let mut log = log_at(0, "GET / HTTP/1.1", 200, Some(0));
    log.client_ip = IpAddr::from([0, 0, 0, 0, 0, 0, 0, 1]);
    assert!(log.to_string().starts_with("::1 - - ["));
}

#[test]
fn log_escapes_request_line() {
    let log = log_at(0, "GET /\"a\\b\"\x1b[31m\tc HTTP/1.1", 400, Some(0));
    assert_eq!(
        log.to_string(),
        r#"127.0.0.1 - - [01/Jan/1970:00:00:00 +0000] "GET /\"a\\b\"\u{1b}[31m\tc HTTP/1.1" 400 0"#
    );
}

#[test]
fn log_timestamps_are_utc_dates() {
    // (seconds since the epoch, expected timestamp), checked against Python's
    // datetime.fromtimestamp(secs, timezone.utc)
    for (secs, expected) in [
        (0, "01/Jan/1970:00:00:00"),
        (951782400, "29/Feb/2000:00:00:00"), // leap day in a leap century
        (951868799, "29/Feb/2000:23:59:59"),
        (4102444799, "31/Dec/2099:23:59:59"), // end of a year
        (4107542400, "01/Mar/2100:00:00:00"), // 2100 isn't a leap year
        (253402300799, "31/Dec/9999:23:59:59"),
    ] {
        let log = log_at(secs, "GET / HTTP/1.1", 200, Some(0));
        let expected = format!("[{} +0000]", expected);
        assert!(
            log.to_string().contains(&expected),
            "{} gave {}, expected {}",
            secs,
            log,
            expected
        );
    }
}

#[test]
fn log_timestamps_before_the_epoch_show_the_epoch() {
    let mut log = log_at(0, "GET / HTTP/1.1", 200, Some(0));
    log.timestamp = UNIX_EPOCH - Duration::from_secs(1);
    assert!(log.to_string().contains("[01/Jan/1970:00:00:00 +0000]"));
}
