//! `ext-workspace`, server side: each monitor's Áreas de Trabalho, one group per monitor, to any
//! client that asks, such as a Barra de Tarefas, which also shows, creates and removes them
//! through it.
//!
//! As with the window list, nothing hooks the places where an Área de Trabalho changes: once per
//! loop, before the replies go out, [`State::refresh_ext_workspaces`] compares the Áreas with
//! what each client was last told and sends the difference, as niri does.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use smithay::{
    backend::input::InputTime,
    output::Output,
    reexports::{
        wayland_protocols::ext::workspace::v1::server::{
            ext_workspace_group_handle_v1::{self, ExtWorkspaceGroupHandleV1, GroupCapabilities},
            ext_workspace_handle_v1::{self, ExtWorkspaceHandleV1, WorkspaceCapabilities},
            ext_workspace_manager_v1::{self, ExtWorkspaceManagerV1},
        },
        wayland_server::{
            Client, DataInit, DisplayHandle, New, Resource,
            backend::{ClientId, GlobalId},
            protocol::wl_output::WlOutput,
        },
    },
    wayland::{Dispatch2, GlobalDispatch2},
};

use crate::{State, workspaces::WorkspaceId};

/// The bound Áreas de Trabalho lists and what each was told.
#[derive(Default)]
pub struct ExtWorkspaces {
    lists: Vec<List>,
}

/// One bound `ext_workspace_manager_v1`.
struct List {
    manager: ExtWorkspaceManagerV1,
    /// requests waiting for `commit`
    pending: Vec<Action>,
    /// one per monitor, with the `wl_output`s it was told the group entered
    groups: Vec<(Output, ExtWorkspaceGroupHandleV1, Vec<WlOutput>)>,
    /// each Área's handle, with what it was last told
    areas: Vec<(Area, ExtWorkspaceHandleV1)>,
}

/// What a list shows of an Área de Trabalho.
#[derive(Clone)]
struct Area {
    id: WorkspaceId,
    /// its monitor; none while it is kept with no monitor connected
    output: Option<Output>,
    /// its place among its monitor's Áreas
    index: usize,
    visible: bool,
}

/// A request waiting for `commit`. Áreas are named by id, since one removed before in the same
/// batch moves the others.
enum Action {
    Activate(WorkspaceId),
    Remove(WorkspaceId),
    Create(Output),
}

impl ExtWorkspaces {
    /// The Área de Trabalho `handle` was given for, while the Área and its list live.
    pub(crate) fn id_of(&self, handle: &ExtWorkspaceHandleV1) -> Option<WorkspaceId> {
        let mut areas = self.lists.iter().flat_map(|list| &list.areas);
        areas.find(|(_, h)| h == handle).map(|(area, _)| area.id)
    }

    /// The handles `client` was given for the Área de Trabalho `id` and still has, one per list
    /// it bound.
    pub fn handles_of(&self, client: &Client, id: WorkspaceId) -> Vec<ExtWorkspaceHandleV1> {
        let of_client = self
            .lists
            .iter()
            .filter(|list| list.manager.client().is_some_and(|c| c.id() == client.id()));
        // a destroyed handle stays listed, so the refresh does not announce the Área again
        let areas = of_client.flat_map(|list| &list.areas);
        areas
            .filter(|(area, handle)| area.id == id && handle.is_alive())
            .map(|(_, handle)| handle.clone())
            .collect()
    }

    /// The list `manager` is, unless it stopped.
    fn list(&mut self, manager: &ExtWorkspaceManagerV1) -> Option<&mut List> {
        self.lists.iter_mut().find(|list| &list.manager == manager)
    }
}

/// The group of `output` among `groups`.
fn group<'a>(
    groups: &'a [(Output, ExtWorkspaceGroupHandleV1, Vec<WlOutput>)],
    output: Option<&Output>,
) -> Option<&'a ExtWorkspaceGroupHandleV1> {
    let output = output?;
    groups.iter().find(|(o, _, _)| o == output).map(|(_, g, _)| g)
}

/// Sends an Área's name and coordinates, both its place: the first is "1".
fn send_place(handle: &ExtWorkspaceHandleV1, index: usize) {
    handle.name((index + 1).to_string());
    handle.coordinates((index as u32).to_ne_bytes().to_vec());
}

fn send_state(handle: &ExtWorkspaceHandleV1, visible: bool) {
    let mut state = ext_workspace_handle_v1::State::empty();
    state.set(ext_workspace_handle_v1::State::Active, visible);
    handle.state(state);
}

/// More requests than this without a `commit` are dropped: no client grows Koema Comp's memory.
const MAX_PENDING: usize = 256;

impl List {
    fn queue(&mut self, action: Action) {
        if self.pending.len() < MAX_PENDING {
            self.pending.push(action);
        }
    }

