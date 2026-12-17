//! The one thing the weather asks of the network: "GET this address, give me the bytes or the
//! reason". Everything else (what to ask, when, what the answer means) is plain code that never
//! sees a socket, so the tests give it an answer of their own, or a local server, and never the
//! internet. [`super::system::soup::Client`] is the one that talks to the world.

use std::time::Duration;

/// Why an answer did not come, as far as the code that waits for it needs to tell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// No connection: no network, the name did not resolve, the server refused, or the secure
    /// connection failed. The text is for a log, not for the person.
    Unreachable(String),
    /// The answer did not finish in time.
    Timeout,
    /// The server answered, but not with a success: the status, and the wait it asked for (the
    /// `Retry-After` header in seconds) when it said one.
    Status {
        code: u16,
        retry_after: Option<Duration>,
    },
    /// The answer is bigger than any this program asks for; it was not read to the end.
    TooBig,
    /// The caller cancelled it.
    Cancelled,
}

/// What a fetch hands to `done`: the whole body of a successful answer.
pub type Outcome = Result<Vec<u8>, FetchError>;

/// Fetches an address. Implementations never block the main loop: they work on it, and `done`
/// runs on it.
pub trait Get {
    /// Starts the GET of `url`. `done` is called exactly once, on the main loop, after this call
    /// has returned: with the body, or with why not. Cancelling `cancel` ends the request and
    /// calls `done` with [`FetchError::Cancelled`].
    fn get(&self, url: &str, cancel: &gio::Cancellable, done: Box<dyn FnOnce(Outcome)>);
}
