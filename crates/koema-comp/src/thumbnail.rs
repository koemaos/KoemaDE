//! A window's picture for the Koema Shell's prévia de janela (`koema_shell_v1.capture_toplevel`):
//! the window as Koema Comp draws it, shrunk into a buffer in shared memory. Only the Koema Shell
//! sees the protocol; nothing is drawn while nobody asks; locked, nothing of the session is read.
//!
//! As with [`crate::screencopy`], a request waits for the next redraw check, where there is a
//! renderer, and each gets `ready` or `failed`, once.

use koema_protocol::server::koema_toplevel_capture_v1::{self, KoemaToplevelCaptureV1};
use smithay::{
    backend::renderer::gles::GlesRenderer,
    reexports::{
        wayland_protocols_wlr::foreign_toplevel::v1::server::zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
        wayland_server::{
            Client, DataInit, DisplayHandle, Resource,
            protocol::{wl_buffer::WlBuffer, wl_shm},
        },
    },
    utils::IsAlive,
    wayland::{
        Dispatch2,
        shm::{with_buffer_contents, with_buffer_contents_mut},
    },
};

use crate::{State, render::thumbnail, window::WindowElement};

/// A picture asked for and not yet taken.
pub(crate) struct Asked {
    capture: KoemaToplevelCaptureV1,
    window: WindowElement,
    buffer: WlBuffer,
}

pub(crate) struct Capture;

impl Dispatch2<KoemaToplevelCaptureV1, State> for Capture {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        capture: &KoemaToplevelCaptureV1,
        _request: koema_toplevel_capture_v1::Request,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        // `destroy`, its one request: the picture is not taken
        state.thumbnails.retain(|asked| asked.capture != *capture);
    }
}

impl State {
    /// `capture`, just made, is to get the picture of the window `toplevel` names in `buffer`:
    /// at the next redraw check, or `failed` at once.
    pub(crate) fn ask_for_thumbnail(
        &mut self,
        capture: KoemaToplevelCaptureV1,
        toplevel: &ZwlrForeignToplevelHandleV1,
        buffer: WlBuffer,
    ) {
        self.thumbnails_asked += 1;
        let fits = with_buffer_contents(&buffer, |_, len, data| {
            let end = data.offset as i64 + data.stride as i64 * data.height as i64;
            data.format == wl_shm::Format::Argb8888
                && data.width > 0
                && data.height > 0
                && data.stride >= data.width * 4
                && data.offset >= 0
                && end <= len as i64
        });
        if !matches!(fits, Ok(true)) {
            let error = koema_toplevel_capture_v1::Error::InvalidBuffer;
            return capture.post_error(error, "not a wl_shm buffer in argb8888 with whole rows");
        }
        // locked, nothing of the session is read
        let window = self.foreign_toplevels.window_of(toplevel);
        let Some(window) = window.filter(|_| !self.is_locked()) else {
            return capture.failed();
        };
        self.thumbnails.push(Asked {
            capture,
            window,
            buffer,
        });
        self.redraw_queued = true;
    }

    /// The pictures of windows asked for and not yet taken get `failed`: the session is being
    /// locked, or another TTY takes the screen.
    pub fn fail_thumbnails(&mut self) {
        for asked in self.thumbnails.drain(..) {
            asked.capture.failed();
        }
    }
}

/// Takes the pictures of windows asked for, all of them: they are of no monitor.
pub(crate) fn serve(state: &mut State, renderer: &mut GlesRenderer) {
    for asked in std::mem::take(&mut state.thumbnails) {
        if !asked.capture.is_alive() {
            continue;
        }
        match copy(state, renderer, &asked) {
            Some((width, height)) => {
                state.thumbnails_taken += 1;
                asked.capture.ready(width, height)
            }
            None => asked.capture.failed(),
        }
    }
}

/// Draws `asked`'s window to fit its buffer and copies the rows to the buffer's top left corner,
/// the rest of it cleared. `None`, the buffer untouched, when there is nothing to copy.
fn copy(state: &State, renderer: &mut GlesRenderer, asked: &Asked) -> Option<(u32, u32)> {
    if !asked.window.alive() {
        return None;
    }
    let room = with_buffer_contents(&asked.buffer, |_, _, data| (data.width, data.height)).ok()?;
    let (size, rgba) = thumbnail(state, renderer, &asked.window, room)?;
    let (width, height) = (size.w as usize, size.h as usize);
    let written = with_buffer_contents_mut(&asked.buffer, |pool, len, data| {
        let (offset, stride) = (data.offset as usize, data.stride as usize);
        let (room_width, room_height) = (data.width as usize, data.height as usize);
        // checked when asked, and again here: the pool may have been made anew since
        if room_width < width
            || room_height < height
            || stride < room_width * 4
            || offset + stride * room_height > len
            || rgba.len() < width * height * 4
        {
            return false;
        }
        // Safety: the pool is `len` bytes long, and the rows written end before it, checked above
        let pool = unsafe { std::slice::from_raw_parts_mut(pool, len) };
        for row in 0..room_height {
            let to = &mut pool[offset + row * stride..offset + row * stride + room_width * 4];
            to.fill(0);
            if row < height {
                let from = &rgba[row * width * 4..(row + 1) * width * 4];
                // read as red, green, blue; wanted as blue, green, red
                let pixels = to.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0);
                for (to, from) in pixels {
                    *to = [from[2], from[1], from[0], from[3]];
                }
            }
        }
        true
    });
    matches!(written, Ok(true)).then_some((width as u32, height as u32))
}
