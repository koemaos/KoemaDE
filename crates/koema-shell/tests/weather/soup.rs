//! The HTTP client against a server of the test's own: what goes out, what comes back, and that
//! nothing waits on the main loop. Each test runs its own GLib main context, so they do not wait
//! for each other. The secure connection is not reachable from here; the test of the TLS backend
//! only says it is there.

use std::{
    cell::{Cell, RefCell},
    net::TcpListener,
    rc::Rc,
    time::{Duration, Instant},
};

use gio::prelude::*;
use glib::MainContext;
use koema_shell::weather::{
    fetch::{FetchError, Get, Outcome},
    system::soup::Client,
};

use crate::server::{Reply, Server};

/// Runs `test` with a main context of its own as the thread's.
pub fn in_a_loop<R>(test: impl FnOnce(&MainContext) -> R) -> R {
    let context = MainContext::new();
    context
        .with_thread_default(|| test(&context))
        .expect("the context is ours")
}

/// Runs `context` until `done` holds; fails after ten seconds.
pub fn until(context: &MainContext, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        context.iteration(false);
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// A client that goes straight to the server: the machine's proxy has no say in a test.
fn client() -> Client {
    Client::new().with_proxy(None)
}

/// Gets `url` and waits for the outcome.
fn fetch(context: &MainContext, client: &Client, url: &str) -> Outcome {
    let slot = Rc::new(RefCell::new(None));
    let put = slot.clone();
    client.get(
        url,
        &gio::Cancellable::new(),
        Box::new(move |outcome| *put.borrow_mut() = Some(outcome)),
    );
    until(context, "the answer", || slot.borrow().is_some());
    slot.take().unwrap()
}

#[test]
fn a_good_answer_comes_back_whole() {
    in_a_loop(|context| {
        let server = Server::always(r#"{"hello":"mundo"}"#);
        let body = fetch(context, &client(), &format!("{}/v1/forecast?a=1", server.base()));
        assert_eq!(body, Ok(br#"{"hello":"mundo"}"#.to_vec()));
        assert_eq!(server.count(), 1);
        assert_eq!(server.seen()[0].target, "/v1/forecast?a=1");
    });
}

#[test]
fn a_chunked_answer_comes_back_whole() {
    in_a_loop(|context| {
        let server = Server::start(|_, _| Reply::Chunked(r#"{"hello":"mundo"}"#.into()));
        let body = fetch(context, &client(), &format!("{}/x", server.base()));
        assert_eq!(body, Ok(br#"{"hello":"mundo"}"#.to_vec()));
    });
}

#[test]
fn only_the_headers_it_must_go_out() {
    in_a_loop(|context| {
        let server = Server::always("{}");
        fetch(context, &client(), &format!("{}/x", server.base())).unwrap();
        let request = &server.seen()[0];
        assert_eq!(request.method, "GET");
        let names: Vec<&str> = request.headers.iter().map(|(name, _)| name.as_str()).collect();
        // `Host`, the program's name, and the one libsoup always adds: nothing else, so no
        // cookie, no referrer, no language, no identifier, no `Accept-Encoding`
        let program = concat!("user-ag", "ent");
        for name in ["host", program, "connection"] {
            assert!(
                names.contains(&name),
                "{name} is missing in {names:?}\n{}",
                request.raw
            );
        }
        assert_eq!(names.len(), 3, "{names:?}\n{}", request.raw);
        // the program's name and version, and not libsoup's after it
        assert_eq!(
            request.header(program),
            Some(concat!("koema-shell/", env!("CARGO_PKG_VERSION")))
        );
        assert_eq!(
            request.header("host"),
            Some(format!("127.0.0.1:{}", server.port()).as_str())
        );
    });
}

#[test]
fn a_status_that_is_not_a_success_carries_its_code_and_the_wait_asked_for() {
    in_a_loop(|context| {
        let server = Server::start(|request, _| match request.target.as_str() {
            "/limit" => Reply::Status(429, Some(120)),
            "/limit-without" => Reply::Status(429, None),
            "/down" => Reply::Status(503, Some(7)),
            _ => Reply::Status(500, None),
        });
        let base = server.base();
        let code = |outcome| match outcome {
            Err(FetchError::Status { code, retry_after }) => (code, retry_after),
            other => panic!("not a status: {other:?}"),
        };
        assert_eq!(
            code(fetch(context, &client(), &format!("{base}/limit"))),
            (429, Some(Duration::from_secs(120)))
        );
        assert_eq!(
            code(fetch(context, &client(), &format!("{base}/limit-without"))),
            (429, None)
        );
        assert_eq!(
            code(fetch(context, &client(), &format!("{base}/down"))),
            (503, Some(Duration::from_secs(7)))
        );
        assert_eq!(
            code(fetch(context, &client(), &format!("{base}/other"))),
            (500, None)
        );
    });
}

#[test]
fn a_redirect_is_not_followed() {
    in_a_loop(|context| {
        let elsewhere = Server::always("{}");
        let target = format!("{}/stolen", elsewhere.base());
        let server = Server::start(move |_, _| Reply::Redirect(target.clone()));
        let outcome = fetch(context, &client(), &format!("{}/x?latitude=1", server.base()));
        assert!(
            matches!(outcome, Err(FetchError::Status { code: 302, .. })),
            "{outcome:?}"
        );
        assert_eq!(elsewhere.count(), 0, "what was asked went on to another address");
    });
}

#[test]
fn a_slow_answer_ends_at_the_deadline_and_the_loop_is_never_held() {
    in_a_loop(|context| {
        let server = Server::start(|_, _| Reply::Slow(Duration::from_secs(5), "{}".into()));
        let client = client().with_limits(Duration::from_millis(400), 1 << 20);
        let ticks = Rc::new(Cell::new(0u32));
        let counted = ticks.clone();
        // something else the loop has to do while the request waits
        let ticker = context.spawn_local(async move {
            loop {
                glib::timeout_future(Duration::from_millis(10)).await;
                counted.set(counted.get() + 1);
            }
        });
        let start = Instant::now();
        let outcome = fetch(context, &client, &format!("{}/x", server.base()));
        ticker.abort();
        assert_eq!(outcome, Err(FetchError::Timeout));
        assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
        assert!(
            ticks.get() >= 5,
            "the loop ran only {} times of the ~40 it had",
            ticks.get()
        );
    });
}

#[test]
fn a_server_that_drips_a_byte_at_a_time_still_ends_at_the_deadline() {
    in_a_loop(|context| {
        let server = Server::start(|_, _| Reply::Drip);
        let client = client().with_limits(Duration::from_millis(500), 1 << 20);
        let start = Instant::now();
        let outcome = fetch(context, &client, &format!("{}/x", server.base()));
        assert_eq!(outcome, Err(FetchError::Timeout));
        assert!(start.elapsed() < Duration::from_secs(4), "{:?}", start.elapsed());
    });
}

#[test]
fn a_cut_answer_is_an_error_and_never_a_short_body() {
    in_a_loop(|context| {
        let server = Server::start(|_, _| Reply::Cut);
        let outcome = fetch(context, &client(), &format!("{}/x", server.base()));
        assert!(matches!(outcome, Err(FetchError::Unreachable(_))), "{outcome:?}");
    });
}

#[test]
fn a_chunked_answer_cut_short_is_an_error_too() {
    in_a_loop(|context| {
        let server = Server::start(|_, _| Reply::CutChunked);
        let outcome = fetch(context, &client(), &format!("{}/x", server.base()));
        assert!(matches!(outcome, Err(FetchError::Unreachable(_))), "{outcome:?}");
    });
}

#[test]
fn a_connection_closed_without_a_word_is_an_error() {
    in_a_loop(|context| {
        let server = Server::start(|_, _| Reply::Close);
        let outcome = fetch(context, &client(), &format!("{}/x", server.base()));
        assert!(matches!(outcome, Err(FetchError::Unreachable(_))), "{outcome:?}");
    });
}

#[test]
fn nobody_listening_is_unreachable() {
    in_a_loop(|context| {
        // a port that was free a moment ago
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let outcome = fetch(context, &client(), &format!("http://127.0.0.1:{port}/x"));
        assert!(matches!(outcome, Err(FetchError::Unreachable(_))), "{outcome:?}");
    });
}

#[test]
fn an_address_that_is_not_one_is_unreachable_after_the_call_returns() {
    in_a_loop(|context| {
        let slot = Rc::new(RefCell::new(None));
        let put = slot.clone();
        client().get(
            "not a url",
            &gio::Cancellable::new(),
            Box::new(move |outcome| *put.borrow_mut() = Some(outcome)),
        );
        assert!(slot.borrow().is_none(), "answered before get returned");
        until(context, "the answer", || slot.borrow().is_some());
        assert!(matches!(slot.take().unwrap(), Err(FetchError::Unreachable(_))));
    });
}

#[test]
fn an_answer_over_the_limit_is_cut_off_and_not_kept() {
    in_a_loop(|context| {
        let server = Server::start(|_, _| Reply::Huge(3 << 20));
        let outcome = fetch(context, &client(), &format!("{}/x", server.base()));
        assert_eq!(outcome, Err(FetchError::TooBig));
    });
}

#[test]
fn an_answer_within_the_limit_is_kept() {
    in_a_loop(|context| {
        let server = Server::start(|_, _| Reply::Huge(300_000));
        let outcome = fetch(context, &client(), &format!("{}/x", server.base()));
        assert_eq!(outcome.map(|body| body.len()), Ok(300_000));
    });
}

#[test]
fn cancelling_ends_the_request_at_once_and_says_so() {
    in_a_loop(|context| {
        let server = Server::start(|_, _| Reply::Slow(Duration::from_secs(5), "{}".into()));
        let slot = Rc::new(RefCell::new(None));
        let put = slot.clone();
        let cancel = gio::Cancellable::new();
        client().get(
            &format!("{}/x", server.base()),
            &cancel,
            Box::new(move |outcome| *put.borrow_mut() = Some(outcome)),
        );
        // let the request go out
        until(context, "the request at the server", || server.count() == 1);
        let start = Instant::now();
        cancel.cancel();
        until(context, "the answer", || slot.borrow().is_some());
        assert_eq!(slot.take().unwrap(), Err(FetchError::Cancelled));
        assert!(start.elapsed() < Duration::from_secs(3), "{:?}", start.elapsed());
    });
}

#[test]
fn the_proxy_of_the_system_is_used_when_there_is_one() {
    in_a_loop(|context| {
        // a proxy that is the test's server: it is asked for the whole address
        let proxy = Server::always(r#"{"by":"proxy"}"#);
        let resolver: gio::SimpleProxyResolver = glib::Object::builder()
            .property("default-proxy", format!("http://127.0.0.1:{}", proxy.port()))
            .build();
        let client = Client::new().with_proxy(Some(resolver.upcast()));
        let body = fetch(
            context,
            &client,
            "http://api.open-meteo.invalid/v1/forecast?latitude=1",
        );
        assert_eq!(body, Ok(br#"{"by":"proxy"}"#.to_vec()));
        assert_eq!(
            proxy.seen()[0].target,
            "http://api.open-meteo.invalid/v1/forecast?latitude=1"
        );
    });
}

#[test]
fn the_system_has_a_secure_connection_to_offer() {
    // https: needs GIO's TLS backend (glib-networking); the package depends on it
    assert!(
        gio::TlsBackend::default().supports_tls(),
        "no TLS backend: glib-networking is not installed"
    );
}
