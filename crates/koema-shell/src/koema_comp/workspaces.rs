//! The Áreas de Trabalho behind the open apps, on the window list's queue: Koema Comp's Área list
//! (`ext-workspace`) says which Áreas are shown, the Koema protocol the Área of each window.
//! The Koema protocol also brings the Menu Iniciar's keyboard gesture, kept for after dispatch,
//! the errors of Koema Comp's configuration files, the keyboard's layouts, each monitor's serial,
//! and the Tiling of each Área de Trabalho and window.

pub(super) use koema_protocol::client::koema_shell_v1::{self, KoemaShellV1};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, protocol::wl_output::WlOutput};
pub(super) use wayland_protocols::ext::workspace::v1::client::ext_workspace_manager_v1::{
    self as manager, ExtWorkspaceManagerV1 as Manager,
};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1::{self as group, ExtWorkspaceGroupHandleV1 as Group},
    ext_workspace_handle_v1::{self as area, ExtWorkspaceHandleV1 as Area},
};

use koema_config::FileError;
use koema_shell::{
    keyboard_and_monitors::KeyboardLayout,
    tiling::{AreaTiling, WindowTiling},
    workspaces::Listed,
};

use super::{Handle, Received};

#[derive(Default)]
pub(super) struct Workspaces {
    /// Each window's Área, as the Koema protocol last told it.
    pub(super) of_windows: Vec<(Handle, Area)>,
    /// Every Área, as of the events received.
    listed: Vec<Told>,
    /// Every group with the monitors it entered, as of the events received.
    groups: Vec<(Group, Vec<WlOutput>)>,
    /// The Áreas shown, as of the Área list's last `done`.
    pub(super) visible: Vec<Area>,
    /// Every Área with its group's monitors, as of the Área list's last `done`.
    pub(super) areas: Vec<Listed<Area, WlOutput>>,
}

/// An Área as of the events received.
struct Told {
    area: Area,
    shown: bool,
    /// Its first coordinate, which Koema Comp makes its place among its monitor's Áreas.
    place: u32,
    group: Option<Group>,
}

impl Dispatch<Manager, ()> for Received {
    fn event(
        received: &mut Self,
        _: &Manager,
        event: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let workspaces = &mut received.workspaces;
        match event {
            manager::Event::Workspace { workspace } => workspaces.listed.push(Told {
                area: workspace,
                shown: false,
                place: 0,
                group: None,
            }),
            manager::Event::WorkspaceGroup { workspace_group } => {
                workspaces.groups.push((workspace_group, Vec::new()))
            }
            manager::Event::Done => {
                let shown = workspaces.listed.iter().filter(|told| told.shown);
                workspaces.visible = shown.map(|told| told.area.clone()).collect();
                let monitors = |group: &Option<Group>| {
                    let found = workspaces.groups.iter().find(|(g, _)| Some(g) == group.as_ref());
                    found.map(|(_, outputs)| outputs.clone()).unwrap_or_default()
                };
                workspaces.areas = (workspaces.listed.iter())
                    .map(|told| Listed {
                        area: told.area.clone(),
                        monitors: monitors(&told.group),
                        place: told.place,
                        visible: told.shown,
                    })
                    .collect();
            }
            _ => {}
        }
    }

    wayland_client::event_created_child!(Received, Manager, [
        manager::EVT_WORKSPACE_GROUP_OPCODE => (Group, ()),
        manager::EVT_WORKSPACE_OPCODE => (Area, ()),
    ]);
}

