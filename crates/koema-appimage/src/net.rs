//! The HTTP client: libsoup 3, as the Shell's weather uses it (the system's TLS, certificates and
//! proxy), but with the blocking calls. Every function here blocks, so the Loja and the Painel call
//! them from a worker thread and hand the answer back to the main loop; that keeps the window free
//! without a main loop of its own in the library, and a `gio::Cancellable` stops any call from
//! another thread. Nothing is kept between requests: a session per call, no cookie jar, no cache.
//!
//! What goes out is the request line, `Host`, the program's name (`koema-loja`, no version), what
//! libsoup always adds, and `Accept` for the APIs. A redirect is followed by hand, so that each hop is
//! judged like the first: https only, at most 5 hops, no user or password in the address, and a host
//! that resolves to the machine itself or to a private network is refused (a link from a web page
//! must not make the Loja knock on the person's router). The name is resolved here and again by
//! libsoup, and a name could answer differently the second time; that is not guarded against, because
//! the connection is https with the certificate checked for that name, so a router in the person's
//! house cannot answer for it. Addresses are parsed with `UriFlags::ENCODED` everywhere: parsing
//! them decoded and writing them again changes the signed addresses of the download sites.

use std::{
    io::Read,
    net::{IpAddr, ToSocketAddrs},
    time::{Duration, Instant},
};

use gio::prelude::*;
use soup::prelude::*;

use crate::{error::Error, store::Forge};

