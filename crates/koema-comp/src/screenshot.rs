//! Screenshots: Print takes the whole monitor the pointer is on, Shift+Print an area
//! the user drags, Alt+Print the active window. Koema Comp does it all itself, with what it already
//! has: it draws the monitor (or the window) apart from the frame shown, as for a window's
//! prévia, leaves the pointer out, encodes a PNG, saves it in the Pictures folder, offers it as
//! the clipboard (`image/png`) and tells the Koema Shell, which says "Captura salva". No client
//! can take a screenshot this way, nor with `wlr-screencopy`, which stays closed to them.
//!
//! The area is chosen on a dimmed monitor Koema Comp draws itself, with a crosshair, while the
//! pointer and the keyboard are its alone: the drag is a rubber band, Esc cancels.
//!
//! Print opens the choice with the capture bar: the Koema Shell draws the bar (a layer surface
//! of the namespace `koema-capture-bar`) above the dimming and tells what the user chooses
//! (photo or video, the sounds, the target); Koema Comp keeps the choice, owns the pointer
//! everywhere but over the bar, and takes the picture or starts the recording
//! ([`crate::recording`]). The bar, the dimming, the crosshair and the outline are never in a
//! picture or a video. Ctrl+Print records the monitor, Ctrl+Shift+Print an area.
//!
//! Locked, nothing is taken: not asked for, not served, and a choice under way is dropped.

use std::{
    io::Write,
    path::{Path, PathBuf},
};

use smithay::{
    backend::renderer::{
        element::{Id, Kind, solid::SolidColorRenderElement},
        gles::GlesRenderer,
        utils::CommitCounter,
    },
    input::pointer::CursorIcon,
    output::Output,
    utils::{Logical, Physical, Point, Rectangle, Size, Transform},
};

use gettextrs::gettext;

use crate::{
    State,
    recording::{End, Sound},
    render::{OutputElement, read_output, thumbnail},
    window::WindowElement,
};

/// What the user is pointing at while the capture bar is shown.
#[derive(Clone, Copy, PartialEq)]
enum Target {
    Area,
    Window,
}

/// What the clipboard offers.
pub(crate) const MIME: &str = "image/png";
/// evdev's left button.
const BTN_LEFT: u32 = 0x110;
/// The width of the rubber band's outline, in pixels.
const OUTLINE: i32 = 2;
/// The namespace of the capture bar, the layer surface of the Koema Shell.
pub(crate) const CAPTURE_BAR: &str = "koema-capture-bar";
/// A choice smaller than this, in pixels, in either direction, is a click and not an area.
const LEAST: i32 = 3;

/// A screenshot asked for and not yet taken: taken at the next frame check, which has a renderer.
pub(crate) enum Asked {
    /// All of a monitor.
    Screen(Output),
    /// A part of a monitor, in its pixels.
    Area(Output, Rectangle<i32, Physical>),
    Window(WindowElement),
}

/// The area being chosen: the user has not pressed yet (`from` is none) or is dragging.
pub(crate) struct Choosing {
    output: Output,
    from: Option<Point<f64, Logical>>,
    to: Point<f64, Logical>,
    /// The area becomes a recording, not a picture.
    video: bool,
    sound: Sound,
    /// A video's frames a second: 30 or 60.
    fps: u32,
    /// The capture bar of the Koema Shell is shown, and its switches are in the fields above.
    bar: bool,
    target: Target,
    /// The window under the pointer, while the target is a window.
    hover: Option<WindowElement>,
}

pub struct Screenshots {
    asked: Option<Asked>,
    choosing: Option<Choosing>,
    /// Where the files go; none: the user's Pictures folder. Set by tests, which must not write
    /// into the real one.
    pub folder: Option<PathBuf>,
    /// The outline and the four dimmed parts, kept from frame to frame.
    ids: [Id; 8],
}

impl Default for Screenshots {
    fn default() -> Self {
        Self {
            asked: None,
            choosing: None,
            folder: None,
            ids: std::array::from_fn(|_| Id::new()),
        }
    }
}

impl State {
    /// Print: the monitor the pointer is on.
    pub(crate) fn screenshot_of_screen(&mut self) {
        if self.is_locked() {
            return;
        }
        let output = self.space.output_under(self.pointer_location()).next().cloned();
        if let Some(output) = output {
            self.screenshots.asked = Some(Asked::Screen(output));
            self.redraw_queued = true;
        }
    }

