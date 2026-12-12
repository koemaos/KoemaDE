//! A client of `wlr-foreign-toplevel-management`, as a Barra de Tarefas is: the list of open
//! windows and their states.

use wayland_client::{Connection, Dispatch, QueueHandle, protocol::wl_output};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self as handle, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self as manager, ZwlrForeignToplevelManagerV1},
};

use super::{Events, Headless, TestClient};

pub use handle::State;

/// One window as the list shows it, with every event applied as it arrives.
#[derive(Debug)]
pub struct ForeignToplevel {
    pub handle: ZwlrForeignToplevelHandleV1,
    pub title: String,
    pub app_id: String,
    /// `State` values of the latest `state` event
    pub states: Vec<u32>,
    /// the monitors it is on, as this client's `wl_output`s
    pub outputs: Vec<wl_output::WlOutput>,
    /// `done` events received: one per batch of changes
    pub dones: usize,
    pub closed: bool,
}

impl ForeignToplevel {
    pub fn is(&self, state: State) -> bool {
        self.states.contains(&(state as u32))
    }
}

impl Headless {
    /// Connects the Koema Shell, binding the window list at version 3.
    pub fn connect_toplevel_list(&mut self) -> TestClient {
        let mut c = self.connect_shell();
        let _: ZwlrForeignToplevelManagerV1 = c.bind(3);
        self.roundtrip(&mut c);
        c
    }
}

impl TestClient {
    /// The open window titled `title` in the list.
    pub fn toplevel(&self, title: &str) -> &ForeignToplevel {
        self.events
            .toplevels
            .iter()
            .find(|t| t.title == title && !t.closed)
            .unwrap_or_else(|| panic!("no open window titled {title:?} in the list"))
    }

    /// The titles of the open windows in the list, in the order they were announced.
    pub fn listed_titles(&self) -> Vec<&str> {
        let open = self.events.toplevels.iter().filter(|t| !t.closed);
        open.map(|t| t.title.as_str()).collect()
    }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for Events {
    fn event(
        events: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        event: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let manager::Event::Toplevel { toplevel } = event {
            events.toplevels.push(ForeignToplevel {
                handle: toplevel,
                title: String::new(),
                app_id: String::new(),
                states: Vec::new(),
                outputs: Vec::new(),
                dones: 0,
                closed: false,
            });
        }
    }

    wayland_client::event_created_child!(Events, ZwlrForeignToplevelManagerV1, [
        manager::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for Events {
    fn event(
        events: &mut Self,
        proxy: &ZwlrForeignToplevelHandleV1,
        event: handle::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(toplevel) = events.toplevels.iter_mut().find(|t| &t.handle == proxy) else {
            return;
        };
        assert!(!toplevel.closed, "{event:?} after closed");
        match event {
            handle::Event::Title { title } => toplevel.title = title,
            handle::Event::AppId { app_id } => toplevel.app_id = app_id,
            handle::Event::State { state } => {
                toplevel.states = state
                    .as_chunks()
                    .0
                    .iter()
                    .map(|b| u32::from_ne_bytes(*b))
                    .collect();
            }
            handle::Event::OutputEnter { output } => toplevel.outputs.push(output),
            handle::Event::OutputLeave { output } => {
                let at = toplevel.outputs.iter().position(|o| o == &output);
                toplevel
                    .outputs
                    .remove(at.expect("output_leave for a monitor never entered"));
            }
            handle::Event::Done => toplevel.dones += 1,
            handle::Event::Closed => toplevel.closed = true,
            _ => {}
        }
    }
}
