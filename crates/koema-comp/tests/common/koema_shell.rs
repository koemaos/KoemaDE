//! A client of `koema_shell_v1`, as the Koema Shell is, next to the window and Áreas de
//! Trabalho lists it refers to.

use koema_protocol::client::koema_shell_v1::{self, KoemaShellV1};
use wayland_client::{
    Connection, Dispatch, QueueHandle,
    protocol::{wl_output::WlOutput, wl_seat::WlSeat},
};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_handle_v1::ExtWorkspaceHandleV1, ext_workspace_manager_v1::ExtWorkspaceManagerV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::ZwlrForeignToplevelHandleV1,
    zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1,
};

use super::{Events, Headless, TestClient};

/// What the window switcher was told through `koema_shell_v1`: the list of windows, the monitor
/// and the selected entry; or that it is over.
#[derive(Debug, Clone, PartialEq)]
pub enum Switcher {
    Show(Vec<ZwlrForeignToplevelHandleV1>, WlOutput, u32),
    Hide,
}

/// One event of the Tiling told through `koema_shell_v1`.
#[derive(Debug, Clone, PartialEq)]
pub enum Tiling {
    /// workspace_tiling: the Área de Trabalho, its mode, its layout, and monocle
    Area(ExtWorkspaceHandleV1, u32, String, u32),
    /// toplevel_tiling: the window, then floating, stack, index and shown
    Window(ZwlrForeignToplevelHandleV1, [u32; 4]),
    Done,
}

impl Headless {
    /// [`connect_shell_with_lists`](Self::connect_shell_with_lists) with `koema_shell_v1` at
    /// `version`, bound before the two lists when `first`.
    pub fn connect_shell_with_lists_at(&mut self, version: u32, first: bool) -> (TestClient, KoemaShellV1) {
        let mut c = self.connect_shell();
        let early: Option<KoemaShellV1> = first.then(|| c.bind(version));
        let _: ZwlrForeignToplevelManagerV1 = c.bind(3);
        let _: ExtWorkspaceManagerV1 = c.bind(1);
        let shell = early.unwrap_or_else(|| c.bind(version));
        self.roundtrip(&mut c);
        (c, shell)
    }

    /// Connects a client marked as the Koema Shell that binds the window list, the Áreas de
    /// Trabalho list and `koema_shell_v1`, in that order.
    pub fn connect_shell_with_lists(&mut self) -> (TestClient, KoemaShellV1) {
        let mut c = self.connect_shell();
        let _: ZwlrForeignToplevelManagerV1 = c.bind(3);
        let _: ExtWorkspaceManagerV1 = c.bind(1);
        let shell: KoemaShellV1 = c.bind(2);
        self.roundtrip(&mut c);
        (c, shell)
    }

    /// Connects the Koema Shell with `koema_shell_v1` bound at `version`, and nothing else.
    pub fn connect_shell_at(&mut self, version: u32) -> (TestClient, KoemaShellV1) {
        let mut c = self.connect_shell();
        let shell: KoemaShellV1 = c.bind(version);
        self.roundtrip(&mut c);
        (c, shell)
    }

    /// Connects the Koema Shell with `koema_shell_v1`, a keyboard and every monitor bound, as
    /// the real one is, in the order the monitors were registered.
    pub fn connect_shell_with_outputs(&mut self) -> (TestClient, Vec<WlOutput>) {
        self.connect_shell_with_outputs_at(2)
    }

    /// The same, with `koema_shell_v1` bound at `version`.
    pub fn connect_shell_with_outputs_at(&mut self, version: u32) -> (TestClient, Vec<WlOutput>) {
        let (c, _, outputs) = self.connect_shell_with_outputs_and_proxy_at(version);
        (c, outputs)
    }

    /// The same, with the `koema_shell_v1` object too, to make requests with.
    pub fn connect_shell_with_outputs_and_proxy_at(
        &mut self,
        version: u32,
    ) -> (TestClient, KoemaShellV1, Vec<WlOutput>) {
        let mut c = self.connect_shell();
        let shell: KoemaShellV1 = c.bind(version);
        let seat: WlSeat = c.bind(9);
        seat.get_keyboard(&c.qh, ());
        let count = c.events.globals.iter().filter(|g| g.1 == "wl_output").count();
        let outputs = (0..count).map(|i| c.bind_output(i)).collect();
        self.roundtrip(&mut c);
        (c, shell, outputs)
    }
}