    /// Alt+Print: `window`, with its Moldura.
    pub(crate) fn screenshot_of_window(&mut self, window: WindowElement) {
        if !self.is_locked() {
            self.screenshots.asked = Some(Asked::Window(window));
            self.redraw_queued = true;
        }
    }

    /// Shift+Print: the monitor the pointer is on dims, and the next drag chooses the area.
    pub(crate) fn screenshot_choose_area(&mut self) {
        self.begin_choosing(false, false);
    }

    /// Print: stops the recording under way; else the choice with the capture bar on the monitor
    /// the pointer is on and, with no Koema Shell to draw the bar, the whole monitor at once.
    /// Print again, with the bar shown, ends the choice.
    pub(crate) fn capture_key(&mut self) {
        if self.is_locked() {
            return;
        }
        if self.is_recording() {
            return self.stop_recording(End::Saved);
        }
        if self.screenshots.choosing.as_ref().is_some_and(|c| c.bar) {
            self.cancel_screenshots();
            return self.pointer_back_to_the_apps();
        }
        let output = self.space.output_under(self.pointer_location()).next().cloned();
        match output {
            Some(output) if self.capture_bar_available(&output) => self.begin_choosing(false, true),
            _ => self.screenshot_of_screen(),
        }
    }

    /// Ctrl+Print: records the monitor the pointer is on, or stops the recording under way.
    pub(crate) fn record_screen_key(&mut self) {
        if self.is_locked() {
            return;
        }
        if self.is_recording() {
            return self.stop_recording(End::Saved);
        }
        let output = self.space.output_under(self.pointer_location()).next().cloned();
        if let Some(output) = output {
            self.start_recording(&output, None, Sound::default(), crate::recording::SLOW);
        }
    }

    /// Ctrl+Shift+Print: the area to record is chosen as for a screenshot; or stops the
    /// recording under way.
    pub(crate) fn record_area_key(&mut self) {
        if self.is_locked() {
            return;
        }
        if self.is_recording() {
            return self.stop_recording(End::Saved);
        }
        self.begin_choosing(true, false);
    }

    /// The monitor the pointer is on dims, the pointer and the keyboard are Koema Comp's (but
    /// over the bar, which is the Koema Shell's), and the next drag chooses the area.
    fn begin_choosing(&mut self, video: bool, bar: bool) {
        let pointer = self.seat.get_pointer().unwrap();
        if self.is_locked() || pointer.is_grabbed() || self.screenshots.choosing.is_some() {
            return;
        }
        let at = self.pointer_location();
        let Some(output) = self.space.output_under(at).next().cloned() else {
            return;
        };
        // each time the bar is shown the choice starts the same
        let bar = bar && self.tell_capture_bar_show(&output);
        self.screenshots.choosing = Some(Choosing {
            output,
            from: None,
            to: at,
            video,
            sound: Sound::default(),
            fps: crate::recording::SLOW,
            bar,
            target: Target::Area,
            hover: None,
        });
        self.impose_cursor(Some(CursorIcon::Crosshair));
        self.redraw_queued = true;
    }

    /// The choice is over, with nothing more to take or already taken: the bar goes down, the
    /// keyboard goes back to the window and the pointer to the apps.
    fn end_choosing(&mut self) {
        if self.screenshots.choosing.take().is_none() {
            return;
        }
        self.tell_capture_bar_hide();
        self.impose_cursor(None);
        if self
            .focused_layer()
            .is_some_and(|layer| layer.namespace() == CAPTURE_BAR)
        {
            self.give_keyboard_back();
        }
        self.pointer_back_to_the_apps();
        self.redraw_queued = true;
    }

    /// The bar's switches: the next thing chosen is a picture or a video, with these sounds.
    pub(crate) fn capture_options(&mut self, video: bool, computer: bool, microphone: bool) {
        if self.is_locked() {
            return;
        }
        let Some(choosing) = self.screenshots.choosing.as_mut().filter(|c| c.bar) else {
            return;
        };
        choosing.video = video;
        choosing.sound = Sound { computer, microphone };
        // a window is never recorded
        if video && choosing.target == Target::Window {
            choosing.target = Target::Area;
            choosing.hover = None;
        }
        self.redraw_queued = true;
    }

