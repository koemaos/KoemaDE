//! A local HTTP server for the tests, standing in for the forges and the sites. It listens on
//! every loopback address, so `127.0.0.1`, `127.0.0.2`... are different "hosts" to the client.

use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex},
    thread,
};

#[derive(Clone, Default)]
pub struct Resp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Resp {
    pub fn ok(body: impl Into<Vec<u8>>) -> Self {
        Resp {
            status: 200,
            headers: vec![],
            body: body.into(),
        }
    }
    pub fn json(value: serde_json::Value) -> Self {
        Resp::ok(serde_json::to_vec(&value).unwrap())
    }
    pub fn redirect(to: &str) -> Self {
        Resp {
            status: 302,
            headers: vec![("Location".into(), to.into())],
            body: vec![],
        }
    }
    pub fn status(status: u16) -> Self {
        Resp {
            status,
            headers: vec![],
            body: vec![],
        }
    }
    pub fn header(mut self, k: &str, v: &str) -> Self {
        self.headers.push((k.into(), v.into()));
        self
    }
}

pub struct Server {
    pub port: u16,
    routes: Arc<Mutex<HashMap<String, Resp>>>,
    hits: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub fn start() -> Server {
        let listener = TcpListener::bind("0.0.0.0:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let routes: Arc<Mutex<HashMap<String, Resp>>> = Arc::default();
        let hits: Arc<Mutex<Vec<String>>> = Arc::default();
        let (r, h) = (routes.clone(), hits.clone());
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (r, h) = (r.clone(), h.clone());
                thread::spawn(move || serve(stream, &r, &h));
            }
        });
        Server { port, routes, hits }
    }

    pub fn set(&self, path: &str, resp: Resp) {
        self.routes.lock().unwrap().insert(path.to_string(), resp);
    }

    /// The paths requested so far (query included), in order.
    pub fn hits(&self) -> Vec<String> {
        self.hits.lock().unwrap().clone()
    }

    pub fn count(&self, path: &str) -> usize {
        self.hits().iter().filter(|p| p.as_str() == path).count()
    }

    /// `host` is `127.0.0.<n>`: an address of this server that is a different site to the client.
    pub fn url(&self, n: u8, path: &str) -> String {
        format!("http://127.0.0.{n}:{}{path}", self.port)
    }

    pub fn host(&self, n: u8) -> String {
        format!("127.0.0.{n}:{}", self.port)
    }
}

fn serve(mut stream: TcpStream, routes: &Mutex<HashMap<String, Resp>>, hits: &Mutex<Vec<String>>) {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 1024];
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let head = String::from_utf8_lossy(&buf);
    let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
    hits.lock().unwrap().push(path.clone());
    let resp = routes
        .lock()
        .unwrap()
        .get(&path)
        .cloned()
        .unwrap_or_else(|| Resp::status(404));
    let mut out = format!(
        "HTTP/1.1 {} X\r\nConnection: close\r\nContent-Length: {}\r\n",
        resp.status,
        resp.body.len()
    );
    for (k, v) in &resp.headers {
        out += &format!("{k}: {v}\r\n");
    }
    out += "\r\n";
    let _ = stream.write_all(out.as_bytes());
    let _ = stream.write_all(&resp.body);
}
