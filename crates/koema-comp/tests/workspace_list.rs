//! "Koema Comp sem tela": the Áreas de Trabalho of each monitor, seen and controlled through
//! `ext-workspace`, as a Barra de Tarefas uses it.

mod common;

use koema_comp::BTN_LEFT;
use smithay::{input::keyboard::Keycode, output::Output, reexports::wayland_server::Resource};
use wayland_client::{Proxy, protocol::wl_output::WlOutput};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1::GroupCapabilities,
    ext_workspace_handle_v1::{ExtWorkspaceHandleV1, WorkspaceCapabilities},
    ext_workspace_manager_v1::ExtWorkspaceManagerV1,
};

use common::*;

// xkb keycodes are evdev codes + 8
const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const KEY_D: Keycode = Keycode::new(32 + 8);
const KEY_W: Keycode = Keycode::new(17 + 8);

const NEW: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_D];
const PREVIOUS: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT];
// in the window mode; the real session's is Super + Ctrl + F4
const REMOVE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_W];

#[test]
fn each_monitor_is_a_group_with_its_areas_in_order_and_the_visible_one_active() {
    let mut koema_comp = Headless::new();
    let _external = koema_comp.add_monitor("ext", OUTPUT_SIZE);
    // three Áreas on the external monitor, the second shown
    koema_comp.motion(1500.0, 100.0);
    koema_comp.chord(&NEW);
    koema_comp.chord(&NEW);
    koema_comp.chord(&PREVIOUS);

    let (mut list, _) = koema_comp.connect_workspace_list();
    let first = list.bind_output(0);
    let second = list.bind_output(1);
    koema_comp.roundtrip(&mut list);

    assert_eq!(list.groups().count(), 2);
    assert_eq!(list.areas(&first), (1, 0));
    assert_eq!(list.areas(&second), (3, 1));
    let names: Vec<&str> = list
        .areas_of(list.group_on(&second))
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(names, ["1", "2", "3"]);
}

/// A list bound to both monitors of Koema Comp with the external monitor "ext".
struct TwoMonitors {
    /// Koema Comp's "ext"
    ext: Output,
    list: TestClient,
    manager: ExtWorkspaceManagerV1,
    /// the list's wl_outputs of the first monitor and of "ext"
    first: WlOutput,
    external: WlOutput,
}

/// Plugs "ext" in right of the first monitor, puts the pointer on it and binds a list.
fn two_monitors_and_a_list(koema_comp: &mut Headless) -> TwoMonitors {
    let ext = koema_comp.add_monitor("ext", OUTPUT_SIZE);
    koema_comp.motion(1500.0, 100.0);
    let (mut list, manager) = koema_comp.connect_workspace_list();
    let first = list.bind_output(0);
    let external = list.bind_output(1);
    koema_comp.roundtrip(&mut list);
    TwoMonitors {
        ext,
        list,
        manager,
        first,
        external,
    }
}

/// What the list knows of the Áreas on `output`, every event counted, to see it unchanged.
fn told(list: &TestClient, output: &WlOutput) -> Vec<(String, Vec<u32>, bool, usize)> {
    let areas = list.areas_of(list.group_on(output));
    areas
        .iter()
        .map(|a| (a.name.clone(), a.coordinates.clone(), a.active, a.events))
        .collect()
}

fn names(list: &TestClient, output: &WlOutput) -> Vec<String> {
    let areas = list.areas_of(list.group_on(output));
    areas.iter().map(|a| a.name.clone()).collect()
}

#[test]
fn creating_switching_and_removing_by_shortcut_reach_the_list_and_leave_the_other_group_alone() {
    let mut koema_comp = Headless::new();
    let TwoMonitors {
        ext,
        mut list,
        first,
        external,
        ..
    } = two_monitors_and_a_list(&mut koema_comp);
    let on_first = told(&list, &first);

    koema_comp.chord(&NEW);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.areas(&external), (2, 1));
    koema_comp.chord(&NEW);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.areas(&external), (3, 2));
    koema_comp.chord(&PREVIOUS);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.areas(&external), (3, 1));
    assert_eq!(workspaces(&koema_comp, &ext), (3, 1));
    koema_comp.chord(&REMOVE);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.areas(&external), (2, 0));
    assert_eq!(names(&list, &external), ["1", "2"]);

    assert_eq!(told(&list, &first), on_first);
}

