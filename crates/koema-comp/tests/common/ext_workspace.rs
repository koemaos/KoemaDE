//! A client of `ext-workspace`, as a Barra de Tarefas is: the Áreas de Trabalho of each monitor,
//! one group per monitor.

use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, WEnum, protocol::wl_output};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1::{self as group, ExtWorkspaceGroupHandleV1},
    ext_workspace_handle_v1::{self as workspace, ExtWorkspaceHandleV1},
    ext_workspace_manager_v1::{self as manager, ExtWorkspaceManagerV1},
};

use super::{Events, Headless, TestClient};

/// One group as the client sees it, with every event applied as it arrives.
#[derive(Debug)]
pub struct ExtGroup {
    pub handle: ExtWorkspaceGroupHandleV1,
    /// the monitors it is on, as this client's `wl_output`s
    pub outputs: Vec<wl_output::WlOutput>,
    /// its Áreas de Trabalho, in the order they entered it
    pub workspaces: Vec<ExtWorkspaceHandleV1>,
    pub capabilities: u32,
    pub removed: bool,
}

/// One Área de Trabalho as the client sees it.
#[derive(Debug)]
pub struct ExtWorkspace {
    pub handle: ExtWorkspaceHandleV1,
    pub name: String,
    pub coordinates: Vec<u32>,
    pub active: bool,
    pub capabilities: u32,
    pub removed: bool,
    /// events received after it was announced
    pub events: usize,
}

impl Headless {
    /// Connects the Koema Shell, binding the Áreas de Trabalho list.
    pub fn connect_workspace_list(&mut self) -> (TestClient, ExtWorkspaceManagerV1) {
        let mut c = self.connect_shell();
        let manager: ExtWorkspaceManagerV1 = c.bind(1);
        self.roundtrip(&mut c);
        (c, manager)
    }
}

impl TestClient {
    /// The groups not removed.
    pub fn groups(&self) -> impl Iterator<Item = &ExtGroup> {
        self.events.ext_groups.iter().filter(|g| !g.removed)
    }

    /// The group on the monitor `output` is, which must be the only one.
    pub fn group_on(&self, output: &wl_output::WlOutput) -> &ExtGroup {
        let mut on = self.groups().filter(|g| g.outputs.contains(output));
        let group = on.next().expect("no group on that monitor");
        assert!(on.next().is_none(), "two groups on one monitor");
        group
    }

    /// The group's Áreas de Trabalho in order, by their coordinates.
    pub fn areas_of(&self, group: &ExtGroup) -> Vec<&ExtWorkspace> {
        let mut areas: Vec<&ExtWorkspace> = group.workspaces.iter().map(|h| self.area(h)).collect();
        areas.sort_by_key(|a| a.coordinates.clone());
        areas
    }

    /// What the client knows of `handle`'s Área de Trabalho.
    pub fn area(&self, handle: &ExtWorkspaceHandleV1) -> &ExtWorkspace {
        self.events
            .ext_workspaces
            .iter()
            .find(|w| &w.handle == handle)
            .expect("a workspace never announced")
    }

    /// How many Áreas de Trabalho the group on `output` has and which one is active, as
    /// [`super::workspaces`] says of Koema Comp's own.
    pub fn areas(&self, output: &wl_output::WlOutput) -> (usize, usize) {
        let areas = self.areas_of(self.group_on(output));
        let active: Vec<usize> = (0..areas.len()).filter(|&i| areas[i].active).collect();
        assert_eq!(active.len(), 1, "one active Área per group");
        (areas.len(), active[0])
    }

    /// The handle of the `index`th Área de Trabalho on `output`.
    pub fn area_handle(&self, output: &wl_output::WlOutput, index: usize) -> ExtWorkspaceHandleV1 {
        self.areas_of(self.group_on(output))[index].handle.clone()
    }
}

impl Dispatch<ExtWorkspaceManagerV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &ExtWorkspaceManagerV1,
        event: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            manager::Event::WorkspaceGroup { workspace_group } => events.ext_groups.push(ExtGroup {
                handle: workspace_group,
                outputs: Vec::new(),
                workspaces: Vec::new(),
                capabilities: 0,
                removed: false,
            }),
            manager::Event::Workspace { workspace } => events.ext_workspaces.push(ExtWorkspace {
                handle: workspace,
                name: String::new(),
                coordinates: Vec::new(),
                active: false,
                capabilities: 0,
                removed: false,
                events: 0,
            }),
            manager::Event::Done => events.ext_dones += 1,
            manager::Event::Finished => events.ext_finished = true,
            _ => {}
        }
    }

    wayland_client::event_created_child!(Events, ExtWorkspaceManagerV1, [
        manager::EVT_WORKSPACE_GROUP_OPCODE => (ExtWorkspaceGroupHandleV1, ()),
        manager::EVT_WORKSPACE_OPCODE => (ExtWorkspaceHandleV1, ()),
    ]);
}

impl Dispatch<ExtWorkspaceGroupHandleV1, ()> for Events {
    fn event(
        events: &mut Self,
        proxy: &ExtWorkspaceGroupHandleV1,
        event: group::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(g) = events.ext_groups.iter_mut().find(|g| &g.handle == proxy) else {
            return;
        };
        assert!(!g.removed, "{event:?} after removed");
        match event {
            group::Event::Capabilities { capabilities } => {
                g.capabilities = match capabilities {
                    WEnum::Value(c) => c.bits(),
                    WEnum::Unknown(c) => c,
                }
            }
            group::Event::OutputEnter { output } => g.outputs.push(output),
            group::Event::OutputLeave { output } => {
                let at = g.outputs.iter().position(|o| o == &output);
                g.outputs
                    .remove(at.expect("output_leave for a monitor never entered"));
            }
            group::Event::WorkspaceEnter { workspace } => {
                assert!(!g.workspaces.contains(&workspace), "workspace_enter twice");
                g.workspaces.push(workspace);
            }
            group::Event::WorkspaceLeave { workspace } => {
                let at = g.workspaces.iter().position(|w| w == &workspace);
                g.workspaces
                    .remove(at.expect("workspace_leave for a workspace never entered"));
            }
            group::Event::Removed => {
                // one this client destroyed is not told to leave
                g.workspaces.retain(|w| w.is_alive());
                assert!(
                    g.workspaces.is_empty(),
                    "group removed before its workspaces left"
                );
                g.removed = true;
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtWorkspaceHandleV1, ()> for Events {
    fn event(
        events: &mut Self,
        proxy: &ExtWorkspaceHandleV1,
        event: workspace::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let in_a_group = events
            .ext_groups
            .iter()
            .any(|g| !g.removed && g.workspaces.contains(proxy));
        let Some(w) = events.ext_workspaces.iter_mut().find(|w| &w.handle == proxy) else {
            return;
        };
        assert!(!w.removed, "{event:?} after removed");
        w.events += 1;
        match event {
            workspace::Event::Name { name } => w.name = name,
            workspace::Event::Coordinates { coordinates } => {
                w.coordinates = coordinates
                    .as_chunks()
                    .0
                    .iter()
                    .map(|b| u32::from_ne_bytes(*b))
                    .collect();
            }
            workspace::Event::State { state } => {
                w.active = matches!(state, WEnum::Value(s) if s.contains(workspace::State::Active));
            }
            workspace::Event::Capabilities { capabilities } => {
                w.capabilities = match capabilities {
                    WEnum::Value(c) => c.bits(),
                    WEnum::Unknown(c) => c,
                }
            }
            workspace::Event::Removed => {
                assert!(!in_a_group, "workspace removed while still in a group");
                w.removed = true;
            }
            _ => {}
        }
    }
}
