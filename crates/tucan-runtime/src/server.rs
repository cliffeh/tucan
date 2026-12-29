use std::{
    borrow::Cow,
    collections::HashMap,
    fmt,
    io::{self, BufRead, BufReader, Read, Write},
    net::{IpAddr, TcpListener, TcpStream},
    thread,
    time::{SystemTime, UNIX_EPOCH},
};

pub const DEFAULT_BIND_ADDR: &str = "127.0.0.1:8080";

pub struct Route<'r> {
    pub uri: Cow<'r, str>,
    pub status_code: Option<u16>,
    pub headers: &'r [(&'r str, &'r str)],
    pub data: Option<Cow<'r, [u8]>>,
}

pub fn create_route_map<'r>(routes: &'r [Route]) -> HashMap<&'r str, &'r Route<'r>> {
    let mut route_map = HashMap::with_capacity(routes.len());
    for route in routes {
        route_map.insert(route.uri.as_ref(), route);
    }
    route_map
}

/// Writes one line per route, sorted by URI: its status, URI, body size (if
/// it has a body) and headers, e.g. `301 /docs [Location: /docs/]`.
pub fn dump_routes(route_map: &HashMap<&str, &Route>, out: &mut impl Write) -> io::Result<()> {
    let mut uris: Vec<&str> = route_map.keys().copied().collect();
    uris.sort_unstable();

    for uri in uris {
        let route = route_map[uri];
        write!(out, "{} {}", route.status_code.unwrap_or(200), uri)?;
        if let Some(data) = &route.data {
            write!(out, " ({} bytes)", data.len())?;
        }
        for (name, value) in route.headers {
            write!(out, " [{}: {}]", name, value)?;
        }
        writeln!(out)?;
    }

    Ok(())
}

#[derive(Debug)]
struct Log {
    client_ip: IpAddr,
    timestamp: SystemTime,
    request_line: String,
    status_code: u16, // TODO consider an enum?
    response_size: Option<usize>,
}

impl Log {
    fn new(client_ip: IpAddr) -> Self {
        Log {
            client_ip,
            timestamp: SystemTime::now(),
            request_line: Default::default(),
            status_code: Default::default(),
            response_size: Default::default(),
        }
    }
}

/// Common Log Format, e.g.
/// `127.0.0.1 - - [29/Dec/2026:23:06:57 +0000] "GET / HTTP/1.1" 200 408`,
/// with `-` for whatever is missing (e.g. the request, if the client sent none).
impl fmt::Display for Log {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} - - [", self.client_ip)?;
        write_timestamp(f, self.timestamp)?;
        f.write_str("] \"")?;
        if self.request_line.is_empty() {
            f.write_str("-")?;
        } else {
            // NB escapes quotes and control characters, so a client can't
            // forge or break up log lines
            write!(f, "{}", self.request_line.escape_debug())?;
        }
        f.write_str("\" ")?;
        match self.status_code {
            0 => f.write_str("-")?,
            status_code => write!(f, "{}", status_code)?,
        }
        match self.response_size {
            Some(response_size) => write!(f, " {}", response_size),
            None => f.write_str(" -"),
        }
    }
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Writes `time` in UTC as e.g. `29/Dec/2026:23:06:57 +0000`.
fn write_timestamp(f: &mut fmt::Formatter, time: SystemTime) -> fmt::Result {
    let secs = time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let (days, secs_of_day) = (secs / 86400, secs % 86400);

    // converts days since 1970-01-01 to a date, per Howard Hinnant's
    // civil_from_days (https://howardhinnant.github.io/date_algorithms.html),
    // using years that start on March 1st so leap days come last
    let days = days + 719_468; // days since 0000-03-01
    let era = days / 146_097; // 400-year eras
    let day_of_era = days % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = (month_from_march + 2) % 12; // 0 for January
    let year = era * 400 + year_of_era + u64::from(month < 2);

    write!(
        f,
        "{:02}/{}/{}:{:02}:{:02}:{:02} +0000",
        day,
        MONTHS[month as usize],
        year,
        secs_of_day / 3600,
        secs_of_day / 60 % 60,
        secs_of_day % 60
    )
}