    /// The bar's frames a second: 60, or else 30.
    pub(crate) fn capture_rate(&mut self, frames: u32) {
        if self.is_locked() {
            return;
        }
        if let Some(choosing) = self.screenshots.choosing.as_mut().filter(|c| c.bar) {
            choosing.fps = if frames == crate::recording::FAST { frames } else { crate::recording::SLOW };
        }
    }

    /// One of the bar's three targets. A screen is taken, or its recording starts, at once.
    pub(crate) fn capture_target(&mut self, target: koema_protocol::server::koema_shell_v1::CaptureTarget) {
        use koema_protocol::server::koema_shell_v1::CaptureTarget as T;
        if self.is_locked() {
            return;
        }
        let Some(choosing) = self.screenshots.choosing.as_mut().filter(|c| c.bar) else {
            return;
        };
        match target {
            T::Area => {
                choosing.target = Target::Area;
                choosing.hover = None;
                choosing.from = None;
            }
            // with a video the target is ignored
            T::Window if choosing.video => {}
            T::Window => {
                choosing.target = Target::Window;
                choosing.from = None;
            }
            T::Screen => {
                let (output, video, sound, fps) =
                    (choosing.output.clone(), choosing.video, choosing.sound, choosing.fps);
                self.end_choosing();
                if video {
                    self.start_recording(&output, None, sound, fps);
                } else {
                    self.screenshots.asked = Some(Asked::Screen(output));
                }
            }
            _ => {}
        }
        self.redraw_queued = true;
    }

    /// The bar's own way out.
    pub(crate) fn capture_cancel(&mut self) {
        if self.screenshots.choosing.as_ref().is_some_and(|c| c.bar) {
            self.cancel_screenshots();
            self.pointer_back_to_the_apps();
        }
    }

    /// Whether the capture bar is shown.
    pub fn capture_bar_shown(&self) -> bool {
        self.screenshots.choosing.as_ref().is_some_and(|c| c.bar)
    }

    /// The surface of the capture bar under `pos`, with its place, while the bar is shown on
    /// the monitor of the choice: the only thing there that is not Koema Comp's.
    pub(crate) fn capture_bar_under(
        &self,
        pos: Point<f64, Logical>,
    ) -> Option<(smithay::reexports::wayland_server::protocol::wl_surface::WlSurface, Point<f64, Logical>)>
    {
        use smithay::desktop::{WindowSurfaceType, layer_map_for_output};
        let output = &self.screenshots.choosing.as_ref().filter(|c| c.bar)?.output;
        let origin = self.space.output_geometry(output)?.loc;
        let map = layer_map_for_output(output);
        let layer = map.layers().find(|layer| layer.namespace() == CAPTURE_BAR)?;
        let at = map.layer_geometry(layer)?.loc + origin;
        layer
            .surface_under(pos - at.to_f64(), WindowSurfaceType::ALL)
            .map(|(surface, p)| (surface, (p + at).to_f64()))
    }

    /// Whether an area is being chosen: the pointer and the keyboard are not the apps'.
    pub fn choosing_area(&self) -> bool {
        self.screenshots.choosing.is_some()
    }

    /// Esc, or the lock, or another TTY: nothing is taken.
    pub(crate) fn cancel_screenshots(&mut self) {
        self.screenshots.asked = None;
        self.end_choosing();
    }

    /// The area is no longer chosen: the pointer is the apps' again, with the one under it
    /// getting it (and a pointer constraint it asked for) now, not at the next motion.
    pub(crate) fn pointer_back_to_the_apps(&mut self) {
        self.pointer_motion(self.pointer_location(), smithay::backend::input::InputTime::now());
    }

    /// The pointer went to `pos` while an area is chosen: the rubber band follows.
    pub(crate) fn choosing_moved(&mut self, pos: Point<f64, Logical>) {
        let window = match self.screenshots.choosing.as_ref() {
            Some(c) if c.target == Target::Window => {
                let output = self.space.output_under(pos).next();
                output
                    .filter(|output| **output == c.output)
                    .and_then(|_| self.space.element_under(pos))
                    .map(|(window, _)| window.clone())
            }
            _ => None,
        };
        // over the capture bar the pointer is the bar's own, not the chooser's crosshair
        if self.screenshots.choosing.is_some() {
            let icon = (self.capture_bar_under(pos).is_none()).then_some(CursorIcon::Crosshair);
            if self.cursor.imposed() != icon {
                self.impose_cursor(icon);
            }
        }
        if let Some(choosing) = &mut self.screenshots.choosing {
            choosing.to = pos;
            if choosing.target == Target::Window {
                choosing.hover = window;
            }
            self.redraw_queued = true;
        }
    }