    /// Tells the list what differs between what it was told and `now`, the Áreas of `outputs`
    /// and those kept with no monitor, and `done` if anything does.
    fn refresh(&mut self, now: &[Area], outputs: &[Output], dh: &DisplayHandle) {
        // the client may be gone already
        let Some(client) = self.manager.client() else {
            return;
        };
        let mut changed = false;

        // the protocol wants an Área out of its group before it goes, and a group empty
        let (gone, staying) = std::mem::take(&mut self.areas)
            .into_iter()
            .partition::<Vec<_>, _>(|(told, _)| !now.iter().any(|a| a.id == told.id));
        self.areas = staying;
        for (told, handle) in gone {
            if let Some(group) = group(&self.groups, told.output.as_ref()) {
                group.workspace_leave(&handle);
            }
            handle.removed();
            changed = true;
        }
        let (gone, staying) = std::mem::take(&mut self.groups)
            .into_iter()
            .partition::<Vec<_>, _>(|(output, _, _)| !outputs.contains(output));
        self.groups = staying;
        for (output, group, _) in gone {
            // its Áreas enter the group of the monitor they went to, below
            for (told, handle) in &mut self.areas {
                if told.output.as_ref() == Some(&output) {
                    group.workspace_leave(handle);
                    told.output = None;
                }
            }
            group.removed();
            changed = true;
        }

        for output in outputs {
            if group(&self.groups, Some(output)).is_some() {
                continue;
            }
            let Ok(group) = client.create_resource::<ExtWorkspaceGroupHandleV1, _, State>(
                dh,
                self.manager.version(),
                Group,
            ) else {
                continue;
            };
            self.manager.workspace_group(&group);
            group.capabilities(GroupCapabilities::CreateWorkspace);
            self.groups.push((output.clone(), group, Vec::new()));
            changed = true;
        }
        // checked against the wl_outputs the client has bound now, so one bound late is told too
        for (output, group, entered) in &mut self.groups {
            changed |= crate::foreign_toplevel::tell_outputs(
                entered,
                output.client_outputs(&client).collect(),
                |o| group.output_enter(o),
                |o| group.output_leave(o),
            );
        }

        for area in now {
            let Some((told, handle)) = self.areas.iter_mut().find(|(told, _)| told.id == area.id) else {
                let Ok(handle) = client.create_resource::<ExtWorkspaceHandleV1, _, State>(
                    dh,
                    self.manager.version(),
                    Handle,
                ) else {
                    continue;
                };
                self.manager.workspace(&handle);
                send_place(&handle, area.index);
                send_state(&handle, area.visible);
                handle.capabilities(WorkspaceCapabilities::Activate | WorkspaceCapabilities::Remove);
                if let Some(group) = group(&self.groups, area.output.as_ref()) {
                    group.workspace_enter(&handle);
                }
                self.areas.push((area.clone(), handle));
                changed = true;
                continue;
            };
            if told.output != area.output {
                if let Some(group) = group(&self.groups, told.output.as_ref()) {
                    group.workspace_leave(handle);
                }
                if let Some(group) = group(&self.groups, area.output.as_ref()) {
                    group.workspace_enter(handle);
                }
                changed = true;
            }
            if told.index != area.index {
                send_place(handle, area.index);
                changed = true;
            }
            if told.visible != area.visible {
                send_state(handle, area.visible);
                changed = true;
            }
            *told = area.clone();
        }

        if changed {
            self.manager.done();
        }
    }
}

impl State {
    /// Tells the bound Áreas de Trabalho lists what changed since the last time: monitors that
    /// came or went, Áreas created, removed, moved to another monitor or shown.
    pub(crate) fn refresh_ext_workspaces(&mut self) {
        let outputs: Vec<Output> = self
            .outputs_left_to_right()
            .into_iter()
            .filter(|output| self.workspaces.contains_key(output))
            .collect();
        let mut now = Vec::new();
        for output in &outputs {
            let workspaces = &self.workspaces[output];
            for (index, workspace) in workspaces.list.iter().enumerate() {
                now.push(Area {
                    id: workspace.id,
                    output: Some(output.clone()),
                    index,
                    visible: index == workspaces.visible,
                });
            }
        }
        for (index, (workspace, _)) in self.parked.iter().enumerate() {
            now.push(Area {
                id: workspace.id,
                output: None,
                index,
                visible: false,
            });
        }
        for list in &mut self.ext_workspaces.lists {
            list.refresh(&now, &outputs, &self.display_handle);
        }
    }

