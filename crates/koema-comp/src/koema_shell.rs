//! Protocolo Koema, server side: `koema_shell_v1`, what Koema Comp tells the Koema Shell beyond
//! the standard protocols, such as the Área de Trabalho of each window.
//!
//! Windows and Áreas de Trabalho are named by the handles the client got from the window list
//! (`foreign_toplevel`) and the Áreas de Trabalho list (`ext_workspace`). As with those lists,
//! once per loop, after both were refreshed, [`State::refresh_koema_shells`] sends each client
//! only the pairs that changed since it was last told, the errors of the configuration
//! files ([`State::config_errors`]) when they changed, the keyboard's layouts and the one in
//! force when they changed, and the serial of each monitor it bound.
//!
//! From version 6 it is told the Tiling of each Área de Trabalho and window and the layouts
//! there are, and asks for changes to the Área a monitor shows.
//!
//! From version 18 it is told which windows ask for the user's attention (an app without the
//! focus asked to be activated and was not granted it, or an X11 window set its urgency hint)
//! until they get the focus: [`State::window_asks_attention`].
//!
//! From version 5 the shell tells where things that have no window open from: the button of
//! each Painel and what was clicked to launch an app. Koema Comp keeps them, in screen
//! coordinates, for the animations to read ([`State::panel_origin`],
//! [`State::take_launch_origin`]).

use std::time::{Duration, Instant};

use koema_protocol::server::koema_shell_v1::{self, KoemaShellV1};
use smithay::desktop::layer_map_for_output;
use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
use smithay::reexports::{
    wayland_protocols::ext::workspace::v1::server::ext_workspace_handle_v1::ExtWorkspaceHandleV1,
    wayland_protocols_wlr::foreign_toplevel::v1::server::zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
    wayland_server::{
        Client, DataInit, DisplayHandle, New, Resource,
        backend::{ClientId, GlobalId},
        protocol::{wl_output::WlOutput, wl_surface::WlSurface},
    },
};
use smithay::utils::{Logical, Point, Rectangle};
use smithay::wayland::{Dispatch2, GlobalDispatch2};

use koema_config::koema_comp::TilingLayout;
use smithay::output::Output;

use crate::{
    ClientState, State,
    animation::monotonic_now,
    handlers::xdg_shell::TOKEN_LIFETIME,
    keyboard::Layout,
    window::WindowElement,
    workspaces::{WindowMode, Workspace},
};

#[derive(Default)]
pub struct KoemaShells {
    /// The bound `koema_shell_v1` objects, with what each was told last.
    bound: Vec<Told>,
    /// Where each Painel opens from, by its surface, until the surface goes.
    panels: Vec<(WlSurface, Rectangle<i32, Logical>)>,
    /// Where each launched app's window opens from, by its activation token, with when it was
    /// told, for as long as a token lives.
    launches: Vec<(String, Rectangle<i32, Logical>, Duration)>,
}

struct Told {
    shell: KoemaShellV1,
    /// The (window, Área de Trabalho) pairs.
    areas: Vec<(ZwlrForeignToplevelHandleV1, ExtWorkspaceHandleV1)>,
    errors: Vec<koema_config::FileError>,
    /// The keyboard's layouts and the index of the one in force; none before the first.
    layouts: Option<Vec<Layout>>,
    active: Option<usize>,
    /// The monitors whose serial it was told.
    serials: Vec<WlOutput>,
    /// From version 6, the Tiling: the names of the layouts, none before the first list; what
    /// each Área de Trabalho and each window was told; and whether a `tiling_done` was sent.
    tiling_layouts: Option<Vec<String>>,
    area_tiling: Vec<(ExtWorkspaceHandleV1, AreaTiling)>,
    window_tiling: Vec<(ZwlrForeignToplevelHandleV1, [u32; 4])>,
    tiling_told: bool,
    /// From version 7, the monitor the shortcuts act on, as told.
    active_output: Option<WlOutput>,
    /// From version 9, whether a lock request will be answered, as told.
    lock_available: Option<bool>,
    /// From version 10, whether "mostrar a área de trabalho" would bring windows back on each
    /// monitor, as told.
    desktops_shown: Vec<(WlOutput, bool)>,
    /// From version 16, whether the screen is being captured, as told.
    sharing: Option<bool>,
    /// From version 17, whether the session is locked, as told.
    session_locked: Option<bool>,
    /// From version 18, the windows told as asking for attention.
    attention: Vec<ZwlrForeignToplevelHandleV1>,
    /// From version 20, whether Caps Lock is on, as told.
    caps_lock: Option<bool>,
    /// From version 21, whether the capture bar was shown to it and not yet taken down, and the
    /// recording it was told started.
    bar: bool,
    recording: Option<u64>,
}