impl TestClient {
    /// The Área de Trabalho `koema_shell_v1` last said the open window titled `title` is on.
    pub fn area_of_window(&self, title: &str) -> Option<ExtWorkspaceHandleV1> {
        let toplevel = &self.toplevel(title).handle;
        let mut told = self.events.toplevel_workspaces.iter().rev();
        told.find(|(t, _)| t == toplevel).map(|(_, w)| w.clone())
    }
}

impl Dispatch<KoemaShellV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &KoemaShellV1,
        event: koema_shell_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            koema_shell_v1::Event::ToplevelWorkspace { toplevel, workspace } => {
                events.toplevel_workspaces.push((toplevel, workspace))
            }
            koema_shell_v1::Event::StartMenu { output } => events.start_menus.push(output),
            koema_shell_v1::Event::TaskbarKeyboard { output } => events.taskbar_keyboards.push(output),
            koema_shell_v1::Event::IslandKeyboard { output } => events.island_keyboards.push(output),
            koema_shell_v1::Event::ActiveOutput { output } => events.active_outputs.push(output),
            koema_shell_v1::Event::MediaKey { key } => events.media_keys.extend(key.into_result().ok()),
            koema_shell_v1::Event::Screenshot { path } => events.screenshots.push(path),
            koema_shell_v1::Event::SwitcherEntry { toplevel } => events.switcher_entries.push(toplevel),
            koema_shell_v1::Event::SwitcherShow { output, selected } => {
                let entries = std::mem::take(&mut events.switcher_entries);
                events.switcher.push(Switcher::Show(entries, output, selected))
            }
            koema_shell_v1::Event::SwitcherHide => events.switcher.push(Switcher::Hide),
            koema_shell_v1::Event::LockAvailable { available } => events.lock_available.push(available),
            koema_shell_v1::Event::ScreenSharing { active } => events.screen_sharing.push(active),
            koema_shell_v1::Event::SessionLocked { locked } => events.session_locked.push(locked),
            koema_shell_v1::Event::ToplevelAttention { toplevel, attention } => {
                events.toplevel_attentions.push((toplevel, attention))
            }
            koema_shell_v1::Event::CapsLock { on } => events.caps_lock.push(on),
            koema_shell_v1::Event::CaptureBarShow { output } => events.capture_bar_shows.push(output),
            koema_shell_v1::Event::CaptureBarHide => events.capture_bar_hides += 1,
            koema_shell_v1::Event::RecordingStarted { output, elapsed } => {
                events.recordings_started.push((output, elapsed))
            }
            koema_shell_v1::Event::RecordingStopped { path, reason } => {
                let reason = u32::from(reason.into_result().expect("a recording_end"));
                events.recordings_stopped.push((path, reason))
            }
            koema_shell_v1::Event::DesktopShown { output, shown } => {
                events.desktops_shown.push((output, shown))
            }
            koema_shell_v1::Event::ConfigError { file, line, reason } => {
                events.config_errors.push((file, line, reason))
            }
            koema_shell_v1::Event::ConfigErrorsDone => {
                let list = std::mem::take(&mut events.config_errors);
                events.config_error_lists.push(list)
            }
            koema_shell_v1::Event::KeyboardLayout {
                layout,
                variant,
                name,
            } => events.keyboard_layouts.push((layout, variant, name)),
            koema_shell_v1::Event::KeyboardLayoutsDone => {
                let list = std::mem::take(&mut events.keyboard_layouts);
                events.keyboard_layout_lists.push(list)
            }
            koema_shell_v1::Event::ActiveKeyboardLayout { index } => {
                events.active_keyboard_layouts.push(index)
            }
            koema_shell_v1::Event::OutputSerial { output, serial } => {
                events.output_serials.push((output, serial))
            }
            koema_shell_v1::Event::TilingLayout { name } => events.tiling_layouts.push(name),
            koema_shell_v1::Event::TilingLayoutsDone => {
                let list = std::mem::take(&mut events.tiling_layouts);
                events.tiling_layout_lists.push(list)
            }
            koema_shell_v1::Event::WorkspaceTiling {
                workspace,
                mode,
                layout,
                monocle,
            } => {
                let mode = u32::from(mode.into_result().expect("a window_mode"));
                events.tiling.push(Tiling::Area(workspace, mode, layout, monocle))
            }
            koema_shell_v1::Event::ToplevelTiling {
                toplevel,
                floating,
                stack,
                index,
                shown,
            } => events
                .tiling
                .push(Tiling::Window(toplevel, [floating, stack, index, shown])),
            koema_shell_v1::Event::TilingDone => events.tiling.push(Tiling::Done),
            _ => {}
        }
    }
}