    /// A button while an area is chosen: left down starts the band, left up ends the choice
    /// (a click with no drag chooses nothing yet). No other button does anything.
    pub(crate) fn choosing_button(&mut self, button: u32, pressed: bool) {
        let Some(choosing) = &mut self.screenshots.choosing else {
            return;
        };
        if button != BTN_LEFT {
            return;
        }
        // a window: the click takes the one marked, as Alt+Print does
        if choosing.target == Target::Window {
            if !pressed && let Some(window) = choosing.hover.clone() {
                self.end_choosing();
                self.screenshots.asked = Some(Asked::Window(window));
            }
            return self.redraw_queued = true;
        }
        if pressed {
            choosing.from = Some(choosing.to);
            return self.redraw_queued = true;
        }
        let Some(from) = choosing.from.take() else {
            return;
        };
        let area = physical_area(&choosing.output, from, choosing.to);
        if area.size.w < LEAST || area.size.h < LEAST {
            return self.redraw_queued = true;
        }
        let (output, video, sound, fps) =
            (choosing.output.clone(), choosing.video, choosing.sound, choosing.fps);
        self.end_choosing();
        if video {
            return self.start_recording(&output, Some(area), sound, fps);
        }
        // taken at the next frame, which no longer has the dimming
        self.screenshots.asked = Some(Asked::Area(output, area));
        self.redraw_queued = true;
    }

    /// Whether a screenshot of `output` waits for a frame check.
    pub(crate) fn screenshot_asked_of(&self, output: &Output) -> bool {
        match &self.screenshots.asked {
            Some(Asked::Screen(o) | Asked::Area(o, _)) => o == output,
            Some(Asked::Window(_)) => true,
            None => false,
        }
    }

    /// What is drawn over everything else of `output` while its area is chosen: the dimming of
    /// all of it, or of all but the band, and the band's outline.
    pub(crate) fn choosing_elements(&self, output: &Output) -> Vec<OutputElement> {
        let Some(choosing) = self.screenshots.choosing.as_ref().filter(|c| c.output == *output) else {
            return Vec::new();
        };
        let size = crate::render::upright_size(output);
        let rect = |x, y, w, h| Rectangle::<i32, Physical>::new((x, y).into(), (w, h).into());
        let ids = &self.screenshots.ids;
        let mut elements = Vec::new();
        let mut add = |slot: usize, area: Rectangle<i32, Physical>, color: [f32; 4]| {
            if area.size.w > 0 && area.size.h > 0 {
                let element = SolidColorRenderElement::new(
                    ids[slot].clone(),
                    area,
                    CommitCounter::default(),
                    color,
                    Kind::Unspecified,
                );
                elements.push(OutputElement::Solid(element));
            }
        };
        const DIM: [f32; 4] = [0.0, 0.0, 0.0, 0.45];
        const LINE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
        let marked = match (choosing.target, &choosing.hover, choosing.from) {
            (Target::Window, Some(window), _) => self.space.element_geometry(window).map(|geometry| {
                let scale = output.current_scale().fractional_scale();
                let origin = output.current_location();
                let (x, y) = ((geometry.loc.x - origin.x), (geometry.loc.y - origin.y));
                let (x, y) = ((f64::from(x) * scale).round() as i32, (f64::from(y) * scale).round() as i32);
                let (w, h) = (
                    (f64::from(geometry.size.w) * scale).round() as i32,
                    (f64::from(geometry.size.h) * scale).round() as i32,
                );
                Rectangle::<i32, Physical>::new((x, y).into(), (w, h).into())
            }),
            (Target::Window, None, _) => None,
            (Target::Area, _, Some(from)) => Some(physical_area(output, from, choosing.to)),
            _ => None,
        };
        match marked {
            None => add(0, Rectangle::from_size(size), DIM),
            Some(area) => {
                let (Point { x, y, .. }, Size { w, h, .. }) = (area.loc, area.size);
                let (right, bottom) = (x + w, y + h);
                add(4, rect(x - OUTLINE, y - OUTLINE, w + 2 * OUTLINE, OUTLINE), LINE);
                add(5, rect(x - OUTLINE, bottom, w + 2 * OUTLINE, OUTLINE), LINE);
                add(6, rect(x - OUTLINE, y, OUTLINE, h), LINE);
                add(7, rect(right, y, OUTLINE, h), LINE);
                add(0, rect(0, 0, size.w, y), DIM);
                add(1, rect(0, bottom, size.w, size.h - bottom), DIM);
                add(2, rect(0, y, x, h), DIM);
                add(3, rect(right, y, size.w - right, h), DIM);
            }
        }
        elements
    }