/// An Área de Trabalho's mode, the name of its layout (empty for none) and whether it has a
/// window in monóculo.
type AreaTiling = (koema_shell_v1::WindowMode, String, bool);

/// The longest file or reason told, in bytes: a Wayland message carries at most 4096, and a
/// reason may quote a whole line of the file.
const MAX_TEXT: usize = 1024;

fn clamp(text: &str) -> &str {
    let mut end = text.len().min(MAX_TEXT);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

impl State {
    /// Tells each bound `koema_shell_v1` the windows whose Área de Trabalho it has not been told
    /// yet: new windows, windows on another Área, and Áreas or windows its client got a handle
    /// for since; the configuration's errors, if they are not those it was told; and, from
    /// version 4, the keyboard's layouts and the one in force likewise, and the serial of each
    /// monitor it bound since. Comparing here, once per loop, catches every way the layout
    /// changes: a shortcut, an XKB option, the shell's request, a new keymap.
    pub(crate) fn refresh_koema_shells(&mut self) {
        // before the early return: what a shell told outlives it
        let now = self.origins_now();
        let shells = &mut self.koema_shells;
        shells.panels.retain(|(panel, _)| panel.is_alive());
        shells
            .launches
            .retain(|(_, _, at)| now.saturating_sub(*at) < TOKEN_LIFETIME);
        // getting the focus ends a window's request, whoever is told
        if let Some(active) = self.active_window() {
            active.set_asks_attention(false);
        }
        if self.koema_shells.bound.is_empty() {
            return;
        }
        let asking: Vec<_> = self
            .foreign_toplevels
            .handles()
            .filter(|(window, _)| window.asks_attention())
            .map(|(_, handle)| handle.clone())
            .collect();
        let areas: Vec<_> = self
            .foreign_toplevels
            .handles()
            .filter_map(|(window, handle)| Some((handle.clone(), self.workspace_of(window)?)))
            .collect();
        let v4 = |told: &Told| told.shell.version() >= koema_shell_v1::EVT_KEYBOARD_LAYOUT_SINCE;
        let (layouts, active) = if self.koema_shells.bound.iter().any(v4) {
            self.layouts_in_force()
        } else {
            Default::default()
        };
        let active_output = self.active_output();
        let v6 = |told: &Told| told.shell.version() >= koema_shell_v1::EVT_TILING_DONE_SINCE;
        // the Tiling of every Área de Trabalho and of every window with a handle
        let mut tiling_layouts = Vec::new();
        let mut area_tiling = Vec::new();
        let mut window_tiling = Vec::new();
        if self.koema_shells.bound.iter().any(v6) {
            let builtin = TilingLayout::VALUES.iter().map(|(_, name)| (*name).to_owned());
            let custom = self
                .config
                .tiling
                .layouts
                .iter()
                .map(|layout| layout.name.clone());
            tiling_layouts = builtin.chain(custom).collect();
            for workspace in self.all_workspaces() {
                let mode = match workspace.mode {
                    WindowMode::Floating => koema_shell_v1::WindowMode::Floating,
                    WindowMode::Tiling => koema_shell_v1::WindowMode::Tiling,
                };
                let layout = workspace.layout.as_ref().map(|layout| layout.name().to_owned());
                let told = (mode, layout.unwrap_or_default(), workspace.monocle.is_some());
                area_tiling.push((workspace.id, told));
            }
            for (window, handle) in self.foreign_toplevels.handles() {
                let id = self.workspace_of(window);
                let workspace = self.all_workspaces().find(|workspace| Some(workspace.id) == id);
                if let Some(workspace) = workspace {
                    window_tiling.push((handle.clone(), workspace.told_of(window)));
                }
            }
        }
        for Told {
            shell,
            areas: told,
            errors,
            layouts: layouts_told,
            active: active_told,
            serials,
            tiling_layouts: tiling_layouts_told,
            area_tiling: area_tiling_told,
            window_tiling: window_tiling_told,
            tiling_told,
            active_output: active_output_told,
            lock_available: _,
            desktops_shown: _,
            sharing: _,
            session_locked: _,
            attention: attention_told,
            caps_lock: _,
            bar: _,
            recording: _,
        } in &mut self.koema_shells.bound
        {
            // the client may be gone already
            let Some(client) = shell.client() else {
                continue;
            };
            if shell.version() >= koema_shell_v1::EVT_TOPLEVEL_ATTENTION_SINCE {
                let of_client = |handle: &&ZwlrForeignToplevelHandleV1| {
                    handle.client().is_some_and(|c| c.id() == client.id())
                };
                let now: Vec<_> = asking.iter().filter(of_client).cloned().collect();
                for handle in attention_told.iter().filter(|h| !now.contains(h)) {
                    // a window that closed is not told anything
                    if handle.is_alive() {
                        shell.toplevel_attention(handle, 0);
                    }
                }
                for handle in now.iter().filter(|h| !attention_told.contains(h)) {
                    shell.toplevel_attention(handle, 1);
                }
                *attention_told = now;
            }
            let of_client = areas
                .iter()
                .filter(|(handle, _)| handle.client().is_some_and(|c| c.id() == client.id()));
            // shortcut: a client with two Áreas de Trabalho lists is told of the first one's
            // handle only; upgrade if the Koema Shell ever binds two
            let now: Vec<_> = of_client
                .filter_map(|(handle, id)| {
                    let area = self.ext_workspaces.handles_of(&client, *id).into_iter().next()?;
                    Some((handle.clone(), area))
                })
                .collect();
            for (toplevel, area) in &now {
                if !told.iter().any(|(t, a)| t == toplevel && a == area) {
                    shell.toplevel_workspace(toplevel, area);
                }
            }
            *told = now;
            if shell.version() >= koema_shell_v1::EVT_CONFIG_ERROR_SINCE && *errors != self.config_errors {
                for error in &self.config_errors {
                    let line = error.line.and_then(|line| u32::try_from(line).ok()).unwrap_or(0);
                    let file = error.file.to_string_lossy();
                    shell.config_error(clamp(&file).to_owned(), line, clamp(&error.reason).to_owned());
                }
                shell.config_errors_done();
                errors.clone_from(&self.config_errors);
            }
            if shell.version() < koema_shell_v1::EVT_KEYBOARD_LAYOUT_SINCE {
                continue;
            }
            if layouts_told.as_ref() != Some(&layouts) {
                for (codes, name) in &layouts {
                    let (code, variant) = codes.clone().unwrap_or_default();
                    let [code, variant, name] = [&code, &variant, name].map(|text| clamp(text).to_owned());
                    shell.keyboard_layout(code, variant, name);
                }
                shell.keyboard_layouts_done();
                *layouts_told = Some(layouts.clone());
                // the protocol tells the layout in force after every list
                *active_told = None;
            }
            if *active_told != Some(active) {
                shell.active_keyboard_layout(active as u32);
                *active_told = Some(active);
            }
            let outputs: Vec<_> = self
                .space
                .outputs()
                .flat_map(|output| output.client_outputs(&client).map(move |wl| (output, wl)))
                .collect();
            serials.retain(|told| told.is_alive());
            for (output, wl_output) in outputs {
                if !serials.contains(&wl_output) {
                    let serial = output.physical_properties().serial_number;
                    // the real session writes "Unknown" for a serial the EDID lacks
                    let serial = if serial == "Unknown" {
                        String::new()
                    } else {
                        serial
                    };
                    shell.output_serial(&wl_output, clamp(&serial).to_owned());
                    serials.push(wl_output);
                }
            }
            if shell.version() >= koema_shell_v1::EVT_ACTIVE_OUTPUT_SINCE {
                let now = active_output
                    .as_ref()
                    .and_then(|output| output.client_outputs(&client).next());
                if let Some(output) = now.filter(|now| Some(now) != active_output_told.as_ref()) {
                    shell.active_output(&output);
                    *active_output_told = Some(output);
                }
            }
            if shell.version() < koema_shell_v1::EVT_TILING_DONE_SINCE {
                continue;
            }
            if tiling_layouts_told.as_ref() != Some(&tiling_layouts) {
                for name in &tiling_layouts {
                    shell.tiling_layout(clamp(name).to_owned());
                }
                shell.tiling_layouts_done();
                *tiling_layouts_told = Some(tiling_layouts.clone());
            }
            // as with `toplevel_workspace`: the first handle of each Área de Trabalho, and the
            // windows already told theirs
            let areas_now: Vec<_> = area_tiling
                .iter()
                .filter_map(|(id, tiling)| {
                    let handle = self.ext_workspaces.handles_of(&client, *id).into_iter().next()?;
                    Some((handle, tiling.clone()))
                })
                .collect();
            let windows_now: Vec<_> = window_tiling
                .iter()
                .filter(|(handle, _)| told.iter().any(|(toplevel, _)| toplevel == handle))
                .cloned()
                .collect();
            let mut sent = false;
            for (handle, (mode, layout, monocle)) in
                areas_now.iter().filter(|area| !area_tiling_told.contains(area))
            {
                shell.workspace_tiling(handle, *mode, clamp(layout).to_owned(), (*monocle).into());
                sent = true;
            }
            for (handle, [floating, stack, index, shown]) in windows_now
                .iter()
                .filter(|window| !window_tiling_told.contains(window))
            {
                shell.toplevel_tiling(handle, *floating, *stack, *index, *shown);
                sent = true;
            }
            if sent || !*tiling_told {
                shell.tiling_done();
                *tiling_told = true;
            }
            *area_tiling_told = areas_now;
            *window_tiling_told = windows_now;
        }
    }

    /// The monitor the user is on: the active window's or, without one, the pointer's.
    pub(crate) fn active_output(&self) -> Option<Output> {
        // the window a Painel, such as the Menu itself, gives the keyboard back to counts
        let window_output = self
            .active_window()
            .and_then(|w| self.output_of(&self.root_of(&w)));
        window_output.or_else(|| self.space.output_under(self.pointer_location()).next().cloned())
    }

    /// The Menu Iniciar's keyboard gesture: asks the Koema Shell to open it on the active
    /// window's monitor or, without one, the pointer's, or to close it. Nothing without a shell.
    /// The taskbar gesture: gives the keyboard back if a taskbar has it, or asks the Koema Shell
    /// to give it to its taskbar on the active monitor, which it then may take for a second.
    pub(crate) fn ask_for_taskbar_keyboard(&mut self) {
        if self.is_locked() {
            return;
        }
        if self
            .focused_layer()
            .is_some_and(|layer| layer.namespace() == "koema-taskbar")
        {
            self.give_keyboard_back();
            return;
        }
        let Some(output) = self.active_output() else {
            return;
        };
        for Told { shell, .. } in &self.koema_shells.bound {
            if shell.version() < koema_shell_v1::EVT_TASKBAR_KEYBOARD_SINCE {
                continue;
            }
            let Some(client) = shell.client() else {
                continue;
            };
            if let Some(wl_output) = output.client_outputs(&client).next() {
                shell.taskbar_keyboard(&wl_output);
                self.taskbar_keyboard_asked = Some((client.id(), crate::animation::monotonic_now()));
            }
        }
    }

    /// The Ilha's keyboard gesture: gives the keyboard back if a bar of the Ilha, or a Painel
    /// opened from one, has it, or asks the Koema Shell to give it to the bars of its Ilha on the
    /// active monitor, which one of them then may take for a second.
    pub(crate) fn ask_for_island_keyboard(&mut self) {
        if self.is_locked() {
            return;
        }
        let on_the_ilha = self
            .focused_layer()
            .is_some_and(|layer| layer.namespace() == "koema-island" || self.island_before_panel.is_some());
        if on_the_ilha {
            self.give_keyboard_back();
            return;
        }
        let Some(output) = self.active_output() else {
            return;
        };
        for Told { shell, .. } in &self.koema_shells.bound {
            if shell.version() < koema_shell_v1::EVT_ISLAND_KEYBOARD_SINCE {
                continue;
            }
            let Some(client) = shell.client() else {
                continue;
            };
            if let Some(wl_output) = output.client_outputs(&client).next() {
                shell.island_keyboard(&wl_output);
                self.island_keyboard_asked = Some((client.id(), crate::animation::monotonic_now()));
            }
        }
    }

    /// A media key's shortcut: tells each Koema Shell new enough to do it and show it. Locked,
    /// only the volume and the brightness (an earlier design): the player's
    /// keys are not told. Nothing without a shell.
    pub(crate) fn tell_media_key(&self, action: koema_config::shortcuts::Action) {
        use koema_config::shortcuts::Action as A;
        use koema_shell_v1::MediaKey as K;
        let key = match action {
            A::VolumeUp => K::VolumeUp,
            A::VolumeDown => K::VolumeDown,
            A::VolumeMute => K::VolumeMute,
            A::MicrophoneMute => K::MicrophoneMute,
            A::BrightnessUp => K::BrightnessUp,
            A::BrightnessDown => K::BrightnessDown,
            A::MediaPlayPause => K::PlayPause,
            A::MediaNext => K::Next,
            A::MediaPrevious => K::Previous,
            A::MediaStop => K::Stop,
            _ => return,
        };
        let of_the_player = matches!(key, K::PlayPause | K::Next | K::Previous | K::Stop);
        if self.is_locked() && of_the_player {
            return;
        }
        for Told { shell, .. } in &self.koema_shells.bound {
            if shell.version() >= koema_shell_v1::EVT_MEDIA_KEY_SINCE {
                shell.media_key(key);
            }
        }
    }

    /// A screenshot was taken: tells each Koema Shell new enough to say so, where the file is
    /// (empty: not saved). Nothing while locked, which takes none.
    pub fn tell_screenshot(&self, path: &str) {
        if self.is_locked() {
            return;
        }
        for Told { shell, .. } in &self.koema_shells.bound {
            if shell.version() >= koema_shell_v1::EVT_SCREENSHOT_SINCE {
                shell.screenshot(path.to_owned());
            }
        }
    }

    /// Tells each Koema Shell new enough the window switcher's list and selection, with the
    /// handles it has to name the windows by, to draw on the monitor the user is on.
    pub(crate) fn tell_switcher(&self) {
        let Some(open) = &self.switcher else {
            return;
        };
        for Told { shell, .. } in &self.koema_shells.bound {
            if shell.version() < koema_shell_v1::EVT_SWITCHER_SHOW_SINCE {
                continue;
            }
            let Some(client) = shell.client() else {
                continue;
            };
            let output = open.output.as_ref();
            let Some(wl_output) = output.and_then(|o| o.client_outputs(&client).next()) else {
                continue;
            };
            let (mut selected, mut told) = (0, 0);
            for (at, window) in open.windows.iter().enumerate() {
                let mut handles = self.foreign_toplevels.handles();
                // a window the Shell has no handle for yet (opened a moment ago) is left out
                let found =
                    handles.find(|(w, h)| *w == window && h.client().is_some_and(|c| c.id() == client.id()));
                if let Some((_, handle)) = found {
                    shell.switcher_entry(handle);
                    if at <= open.selected {
                        selected = told;
                    }
                    told += 1;
                }
            }
            shell.switcher_show(&wl_output, selected);
        }
    }

    /// The window switcher is over: each Koema Shell new enough takes its picture down.
    pub(crate) fn tell_switcher_gone(&self) {
        for Told { shell, .. } in &self.koema_shells.bound {
            if shell.version() >= koema_shell_v1::EVT_SWITCHER_HIDE_SINCE {
                shell.switcher_hide();
            }
        }
    }

    /// Shows the capture bar of `output` to each Koema Shell new enough; whether any was told.
    pub(crate) fn tell_capture_bar_show(&mut self, output: &Output) -> bool {
        let mut told_any = false;
        for told in &mut self.koema_shells.bound {
            if told.shell.version() < koema_shell_v1::EVT_CAPTURE_BAR_SHOW_SINCE {
                continue;
            }
            let Some(client) = told.shell.client() else {
                continue;
            };
            if let Some(wl_output) = output.client_outputs(&client).next() {
                told.shell.capture_bar_show(&wl_output);
                told.bar = true;
                told_any = true;
            }
        }
        told_any
    }

    /// Whether a Koema Shell new enough to show the capture bar on `output` is bound.
    pub(crate) fn capture_bar_available(&self, output: &Output) -> bool {
        self.koema_shells.bound.iter().any(|told| {
            told.shell.version() >= koema_shell_v1::EVT_CAPTURE_BAR_SHOW_SINCE
                && told
                    .shell
                    .client()
                    .is_some_and(|client| output.client_outputs(&client).next().is_some())
        })
    }

    /// The choice of what to capture is over: the Koema Shells that were shown the bar take it
    /// down.
    pub(crate) fn tell_capture_bar_hide(&mut self) {
        for told in &mut self.koema_shells.bound {
            if std::mem::take(&mut told.bar) {
                told.shell.capture_bar_hide();
            }
        }
    }

    /// Tells each Koema Shell new enough that a recording is under way, once, with the seconds
    /// so far (also to one that binds meanwhile); and, with no recording, forgets it was told.
    pub(crate) fn tell_recording_started(&mut self) {
        let target = self.recording.target().map(|(output, _)| output.clone());
        let id = self.recording.active_id();
        let elapsed = self.recording.elapsed();
        for told in &mut self.koema_shells.bound {
            if told.shell.version() < koema_shell_v1::EVT_RECORDING_STARTED_SINCE {
                continue;
            }
            let (Some(output), Some(id)) = (&target, id) else {
                told.recording = None;
                continue;
            };
            if told.recording == Some(id) {
                continue;
            }
            let Some(client) = told.shell.client() else {
                continue;
            };
            if let Some(wl_output) = output.client_outputs(&client).next() {
                told.shell.recording_started(&wl_output, elapsed);
                told.recording = Some(id);
            }
        }
    }

    /// Tells each Koema Shell new enough how the recordings that finished ended.
    pub(crate) fn tell_recording_stopped(&mut self) {
        for (path, end) in std::mem::take(&mut self.recording.stopped) {
            let reason = match end {
                crate::recording::End::Saved => koema_shell_v1::RecordingEnd::Saved,
                crate::recording::End::Failed => koema_shell_v1::RecordingEnd::Failed,
                crate::recording::End::DiskFull => koema_shell_v1::RecordingEnd::DiskFull,
            };
            for told in &mut self.koema_shells.bound {
                if told.shell.version() >= koema_shell_v1::EVT_RECORDING_STOPPED_SINCE {
                    told.shell.recording_stopped(path.clone(), reason);
                    told.recording = None;
                }
            }
        }
    }

    pub(crate) fn ask_for_start_menu(&self) {
        let Some(output) = self.active_output() else {
            return;
        };
        for Told { shell, .. } in &self.koema_shells.bound {
            if shell.version() < koema_shell_v1::EVT_START_MENU_SINCE {
                continue;
            }
            let Some(client) = shell.client() else {
                continue;
            };
            if let Some(wl_output) = output.client_outputs(&client).next() {
                shell.start_menu(&wl_output);
            }
        }
    }
}

impl State {
    /// The monitor that shows the Área de Trabalho of `handle` now, and the Área: none for one
    /// that is hidden, kept with no monitor, or gone.
    fn shown_area(&self, handle: &ExtWorkspaceHandleV1) -> Option<(Output, &Workspace)> {
        let id = self.ext_workspaces.id_of(handle)?;
        self.workspaces.iter().find_map(|(output, workspaces)| {
            let shown = &workspaces.list[workspaces.visible];
            (shown.id == id).then(|| (output.clone(), shown))
        })
    }

    /// Where the Painel whose surface is `panel` opens from, on the screen: the button that
    /// opened it, as the Koema Shell told before the Painel showed. Kept until the surface goes.
    pub fn panel_origin(&self, panel: &WlSurface) -> Option<Rectangle<i32, Logical>> {
        let panels = &self.koema_shells.panels;
        panels.iter().find(|(p, _)| p == panel).map(|(_, at)| *at)
    }

    /// Where the window that activates with `token` opens from, on the screen: what was clicked
    /// to launch its app. Kept for a token's life at most; this does not look at the time, so
    /// `None` means it is no longer kept.
    pub fn launch_origin(&self, token: &str) -> Option<Rectangle<i32, Logical>> {
        let launches = &self.koema_shells.launches;
        launches.iter().find(|(t, ..)| t == token).map(|(_, at, _)| *at)
    }

    /// [`Self::launch_origin`], forgotten: one window opens from it.
    pub fn take_launch_origin(&mut self, token: &str) -> Option<Rectangle<i32, Logical>> {
        let launches = &mut self.koema_shells.launches;
        let at = launches.iter().position(|(t, ..)| t == token)?;
        Some(launches.remove(at).1)
    }

    /// What the launch origins are stamped and expired by: the tests' clock when they set one,
    /// so they never wait, and the monotonic one with the animations off.
    fn origins_now(&self) -> Duration {
        self.clock.now().unwrap_or_else(monotonic_now)
    }

    /// The rectangle at (`x`, `y`) on the mapped layer surface `surface`, on the screen: at
    /// once, as the surface may go right after. None on another surface, or empty.
    fn on_screen(&self, surface: &WlSurface, [x, y, w, h]: [i32; 4]) -> Option<Rectangle<i32, Logical>> {
        if w <= 0 || h <= 0 {
            return None;
        }
        let (output, layer) = self.layer_for(surface)?;
        let origin = self.space.output_geometry(&output)?.loc
            + layer_map_for_output(&output).layer_geometry(&layer)?.loc;
        Some(Rectangle::new(origin + Point::from((x, y)), (w, h).into()))
    }
}

/// Whether `client` is the connection Koema Comp handed the Koema Shell it started.
pub(crate) fn is_koema_shell(client: &Client) -> bool {
    client
        .get_data::<ClientState>()
        .is_some_and(|data| data.is_koema_shell)
}

impl State {
    /// Tells each Koema Shell new enough, for each monitor it bound, whether "mostrar a área de
    /// trabalho" would bring windows back, once and whenever it changes.
    pub(crate) fn tell_desktops_shown(&mut self) {
        let outputs: Vec<_> = self.space.outputs().cloned().collect();
        let outputs: Vec<_> = outputs.iter().map(|o| (o, self.desktop_is_shown(o))).collect();
        for told in &mut self.koema_shells.bound {
            let Some(client) = told.shell.client() else {
                continue;
            };
            if told.shell.version() < koema_shell_v1::EVT_DESKTOP_SHOWN_SINCE {
                continue;
            }
            told.desktops_shown.retain(|(wl_output, _)| wl_output.is_alive());
            for (output, shown) in &outputs {
                for wl_output in output.client_outputs(&client) {
                    if !told.desktops_shown.contains(&(wl_output.clone(), *shown)) {
                        told.shell.desktop_shown(&wl_output, *shown as u32);
                        told.desktops_shown.retain(|(o, _)| *o != wl_output);
                        told.desktops_shown.push((wl_output, *shown));
                    }
                }
            }
        }
    }

    /// How long the sign of a shared screen stays after the last picture.
    const SHARING_LINGER: Duration = Duration::from_secs(3);

    /// Tells each Koema Shell new enough whether the screen is being captured (a frame waits
    /// to be taken, or a picture was given less than [`Self::SHARING_LINGER`] before `now`),
    /// when it changes; not told "off" to one that never heard "on". Locked, nothing is given:
    /// off. A timer ends the linger, for nothing else may wake the loop on a screen at rest.
    pub fn tell_sharing(&mut self, now: Instant) {
        let linger = self
            .last_capture
            .filter(|last| !self.is_locked() && now.saturating_duration_since(*last) < Self::SHARING_LINGER);
        let active = linger.is_some() || self.ext_frame_waits();
        if let (Some(last), None, Some(handle)) = (linger, self.sharing_timer, &self.loop_handle) {
            let timer = Timer::from_deadline(last + Self::SHARING_LINGER);
            self.sharing_timer = handle
                .insert_source(timer, |_, _, state| {
                    state.sharing_timer = None;
                    state.tell_sharing(Instant::now());
                    let _ = state.display_handle.flush_clients();
                    TimeoutAction::Drop
                })
                .ok();
        }
        for told in &mut self.koema_shells.bound {
            let new_enough = told.shell.version() >= koema_shell_v1::EVT_SCREEN_SHARING_SINCE;
            if new_enough && told.sharing.unwrap_or(false) != active {
                told.shell.screen_sharing(active as u32);
            }
            if new_enough {
                told.sharing = Some(active);
            }
        }
    }

    /// Tells each Koema Shell new enough whether the session is locked, once and whenever it
    /// changes.
    pub(crate) fn tell_session_locked(&mut self) {
        let locked = self.is_locked();
        for told in &mut self.koema_shells.bound {
            let new_enough = told.shell.version() >= koema_shell_v1::EVT_SESSION_LOCKED_SINCE;
            if new_enough && told.session_locked != Some(locked) {
                told.shell.session_locked(locked as u32);
                told.session_locked = Some(locked);
            }
        }
    }

    /// The app of `window` asks for the user's attention without being given the focus: the
    /// Koema Shell new enough is told (see [`Self::refresh_koema_shells`]) until the window gets
    /// the focus. Nothing for the window that has it already.
    pub(crate) fn window_asks_attention(&mut self, window: &WindowElement) {
        if self.active_window().as_ref() != Some(window) {
            window.set_asks_attention(true);
        }
    }

    /// Tells each Koema Shell new enough whether Caps Lock is on, once and whenever it changes.
    /// The keymap's modifier state is the source, not the key: one remapped never turns it on.
    pub(crate) fn tell_caps_lock(&mut self) {
        let on = self.keyboard().modifier_state().caps_lock;
        for told in &mut self.koema_shells.bound {
            let new_enough = told.shell.version() >= koema_shell_v1::EVT_CAPS_LOCK_SINCE;
            if new_enough && told.caps_lock != Some(on) {
                told.shell.caps_lock(on as u32);
                told.caps_lock = Some(on);
            }
        }
    }

    /// Tells each Koema Shell new enough whether a lock request will be answered, once and
    /// whenever it changes.
    pub(crate) fn tell_lock_available(&mut self) {
        let available = self.can_lock();
        for told in &mut self.koema_shells.bound {
            let new_enough = told.shell.version() >= koema_shell_v1::EVT_LOCK_AVAILABLE_SINCE;
            if new_enough && told.lock_available != Some(available) {
                told.shell.lock_available(available as u32);
                told.lock_available = Some(available);
            }
        }
    }
}

/// The `koema_shell_v1` global.
pub struct ShellGlobal;

pub fn create_global(dh: &DisplayHandle) -> GlobalId {
    dh.create_global::<State, KoemaShellV1, _>(21, ShellGlobal)
}

impl GlobalDispatch2<KoemaShellV1, State> for ShellGlobal {
    fn bind(
        &self,
        state: &mut State,
        _dh: &DisplayHandle,
        _client: &Client,
        resource: New<KoemaShellV1>,
        data_init: &mut DataInit<'_, State>,
    ) {
        // the refresh after this dispatch tells it every window
        let shell = data_init.init(resource, Shell);
        state.koema_shells.bound.push(Told {
            shell,
            areas: Vec::new(),
            errors: Vec::new(),
            layouts: None,
            active: None,
            serials: Vec::new(),
            tiling_layouts: None,
            area_tiling: Vec::new(),
            window_tiling: Vec::new(),
            tiling_told: false,
            active_output: None,
            lock_available: None,
            desktops_shown: Vec::new(),
            sharing: None,
            session_locked: None,
            attention: Vec::new(),
            caps_lock: None,
            bar: false,
            recording: None,
        });
    }

    /// Other clients are not told the global exists, as with the Efeitos de Fundo.
    fn can_view(&self, client: &Client) -> bool {
        is_koema_shell(client)
    }
}

pub struct Shell;

impl Dispatch2<KoemaShellV1, State> for Shell {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        _shell: &KoemaShellV1,
        request: koema_shell_v1::Request,
        _dh: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        // the backend refuses a request newer than the object's version; `destroy`:
        // `destroyed` forgets the object
        use koema_shell_v1::Request;
        match request {
            Request::SetKeyboardLayout { index } => state.set_layout(index),
            // as the shortcut that quits; only the Koema Shell Koema Comp started can ask
            Request::Quit if !state.is_locked() => state.quit_requested = true,
            Request::Quit => {}
            // as the shortcut that locks; nothing where Koema Comp cannot lock
            Request::Lock => state.ask_for_lock(),
            Request::CaptureToplevel {
                capture,
                toplevel,
                buffer,
            } => {
                let capture = data_init.init(capture, crate::thumbnail::Capture);
                state.ask_for_thumbnail(capture, &toplevel, buffer);
            }
            Request::ShowDesktop { output } if !state.is_locked() => {
                if let Some(output) = Output::from_resource(&output) {
                    state.show_desktop(&output);
                }
            }
            Request::ShowDesktop { .. } => {}
            Request::SetPanelOrigin {
                panel,
                surface,
                x,
                y,
                width,
                height,
            } => {
                let at = state.on_screen(&surface, [x, y, width, height]);
                let panels = &mut state.koema_shells.panels;
                panels.retain(|(p, _)| *p != panel);
                panels.extend(at.map(|at| (panel, at)));
            }
            Request::SetLaunchOrigin {
                token,
                surface,
                x,
                y,
                width,
                height,
            } => {
                let at = state.on_screen(&surface, [x, y, width, height]);
                let now = state.origins_now();
                let launches = &mut state.koema_shells.launches;
                launches.retain(|(t, ..)| *t != token);
                launches.extend(at.map(|at| (token, at, now)));
            }
            Request::SetWorkspaceTiling { workspace, on } => {
                if let Some((output, is)) = state.shown_area(&workspace)
                    && (is.mode == WindowMode::Tiling) != (on != 0)
                {
                    state.toggle_tiling_on(&output);
                }
            }
            Request::SetWorkspaceLayout { workspace, layout } => {
                let layout = state.config.tiling.layout_named(&layout);
                if let (Some((output, is)), Some(layout)) = (state.shown_area(&workspace), layout)
                    && is.layout.as_ref().map(TilingLayout::name) != Some(layout.name())
                {
                    state.set_tiling_layout_on(&output, layout);
                }
            }
            Request::SetWorkspaceMonocle { workspace, on } => {
                if let Some((output, _)) = state.shown_area(&workspace) {
                    state.set_monocle_on(&output, on != 0);
                }
            }
            Request::CaptureOptions {
                kind,
                computer_sound,
                microphone,
            } => {
                let video = matches!(kind.into_result(), Ok(koema_shell_v1::CaptureKind::Video));
                state.capture_options(video, computer_sound != 0, microphone != 0);
            }
            Request::CaptureTarget { target } => {
                if let Ok(target) = target.into_result() {
                    state.capture_target(target);
                }
            }
            Request::CaptureRate { frames } => state.capture_rate(frames),
            Request::CaptureCancel => state.capture_cancel(),
            Request::StopRecording => state.stop_recording(crate::recording::End::Saved),
            Request::SetToplevelFloating { toplevel, on } => {
                let window = state.foreign_toplevels.window_of(&toplevel);
                // one on screen: not minimised, nor on a hidden Área de Trabalho
                let window = window.filter(|window| state.space.elements().any(|w| w == window));
                let floats = window.as_ref().and_then(|window| {
                    let workspaces = state.workspaces.get(&state.output_of(window)?)?;
                    let workspace = &workspaces.list[workspaces.visible];
                    (workspace.mode == WindowMode::Tiling).then(|| !workspace.lists(window))
                });
                if let (Some(window), Some(floats)) = (window, floats)
                    && floats != (on != 0)
                {
                    state.toggle_floating_of(&window);
                }
            }
            _ => {}
        }
    }

    fn destroyed(&self, state: &mut State, _client: ClientId, shell: &KoemaShellV1) {
        state.koema_shells.bound.retain(|told| told.shell != *shell);
    }
}
