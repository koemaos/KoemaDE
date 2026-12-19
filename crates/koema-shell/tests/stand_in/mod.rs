//! A web server of the test's own on a free port of 127.0.0.1, for the media Widget's tests: it
//! answers what the test says, and keeps every request it got, whole. Nothing here talks to the
//! internet; the Widget is pointed at it with `Net::to`.

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

#[derive(Debug, Clone)]
pub struct Seen {
    pub raw: String,
    /// The path with its query, as asked.
    pub target: String,
    /// Header names (lower case) and values, in the order sent.
    pub headers: Vec<(String, String)>,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        (self.headers.iter()).find(|(h, _)| h == name).map(|(_, v)| v.as_str())
    }
    pub fn path(&self) -> &str {
        self.target.split('?').next().unwrap()
    }
    /// The query's pairs, as sent (not decoded).
    pub fn query(&self) -> Vec<(String, String)> {
        let Some((_, query)) = self.target.split_once('?') else { return Vec::new() };
        (query.split('&'))
            .filter_map(|pair| pair.split_once('='))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    }
}

#[derive(Debug, Clone)]
pub enum Reply {
    /// 200 with this type and body.
    Body(&'static str, Vec<u8>),
    /// This status with an empty JSON body.
    Status(u16),
    /// 302 to this address.
    Redirect(String),
    /// Waits, then answers as `Body` does.
    Slow(Duration, &'static str, Vec<u8>),
    /// A 200 that says it has this many bytes and sends them as they are asked, a few at a time.
    Huge(usize),
}

type Handler = dyn Fn(&Seen, usize) -> Reply + Send + Sync;

pub struct Server {
    port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
    stop: Arc<AtomicBool>,
}

impl Server {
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
                let (handler, seen) = (handler.clone(), accepted.clone());
                thread::spawn(move || serve(stream, &*handler, &seen));
            }
        });
        Self { port, seen, stop }
    }

    /// `127.0.0.1:<port>`, what `Net::to` takes.
    pub fn target(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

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
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }
}

fn serve(mut stream: TcpStream, handler: &Handler, seen: &Mutex<Vec<Seen>>) {
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 1024];
    while !bytes.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
        }
    }
    let raw = String::from_utf8_lossy(&bytes).into_owned();
    let mut lines = raw.split("\r\n");
    let target = lines.next().unwrap_or_default().split(' ').nth(1).unwrap_or_default().to_owned();
    let headers = (lines.filter_map(|l| l.split_once(':')))
        .map(|(n, v)| (n.to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let request = Seen { raw, target, headers };
    let number = {
        let mut seen = seen.lock().unwrap();
        seen.push(request.clone());
        seen.len() - 1
    };
    let head = |status: &str, ctype: &str, extra: &str, length: usize| {
        format!("HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\n{extra}Content-Length: {length}\r\nConnection: close\r\n\r\n")
    };
    let _ = match handler(&request, number) {
        Reply::Body(ctype, body) => {
            stream.write_all(&[head("200 OK", ctype, "", body.len()).as_bytes(), &body].concat())
        }
        Reply::Status(code) => stream.write_all(head(&format!("{code} No"), "application/json", "", 2).as_bytes()).and_then(|_| stream.write_all(b"{}")),
        Reply::Redirect(to) => {
            stream.write_all(head("302 Found", "text/plain", &format!("Location: {to}\r\n"), 0).as_bytes())
        }
        Reply::Slow(wait, ctype, body) => {
            thread::sleep(wait);
            stream.write_all(&[head("200 OK", ctype, "", body.len()).as_bytes(), &body].concat())
        }
        Reply::Huge(size) => {
            let _ = stream.write_all(head("200 OK", "image/png", "", size).as_bytes());
            let block = vec![0u8; 8192];
            let mut left = size;
            while left > 0 && stream.write_all(&block[..block.len().min(left)]).is_ok() {
                left -= block.len().min(left);
            }
            Ok(())
        }
    };
}
