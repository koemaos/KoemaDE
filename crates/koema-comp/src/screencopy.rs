//! Screen capture (`zwlr_screencopy_manager_v1`, version 3). Only a client marked
//! [`ClientState::may_capture`] sees the protocol, and Koema Comp marks only the screen-sharing
//! portal (Koema Comp takes the screenshots itself, see [`crate::screenshot`]): any
//! client could read the screen at any time, silently. With the session locked nothing is read.
//! While pictures go to that client the Koema Shell shows a sign (see [`State::tell_sharing`]).
//!
//! A picture is copied to a buffer in shared memory, as the monitor's own buffer is: at the
//! mode's size, turned by the monitor's rotation, the first row on top, with no transform flag.
//! That is what wlroots sends and what the portal is written for: the protocol says nothing of
//! rotation, and a client turns the picture by the `wl_output` transform it is told. A monitor
//! turned on its side gives a picture on its side, as the panel is. Every request is answered at once, with the
//! picture at the next redraw check or with `failed`: one left unanswered would hold its
//! client back.

use std::sync::atomic::{AtomicBool, Ordering};

use smithay::{
    backend::renderer::gles::GlesRenderer,
    output::Output,
    reexports::{
        wayland_protocols_wlr::screencopy::v1::server::{
            zwlr_screencopy_frame_v1::{self, Flags, ZwlrScreencopyFrameV1},
            zwlr_screencopy_manager_v1::{self, ZwlrScreencopyManagerV1},
        },
        wayland_server::{
            Client, DataInit, DisplayHandle, New, Resource,
            protocol::{wl_buffer::WlBuffer, wl_output::WlOutput, wl_shm},
        },
    },
    wayland::{
        Dispatch2, GlobalDispatch2,
        shm::{with_buffer_contents, with_buffer_contents_mut},
    },
};

use crate::{
    State,
    render::{OutputElement, read_output},
    state::ClientState,
};

/// The one format offered: in memory blue, green, red and a byte ignored, which clients read
/// and Koema Comp's shm already has.
const FORMAT: wl_shm::Format = wl_shm::Format::Xrgb8888;

/// A picture asked for and not yet taken.
pub(crate) struct Capture {
    output: Output,
    frame: ZwlrScreencopyFrameV1,
    buffer: WlBuffer,
    with_pointer: bool,
    /// Asked with `copy_with_damage`: told all of it changed.
    with_damage: bool,
}

pub(crate) fn create_global(dh: &DisplayHandle) {
    dh.create_global::<State, ZwlrScreencopyManagerV1, _>(3, ManagerGlobal);
}

struct ManagerGlobal;
struct Manager;

/// A frame, of `output` at `size` (width, height) unless it failed at once.
struct Frame {
    output: Option<(Output, (i32, i32))>,
    with_pointer: bool,
    used: AtomicBool,
}

impl GlobalDispatch2<ZwlrScreencopyManagerV1, State> for ManagerGlobal {
    fn bind(
        &self,
        _state: &mut State,
        _dh: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrScreencopyManagerV1>,
        data_init: &mut DataInit<'_, State>,
    ) {
        data_init.init(resource, Manager);
    }

    /// Only a client marked at the connection: to the others the protocol is not even listed.
    fn can_view(&self, client: &Client) -> bool {
        client
            .get_data::<ClientState>()
            .is_some_and(|data| data.may_capture)
    }
}

impl Dispatch2<ZwlrScreencopyManagerV1, State> for Manager {
    fn request(
        &self,
        _state: &mut State,
        _client: &Client,
        _manager: &ZwlrScreencopyManagerV1,
        request: zwlr_screencopy_manager_v1::Request,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        use zwlr_screencopy_manager_v1::Request;
        let (frame, overlay_cursor, output, whole) = match request {
            Request::CaptureOutput {
                frame,
                overlay_cursor,
                output,
            } => (frame, overlay_cursor, output, true),
            // shortcut: a part of a monitor fails at once; serve it if a client ever asks
            // (no client does today)
            Request::CaptureOutputRegion {
                frame,
                overlay_cursor,
                output,
                ..
            } => (frame, overlay_cursor, output, false),
            _ => return,
        };
        let output = whole.then(|| size_of(&output)).flatten();
        let frame = data_init.init(
            frame,
            Frame {
                output: output.clone(),
                with_pointer: overlay_cursor != 0,
                used: AtomicBool::new(false),
            },
        );
        let Some((_, (width, height))) = output else {
            return frame.failed();
        };
        // rows with no padding: clients step them by width × 4 whatever they are told
        frame.buffer(FORMAT, width as u32, height as u32, width as u32 * 4);
        if frame.version() >= 3 {
            frame.buffer_done();
        }
    }
}

/// The monitor of `output` and its mode's size.
fn size_of(output: &WlOutput) -> Option<(Output, (i32, i32))> {
    let output = Output::from_resource(output)?;
    let size = output.current_mode()?.size;
    Some((output, (size.w, size.h)))
}

