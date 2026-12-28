use std::{
    borrow::Cow,
    collections::HashMap,
    fmt::Display,
    io::{self, BufRead, BufReader, Read, Write},
    net::{IpAddr, TcpListener, TcpStream},
    thread,
    time::SystemTime,
};

const DEFAULT_BIND_ADDR: &str = "127.0.0.1:8080";

pub struct Route<'r> {
    pub uri: Cow<'r, str>,
    pub data: Cow<'r, [u8]>,
}

pub fn create_route_map<'r>(routes: &'r [Route]) -> HashMap<&'r str, &'r Route<'r>> {
    let mut route_map = HashMap::with_capacity(routes.len());
    for route in routes {
        route_map.insert(route.uri.as_ref(), route);
    }
    route_map
}

#[derive(Debug)]
struct Log<'l> {
    client_ip: IpAddr,
    identity: &'l str, // unused; always "-"
    user_id: &'l str,  // unused; always "-"
    timestamp: SystemTime,
    request_line: String,
    status_code: u16, // TODO consider an enum?
    response_size: Option<usize>,
}

impl<'l> Log<'l> {
    fn new(client_ip: IpAddr) -> Self {
        Log {
            client_ip,
            identity: "-",
            user_id: "-",
            timestamp: SystemTime::now(),
            request_line: Default::default(),
            status_code: Default::default(),
            response_size: Default::default(),
        }
    }
}

// impl<'l> Display for Log<'l> {
//     fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
//         // write!(f, "{} {} {}", self.client_ip, self.identity, self.user_id)
//         write!(f, "{}", self)
//     }
// }

// TODO this should probably return errors?
pub fn serve<'r>(route_map: &'r HashMap<&'r str, &'r Route>) {
    // TODO parameterize
    let bind_addr = DEFAULT_BIND_ADDR;
    // TODO handle error
    let listener = TcpListener::bind(bind_addr).unwrap();

    thread::scope(|s| {
        for mut incoming in listener.incoming() {
            s.spawn(move || handle_incoming_client(&mut incoming, route_map));
        }
    });
}

fn handle_incoming_client<'r>(
    incoming: &mut Result<TcpStream, io::Error>,
    route_map: &'r HashMap<&'r str, &'r Route>,
) {
    match incoming {
        Ok(stream) => match handle_client(stream, route_map) {
            Ok(log) => println!("{:?}", log),
            Err(e) => eprintln!("{}", e),
        },
        // TODO print timestamp?
        Err(e) => eprintln!("{}", e),
    }
}

fn handle_client<'r>(
    stream: &mut TcpStream,
    route_map: &'r HashMap<&'r str, &'r Route>,
) -> io::Result<Log<'r>> {
    let mut log = Log::new(stream.peer_addr()?.ip()); // timestamp: SystemTime::now()

    let buf_reader = BufReader::new(&mut *stream);
    let mut request_line: String = String::new();
    // NB 8kb seems like a reasonable limit for the request line
    if buf_reader.take(8192).read_line(&mut request_line)? == 0 {
        // EOF
        return Ok(log);
    };
    log.request_line = request_line.clone();

    let mut parts = request_line.split_whitespace();

    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        // TODO care about protocol?
        (Some(method), Some(target), Some(_protocol), None) => {
            match method {
                // TODO support other HTTP methods?
                "GET" => {
                    if let Some(route) = route_map.get(target) {
                        stream.write_all(b"HTTP/1.1 200 OK\r\n")?;
                        log.status_code = 200;

                        let response_size = route.data.len();
                        log.response_size = Some(response_size);
                        stream.write_all(b"Content-Length: ")?;
                        stream.write_all(format!("{}", response_size).as_bytes())?;
                        stream.write_all(b"\r\n")?;

                        // TODO guess/write Content-Type

                        stream.write_all(b"\r\n")?;
                        stream.write_all(&route.data)?;
                    } else {
                        log.status_code = 404;
                        stream.write_all(b"HTTP/1.1 404 Not Found\r\n")?;
                    }
                    Ok(log)
                }
                _ => {
                    stream.write_all(b"HTTP/1.1 405 Method Not Allowed\r\n")?;
                    log.status_code = 405;
                    Ok(log)
                }
            }
        }
        _ => {
            log.status_code = 400;
            stream.write_all(b"HTTP/1.1 400 Bad Request\r\n")?;
            Ok(log)
        }
    }
}
