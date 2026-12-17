//! The clipboard that outlives its app. When an app copies, Koema Comp reads a bounded
//! set of what it offers, in threads that never block the loop; when the app goes away, Koema Comp
//! offers what it read as its own selection, like a screenshot. What the source marks as a
//! secret (`x-kde-passwordManagerHint` is `secret`) is never kept. Only the clipboard: the
//! primary selection is whatever is selected now, and is gone with its app.

use std::{
    io::Read,
    os::fd::{AsRawFd, OwnedFd},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use smithay::{
    reexports::calloop::{
        LoopHandle,
        ping::{Ping, make_ping},
    },
    wayland::selection::{
        SelectionTarget,
        data_device::{
            SelectionRequestError, current_data_device_selection_userdata,
            request_data_device_client_selection, set_data_device_selection,
        },
    },
};

use crate::State;

/// What Koema Comp serves as the clipboard: each type with its content.
pub(crate) type Kept = Arc<[(String, Vec<u8>)]>;

/// The type a password manager sets to `secret` on what it copies.
const HINT: &str = "x-kde-passwordManagerHint";
/// Types read from one copy, text first.
const MAX_TYPES: usize = 6;
/// A type larger than this is not kept (not cut: a cut paste is a wrong paste).
const MAX_BYTES: usize = 8 << 20;
/// A type whose source has not finished writing by then is not kept.
const DEADLINE: Duration = Duration::from_secs(5);

type Finished = (u64, String, Option<Vec<u8>>);

#[derive(Default)]
pub(crate) struct Clipboard {
    /// Counts up with every copy, so a late read of an older one is ignored.
    copy: u64,
    /// The clipboard is an app's copy that Koema Comp reads and keeps for when its source goes.
    tracking: bool,
    /// The types to ask the source for, once its selection is set.
    wanted: Vec<String>,
    /// Reads not finished.
    pending: usize,
    secret: bool,
    kept: Vec<(String, Vec<u8>)>,
    /// The source went before every read finished: Koema Comp offers what it has when they have.
    orphan: bool,
    read: Arc<Mutex<Vec<Finished>>>,
    /// Wakes the loop when a read finishes.
    wake: Option<Ping>,
}

fn keepable(mime: &str) -> bool {
    mime.starts_with("text/")
        || mime.starts_with("image/")
        || matches!(mime, "UTF8_STRING" | "STRING" | "TEXT")
}

/// Writes `mime` of `kept` into `fd`, from a thread: a reader that does not read must not hold
/// Koema Comp.
pub(crate) fn serve(kept: &Kept, mime: &str, fd: OwnedFd) {
    let Some(at) = kept.iter().position(|(m, _)| m == mime) else {
        return;
    };
    let kept = kept.clone();
    std::thread::spawn(move || {
        let _ = std::io::Write::write_all(&mut std::fs::File::from(fd), &kept[at].1);
    });
}

/// Everything `reader` gets until its writer closes, or nothing if that takes too long or too
/// much. Waits with `poll`, so no read blocks.
fn read_capped(mut reader: std::io::PipeReader) -> Option<Vec<u8>> {
    let end = Instant::now() + DEADLINE;
    let (mut data, mut buf) = (Vec::new(), [0u8; 16384]);
    loop {
        let left = end.checked_duration_since(Instant::now())?;
        let mut waiting = libc::pollfd {
            fd: reader.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd, and a count of one
        let ready = unsafe { libc::poll(&mut waiting, 1, left.as_millis().min(i32::MAX as u128) as i32) };
        match ready {
            0 => return None,
            n if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted => {
                continue;
            }
            n if n < 0 => return None,
            _ => {}
        }
        match reader.read(&mut buf) {
            Ok(0) => return Some(data),
            Ok(n) => {
                data.extend_from_slice(&buf[..n]);
                if data.len() > MAX_BYTES {
                    return None;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

impl State {
    /// The loop is woken when a read finishes (see [`set_loop_handle`](Self::set_loop_handle)).
    pub(crate) fn watch_clipboard(&mut self, handle: &LoopHandle<'static, State>) {
        if let Ok((ping, source)) = make_ping()
            && handle.insert_source(source, |_, _, _| {}).is_ok()
        {
            self.clipboard.wake = Some(ping);
        }
    }

    /// The clipboard has a new source offering `mimes`, or `None` if it was cleared: what was
    /// kept is gone, and the new copy is read at the next [`refresh_clipboard`].
    pub(crate) fn clipboard_copied(&mut self, mimes: Option<Vec<String>>) {
        let c = &mut self.clipboard;
        *c = Clipboard {
            copy: c.copy + 1,
            read: c.read.clone(),
            wake: c.wake.take(),
            ..Default::default()
        };
        let Some(mut mimes) = mimes else { return };
        let hinted = mimes.iter().any(|m| m == HINT);
        mimes.retain(|m| keepable(m));
        // text first, but one place stays for an image (png preferred) when the source offers one
        let (mut images, mut texts): (Vec<_>, Vec<_>) =
            mimes.into_iter().partition(|m| m.starts_with("image/"));
        images.sort_by_key(|m| m != "image/png");
        // plain text is what every app pastes: it is never the one cut
        texts.sort_by_key(|m| !m.starts_with("text/plain"));
        texts.truncate(MAX_TYPES - images.len().min(1));
        images.truncate(MAX_TYPES - texts.len());
        let mut mimes = texts;
        mimes.extend(images);
        if hinted {
            mimes.push(HINT.to_owned());
        }
        c.tracking = !mimes.is_empty();
        c.pending = mimes.len();
        c.wanted = mimes;
    }

    /// Offers `kept` as the clipboard, Koema Comp being its source.
    pub(crate) fn offer_kept(&mut self, kept: Kept) {
        self.clipboard_copied(None);
        let mimes: Vec<String> = kept.iter().map(|(m, _)| m.clone()).collect();
        set_data_device_selection(&self.display_handle, &self.seat, mimes.clone(), Some(kept));
        // Smithay tells the X11 side of a selection a client sets, not of one the compositor sets
        if let Some(xwm) = self.xwm.as_mut() {
            let _ = xwm.new_selection(SelectionTarget::Clipboard, Some(mimes));
        }
    }

    /// Whether Koema Comp has read everything of the copy it keeps.
    pub fn clipboard_settled(&self) -> bool {
        self.clipboard.pending == 0
    }

    /// The types Koema Comp has read of the copy it keeps.
    pub fn clipboard_kept_types(&self) -> Vec<String> {
        self.clipboard.kept.iter().map(|(m, _)| m.clone()).collect()
    }

    /// Asks the clipboard's source for `mime`, to be written into `fd`.
    fn ask_clipboard(&mut self, mime: &str, fd: OwnedFd) -> bool {
        // Some: Koema Comp's own selection, whose user data is None for an X11 app's
        let from_x11 = current_data_device_selection_userdata(&self.seat).is_some_and(|data| data.is_none());
        match self.xwm.as_mut() {
            Some(xwm) if from_x11 => xwm
                .send_selection(SelectionTarget::Clipboard, mime.to_owned(), fd)
                .is_ok(),
            _ => request_data_device_client_selection(&self.seat, mime.to_owned(), fd).is_ok(),
        }
    }

    /// Whether no one has the clipboard: asks for a type no one has, which says why it cannot.
    fn clipboard_is_empty(&self) -> bool {
        let Ok(null) = std::fs::File::open("/dev/null") else {
            return false;
        };
        matches!(
            request_data_device_client_selection(&self.seat, String::new(), null.into()),
            Err(SelectionRequestError::NoSelection)
        )
    }

    /// After each dispatch: takes the reads that finished, starts those of a new copy and, when
    /// the source of the copy has gone, offers what was read.
    pub(crate) fn refresh_clipboard(&mut self) {
        if !self.clipboard.tracking {
            return;
        }
        let finished = std::mem::take(&mut *self.clipboard.read.lock().unwrap());
        let c = &mut self.clipboard;
        for (copy, mime, content) in finished {
            if copy != c.copy {
                continue;
            }
            c.pending = c.pending.saturating_sub(1);
            match content {
                Some(content) if mime == HINT => c.secret |= content.trim_ascii() == b"secret",
                Some(content) => c.kept.push((mime, content)),
                None => {}
            }
        }
        if c.secret {
            c.kept.clear();
        }

        for mime in std::mem::take(&mut self.clipboard.wanted) {
            let Ok((reader, writer)) = std::io::pipe() else {
                self.clipboard.pending -= 1;
                continue;
            };
            if !self.ask_clipboard(&mime, writer.into()) {
                self.clipboard.pending -= 1;
                continue;
            }
            let c = &self.clipboard;
            let (copy, finished, wake) = (c.copy, c.read.clone(), c.wake.clone());
            std::thread::spawn(move || {
                let content = read_capped(reader);
                finished.lock().unwrap().push((copy, mime, content));
                if let Some(wake) = wake {
                    wake.ping();
                }
            });
        }

        if !self.clipboard.orphan && self.clipboard_is_empty() {
            self.clipboard.orphan = true;
        }
        let c = &mut self.clipboard;
        if c.orphan && c.pending == 0 {
            let kept = std::mem::take(&mut c.kept);
            let secret = c.secret;
            if !secret && !kept.is_empty() {
                self.offer_kept(kept.into());
            } else {
                self.clipboard_copied(None);
            }
        }
    }
}
