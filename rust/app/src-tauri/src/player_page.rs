//! Serves the page that holds YouTube's player.
//!
//! It is separate from the app's window for two reasons. YouTube only plays in pages with a
//! web address, which the window has on no system but Windows and Android. And YouTube's
//! script, which comes from the internet, must not get at the app's commands.

/// The page's content type and text.
fn file(path: &str) -> Option<(&'static str, &'static str)> {
    match path {
        "/player.html" => Some((
            "text/html; charset=utf-8",
            include_str!("../player/player.html"),
        )),
        "/player.js" => Some((
            "text/javascript; charset=utf-8",
            include_str!("../player/player.js"),
        )),
        _ => None,
    }
}

/// YouTube needs to see where it is embedded, and nothing else may be loaded.
const HEADERS: [(&str, &str); 3] = [
    ("Referrer-Policy", "strict-origin-when-cross-origin"),
    (
        "Content-Security-Policy",
        "default-src 'none'; script-src 'self' https://www.youtube.com; \
         frame-src https://www.youtube.com; style-src 'unsafe-inline'",
    ),
    ("X-Content-Type-Options", "nosniff"),
];

#[cfg(desktop)]
pub use desktop::start;

#[cfg(desktop)]
mod desktop {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{Ipv4Addr, TcpListener, TcpStream};
    use std::time::Duration;

    use super::{HEADERS, file};

    const TIMEOUT: Duration = Duration::from_secs(5);
    /// Far more than a browser sends for these two files.
    const MAX_REQUEST: u64 = 32 * 1024;

    /// Serves the page to this computer only, for as long as the app runs. Returns its address.
    pub fn start() -> std::io::Result<String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                // A connection without a request must not hold up the others.
                std::thread::spawn(move || answer(stream));
            }
        });
        // YouTube turns down songs in pages at 127.0.0.1, but not at localhost.
        Ok(format!("http://localhost:{port}/player.html"))
    }

    fn answer(mut stream: TcpStream) -> std::io::Result<()> {
        stream.set_read_timeout(Some(TIMEOUT))?;
        stream.set_write_timeout(Some(TIMEOUT))?;
        let mut lines = BufReader::new(stream.try_clone()?.take(MAX_REQUEST)).lines();
        let request = lines.next().transpose()?.unwrap_or_default();
        // The rest has to be read, or closing the connection would cut off the answer.
        while lines
            .next()
            .transpose()?
            .is_some_and(|line| !line.is_empty())
        {}
        let path = request
            .strip_prefix("GET ")
            .and_then(|rest| rest.split([' ', '?']).next());
        let (status, (kind, text)) = match path.and_then(file) {
            Some(file) => ("200 OK", file),
            None => ("404 Not Found", ("text/plain", "")),
        };
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\n\
             Cache-Control: no-store\r\nConnection: close\r\n",
            text.len()
        )?;
        for (name, value) in HEADERS {
            write!(stream, "{name}: {value}\r\n")?;
        }
        write!(stream, "\r\n{text}")
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn ask(port: &str, request: &str) -> String {
            let mut stream = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connected");
            stream.write_all(request.as_bytes()).expect("sent");
            let mut answer = String::new();
            stream.read_to_string(&mut answer).expect("answered");
            answer
        }

        #[test]
        fn only_the_two_files_are_served() {
            let address = start().expect("started");
            let (host, _) = address.rsplit_once('/').expect("a path");
            let port = host.rsplit_once(':').expect("a port").1;
            // Connections that say nothing hold nobody up.
            let _silent = TcpStream::connect(format!("127.0.0.1:{port}")).expect("connected");
            let page = ask(port, "GET /player.html?muted HTTP/1.1\r\nHost: x\r\n\r\n");
            assert!(page.starts_with("HTTP/1.1 200 OK\r\n"), "{page}");
            assert!(page.contains("Content-Security-Policy: default-src 'none';"));
            // Git may give the file other line endings on Windows.
            assert!(page.trim_end().ends_with("</html>"));
            assert!(ask(port, "GET /player.js HTTP/1.1\r\n\r\n").contains("text/javascript"));
            for request in [
                "GET / HTTP/1.1\r\n\r\n",
                "GET /../Cargo.toml HTTP/1.1\r\n\r\n",
                "POST /player.html HTTP/1.1\r\n\r\n",
                "nonsense\r\n\r\n",
            ] {
                assert!(ask(port, request).starts_with("HTTP/1.1 404"), "{request}");
            }
        }
    }
}

/// Phones let the app answer for an address of its own, so nothing has to listen there.
#[cfg(mobile)]
pub const ADDRESS: &str = "http://player.localhost/player.html";

#[cfg(mobile)]
pub fn respond<R: tauri::Runtime>(
    _: tauri::UriSchemeContext<'_, R>,
    request: tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<&'static [u8]> {
    use tauri::http::{Response, StatusCode, header::CONTENT_TYPE};
    let Some((kind, text)) = file(request.uri().path()) else {
        let mut missing = Response::new(&[] as &[u8]);
        *missing.status_mut() = StatusCode::NOT_FOUND;
        return missing;
    };
    let mut answer = Response::builder().header(CONTENT_TYPE, kind);
    for (name, value) in HEADERS {
        answer = answer.header(name, value);
    }
    answer
        .body(text.as_bytes())
        .unwrap_or_else(|_| Response::new(&[]))
}