    /// Where the pictures go: the Pictures folder of the user's `user-dirs.dirs`, else
    /// `~/Imagens`, and in it `Capturas de tela`.
    fn screenshot_folder(&self) -> Option<PathBuf> {
        let base = match &self.screenshots.folder {
            Some(folder) => folder.clone(),
            None => pictures_folder()?,
        };
        Some(base.join(gettext("Capturas de tela")))
    }

    /// Keeps `png`: saved, offered as the clipboard and told to the Koema Shell. The file is not
    /// a reason to lose the clipboard, nor the clipboard a reason to lose the file.
    fn keep_screenshot(&mut self, png: Vec<u8>) {
        let saved = self
            .screenshot_folder()
            .ok_or("no home".into())
            .and_then(|folder| save(&folder, &png));
        let path = match saved {
            Ok(path) => path.to_string_lossy().into_owned(),
            Err(err) => {
                eprintln!("Koema Comp: screenshot: {err}");
                String::new()
            }
        };
        self.offer_kept(vec![(MIME.to_owned(), png)].into());
        self.tell_screenshot(&path);
    }
}

/// `from` to `to`, on `output`, as pixels of it: kept on it, the corners in any order.
fn physical_area(
    output: &Output,
    from: Point<f64, Logical>,
    to: Point<f64, Logical>,
) -> Rectangle<i32, Physical> {
    let scale = output.current_scale().fractional_scale();
    let origin = output.current_location();
    let size = crate::render::upright_size(output);
    let pixel = |p: Point<f64, Logical>| {
        let x = ((p.x - f64::from(origin.x)) * scale).round() as i32;
        let y = ((p.y - f64::from(origin.y)) * scale).round() as i32;
        (x.clamp(0, size.w), y.clamp(0, size.h))
    };
    let (a, b) = (pixel(from), pixel(to));
    let (x, y) = (a.0.min(b.0), a.1.min(b.1));
    Rectangle::new((x, y).into(), (a.0.max(b.0) - x, a.1.max(b.1) - y).into())
}

/// The Pictures folder as `user-dirs.dirs` says (what `xdg-user-dir PICTURES` reads), else
/// `~/Imagens`. None without a home.
fn pictures_folder() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").filter(|home| !home.is_empty())?);
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from);
    Some(pictures_folder_in(&home, config))
}

/// [`pictures_folder`] for a `home` and a configuration folder (none: `home/.config`).
fn pictures_folder_in(home: &Path, config: Option<PathBuf>) -> PathBuf {
    let config = config.unwrap_or_else(|| home.join(".config"));
    let listed = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let line = listed
        .lines()
        .find_map(|line| line.trim().strip_prefix("XDG_PICTURES_DIR="))
        .map(|value| value.trim().trim_matches('"'));
    match line {
        Some(dir) => match dir.strip_prefix("$HOME") {
            Some(rest) => home.join(rest.trim_start_matches('/')),
            None => PathBuf::from(dir),
        },
        None => home.join(gettext("Imagens")),
    }
}

/// The file named for the moment, in `folder`, made if it is not there; "(2)" and on if the name
/// is taken.
fn save(folder: &Path, png: &[u8]) -> Result<PathBuf, Box<dyn std::error::Error>> {
    std::fs::create_dir_all(folder)?;
    let now = gio::glib::DateTime::now_local()?;
    let stem = gettext("Captura de tela de {}").replace("{}", &now.format("%Y-%m-%d %H-%M-%S")?);
    for number in 1.. {
        let name = match number {
            1 => format!("{stem}.png"),
            n => format!("{stem} ({n}).png"),
        };
        let path = folder.join(name);
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                file.write_all(png)?;
                return Ok(path);
            }
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err.into()),
        }
    }
    unreachable!()
}