#[test]
fn the_group_may_create_areas_and_each_area_may_be_activated_and_removed() {
    let mut koema_comp = Headless::new();
    let TwoMonitors { list, first, .. } = two_monitors_and_a_list(&mut koema_comp);

    let create = GroupCapabilities::CreateWorkspace;
    assert_eq!(list.group_on(&first).capabilities, create.bits());
    let area = list.area(&list.area_handle(&first, 0));
    let both = WorkspaceCapabilities::Activate | WorkspaceCapabilities::Remove;
    assert_eq!(area.capabilities, both.bits());
}

#[test]
fn activating_an_area_waits_for_commit_and_then_shows_it() {
    let mut koema_comp = Headless::new();
    let TwoMonitors {
        ext,
        mut list,
        manager,
        external,
        ..
    } = two_monitors_and_a_list(&mut koema_comp);
    koema_comp.chord(&NEW);
    koema_comp.roundtrip(&mut list);

    list.area_handle(&external, 0).activate();
    koema_comp.roundtrip(&mut list);
    assert_eq!(workspaces(&koema_comp, &ext), (2, 1));
    let dones = list.events.ext_dones;

    manager.commit();
    koema_comp.roundtrip(&mut list);
    assert_eq!(workspaces(&koema_comp, &ext), (2, 0));
    assert_eq!(list.areas(&external), (2, 0));
    // one batch, and nothing more while nothing changes
    assert_eq!(list.events.ext_dones, dones + 1);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.events.ext_dones, dones + 1);
}

#[test]
fn a_request_sent_while_a_button_is_held_still_works() {
    let mut koema_comp = Headless::new();
    let TwoMonitors {
        ext,
        mut list,
        manager,
        external,
        ..
    } = two_monitors_and_a_list(&mut koema_comp);
    koema_comp.chord(&NEW);
    koema_comp.roundtrip(&mut list);
    // a bar that acts on the press, not the release
    koema_comp.motion(100.0, 100.0);
    koema_comp.press(BTN_LEFT);

    list.area_handle(&external, 0).activate();
    manager.commit();
    koema_comp.roundtrip(&mut list);
    koema_comp.release(BTN_LEFT);

    assert_eq!(workspaces(&koema_comp, &ext), (2, 0));
}

#[test]
fn creating_through_a_group_adds_an_area_after_the_visible_one_on_that_monitor_and_shows_it() {
    let mut koema_comp = Headless::new();
    let TwoMonitors {
        ext,
        mut list,
        manager,
        first,
        external,
    } = two_monitors_and_a_list(&mut koema_comp);
    koema_comp.chord(&NEW);
    koema_comp.chord(&PREVIOUS);
    koema_comp.roundtrip(&mut list);

    // the pointer is on "ext", but the group says which monitor
    list.group_on(&first).handle.create_workspace("ignorado".into());
    list.group_on(&external)
        .handle
        .create_workspace("ignorado".into());
    manager.commit();
    koema_comp.roundtrip(&mut list);

    let output = koema_comp.output.clone();
    assert_eq!(workspaces(&koema_comp, &output), (2, 1));
    assert_eq!(list.areas(&first), (2, 1));
    assert_eq!(workspaces(&koema_comp, &ext), (3, 1));
    assert_eq!(list.areas(&external), (3, 1));
    assert_eq!(names(&list, &external), ["1", "2", "3"]);
}

#[test]
fn requests_beyond_a_cap_without_a_commit_are_dropped() {
    let mut koema_comp = Headless::new();
    let TwoMonitors {
        mut list,
        manager,
        first,
        ..
    } = two_monitors_and_a_list(&mut koema_comp);

    let group = list.group_on(&first).handle.clone();
    for _ in 0..1000 {
        group.create_workspace("ignorado".into());
    }
    manager.commit();
    koema_comp.roundtrip(&mut list);

    let output = koema_comp.output.clone();
    assert_eq!(workspaces(&koema_comp, &output).0, 1 + 256);
}

