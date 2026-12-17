// Portions derived from Smithay's smallvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

use crate::{State, grabs::resize_grab, state::ClientState};
use smithay::{
    backend::{allocator::dmabuf::Dmabuf, renderer::utils::on_commit_buffer_handler},
    reexports::wayland_server::{
        Client,
        protocol::{wl_buffer, wl_surface::WlSurface},
    },
    wayland::{
        buffer::BufferHandler,
        compositor::{
            CompositorClientState, CompositorHandler, CompositorState, get_parent, is_sync_subsurface,
        },
        dmabuf::{DmabufFeedback, DmabufGlobal, DmabufHandler, DmabufState, ImportNotifier},
        shm::{ShmHandler, ShmState},
    },
    xwayland::XWaylandClientData,
};

use super::{layer_shell, xdg_shell};

/// The surface at the top of `surface`'s subsurface parents, itself without one.
pub(crate) fn root_surface(surface: &WlSurface) -> WlSurface {
    let mut root = surface.clone();
    while let Some(parent) = get_parent(&root) {
        root = parent;
    }
    root
}

impl CompositorHandler for State {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor_state
    }

    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        if let Some(xwayland) = client.get_data::<XWaylandClientData>() {
            return &xwayland.compositor_state;
        }
        &client.get_data::<ClientState>().unwrap().compositor_state
    }

    fn new_surface(&mut self, surface: &WlSurface) {
        crate::explicit_sync::surface_created(self, surface);
    }

    fn commit(&mut self, surface: &WlSurface) {
        on_commit_buffer_handler::<Self>(surface);
        if let Some(import) = &mut self.early_import {
            import(surface);
        }
        if !is_sync_subsurface(surface)
            && let Some(window) = xdg_shell::window_for(&self.space, &root_surface(surface))
        {
            window.on_commit();
            self.window_committed(&window);
            self.tile_committed(&window);
        }
        if let Some(window) = xdg_shell::window_for(&self.space, surface)
            && window.toplevel().is_some_and(|t| !t.is_initial_configure_sent())
        {
            self.tile_at_first_commit(&window);
        }

        xdg_shell::handle_commit(&mut self.popups, &self.space, surface);
        resize_grab::handle_commit(&mut self.space, surface);
        layer_shell::handle_commit(self, surface);
        self.cursor.handle_commit(surface);
    }
}

impl BufferHandler for State {
    fn buffer_destroyed(&mut self, _buffer: &wl_buffer::WlBuffer) {}
}

impl ShmHandler for State {
    fn shm_state(&self) -> &ShmState {
        &self.shm_state
    }
}

impl DmabufHandler for State {
    fn dmabuf_state(&mut self) -> &mut DmabufState {
        &mut self.dmabuf_state
    }

    fn new_surface_feedback(
        &mut self,
        surface: &WlSurface,
        _global: &DmabufGlobal,
    ) -> Option<DmabufFeedback> {
        self.scanout.feedback_for(surface)
    }

    fn dmabuf_imported(&mut self, _global: &DmabufGlobal, dmabuf: Dmabuf, notifier: ImportNotifier) {
        if self.dmabuf_import.as_mut().is_some_and(|import| import(&dmabuf)) {
            // an error here means the app is already gone
            let _ = notifier.successful::<State>();
        } else {
            notifier.failed();
        }
    }
}