impl Dispatch<Group, ()> for Received {
    fn event(
        received: &mut Self,
        proxy: &Group,
        event: group::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let workspaces = &mut received.workspaces;
        let outputs = workspaces.groups.iter_mut().find(|(group, _)| group == proxy);
        let mut listed = workspaces.listed.iter_mut();
        match event {
            group::Event::OutputEnter { output } => {
                if let Some((_, outputs)) = outputs {
                    outputs.push(output);
                }
            }
            group::Event::OutputLeave { output } => {
                if let Some((_, outputs)) = outputs {
                    outputs.retain(|o| o != &output);
                }
            }
            group::Event::WorkspaceEnter { workspace } => {
                if let Some(told) = listed.find(|told| told.area == workspace) {
                    told.group = Some(proxy.clone());
                }
            }
            // an Área that moves may enter its new group before it leaves the old one
            group::Event::WorkspaceLeave { workspace } => {
                let entered = |told: &&mut Told| told.area == workspace && told.group.as_ref() == Some(proxy);
                if let Some(told) = listed.find(entered) {
                    told.group = None;
                }
            }
            group::Event::Removed => {
                workspaces.groups.retain(|(group, _)| group != proxy);
                proxy.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<Area, ()> for Received {
    fn event(
        received: &mut Self,
        proxy: &Area,
        event: area::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let listed = &mut received.workspaces.listed;
        match event {
            area::Event::State {
                state: WEnum::Value(state),
            } => {
                if let Some(told) = listed.iter_mut().find(|told| &told.area == proxy) {
                    told.shown = state.contains(area::State::Active);
                }
            }
            area::Event::Coordinates { coordinates } => {
                let first = coordinates.first_chunk().copied().map(u32::from_ne_bytes);
                if let Some(told) = listed.iter_mut().find(|told| &told.area == proxy) {
                    told.place = first.unwrap_or_default();
                }
            }
            area::Event::Removed => {
                proxy.destroy();
                listed.retain(|told| &told.area != proxy);
                received.tiling.forget_area(proxy);
            }
            _ => {}
        }
    }
}

impl Dispatch<KoemaShellV1, ()> for Received {
    fn event(
        received: &mut Self,
        _: &KoemaShellV1,
        event: koema_shell_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            koema_shell_v1::Event::ToplevelWorkspace { toplevel, workspace } => {
                let of_windows = &mut received.workspaces.of_windows;
                of_windows.retain(|(window, _)| *window != toplevel);
                of_windows.push((toplevel, workspace));
            }
            koema_shell_v1::Event::StartMenu { output } => received.start_menus.push(output),
            koema_shell_v1::Event::TaskbarKeyboard { output } => received.taskbar_keyboards.push(output),
            koema_shell_v1::Event::IslandKeyboard { output } => received.island_keyboards.push(output),
            koema_shell_v1::Event::Screenshot { path } => received.screenshots.push(path),
            koema_shell_v1::Event::CaptureBarShow { output } => {
                received.capture_bar = Some(output);
                received.capture_bar_shows += 1;
            }
            koema_shell_v1::Event::CaptureBarHide => received.capture_bar = None,
            koema_shell_v1::Event::RecordingStarted { elapsed, .. } => {
                let began = std::time::Instant::now()
                    .checked_sub(std::time::Duration::from_secs(elapsed.into()))
                    .unwrap_or_else(std::time::Instant::now);
                received.recording = Some(super::Recording {
                    began,
                    stopping: false,
                });
            }
            koema_shell_v1::Event::RecordingStopped { path, reason } => {
                received.recording = None;
                let reason = reason
                    .into_result()
                    .unwrap_or(koema_shell_v1::RecordingEnd::Failed);
                received.recordings_stopped.push((path, reason));
            }
            koema_shell_v1::Event::SwitcherEntry { toplevel } => received.switcher_entries.push(toplevel),
            koema_shell_v1::Event::SwitcherShow { output, selected } => {
                let entries = std::mem::take(&mut received.switcher_entries);
                let selected = selected as usize;
                received.switcher = Some(super::SwitcherTold {
                    entries,
                    output,
                    selected,
                });
            }
            koema_shell_v1::Event::SwitcherHide => {
                received.switcher_entries.clear();
                received.switcher = None;
            }
            koema_shell_v1::Event::MediaKey { key } => received.media_keys.extend(key.into_result().ok()),
            koema_shell_v1::Event::ActiveOutput { output } => received.active_output = Some(output),
            koema_shell_v1::Event::DesktopShown { output, shown } => {
                received.desktops_shown.retain(|(told, _)| *told != output);
                received.desktops_shown.push((output, shown == 1));
            }
            koema_shell_v1::Event::ScreenSharing { active } => received.sharing = active == 1,
            koema_shell_v1::Event::SessionLocked { locked } => received.session_locked = locked == 1,
            koema_shell_v1::Event::ToplevelAttention { toplevel, attention } => {
                let listing = received.windows.iter_mut().find(|l| l.pending.handle == toplevel);
                if let Some(listing) = listing {
                    listing.attention = attention == 1;
                }
            }
            koema_shell_v1::Event::CapsLock { on } => received.caps_lock = Some(on == 1),
            koema_shell_v1::Event::LockAvailable { available } => received.lock_available = available == 1,
            koema_shell_v1::Event::ConfigError { file, line, reason } => {
                received.errors_told.push(FileError {
                    file: file.into(),
                    line: (line > 0).then_some(line as usize),
                    reason,
                })
            }
            koema_shell_v1::Event::ConfigErrorsDone => {
                received.config_errors = std::mem::take(&mut received.errors_told)
            }
            koema_shell_v1::Event::KeyboardLayout {
                layout,
                variant,
                name,
            } => received.keyboard_and_monitors.keyboard_layout(KeyboardLayout {
                layout,
                variant,
                name,
            }),
            koema_shell_v1::Event::KeyboardLayoutsDone => {
                received.keyboard_and_monitors.keyboard_layouts_done()
            }
            koema_shell_v1::Event::ActiveKeyboardLayout { index } => {
                received.keyboard_and_monitors.active_keyboard_layout(index)
            }
            koema_shell_v1::Event::OutputSerial { output, serial } => {
                received.keyboard_and_monitors.output_serial(output, serial)
            }
            koema_shell_v1::Event::TilingLayout { name } => received.tiling.tiling_layout(name),
            koema_shell_v1::Event::TilingLayoutsDone => received.tiling.tiling_layouts_done(),
            koema_shell_v1::Event::WorkspaceTiling {
                workspace,
                mode,
                layout,
                monocle,
            } => received.tiling.workspace_tiling(
                workspace,
                AreaTiling {
                    // a mode this shell does not know is not Tiling to it
                    tiling: mode == WEnum::Value(koema_shell_v1::WindowMode::Tiling),
                    layout,
                    monocle: monocle != 0,
                },
            ),
            koema_shell_v1::Event::ToplevelTiling {
                toplevel,
                floating,
                stack,
                index,
                shown,
            } => received.tiling.toplevel_tiling(
                toplevel,
                WindowTiling {
                    floating: floating != 0,
                    stack,
                    index,
                    shown: shown != 0,
                },
            ),
            koema_shell_v1::Event::TilingDone => received.tiling.tiling_done(),
            _ => {}
        }
    }
}