#[test]
fn the_last_area_of_a_monitor_is_not_removed_through_the_list_either() {
    let mut koema_comp = Headless::new();
    let TwoMonitors {
        mut list,
        manager,
        first,
        ..
    } = two_monitors_and_a_list(&mut koema_comp);
    let only = list.area_handle(&first, 0);

    only.remove();
    manager.commit();
    koema_comp.roundtrip(&mut list);

    let output = koema_comp.output.clone();
    assert_eq!(workspaces(&koema_comp, &output), (1, 0));
    assert!(!list.area(&only).removed);
    assert_eq!(list.areas(&first), (1, 0));
}

#[test]
fn removing_a_hidden_area_keeps_the_visible_one_and_the_focus_on_the_other_monitor() {
    let mut koema_comp = Headless::new();
    let TwoMonitors {
        ext,
        mut list,
        manager,
        external,
        ..
    } = two_monitors_and_a_list(&mut koema_comp);
    // "ext": a window in its first Área, then a second Área shown, with a window
    let mut hidden = koema_comp.open_app(400, 300);
    koema_comp.place(&hidden, 1380, 100);
    koema_comp.chord(&NEW);
    let mut visible = koema_comp.open_app(300, 200);
    koema_comp.place(&visible, 1480, 200);
    // the focus on a window of the first monitor
    koema_comp.motion(100.0, 100.0);
    let mut focused = koema_comp.open_app(300, 200);
    koema_comp.place(&focused, 100, 100);
    koema_comp.click(150.0, 150.0);
    koema_comp.sync(&mut [&mut hidden, &mut visible, &mut focused]);
    assert_eq!(
        focused.client.events.keyboard_focus.as_ref(),
        Some(&focused.surface)
    );
    koema_comp.roundtrip(&mut list);
    let first_area = list.area_handle(&external, 0);

    first_area.remove();
    manager.commit();
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut hidden, &mut visible, &mut focused]);

    assert_eq!(workspaces(&koema_comp, &ext), (1, 0));
    assert!(list.area(&first_area).removed);
    assert_eq!(list.areas(&external), (1, 0));
    // the removed Área's window joins the one shown, as with the shortcut
    let on_screen: Vec<_> = koema_comp.state.space.elements().cloned().collect();
    assert!(on_screen.contains(&koema_comp.window(&hidden)));
    assert!(on_screen.contains(&koema_comp.window(&visible)));
    assert_eq!(
        focused.client.events.keyboard_focus.as_ref(),
        Some(&focused.surface)
    );
}

/// The handles of the Áreas on `output`, in order.
fn handles(list: &TestClient, output: &WlOutput) -> Vec<ExtWorkspaceHandleV1> {
    let areas = list.areas_of(list.group_on(output));
    areas.iter().map(|a| a.handle.clone()).collect()
}

#[test]
fn a_monitor_coming_and_going_brings_and_removes_its_group_and_its_areas_keep_their_handles() {
    let mut koema_comp = Headless::new();
    let (mut list, _) = koema_comp.connect_workspace_list();
    let first = list.bind_output(0);
    koema_comp.roundtrip(&mut list);

    let ext = koema_comp.add_monitor("ext", OUTPUT_SIZE);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.groups().count(), 2);
    // the client is told of the monitor once it binds it
    let external = list.bind_output(1);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.areas(&external), (1, 0));

    koema_comp.motion(1500.0, 100.0);
    koema_comp.chord(&NEW);
    koema_comp.roundtrip(&mut list);
    let migrating = handles(&list, &external);
    let announced = list.events.ext_workspaces.len();

    koema_comp.state.remove_output(&ext);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.groups().count(), 1);
    assert_eq!(list.areas(&first), (3, 0));
    assert_eq!(handles(&list, &first)[1..], migrating);
    assert_eq!(names(&list, &first), ["1", "2", "3"]);
    // the same Áreas moved: none was removed or announced again
    assert_eq!(list.events.ext_workspaces.len(), announced);
    assert!(list.events.ext_workspaces.iter().all(|w| !w.removed));

    let _ext = koema_comp.add_monitor("ext", OUTPUT_SIZE);
    koema_comp.roundtrip(&mut list);
    let external = list.bind_output(1);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.groups().count(), 2);
    assert_eq!(handles(&list, &external), migrating);
    assert_eq!(list.areas(&external), (2, 1));
    assert_eq!(list.areas(&first), (1, 0));
    assert_eq!(list.events.ext_workspaces.len(), announced);
}