pub fn serve<'r>(route_map: &'r HashMap<&'r str, &'r Route>, bind_addr: &str) -> io::Result<()> {
    let listener = TcpListener::bind(bind_addr)?;
    // NB reports the actual address, e.g. the port chosen for "127.0.0.1:0"
    println!("listening on http://{}", listener.local_addr()?);

    thread::scope(|s| {
        for mut incoming in listener.incoming() {
            s.spawn(move || handle_incoming_client(&mut incoming, route_map));
        }
    });

    Ok(())
}

fn handle_incoming_client<'r>(
    incoming: &mut Result<TcpStream, io::Error>,
    route_map: &'r HashMap<&'r str, &'r Route>,
) {
    match incoming {
        Ok(stream) => match handle_tcp_stream(stream, route_map) {
            Ok(log) => println!("{}", log),
            Err(e) => eprintln!("{}", e),
        },
        // TODO print timestamp?
        Err(e) => eprintln!("{}", e),
    }
}

fn reason_phrase(status_code: u16) -> &'static str {
    match status_code {
        200 => "OK",
        301 => "Moved Permanently",
        302 => "Found",
        404 => "Not Found",
        _ => "",
    }
}

fn handle_tcp_stream<'r>(
    stream: &mut TcpStream,
    route_map: &'r HashMap<&'r str, &'r Route>,
) -> io::Result<Log> {
    let mut log = Log::new(stream.peer_addr()?.ip()); // timestamp: SystemTime::now()

    let mut request_line: String = String::new();
    {
        // NB 8kb seems like a reasonable limit for the request line and headers
        let mut reader = BufReader::new(&mut *stream).take(8192);
        if reader.read_line(&mut request_line)? == 0 {
            // EOF
            return Ok(log);
        };

        // read (and discard) the headers too: closing the connection with
        // unread data makes the OS reset it, which can lose our response
        let mut header = String::new();
        while reader.read_line(&mut header)? != 0 && !header.trim().is_empty() {
            header.clear();
        }
    }
    log.request_line = request_line.trim().into();

    let mut parts = request_line.split_whitespace();

    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        // TODO care about protocol?
        (Some(method), Some(target), Some(_protocol), None) => {
            match method {
                // TODO support other HTTP methods?
                "GET" => {
                    if let Some(route) = route_map.get(target) {
                        let status_code = route.status_code.unwrap_or(200);
                        log.status_code = status_code;
                        stream.write_all(
                            format!(
                                "HTTP/1.1 {} {}\r\n",
                                status_code,
                                reason_phrase(status_code)
                            )
                            .as_bytes(),
                        )?;

                        for (name, value) in route.headers {
                            stream.write_all(format!("{}: {}\r\n", name, value).as_bytes())?;
                        }

                        let data: &[u8] = route.data.as_deref().unwrap_or_default();
                        let response_size = data.len();
                        log.response_size = Some(response_size);
                        stream.write_all(
                            format!("Content-Length: {}\r\n", response_size).as_bytes(),
                        )?;

                        // TODO guess/write Content-Type

                        stream.write_all(b"\r\n")?;
                        stream.write_all(data)?;
                    } else {
                        log.status_code = 404;
                        stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")?;
                    }

                    Ok(log)
                }
                _ => {
                    log.status_code = 405;
                    stream.write_all(
                        b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n",
                    )?;

                    Ok(log)
                }
            }
        }
        _ => {
            log.status_code = 400;
            stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")?;

            Ok(log)
        }
    }
}

// NB kept in a separate file so the tests aren't embedded in generated sites
#[cfg(test)]
#[path = "server_tests.rs"]
mod tests;
