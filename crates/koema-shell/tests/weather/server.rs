//! A web server of the test's own, on a free port of 127.0.0.1: it says what the test tells it
//! (recorded answers, slow ones, broken ones, 429, 500) and keeps every request it got, whole, so
//! a test can count them and read their headers. Nothing here talks to the internet.

use std::{
    io::{Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

/// One request as the server read it.
#[derive(Debug, Clone)]
pub struct Seen {
    /// The request line and the headers, as sent.
    pub raw: String,
    /// `GET`.
    pub method: String,
    /// The path with its query, as asked.
    pub target: String,
    /// The header names (lower case) and values, in the order sent.
    pub headers: Vec<(String, String)>,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header == name)
            .map(|(_, value)| value.as_str())
    }

    /// The value of a query parameter, as sent (not decoded).
    pub fn param(&self, name: &str) -> Option<String> {
        let query = self.target.split_once('?')?.1;
        query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.to_owned())
    }
}

/// What the server does with a request.
#[derive(Debug, Clone)]
pub enum Reply {
    /// 200 with this JSON.
    Json(String),
    /// This status, with `Retry-After` when given, and a short body.
    Status(u16, Option<u64>),
    /// Waits, then answers 200 with this JSON.
    Slow(Duration, String),
    /// Starts a 200 and sends a byte every so often for as long as it is let: never silent for
    /// long, never finishing.
    Drip,
    /// A 200 that says it has a thousand bytes, sends ten and closes.
    Cut,
    /// 200 with this JSON in chunks, as the forecast service sends it.
    Chunked(String),
    /// A chunked 200 that sends a chunk of ten bytes and closes without the last chunk.
    CutChunked,
    /// A 200 with this many bytes of body.
    Huge(usize),
    /// Closes the connection without a word.
    Close,
    /// 302 to this address.
    Redirect(String),
}

type Handler = dyn Fn(&Seen, usize) -> Reply + Send + Sync;

pub struct Server {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
    stop: Arc<AtomicBool>,
}

impl Server {
    /// `handler` gets each request and its number (from 0), and says what to do.
    pub fn start(handler: impl Fn(&Seen, usize) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let handler: Arc<Handler> = Arc::new(handler);
        let (accepted, halted) = (seen.clone(), stop.clone());
        thread::spawn(move || {
            for stream in listener.incoming() {
                if halted.load(Ordering::SeqCst) {
                    break;
                }
                let Ok(stream) = stream else { continue };
                let (handler, seen, halted) = (handler.clone(), accepted.clone(), halted.clone());
                thread::spawn(move || serve(stream, &*handler, &seen, &halted));
            }
        });
        Self { port, seen, stop }
    }

    /// Always the same JSON.
    pub fn always(json: &str) -> Self {
        let json = json.to_owned();
        Self::start(move |_, _| Reply::Json(json.clone()))
    }

    /// `http://127.0.0.1:<port>`.
    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// How many requests it got.
    pub fn count(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // the accepting thread is waiting for one more connection
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn read_request(stream: &mut TcpStream) -> Option<String> {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 1024];
    while !bytes.windows(4).any(|window| window == b"\r\n\r\n") {
        let size = stream.read(&mut chunk).ok()?;
        if size == 0 {
            return None;
        }
        bytes.extend_from_slice(&chunk[..size]);
        if bytes.len() > 64 * 1024 {
            return None;
        }
    }
    String::from_utf8(bytes).ok()
}

fn serve(mut stream: TcpStream, handler: &Handler, seen: &Mutex<Vec<Seen>>, halted: &AtomicBool) {
    let Some(raw) = read_request(&mut stream) else {
        return;
    };
    let mut lines = raw.split("\r\n");
    let mut first = lines.next().unwrap_or_default().split(' ');
    let (method, target) = (
        first.next().unwrap_or_default().to_owned(),
        first.next().unwrap_or_default().to_owned(),
    );
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let request = Seen {
        raw,
        method,
        target,
        headers,
    };
    let number = {
        let mut seen = seen.lock().unwrap();
        seen.push(request.clone());
        seen.len() - 1
    };
    let reply = handler(&request, number);
    let head = |status: &str, extra: &str, length: usize| {
        format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json; charset=utf-8\r\n{extra}Content-Length: {length}\r\nConnection: close\r\n\r\n"
        )
    };
    let _ = match reply {
        Reply::Json(body) => stream.write_all((head("200 OK", "", body.len()) + &body).as_bytes()),
        Reply::Status(code, retry_after) => {
            let body = r#"{"error":true,"reason":"no"}"#;
            let extra = retry_after.map_or(String::new(), |seconds| format!("Retry-After: {seconds}\r\n"));
            stream.write_all((head(&format!("{code} Whatever"), &extra, body.len()) + body).as_bytes())
        }
        Reply::Slow(wait, body) => {
            thread::sleep(wait);
            stream.write_all((head("200 OK", "", body.len()) + &body).as_bytes())
        }
        Reply::Drip => {
            let _ = stream.write_all(head("200 OK", "", 1_000_000).as_bytes());
            while !halted.load(Ordering::SeqCst) {
                if stream.write_all(b" ").is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
            Ok(())
        }
        Reply::Cut => stream.write_all((head("200 OK", "", 1000) + "0123456789").as_bytes()),
        Reply::Chunked(body) => {
            let (first, second) = body.split_at(body.len() / 2);
            stream.write_all(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{first}\r\n{:x}\r\n{second}\r\n0\r\n\r\n",
                    first.len(),
                    second.len()
                )
                .as_bytes(),
            )
        }
        Reply::CutChunked => stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\na\r\n0123456789\r\n",
        ),
        Reply::Huge(size) => {
            let _ = stream.write_all(head("200 OK", "", size).as_bytes());
            let block = vec![b' '; 8192];
            let mut left = size;
            let mut result = Ok(());
            while left > 0 && result.is_ok() {
                let part = left.min(block.len());
                result = stream.write_all(&block[..part]);
                left -= part;
            }
            result
        }
        Reply::Close => Ok(()),
        Reply::Redirect(to) => stream.write_all(head("302 Found", &format!("Location: {to}\r\n"), 0).as_bytes()),
    };
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Both);
}