impl Dispatch2<ZwlrScreencopyFrameV1, State> for Frame {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        frame: &ZwlrScreencopyFrameV1,
        request: zwlr_screencopy_frame_v1::Request,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        use zwlr_screencopy_frame_v1::{Error, Request};
        let (buffer, with_damage) = match request {
            Request::Copy { buffer } => (buffer, false),
            Request::CopyWithDamage { buffer } => (buffer, true),
            _ => return,
        };
        if self.used.swap(true, Ordering::Relaxed) {
            return frame.post_error(Error::AlreadyUsed, "the frame was already copied");
        }
        let Some((output, (width, height))) = self.output.clone() else {
            return;
        };
        let fits = with_buffer_contents(&buffer, |_, len, data| {
            let end = data.offset as i64 + data.stride as i64 * data.height as i64;
            data.format == FORMAT
                && (data.width, data.height, data.stride) == (width, height, width * 4)
                && data.offset >= 0
                && end <= len as i64
        });
        if !matches!(fits, Ok(true)) {
            return frame.post_error(Error::InvalidBuffer, "not the buffer the frame asked for");
        }
        // locked, nothing of the session is read; and the size may have changed since
        let mode = output.current_mode().map(|mode| (mode.size.w, mode.size.h));
        let shown = state.space.outputs().any(|o| *o == output);
        if state.is_locked() || !shown || mode != Some((width, height)) {
            return frame.failed();
        }
        state.captures.push(Capture {
            output,
            frame: frame.clone(),
            buffer,
            with_pointer: self.with_pointer,
            with_damage,
        });
        state.redraw_queued = true;
    }
}

impl State {
    /// The pictures asked for and not yet taken get `failed`, those of `output` or all of them:
    /// the session is being locked, the monitor went away, another TTY takes the screen.
    pub fn fail_captures(&mut self, output: Option<&Output>) {
        self.captures.retain(|capture| {
            let fails = output.is_none_or(|output| capture.output == *output);
            if fails {
                capture.frame.failed();
            }
            !fails
        });
    }

    /// Whether a picture of `output` waits to be taken.
    pub(crate) fn capture_asked(&self, output: &Output) -> bool {
        self.captures.iter().any(|capture| capture.output == *output)
    }
}

/// Takes the pictures asked of `output`, of what `elements` draw on it; the first
/// `pointer_elements` of them are the pointer's, left out unless the picture is to have it.
pub(crate) fn serve(
    state: &mut State,
    renderer: &mut GlesRenderer,
    elements: &[OutputElement],
    pointer_elements: usize,
    output: &Output,
) {
    let (asked, others) = std::mem::take(&mut state.captures)
        .into_iter()
        .partition(|capture| capture.output == *output);
    state.captures = others;
    for capture in asked {
        let drawn = &elements[if capture.with_pointer { 0 } else { pointer_elements }..];
        match copy(renderer, drawn, &capture) {
            Ok((width, height)) => {
                let frame = &capture.frame;
                frame.flags(Flags::empty());
                if capture.with_damage {
                    frame.damage(0, 0, width, height);
                }
                state.last_capture = Some(std::time::Instant::now());
                let now = crate::animation::monotonic_now();
                let seconds = now.as_secs();
                frame.ready((seconds >> 32) as u32, seconds as u32, now.subsec_nanos());
            }
            Err(err) => {
                eprintln!("Koema Comp: screencopy: {err}");
                capture.frame.failed();
            }
        }
    }
}

/// Draws `elements` as `capture`'s monitor shows them and copies the rows into its buffer.
fn copy(
    renderer: &mut GlesRenderer,
    elements: &[OutputElement],
    capture: &Capture,
) -> Result<(u32, u32), Box<dyn std::error::Error>> {
    let output = &capture.output;
    let (size, rgba) = read_output(renderer, elements, output, output.current_transform())?;
    write_rows(&capture.buffer, (size.w, size.h), &rgba)?;
    Ok((size.w as u32, size.h as u32))
}

/// Writes `rgba` (red, green, blue, alpha; `size` wide and high) into `buffer` as blue, green,
/// red and a byte ignored. Checked again here: the pool may have been made anew since the
/// buffer was.
pub(crate) fn write_rows(
    buffer: &WlBuffer,
    size: (i32, i32),
    rgba: &[u8],
) -> Result<(), Box<dyn std::error::Error>> {
    let (width, height) = (size.0 as usize, size.1 as usize);
    let written = with_buffer_contents_mut(buffer, |pool, len, data| {
        let (offset, stride) = (data.offset as usize, data.stride as usize);
        if (data.width as usize) < width
            || (data.height as usize) < height
            || stride < width * 4
            || offset + stride * height > len
            || rgba.len() < width * height * 4
        {
            return false;
        }
        // Safety: the pool is `len` bytes long, and the rows written end before it, checked above
        let pool = unsafe { std::slice::from_raw_parts_mut(pool, len) };
        for row in 0..height {
            let from = &rgba[row * width * 4..(row + 1) * width * 4];
            let to = &mut pool[offset + row * stride..offset + row * stride + width * 4];
            // read as red, green, blue; wanted as blue, green, red
            let pixels = to.as_chunks_mut::<4>().0.iter_mut().zip(from.as_chunks::<4>().0);
            for (to, from) in pixels {
                *to = [from[2], from[1], from[0], 255];
            }
        }
        true
    });
    match written {
        Ok(true) => Ok(()),
        Ok(false) => Err("the buffer changed after it was given".into()),
        Err(err) => Err(format!("{err:?}").into()),
    }
}
