//! The HTTP client: libsoup 3 on GLib's main loop. HTTPS, the certificates and the proxy are the
//! system's (GIO's TLS backend and proxy resolver), so the Shell carries no TLS library and a
//! person's proxy settings apply. A request never blocks the loop: it is asynchronous, with a
//! deadline of its own and a limit on the size of the answer.
//!
//! What goes out is the request line, `Host`, the program's name and version, and the
//! `Accept-Encoding` and `Connection` headers libsoup always adds: no cookie, no referrer, no
//! identifier, nothing from the machine or the person. A redirect is not followed, so the
//! address asked for is the only one that ever gets the coordinates or the typed name.
//!
//! One session is made for each request, on the thread's main context at that moment, and goes
//! with it: nothing is kept between two requests, no connection, cookie or cache.

use std::{cell::Cell, rc::Rc, time::Duration};

use gio::prelude::*;
use soup::prelude::*;

use super::super::fetch::{FetchError, Get, Outcome};

/// How long a request may take from start to its last byte. libsoup's own timeout counts the
/// silence between two reads, which a server that sends a byte now and then never exceeds.
pub const DEADLINE: Duration = Duration::from_secs(20);

/// The biggest answer read: the forecast and the list of cities are a few kilobytes.
pub const MAX_BODY: usize = 1 << 20;

/// The longest wait a server may ask for with `Retry-After` that is believed.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(24 * 3600);

/// Which proxy a request goes through.
#[derive(Clone)]
enum Proxy {
    /// The one the system says for the address (GIO's default resolver).
    System,
    /// The given resolver, or none at all.
    Chosen(Option<gio::ProxyResolver>),
}

/// The client. Cheap to make; keep it as long as the weather runs.
#[derive(Clone)]
pub struct Client {
    proxy: Proxy,
    deadline: Duration,
    max_body: usize,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    /// Through the system's proxy, with the deadline and the size limit above.
    pub fn new() -> Self {
        Self {
            proxy: Proxy::System,
            deadline: DEADLINE,
            max_body: MAX_BODY,
        }
    }

    /// Through `resolver` instead of the system's, or straight to the server with `None`.
    pub fn with_proxy(mut self, resolver: Option<gio::ProxyResolver>) -> Self {
        self.proxy = Proxy::Chosen(resolver);
        self
    }

    /// With another deadline and size limit.
    pub fn with_limits(mut self, deadline: Duration, max_body: usize) -> Self {
        self.deadline = deadline;
        self.max_body = max_body;
        self
    }

    fn session(&self) -> soup::Session {
        let session = soup::Session::new();
        session.set_user_agent(concat!("koema-shell/", env!("CARGO_PKG_VERSION")));
        // the silence allowed between two reads; the deadline is the total
        session.set_timeout(15);
        // the answers are a few kilobytes: no `Accept-Encoding`, so the bytes read are the bytes
        // the server counted in its `Content-Length`, which is how a cut-short answer is told
        session.remove_feature_by_type(soup::ContentDecoder::static_type());
        if let Proxy::Chosen(resolver) = &self.proxy {
            session.set_proxy_resolver(resolver.as_ref());
        }
        session
    }
}

/// Whether `received` bytes are all the answer, as far as its headers say: no `Content-Length`
/// (a chunked answer, whose end libsoup checks itself) or one that `received` matches.
fn complete(message: &soup::Message, received: usize) -> bool {
    message.response_headers().is_none_or(|headers| {
        // a chunked answer has no length to count (libsoup says 0 then)
        headers.encoding() != soup::Encoding::ContentLength || headers.content_length() as usize == received
    })
}

/// The wait in a `Retry-After` header that says whole seconds; the date form is not read.
fn retry_after(text: &str) -> Option<Duration> {
    let seconds = text.trim().parse::<u64>().ok()?;
    Some(Duration::from_secs(seconds).min(MAX_RETRY_AFTER))
}

impl Get for Client {
    fn get(&self, url: &str, cancel: &gio::Cancellable, done: Box<dyn FnOnce(Outcome)>) {
        let message = match soup::Message::new("GET", url) {
            Ok(message) => message,
            Err(error) => {
                // the callback never runs before this call returns
                let reason = error.to_string();
                glib::MainContext::ref_thread_default().spawn_local(async move {
                    done(Err(FetchError::Unreachable(reason)));
                });
                return;
            }
        };
        message.set_flags(soup::MessageFlags::NO_REDIRECT);
        let session = self.session();

        // the request's own cancellable: the caller's, the deadline's and the size limit's
        let own = gio::Cancellable::new();
        let timed_out = Rc::new(Cell::new(false));
        let too_big = Rc::new(Cell::new(false));
        let received = Rc::new(Cell::new(0usize));
        let (max_body, limit_stop) = (self.max_body, own.clone());
        let limit = too_big.clone();
        message.connect_got_body_data(move |_, size| {
            received.set(received.get() + size as usize);
            if received.get() > max_body {
                limit.set(true);
                limit_stop.cancel();
            }
        });
        // on the thread's own main context, as the session's work is
        let timer = {
            let (own, timed_out, deadline) = (own.clone(), timed_out.clone(), self.deadline);
            glib::MainContext::ref_thread_default().spawn_local(async move {
                glib::timeout_future(deadline).await;
                timed_out.set(true);
                own.cancel();
            })
        };
        let callers = {
            let own = own.clone();
            cancel.connect_cancelled_local(move |_| own.cancel())
        };

        let (cancel, kept, answered) = (cancel.clone(), session.clone(), message.clone());
        session.send_and_read_async(&message, glib::Priority::DEFAULT, Some(&own), move |result| {
            // the session lives until its request is over
            let _session = kept;
            timer.abort();
            if let Some(callers) = callers {
                cancel.disconnect_cancelled(callers);
            }
            done(match result {
                Ok(body) => match answered.status_code() {
                    // libsoup hands over what came when the server closes early: the length the
                    // server declared is the check
                    200..=299 if complete(&answered, body.len()) => Ok(body.to_vec()),
                    200..=299 => Err(FetchError::Unreachable("the answer was cut short".to_owned())),
                    code => Err(FetchError::Status {
                        code: code as u16,
                        retry_after: answered
                            .response_headers()
                            .and_then(|headers| headers.one("Retry-After"))
                            .and_then(|text| retry_after(&text)),
                    }),
                },
                Err(_) if too_big.get() => Err(FetchError::TooBig),
                Err(_) if timed_out.get() => Err(FetchError::Timeout),
                Err(_) if cancel.is_cancelled() => Err(FetchError::Cancelled),
                Err(error) if error.matches(gio::IOErrorEnum::TimedOut) => Err(FetchError::Timeout),
                Err(error) => Err(FetchError::Unreachable(error.message().to_owned())),
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::retry_after;
    use std::time::Duration;

    #[test]
    fn retry_after_is_whole_seconds_and_capped() {
        assert_eq!(retry_after("120"), Some(Duration::from_secs(120)));
        assert_eq!(retry_after(" 7 "), Some(Duration::from_secs(7)));
        assert_eq!(retry_after("99999999999"), Some(Duration::from_secs(24 * 3600)));
        for text in ["", "-1", "1.5", "Wed, 21 Oct 2026 07:28:00 GMT", "soon"] {
            assert_eq!(retry_after(text), None, "{text:?}");
        }
    }
}