pub const MAX_REDIRECTS: u32 = 5;
/// Bytes of an answer of a forge's API.
pub const MAX_API_BYTES: usize = 4 * 1024 * 1024;
/// How long an API call may take, from the first byte sent to the last read.
pub const API_DEADLINE: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub struct Client {
    local: bool,
    /// The program's name the answers see; `koema-loja` for the Loja's.
    user_agent: String,
    /// Tests only: every address that passes the judgement is asked of this `host:port` of the
    /// test's own server, in plain http, whatever host and path it names.
    #[cfg(feature = "test-server")]
    rewrite: Option<String>,
    deadline: Duration,
    hosts: Vec<(String, Forge)>,
    api: [String; 3],
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

fn slot(forge: Forge) -> usize {
    match forge {
        Forge::Github => 0,
        Forge::Gitlab => 1,
        Forge::Codeberg => 2,
    }
}

impl Client {
    /// The real sites: https only.
    pub fn new() -> Self {
        Client {
            local: false,
            user_agent: "koema-loja".into(),
            #[cfg(feature = "test-server")]
            rewrite: None,
            deadline: API_DEADLINE,
            hosts: vec![
                ("github.com".into(), Forge::Github),
                ("www.github.com".into(), Forge::Github),
                ("gitlab.com".into(), Forge::Gitlab),
                ("codeberg.org".into(), Forge::Codeberg),
            ],
            api: [
                "https://api.github.com".into(),
                "https://gitlab.com/api/v4".into(),
                "https://codeberg.org/api/v1".into(),
            ],
        }
    }

    /// For the tests only: plain `http` and loopback addresses allowed, and the three forges served
    /// by the given `host:port` (the site) and API base. Compiled only with the `test-server`
    /// feature, which no program turns on: there is no variable or setting that reaches this.
    #[cfg(feature = "test-server")]
    pub fn local(sites: [(&str, &str); 3]) -> Self {
        let forges = [Forge::Github, Forge::Gitlab, Forge::Codeberg];
        Client {
            local: true,
            user_agent: "koema-loja".into(),
            rewrite: None,
            deadline: API_DEADLINE,
            hosts: sites
                .iter()
                .zip(forges)
                .map(|((host, _), f)| (host.to_string(), f))
                .collect(),
            api: sites.map(|(_, api)| api.to_string()),
        }
    }

    /// A client for a service of no forge, naming itself `user_agent`: https only, every hop of a
    /// redirect judged, no host that is the machine itself or a private network.
    pub fn plain(user_agent: &str) -> Self {
        Client {
            user_agent: user_agent.to_owned(),
            ..Self::new()
        }
    }

    /// For the tests only: as [`Client::plain`], but what it would ask of any host it asks of
    /// `target` (`127.0.0.1:port`) in plain http. The address is judged first as it is written:
    /// https, a literal private address refused, and a name that is not a literal address is not
    /// resolved (so a test never makes a DNS query).
    #[cfg(feature = "test-server")]
    pub fn plain_to(user_agent: &str, target: &str) -> Self {
        Client {
            user_agent: user_agent.to_owned(),
            rewrite: Some(target.to_owned()),
            ..Self::new()
        }
    }

    /// The forge a host is the site of, if any (`host` with its port, when it has one).
    pub fn forge_of(&self, host: &str) -> Option<Forge> {
        self.hosts
            .iter()
            .find(|(h, _)| h.eq_ignore_ascii_case(host))
            .map(|(_, f)| *f)
    }

    /// Whether `host` is where GitHub keeps the files of the releases.
    pub(crate) fn is_storage(&self, host: &str) -> bool {
        GITHUB_STORAGE
            .iter()
            .any(|h| h.eq_ignore_ascii_case(host))
            || (self.local && host.starts_with("127.0.0.7:"))
    }

    pub fn api(&self, forge: Forge) -> &str {
        &self.api[slot(forge)]
    }

    pub(crate) fn judge(&self, address: &str) -> Result<glib::Uri, Error> {
        // glib's own string conversion panics on a NUL, and an address may come from a forge's answer
        if address.contains('\0') {
            return Err(Error::BadAddress);
        }
        let uri = glib::Uri::parse(address, glib::UriFlags::ENCODED).map_err(|_| Error::BadAddress)?;
        let scheme = uri.scheme();
        #[cfg(feature = "test-server")]
        if self.rewrite.is_some() {
            if scheme != "https" {
                return Err(Error::NotHttps);
            }
            if uri.userinfo().is_some() || uri.user().is_some() || uri.password().is_some() {
                return Err(Error::BadAddress);
            }
            let host = uri.host().filter(|h| !h.is_empty()).ok_or(Error::BadAddress)?;
            let literal = host.trim_matches(['[', ']']).parse::<IpAddr>().ok();
            if literal.is_some_and(private) || host.eq_ignore_ascii_case("localhost") {
                return Err(Error::PrivateAddress);
            }
            return Ok(uri);
        }
        // the tests' own server: plain http and no address check, but only on 127.x.x.x
        let test_host = self.local && uri.host().is_some_and(|h| h.starts_with("127."));
        if scheme != "https" && !(test_host && scheme == "http") {
            return Err(Error::NotHttps);
        }
        if uri.userinfo().is_some() || uri.user().is_some() || uri.password().is_some() {
            return Err(Error::BadAddress);
        }
        let host = uri.host().filter(|h| !h.is_empty()).ok_or(Error::BadAddress)?;
        if !test_host {
            let port = if uri.port() > 0 { uri.port() as u16 } else { 443 };
            let addresses = (host.as_str(), port)
                .to_socket_addrs()
                .map_err(|_| Error::Offline)?;
            for a in addresses {
                if private(a.ip()) {
                    return Err(Error::PrivateAddress);
                }
            }
        }
        Ok(uri)
    }

    /// The same client with another time limit for reading one answer.
    pub fn with_deadline(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }

    /// Opens `address` for reading, following redirects (judged each). `accept` is the `Accept` header.
    pub fn open(
        &self,
        address: &str,
        accept: Option<&str>,
        cancel: &gio::Cancellable,
    ) -> Result<Opened, Error> {
        self.open_as("GET", address, accept, None, cancel)
    }

    /// `open` with a method and, for a POST, a JSON body. A POST is never redirected: the body
    /// would go to a place the caller did not name.
    fn open_as(
        &self,
        method: &str,
        address: &str,
        accept: Option<&str>,
        body: Option<&[u8]>,
        cancel: &gio::Cancellable,
    ) -> Result<Opened, Error> {
        let session = soup::Session::new();
        session.set_user_agent(&self.user_agent);
        session.set_timeout(20);
        session.remove_feature_by_type(soup::ContentDecoder::static_type());
        let mut url = self.judge(address)?;
        for _ in 0..=MAX_REDIRECTS {
            let asked = self.asked(&url);
            let message = soup::Message::new(method, &asked).map_err(|_| Error::BadAddress)?;
            message.set_flags(soup::MessageFlags::NO_REDIRECT);
            if let Some(body) = body {
                message.set_request_body_from_bytes(Some("application/json"), Some(&glib::Bytes::from(body)));
            }
            if let (Some(accept), Some(headers)) = (accept, message.request_headers()) {
                headers.append("Accept", accept);
            }
            let stream = session.send(&message, Some(cancel)).map_err(|e| {
                if cancel.is_cancelled() {
                    Error::Cancelled
                } else {
                    let _ = e;
                    Error::Offline
                }
            })?;
            let status = glib::translate::IntoGlib::into_glib(message.status()) as u32;
            let header = |name: &str| {
                message
                    .response_headers()
                    .and_then(|h| h.one(name))
                    .map(|s| s.to_string())
            };
            if [301, 302, 303, 307, 308].contains(&status) {
                if body.is_some() {
                    return Err(Error::BadAnswer);
                }
                let location = header("Location").ok_or(Error::BadAddress)?;
                let next = url
                    .parse_relative(&location, glib::UriFlags::ENCODED)
                    .map_err(|_| Error::BadAddress)?;
                url = self.judge(&next.to_str())?;
                continue;
            }
            // a POST's 400 is read by the caller: a service says why in its body
            if status >= 400 && !(body.is_some() && status == 400) {
                let reset = header("X-RateLimit-Reset")
                    .and_then(|v| v.parse::<i64>().ok())
                    .or_else(|| {
                        header("Retry-After")
                            .and_then(|v| v.parse::<i64>().ok())
                            .map(|s| glib::real_time() / 1_000_000 + s)
                    });
                let limited = status == 429
                    || (status == 403
                        && (header("X-RateLimit-Remaining").as_deref() == Some("0") || reset.is_some()));
                return Err(match status {
                    _ if limited => Error::RateLimited(reset),
                    404 | 410 => Error::ProjectGone,
                    _ => Error::HttpStatus(status),
                });
            }
            let length = message
                .response_headers()
                .map(|h| h.content_length())
                .filter(|n| *n >= 0)
                .map(|n| n as u64);
            return Ok(Opened {
                status,
                url: url.to_str().to_string(),
                length,
                disposition: header("Content-Disposition"),
                content_type: header("Content-Type"),
                stream,
            });
        }
        Err(Error::TooManyRedirects)
    }

    /// What is really asked for `url`: itself, or in a test the address of the test's server.
    fn asked(&self, url: &glib::Uri) -> String {
        #[cfg(feature = "test-server")]
        if let Some(target) = &self.rewrite {
            let query = url.query().map_or(String::new(), |q| format!("?{q}"));
            return format!("http://{target}{}{query}", url.path());
        }
        url.to_str().to_string()
    }

    /// The answer to a GET of `address` (judged, redirects too): its `Content-Type` and its body,
    /// at most `max` bytes. `accept` is the `Accept` header. An answer that says it is longer than
    /// `max` is refused before a byte of it is read.
    pub fn get(
        &self,
        address: &str,
        accept: &str,
        max: usize,
        cancel: &gio::Cancellable,
    ) -> Result<(Option<String>, Vec<u8>), Error> {
        let opened = self.open(address, Some(accept), cancel)?;
        if opened.length.is_some_and(|length| length > max as u64) {
            return Err(Error::BadAnswer);
        }
        let content_type = opened.content_type.clone();
        Ok((content_type, self.read_body(opened, max, cancel)?))
    }

    /// An API answer, as JSON, read up to `MAX_API_BYTES` within the deadline.
    pub fn json(&self, address: &str, cancel: &gio::Cancellable) -> Result<serde_json::Value, Error> {
        let opened = self.open(
            address,
            Some("application/vnd.github+json, application/json"),
            cancel,
        )?;
        let body = self.read_body(opened, MAX_API_BYTES, cancel)?;
        serde_json::from_slice(&body).map_err(|_| Error::BadAnswer)
    }

    /// The body of a GET (`Accept: application/json`), at most `max` bytes.
    pub fn get_bytes(&self, address: &str, max: usize, cancel: &gio::Cancellable) -> Result<Vec<u8>, Error> {
        let opened = self.open(address, Some("application/json"), cancel)?;
        self.read_body(opened, max, cancel)
    }

    /// POSTs `body` as `application/json` and returns the status (2xx, or 400, whose body says why)
    /// and the answer's body, at most `max` bytes.
    pub fn post_json(
        &self,
        address: &str,
        body: &serde_json::Value,
        max: usize,
        cancel: &gio::Cancellable,
    ) -> Result<(u32, Vec<u8>), Error> {
        let bytes = serde_json::to_vec(body).map_err(|_| Error::BadAnswer)?;
        let opened = self.open_as("POST", address, Some("application/json"), Some(&bytes), cancel)?;
        let status = opened.status;
        Ok((status, self.read_body(opened, max, cancel)?))
    }

    /// The bytes of an open answer: at most `max`, within the deadline, cancellable.
    pub fn read_body(&self, opened: Opened, max: usize, cancel: &gio::Cancellable) -> Result<Vec<u8>, Error> {
        let deadline = Instant::now() + self.deadline;
        let mut body = Vec::new();
        let mut reader = opened.stream.into_read().take(max as u64 + 1);
        let mut chunk = [0u8; 16 * 1024];
        loop {
            if cancel.is_cancelled() {
                return Err(Error::Cancelled);
            }
            if Instant::now() > deadline {
                return Err(Error::Offline);
            }
            match reader.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => body.extend_from_slice(&chunk[..n]),
                Err(_) => {
                    return Err(if cancel.is_cancelled() {
                        Error::Cancelled
                    } else {
                        Error::Offline
                    });
                }
            }
        }
        if body.len() > max {
            return Err(Error::BadAnswer);
        }
        Ok(body)
    }
}