    /// Carries out a list's requests, in the order they came, with the shortcuts' rules.
    fn run_workspace_requests(&mut self, actions: Vec<Action>) {
        if actions.is_empty() {
            return;
        }
        // a dragged window would be put back on screen by its drag; a list asks while a button
        // is held too (any press holds a grab), so the drag ends where the shortcuts would wait
        self.end_grab();
        for action in actions {
            let time = InputTime::now();
            // an Área kept with no monitor, or a monitor gone since, is left alone
            match action {
                Action::Activate(id) => {
                    if let Some((output, index)) = self.place_of(id) {
                        self.show_workspace_at(&output, index, time);
                    }
                }
                Action::Remove(id) => {
                    if let Some((output, index)) = self.place_of(id) {
                        self.remove_workspace_at(&output, index, time);
                    }
                }
                Action::Create(output) => {
                    if self.workspaces.contains_key(&output) {
                        self.new_workspace_on(&output, time);
                    }
                }
            }
        }
    }

    /// The monitor and place of the Área de Trabalho `id`, unless it is kept with no monitor.
    fn place_of(&self, id: WorkspaceId) -> Option<(Output, usize)> {
        self.workspaces.iter().find_map(|(output, workspaces)| {
            let index = workspaces.list.iter().position(|w| w.id == id)?;
            Some((output.clone(), index))
        })
    }
}

/// The `ext_workspace_manager_v1` global, the Koema Shell's only unless
/// Koema Comp was started with `--lists-for-all-apps`.
pub struct ManagerGlobal(Arc<AtomicBool>);

pub fn create_global(dh: &DisplayHandle, for_all_apps: Arc<AtomicBool>) -> GlobalId {
    dh.create_global::<State, ExtWorkspaceManagerV1, _>(1, ManagerGlobal(for_all_apps))
}

impl GlobalDispatch2<ExtWorkspaceManagerV1, State> for ManagerGlobal {
    fn bind(
        &self,
        state: &mut State,
        _dh: &DisplayHandle,
        _client: &Client,
        resource: New<ExtWorkspaceManagerV1>,
        data_init: &mut DataInit<'_, State>,
    ) {
        let manager = data_init.init(resource, Manager);
        // the refresh after this dispatch tells it everything
        state.ext_workspaces.lists.push(List {
            manager,
            pending: Vec::new(),
            groups: Vec::new(),
            areas: Vec::new(),
        });
    }

    /// Any app holding it could raise and focus its own window past the activation rules, close
    /// or minimise other apps' windows and switch Áreas de Trabalho.
    fn can_view(&self, client: &Client) -> bool {
        self.0.load(Ordering::Relaxed) || crate::koema_shell::is_koema_shell(client)
    }
}

pub struct Manager;

impl Dispatch2<ExtWorkspaceManagerV1, State> for Manager {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        manager: &ExtWorkspaceManagerV1,
        request: ext_workspace_manager_v1::Request,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        match request {
            ext_workspace_manager_v1::Request::Commit => {
                if let Some(list) = state.ext_workspaces.list(manager) {
                    let actions = std::mem::take(&mut list.pending);
                    state.run_workspace_requests(actions);
                }
            }
            ext_workspace_manager_v1::Request::Stop => {
                state.ext_workspaces.lists.retain(|list| &list.manager != manager);
                manager.finished();
            }
            _ => {}
        }
    }

    fn destroyed(&self, state: &mut State, _client: ClientId, manager: &ExtWorkspaceManagerV1) {
        state.ext_workspaces.lists.retain(|list| &list.manager != manager);
    }
}

pub struct Group;

impl Dispatch2<ExtWorkspaceGroupHandleV1, State> for Group {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        group: &ExtWorkspaceGroupHandleV1,
        request: ext_workspace_group_handle_v1::Request,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        // the name is not kept: Áreas are named by their place
        if let ext_workspace_group_handle_v1::Request::CreateWorkspace { .. } = request {
            // a removed group, or one of a stopped list, is inert
            for list in &mut state.ext_workspaces.lists {
                if let Some((output, _, _)) = list.groups.iter().find(|(_, g, _)| g == group) {
                    let output = output.clone();
                    list.queue(Action::Create(output));
                }
            }
        }
    }
}

pub struct Handle;

impl Dispatch2<ExtWorkspaceHandleV1, State> for Handle {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        handle: &ExtWorkspaceHandleV1,
        request: ext_workspace_handle_v1::Request,
        _dh: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        // a removed Área's handle, or one of a stopped list, is inert
        let lists = state.ext_workspaces.lists.iter_mut();
        let Some((list, id)) = lists
            .filter_map(|list| {
                let id = list.areas.iter().find(|(_, h)| h == handle)?.0.id;
                Some((list, id))
            })
            .next()
        else {
            return;
        };
        match request {
            ext_workspace_handle_v1::Request::Activate => list.queue(Action::Activate(id)),
            ext_workspace_handle_v1::Request::Remove => list.queue(Action::Remove(id)),
            // not offered among its capabilities
            _ => {}
        }
    }
}
