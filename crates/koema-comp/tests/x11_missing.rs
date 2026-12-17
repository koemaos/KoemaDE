//! Koema Comp where XWayland is missing or fails to start. A test binary of its own: it changes
//! `PATH` for the whole process, which no other test may see.

mod common;

#[allow(dead_code)]
#[path = "../../koema-shell/tests/executable_file/mod.rs"]
mod executable_file;

use std::fs;

use common::{x11::*, *};
use smithay::reexports::calloop::EventLoop;

#[test]
fn without_xwayland_or_with_one_that_fails_to_start_koema_comp_goes_on_with_wayland_only() {
    let dir = std::env::temp_dir().join(format!("koema-comp-x11-missing-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    // SAFETY: the only test in this process, and nothing else runs yet
    unsafe { std::env::set_var("PATH", &dir) };

    // no Xwayland program at all
    let mut koema_comp = XHeadless {
        headless: Headless::new(),
        event_loop: EventLoop::try_new().unwrap(),
    };
    let handle = koema_comp.event_loop.handle();
    koema_comp.state.start_xwayland(handle);
    assert_eq!(koema_comp.state.x_display(), None);
    koema_comp.open_app(100, 100);

    // an Xwayland that ends before it is ready
    let fake = dir.join("Xwayland");
    executable_file::write_executable(&fake, "#!/bin/sh\nexit 1\n");
    let mut koema_comp = XHeadless {
        headless: Headless::new(),
        event_loop: EventLoop::try_new().unwrap(),
    };
    let handle = koema_comp.event_loop.handle();
    koema_comp.state.start_xwayland(handle);
    assert!(koema_comp.state.x_display().is_some(), "it started");
    koema_comp.pump_until("Koema Comp to see XWayland fail", |k| {
        k.state.x_display().is_none()
    });
    assert!(koema_comp.state.xwm.is_none());
    koema_comp.open_app(100, 100);
    assert_eq!(koema_comp.stacking().len(), 1);

    fs::remove_dir_all(&dir).unwrap();
}
