//! The media Widget's way to the network: the careful client of `koema-appimage` (https only,
//! each redirect judged, no address of the machine itself or of a private network, limits of size
//! and time), called on a worker thread so that a slow name lookup never holds the main loop, with
//! the time limit kept on the main loop, which cancels the call when it runs out.

use std::{cell::Cell, rc::Rc, time::Duration};

use gtk4::gdk_pixbuf::{PixbufLoader, prelude::PixbufLoaderExt};
use gio::prelude::CancellableExt;
use koema_appimage::Client;

/// The most bytes a cover may have: what a cover that is a file already has.
pub const MAX_COVER_BYTES: usize = 4 * 1024 * 1024;
/// The most pixels a cover may declare, in bytes of 4 each: a small file may declare many.
const MAX_COVER_PIXELS_BYTES: usize = 64 * 1024 * 1024;
/// How long a cover may take, from the request to the last byte.
pub const COVER_LIMIT: Duration = Duration::from_secs(10);
/// How long a request to the lyrics' service may take.
pub const LYRICS_LIMIT: Duration = Duration::from_secs(15);
/// The service of the lyrics.
pub const LYRICS_SERVICE: &str = "https://lrclib.net";
/// What the lyrics' service is told the client is: the Shell's name and version, and where to
/// read about it. Nothing of the person or of the machine.
pub fn lyrics_user_agent() -> String {
    format!("koema-shell/{} (https://koemaos.com.br)", env!("CARGO_PKG_VERSION"))
}

/// The ways out of the Widget: a client for covers, one for the lyrics, the service's address and
/// the time limits.
#[derive(Clone)]
pub struct Net {
    pub cover: Client,
    pub lyrics: Client,
    pub lyrics_base: String,
    pub cover_limit: Duration,
    pub lyrics_limit: Duration,
    /// How long after a failure the lyrics of a song are asked for again.
    pub lyrics_retry: Duration,
}

impl Net {
    /// The real ones; in a test build with `KOEMA_SHELL_REDE_LOCAL` set (`host:port`), every
    /// address asked goes to that address in plain http, after being judged as it is written.
    pub fn real() -> Self {
        #[cfg(feature = "test-server")]
        if let Some(target) = std::env::var_os("KOEMA_SHELL_REDE_LOCAL").and_then(|t| t.into_string().ok()) {
            return Self::to(&target);
        }
        Self::with(Client::plain("koema-shell"), Client::plain(&lyrics_user_agent()))
    }

    /// For the tests: everything asked goes to `target`, `host:port` of the test's own server.
    #[cfg(feature = "test-server")]
    pub fn to(target: &str) -> Self {
        Self::with(
            Client::plain_to("koema-shell", target),
            Client::plain_to(&lyrics_user_agent(), target),
        )
    }

    fn with(cover: Client, lyrics: Client) -> Self {
        Self {
            cover,
            lyrics,
            lyrics_base: LYRICS_SERVICE.to_owned(),
            cover_limit: COVER_LIMIT,
            lyrics_limit: LYRICS_LIMIT,
            lyrics_retry: super::lyrics::RETRY,
        }
    }
}

/// Calls `then` on the main loop of this thread after `time`.
pub fn after(time: Duration, then: impl FnOnce() + 'static) {
    glib::spawn_future_local(async move {
        glib::timeout_future(time).await;
        then();
    });
}

/// Runs `job` on a worker thread and gives `then` its answer on the main loop; when `limit` runs
/// out first the job is cancelled and `then` gets None.
pub fn run<T: Send + 'static>(
    limit: Duration,
    job: impl FnOnce(&gio::Cancellable) -> Option<T> + Send + 'static,
    then: impl FnOnce(Option<T>) + 'static,
) {
    let cancel = gio::Cancellable::new();
    let finished = Rc::new(Cell::new(false));
    let (c, f) = (cancel.clone(), finished.clone());
    after(limit, move || {
        if !f.get() {
            c.cancel();
        }
    });
    let work = gio::spawn_blocking(move || job(&cancel));
    glib::spawn_future_local(async move {
        let answer = work.await.ok().flatten();
        finished.set(true);
        then(answer);
    });
}

/// Why a cover was not taken.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// The address, the answer or the time was not acceptable.
    Net,
    NotAnImage,
}

/// The bytes of the cover at `address`, which are a picture of a size that can be shown.
pub fn fetch_cover(client: &Client, address: &str, cancel: &gio::Cancellable) -> Result<Vec<u8>, Refused> {
    let (content_type, body) = client
        .get(address, "image/*", MAX_COVER_BYTES, cancel)
        .map_err(|_| Refused::Net)?;
    if !content_type.is_some_and(|t| t.trim_start().to_ascii_lowercase().starts_with("image/")) {
        return Err(Refused::NotAnImage);
    }
    let too_big = Rc::new(Cell::new(false));
    let loader = PixbufLoader::new();
    let flag = too_big.clone();
    loader.connect_size_prepared(move |loader, width, height| {
        let bytes = usize::try_from(width).ok().and_then(|w| w.checked_mul(usize::try_from(height).ok()?));
        if bytes.and_then(|p| p.checked_mul(4)).is_none_or(|b| b > MAX_COVER_PIXELS_BYTES) {
            flag.set(true);
            // decoded as one pixel, not as many as it says
            loader.set_size(1, 1);
        }
    });
    let decoded = loader.write(&body).and_then(|()| loader.close());
    if decoded.is_err() || too_big.get() {
        return Err(Refused::NotAnImage);
    }
    Ok(body)
}
