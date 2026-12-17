//! A local HTTP server for the tests of what goes by the network: it records every request whole
//! and answers by "METHOD path". Nothing here, and no test, talks to a real server.
#![allow(dead_code)]

use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

#[derive(Clone, Debug)]
pub struct Request {
    pub method: String,
    pub path: String,
    /// The request line and the headers, lower-cased.
    pub head: String,
    pub body: Vec<u8>,
}

impl Request {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap()
    }
}

#[derive(Clone)]
pub enum Reply {
    Body(u16, Vec<u8>),
    /// Zeros with no end.
    Endless,
    /// One byte every 100 ms, with a length that promises thousands.
    Dribble,
}

impl Reply {
    pub fn json(value: serde_json::Value) -> Self {
        Reply::Body(200, serde_json::to_vec(&value).unwrap())
    }
}

pub struct Server {
    pub address: String,
    seen: Arc<Mutex<Vec<Request>>>,
    routes: Arc<Mutex<HashMap<String, Reply>>>,
}

impl Server {
    pub fn start() -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let seen: Arc<Mutex<Vec<Request>>> = Arc::default();
        let routes: Arc<Mutex<HashMap<String, Reply>>> = Arc::default();
        let (s, r) = (seen.clone(), routes.clone());
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (s, r) = (s.clone(), r.clone());
                thread::spawn(move || serve(stream, &s, &r));
            }
        });
        Server { address, seen, routes }
    }

    /// `route` is `"POST /fetch"`: the method and the path with its query.
    pub fn set(&self, route: &str, reply: Reply) {
        self.routes.lock().unwrap().insert(route.to_owned(), reply);
    }

    pub fn requests(&self) -> Vec<Request> {
        self.seen.lock().unwrap().clone()
    }

    pub fn count(&self) -> usize {
        self.requests().len()
    }

    /// A client for this server and nothing else.
    pub fn client(&self) -> koema_appimage::Client {
        koema_appimage::Client::local([(self.address.trim_start_matches("http://"), self.address.as_str()); 3])
    }
}

fn serve(mut stream: TcpStream, seen: &Mutex<Vec<Request>>, routes: &Mutex<HashMap<String, Reply>>) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let (head_end, length) = loop {
        let n = stream.read(&mut chunk).unwrap_or(0);
        buf.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&buf).to_ascii_lowercase();
        if let Some(end) = text.find("\r\n\r\n") {
            let length = text[..end]
                .lines()
                .find_map(|l| l.strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)))
                .unwrap_or(0);
            if buf.len() >= end + 4 + length {
                break (end, length);
            }
        }
        if n == 0 {
            return;
        }
    };
    let head = String::from_utf8_lossy(&buf[..head_end]).to_ascii_lowercase();
    let line = String::from_utf8_lossy(&buf).lines().next().unwrap_or_default().to_owned();
    let mut words = line.split_whitespace();
    let (method, path) = (words.next().unwrap_or_default().to_owned(), words.next().unwrap_or_default().to_owned());
    let request = Request { method: method.clone(), path: path.clone(), head, body: buf[head_end + 4..head_end + 4 + length].to_vec() };
    seen.lock().unwrap().push(request);
    let reply = routes.lock().unwrap().get(&format!("{method} {path}")).cloned().unwrap_or(Reply::Body(404, Vec::new()));
    match reply {
        Reply::Body(status, body) => {
            let head = format!("HTTP/1.1 {status} X\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
        Reply::Endless => {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n");
            let zeros = [b' '; 65536];
            while stream.write_all(&zeros).is_ok() {}
        }
        Reply::Dribble => {
            let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 100000\r\n\r\n");
            for _ in 0..100 {
                if stream.write_all(b" ").is_err() {
                    return;
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
    }
}
