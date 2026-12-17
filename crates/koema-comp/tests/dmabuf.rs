//! "Koema Comp sem tela": buffers da placa de vídeo (linux-dmabuf). The global is created from
//! Mesa's software EGL device, as the winit glue creates it from its renderer; drawing such a
//! buffer is in tests/drawing.rs.

mod common;

use std::collections::HashSet;

use smithay::backend::{allocator::Fourcc, renderer::ImportDma};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{zwp_linux_buffer_params_v1, zwp_linux_dmabuf_v1};

use common::*;

#[test]
fn koema_comp_offers_linux_dmabuf_with_the_formats_its_renderer_imports() {
    let renderer = software_renderer();
    let mut koema_comp = Headless::new();
    koema_comp.state.create_dmabuf_global(&renderer, |_| false);
    let mut c = koema_comp.connect();
    // version 3 gets the formats as modifier events, whichever version the global has
    let _dmabuf: zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1 = c.bind(3);
    koema_comp.roundtrip(&mut c);

    let offered: HashSet<(u32, u64)> = c.events.dmabuf_formats.iter().copied().collect();
    let importable: HashSet<(u32, u64)> = renderer
        .dmabuf_formats()
        .iter()
        .map(|format| (format.code as u32, u64::from(format.modifier)))
        .collect();
    assert_eq!(offered, importable);
    assert!(
        offered.contains(&(Fourcc::Argb8888 as u32, 0)),
        "linear ARGB8888, what the tests draw with, is offered"
    );
}

#[test]
fn a_buffer_the_renderer_refuses_fails_for_its_app_and_koema_comp_goes_on() {
    let renderer = software_renderer();
    let mut koema_comp = Headless::new();
    koema_comp.state.create_dmabuf_global(&renderer, |_| false);
    let mut c = koema_comp.connect();
    let dmabuf: zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1 = c.bind(3);
    // the refusal is the renderer's, so any fd of the right size will do
    let fd = rustix::fs::memfd_create("koema-test-refused", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
    rustix::fs::ftruncate(&fd, 64 * 64 * 4).unwrap();
    let params = dmabuf.create_params(&c.qh, ());
    params.add(std::os::fd::AsFd::as_fd(&fd), 0, 0, 64 * 4, 0, 0);
    params.create(
        64,
        64,
        Fourcc::Argb8888 as u32,
        zwp_linux_buffer_params_v1::Flags::empty(),
    );
    koema_comp.roundtrip(&mut c);
    assert_eq!(c.events.dmabuf_failures, 1, "the app is told the buffer failed");

    // the app is still connected, and another one opens a window
    koema_comp.roundtrip(&mut c);
    let app = koema_comp.open_app(100, 100);
    assert_eq!(koema_comp.geometry(&app).size, (100, 100).into());
}
