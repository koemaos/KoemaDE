//! A small binding to `libpolkit-agent-1`'s `PolkitAgentSession`: the conversation with polkit's
//! own helper (`polkit-agent-helper-1`, reached through `/run/polkit/agent-helper.socket` or
//! spawned setuid), which asks PAM. The Koema only passes what the user types: the helper and PAM
//! decide whether it is right, and the helper tells polkitd.
//!
//! One [`Session`] is one try: after [`Event::Completed`] it is done, and another try with the same
//! cookie is a new one (polkit 128 never emits `completed` twice for one session).

use std::ffi::{c_char, c_int};

use glib::{gobject_ffi::GObject, prelude::*, translate::*};

#[link(name = "polkit-agent-1")]
#[link(name = "polkit-gobject-1")]
unsafe extern "C" {
    fn polkit_unix_user_new(uid: c_int) -> *mut GObject;
    fn polkit_agent_session_new(identity: *mut GObject, cookie: *const c_char) -> *mut GObject;
    fn polkit_agent_session_initiate(session: *mut GObject);
    fn polkit_agent_session_response(session: *mut GObject, response: *const c_char);
    fn polkit_agent_session_cancel(session: *mut GObject);
}

/// What the helper says during a try, in its order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// PAM asks something (the password, mostly); `echo` says whether what is typed may be shown.
    Request { prompt: String, echo: bool },
    /// PAM's error, to show (a wrong password, a locked account).
    Error(String),
    /// PAM's information, to show.
    Info(String),
    /// The try is over: whether the user was authorized.
    Completed(bool),
}

/// One try at authenticating the user `uid` for polkitd's request `cookie`. Dropping it ends the
/// helper, without [`Event::Completed`].
pub struct Session(glib::Object);

impl Session {
    /// Starts the try: the helper is reached and asked, and `event` is called on this thread's
    /// main context with what it says. `None` for a uid or cookie polkit cannot be given.
    /// `event` must not own the session (a cycle): hold it weakly, or apart.
    pub fn start(uid: u32, cookie: &str, event: impl Fn(Event) + 'static) -> Option<Self> {
        let uid = c_int::try_from(uid).ok()?;
        let cookie = std::ffi::CString::new(cookie).ok()?;
        // SAFETY: both constructors return a new reference (transfer full) or NULL, checked;
        // the session takes its own reference to the identity and copies the cookie.
        let session: glib::Object = unsafe {
            let identity = polkit_unix_user_new(uid);
            if identity.is_null() {
                return None;
            }
            let identity: glib::Object = from_glib_full(identity);
            let session = polkit_agent_session_new(identity.as_ptr(), cookie.as_ptr());
            if session.is_null() {
                return None;
            }
            from_glib_full(session)
        };
        let event = std::rc::Rc::new(event);
        let text = |values: &[glib::Value]| {
            values[1]
                .get::<Option<String>>()
                .ok()
                .flatten()
                .unwrap_or_default()
        };
        session.connect_local("request", false, {
            let event = event.clone();
            move |values| {
                let echo = values[2].get::<bool>().unwrap_or(false);
                event(Event::Request {
                    prompt: text(values),
                    echo,
                });
                None
            }
        });
        session.connect_local("show-error", false, {
            let event = event.clone();
            move |values| {
                event(Event::Error(text(values)));
                None
            }
        });
        session.connect_local("show-info", false, {
            let event = event.clone();
            move |values| {
                event(Event::Info(text(values)));
                None
            }
        });
        session.connect_local("completed", false, move |values| {
            event(Event::Completed(values[1].get::<bool>().unwrap_or(false)));
            None
        });
        // SAFETY: a live PolkitAgentSession, the main context's thread
        unsafe { polkit_agent_session_initiate(session.as_ptr()) };
        Some(Self(session))
    }

    /// Answers the last [`Event::Request`] with `answer`, then overwrites it, and the copy made
    /// for the C call, with zeros: libpolkit-agent writes it to the helper before returning and
    /// keeps no copy. An answer with a NUL in it is not sent (the helper would cut it).
    pub fn respond(&self, answer: &mut String) {
        if !answer.contains('\0') {
            let mut buffer = Vec::with_capacity(answer.len() + 1);
            buffer.extend_from_slice(answer.as_bytes());
            buffer.push(0);
            // SAFETY: a live PolkitAgentSession and a NUL-ended string that outlives the call
            unsafe { polkit_agent_session_response(self.0.as_ptr(), buffer.as_ptr().cast()) };
            erase(&mut buffer);
        }
        // SAFETY: zeros are valid UTF-8
        erase(unsafe { answer.as_mut_vec() });
        answer.clear();
    }

    /// Ends the try: the helper is stopped and [`Event::Completed`] comes with `false`.
    pub fn cancel(&self) {
        // SAFETY: a live PolkitAgentSession
        unsafe { polkit_agent_session_cancel(self.0.as_ptr()) };
    }
}

/// Overwrites `bytes` with zeros in a way the compiler keeps, though they are not read again.
fn erase(bytes: &mut [u8]) {
    for byte in bytes.iter_mut() {
        // SAFETY: a valid, aligned &mut u8
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_erased_after_it_is_given() {
        let mut bytes = b"segredo".to_vec();
        erase(&mut bytes);
        assert!(bytes.iter().all(|byte| *byte == 0));
    }

    #[test]
    fn a_session_is_made_without_reaching_the_helper_until_started() {
        // a uid polkit cannot take is refused, a cookie with a NUL too
        assert!(Session::start(u32::MAX, "cookie", |_| {}).is_none());
        assert!(Session::start(1000, "co\0okie", |_| {}).is_none());
    }
}
