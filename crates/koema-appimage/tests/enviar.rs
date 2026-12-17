//! The client's POST and its bounded reads: what goes out is the JSON given and the program's name,
//! a POST is never redirected, and an answer too big or too slow is refused.

use std::{
    io::{Read, Write},
    net::TcpListener,
    sync::mpsc,
    thread,
    time::Duration,
};

use koema_appimage::{Client, Error};

/// One request answered with `reply(request head)`; the whole request (head and body) is sent on
/// the channel.
fn serve_once(reply: impl FnOnce(&str) -> Vec<u8> + Send + 'static) -> (String, mpsc::Receiver<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let (send, got) = mpsc::channel();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = stream.read(&mut chunk).unwrap_or(0);
            buf.extend_from_slice(&chunk[..n]);
            let text = String::from_utf8_lossy(&buf).into_owned();
            if let Some(end) = text.find("\r\n\r\n") {
                let length = text[..end]
                    .lines()
                    .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap()))
                    .unwrap_or(0);
                if buf.len() >= end + 4 + length {
                    break;
                }
            }
            if n == 0 {
                break;
            }
        }
        let head = String::from_utf8_lossy(&buf).into_owned();
        let out = reply(&head);
        let _ = stream.write_all(&out);
        let _ = send.send(buf);
    });
    (address, got)
}

fn ok(body: &str) -> Vec<u8> {
    format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
}

fn client(address: &str) -> Client {
    Client::local([(address, address); 3])
}

#[test]
fn a_post_sends_the_json_and_only_the_program_name() {
    let (address, got) = serve_once(|_| ok("{\"success\":true}"));
    let cancel = gio::Cancellable::new();
    let body = serde_json::json!({"a": 1, "b": "ç"});
    let answer = client(&address).post_json(&format!("{address}/x/y"), &body, 1000, &cancel).unwrap();
    assert_eq!(answer, (200, b"{\"success\":true}".to_vec()));
    let request = String::from_utf8(got.recv().unwrap()).unwrap();
    assert!(request.starts_with("POST /x/y HTTP/1.1\r\n"), "{request}");
    let lower = request.to_ascii_lowercase();
    assert!(lower.contains("koema-loja") && !lower.contains("koema-loja/"), "{request}");
    assert!(lower.contains("content-type: application/json"), "{request}");
    assert!(!lower.contains("cookie") && !lower.contains("authorization"), "{request}");
    assert!(request.ends_with("{\"a\":1,\"b\":\"ç\"}"), "{request}");
}

#[test]
fn a_post_is_never_redirected() {
    let (address, _got) = serve_once(|_| b"HTTP/1.1 307 X\r\nConnection: close\r\nLocation: /other\r\nContent-Length: 0\r\n\r\n".to_vec());
    let cancel = gio::Cancellable::new();
    let result = client(&address).post_json(&format!("{address}/x"), &serde_json::json!({}), 1000, &cancel);
    assert!(matches!(result, Err(Error::BadAnswer)), "{result:?}");
}

#[test]
fn a_post_is_judged_like_a_get() {
    let cancel = gio::Cancellable::new();
    let post = |address: &str| Client::new().post_json(address, &serde_json::json!({}), 1000, &cancel);
    assert!(matches!(post("http://example.com/x"), Err(Error::NotHttps)));
    assert!(matches!(post(concat!("https://user:pw", "@example.com/x")), Err(Error::BadAddress)));
    assert!(matches!(post("https://127.0.0.1/x"), Err(Error::PrivateAddress)));
}

#[test]
fn an_answer_over_the_limit_is_refused_and_a_slow_one_gives_up() {
    let (address, _got) = serve_once(|_| ok(&"x".repeat(5000)));
    let cancel = gio::Cancellable::new();
    let result = client(&address).get_bytes(&format!("{address}/big"), 1000, &cancel);
    assert!(matches!(result, Err(Error::BadAnswer)), "{result:?}");

    // it promises a long body and drips a byte at a time
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut chunk = [0u8; 1024];
        let _ = stream.read(&mut chunk);
        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 100000\r\n\r\n");
        for _ in 0..100 {
            if stream.write_all(b"x").is_err() {
                return;
            }
            thread::sleep(Duration::from_millis(100));
        }
    });
    let started = std::time::Instant::now();
    let slow = client(&address).with_deadline(Duration::from_secs(1));
    let result = slow.get_bytes(&format!("{address}/slow"), 1 << 20, &cancel);
    assert!(matches!(result, Err(Error::Offline)), "{result:?}");
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_post_that_gets_400_gives_the_body_and_another_error_does_not() {
    let say = "{\"success\":false,\"msg\":\"why\"}";
    let (address, _got) = serve_once(move |_| format!("HTTP/1.1 400 X\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{say}", say.len()).into_bytes());
    let cancel = gio::Cancellable::new();
    let (status, body) = client(&address).post_json(&format!("{address}/x"), &serde_json::json!({}), 1000, &cancel).unwrap();
    assert_eq!((status, body), (400, say.as_bytes().to_vec()));
    let (address, _got) = serve_once(|_| b"HTTP/1.1 500 X\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_vec());
    let result = client(&address).post_json(&format!("{address}/x"), &serde_json::json!({}), 1000, &cancel);
    assert!(matches!(result, Err(Error::HttpStatus(500))), "{result:?}");
    // a GET's 400 stays an error
    let (address, _got) = serve_once(|_| b"HTTP/1.1 400 X\r\nConnection: close\r\nContent-Length: 0\r\n\r\n".to_vec());
    assert!(matches!(client(&address).get_bytes(&format!("{address}/x"), 10, &cancel), Err(Error::HttpStatus(400))));
}