/// An open answer: where it really came from (after the redirects), how long it says it is, and its bytes.
pub struct Opened {
    pub status: u32,
    pub url: String,
    pub length: Option<u64>,
    pub disposition: Option<String>,
    pub content_type: Option<String>,
    pub stream: gio::InputStream,
}

impl Opened {
    pub fn site(&self) -> String {
        glib::Uri::parse(&self.url, glib::UriFlags::ENCODED)
            .ok()
            .and_then(|u| u.host().map(|h| h.to_string()))
            .unwrap_or_default()
    }
}

/// Where GitHub keeps the files of the releases.
const GITHUB_STORAGE: [&str; 2] = [
    "release-assets.githubusercontent.com",
    "objects.githubusercontent.com",
];

/// Whether `site` is where `forge` itself keeps the files of its projects. A release may also point
/// at a file of any other site, which says nothing of who made it.
pub fn own_site(forge: Forge, site: &str) -> bool {
    let site = site.to_ascii_lowercase();
    match forge {
        Forge::Github => site == "github.com" || GITHUB_STORAGE.contains(&site.as_str()),
        Forge::Gitlab => site == "gitlab.com",
        Forge::Codeberg => site == "codeberg.org",
    }
}

/// Loopback, private, link-local, unspecified, multicast and shared-address ranges, v4 and v6.
pub fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            a.is_loopback()
                || a.is_private()
                || a.is_link_local()
                || a.is_unspecified()
                || a.is_multicast()
                || a.is_broadcast()
                || o[0] == 0
                || (o[0] == 100 && (64..128).contains(&o[1]))
        }
        IpAddr::V6(a) => {
            let s = a.segments();
            a.to_ipv4_mapped().is_some_and(|v4| private(IpAddr::V4(v4)))
                || a.is_loopback()
                || a.is_unspecified()
                || a.is_multicast()
                || (s[0] & 0xfe00) == 0xfc00
                || (s[0] & 0xffc0) == 0xfe80
        }
    }
}