/// A PNG of `rgba` (four bytes a pixel, rows from the top), compressed fast: the frame waits.
fn encode(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, png::EncodingError> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    encoder.write_header()?.write_image_data(rgba)?;
    Ok(out)
}

/// Takes the screenshot asked for, if it is of `output` (or a window's), of what `elements`
/// draw on it without the pointer's first `pointer_elements`.
pub(crate) fn serve(
    state: &mut State,
    renderer: &mut GlesRenderer,
    elements: &[OutputElement],
    pointer_elements: usize,
    output: &Output,
) {
    if !state.screenshot_asked_of(output) {
        return;
    }
    let Some(asked) = state.screenshots.asked.take() else {
        return;
    };
    if state.is_locked() {
        return;
    }
    let drawn = &elements[pointer_elements.min(elements.len())..];
    let picture = match asked {
        Asked::Screen(output) => {
            read_output(renderer, drawn, &output, Transform::Normal).map(|(size, mut rgba)| {
                // the monitor is opaque
                rgba.as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .for_each(|pixel| pixel[3] = 255);
                (size.w as u32, size.h as u32, rgba)
            })
        }
        Asked::Area(output, area) => read_output(renderer, drawn, &output, Transform::Normal)
            .map(|(size, rgba)| cropped(size.w as usize, &rgba, area)),
        Asked::Window(window) => thumbnail(state, renderer, &window, (1 << 15, 1 << 15))
            .map(|(size, mut rgba)| {
                // drawn premultiplied, wanted straight
                for pixel in rgba.as_chunks_mut::<4>().0 {
                    let alpha = u32::from(pixel[3]);
                    if alpha != 0 && alpha != 255 {
                        for channel in &mut pixel[..3] {
                            *channel = (u32::from(*channel) * 255 / alpha).min(255) as u8;
                        }
                    }
                }
                (size.w as u32, size.h as u32, rgba)
            })
            .ok_or_else(|| "the window has nothing to draw".into()),
    };
    match picture
        .map_err(|err| err.to_string())
        .and_then(|(w, h, rgba)| encode(w, h, &rgba).map_err(|err| err.to_string()))
    {
        Ok(png) => state.keep_screenshot(png),
        Err(err) => eprintln!("Koema Comp: screenshot: {err}"),
    }
}

/// The rows and columns of `area` in `rgba`, `width` pixels a row.
fn cropped(width: usize, rgba: &[u8], area: Rectangle<i32, Physical>) -> (u32, u32, Vec<u8>) {
    let (x, y) = (area.loc.x as usize, area.loc.y as usize);
    let (w, h) = (area.size.w as usize, area.size.h as usize);
    let mut out = Vec::with_capacity(w * h * 4);
    for row in y..y + h {
        let from = (row * width + x) * 4;
        out.extend_from_slice(&rgba[from..from + w * 4]);
    }
    out.as_chunks_mut::<4>()
        .0
        .iter_mut()
        .for_each(|pixel| pixel[3] = 255);
    (w as u32, h as u32, out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pictures_folder_is_the_one_user_dirs_names_else_imagens() {
        let root = std::env::temp_dir().join(format!("koema-comp-userdirs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, config) = (root.join("home"), root.join("config"));
        std::fs::create_dir_all(&config).unwrap();
        assert_eq!(pictures_folder_in(&home, None), home.join("Imagens"), "no file");
        std::fs::write(
            config.join("user-dirs.dirs"),
            "# comment\nXDG_DOWNLOAD_DIR=\"$HOME/Baixados\"\nXDG_PICTURES_DIR=\"$HOME/Fotos\"\n",
        )
        .unwrap();
        assert_eq!(
            pictures_folder_in(&home, Some(config.clone())),
            home.join("Fotos")
        );
        assert_eq!(
            pictures_folder_in(&home, None),
            home.join("Imagens"),
            "home/.config has none"
        );
        std::fs::write(config.join("user-dirs.dirs"), "XDG_PICTURES_DIR=\"/mnt/fotos\"\n").unwrap();
        assert_eq!(
            pictures_folder_in(&home, Some(config)),
            PathBuf::from("/mnt/fotos")
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