#[test]
fn areas_kept_while_no_monitor_is_connected_are_in_no_group_and_come_back_with_one() {
    let mut koema_comp = Headless::new();
    let (mut list, _) = koema_comp.connect_workspace_list();
    let _ = list.bind_output(0);
    koema_comp.chord(&NEW);
    koema_comp.roundtrip(&mut list);
    let announced = list.events.ext_workspaces.len();

    let output = koema_comp.output.clone();
    koema_comp.state.remove_output(&output);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.groups().count(), 0);
    assert!(list.events.ext_workspaces.iter().all(|w| !w.removed));

    let _same = koema_comp.add_monitor("", OUTPUT_SIZE);
    koema_comp.roundtrip(&mut list);
    let back = list.bind_output(0);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.areas(&back), (2, 1));
    assert_eq!(list.events.ext_workspaces.len(), announced);
}

#[test]
fn a_list_that_goes_away_or_stops_harms_nothing_and_another_keeps_being_told() {
    let mut koema_comp = Headless::new();
    let TwoMonitors {
        mut list, external, ..
    } = two_monitors_and_a_list(&mut koema_comp);
    // one goes away in the middle of a batch of requests
    let (leaving, _) = koema_comp.connect_workspace_list();
    leaving.events.ext_workspaces[0].handle.remove();
    leaving.conn.flush().unwrap();
    drop(leaving);
    // one stops, then still uses a handle it had
    let (mut stopping, manager) = koema_comp.connect_workspace_list();
    let announced = stopping.events.ext_workspaces.len();
    manager.stop();
    koema_comp.roundtrip(&mut stopping);
    assert!(stopping.events.ext_finished);
    stopping.events.ext_workspaces[0].handle.activate();
    koema_comp.roundtrip(&mut stopping);

    koema_comp.chord(&NEW);
    koema_comp.roundtrip(&mut list);
    koema_comp.roundtrip(&mut stopping);
    assert_eq!(list.areas(&external), (2, 1));
    assert_eq!(stopping.events.ext_workspaces.len(), announced);
}

#[test]
fn koema_comp_finds_the_handle_a_client_was_given_for_an_area() {
    let mut koema_comp = Headless::new();
    let TwoMonitors {
        ext, list, external, ..
    } = two_monitors_and_a_list(&mut koema_comp);
    let id = koema_comp.state.workspaces[&ext].list[0].id;

    let handles = koema_comp
        .state
        .ext_workspaces
        .handles_of(&list.server_client, id);

    assert_eq!(handles.len(), 1);
    let handle = list.area_handle(&external, 0);
    // the protocol's `id` event hides the method
    let server_id = Resource::id(&handles[0]);
    assert_eq!(server_id.protocol_id(), handle.id().protocol_id());
}

#[test]
fn handles_the_client_destroyed_are_neither_given_again_nor_found() {
    let mut koema_comp = Headless::new();
    let TwoMonitors {
        ext,
        mut list,
        first,
        external,
        ..
    } = two_monitors_and_a_list(&mut koema_comp);
    let id = koema_comp.state.workspaces[&ext].list[0].id;
    let announced = list.events.ext_workspaces.len();

    list.area_handle(&external, 0).destroy();
    list.group_on(&first).handle.destroy();
    koema_comp.chord(&NEW);
    koema_comp.roundtrip(&mut list);
    koema_comp.state.remove_output(&ext);
    koema_comp.roundtrip(&mut list);

    // only the new Área was announced
    assert_eq!(list.events.ext_workspaces.len(), announced + 1);
    let handles = koema_comp
        .state
        .ext_workspaces
        .handles_of(&list.server_client, id);
    assert!(handles.is_empty());
}
