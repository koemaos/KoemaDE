//! A game locks or confines the pointer and reads the mouse's motion with no screen's limit
//! (`zwp_pointer_constraints_v1`, `zwp_relative_pointer_manager_v1`): the pointer held while its
//! window has the pointer and the keyboard, and never when it would trap the user.

mod common;

use std::sync::{Arc, Mutex};

use smithay::{
    backend::input::{ButtonState, KeyState},
    input::keyboard::Keycode,
    utils::{Logical, Point},
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop,
    protocol::{wl_compositor, wl_region},
};
use wayland_protocols::wp::{
    pointer_constraints::zv1::client::{
        zwp_confined_pointer_v1::{self, ZwpConfinedPointerV1},
        zwp_locked_pointer_v1::{self, ZwpLockedPointerV1},
        zwp_pointer_constraints_v1::{Lifetime, ZwpPointerConstraintsV1},
    },
    relative_pointer::zv1::client::{
        zwp_relative_pointer_manager_v1::ZwpRelativePointerManagerV1,
        zwp_relative_pointer_v1::{self, ZwpRelativePointerV1},
    },
};

use common::*;
use koemawm::{BTN_LEFT, render::BackgroundEffects};

#[derive(Debug, Clone, PartialEq)]
enum Told {
    Locked,
    Unlocked,
    Confined,
    Unconfined,
    /// dx, dy, dx_unaccel, dy_unaccel
    Relative(f64, f64, f64, f64),
}

type Log = Arc<Mutex<Vec<Told>>>;

impl Dispatch<ZwpLockedPointerV1, Log> for Events {
    fn event(
        _: &mut Self,
        _: &ZwpLockedPointerV1,
        event: zwp_locked_pointer_v1::Event,
        log: &Log,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        log.lock().unwrap().push(match event {
            zwp_locked_pointer_v1::Event::Locked => Told::Locked,
            _ => Told::Unlocked,
        });
    }
}

impl Dispatch<ZwpConfinedPointerV1, Log> for Events {
    fn event(
        _: &mut Self,
        _: &ZwpConfinedPointerV1,
        event: zwp_confined_pointer_v1::Event,
        log: &Log,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        log.lock().unwrap().push(match event {
            zwp_confined_pointer_v1::Event::Confined => Told::Confined,
            _ => Told::Unconfined,
        });
    }
}

impl Dispatch<ZwpRelativePointerV1, Log> for Events {
    fn event(
        _: &mut Self,
        _: &ZwpRelativePointerV1,
        event: zwp_relative_pointer_v1::Event,
        log: &Log,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_relative_pointer_v1::Event::RelativeMotion {
            dx,
            dy,
            dx_unaccel,
            dy_unaccel,
            ..
        } = event
        {
            log.lock()
                .unwrap()
                .push(Told::Relative(dx, dy, dx_unaccel, dy_unaccel));
        }
    }
}

delegate_noop!(Events: ZwpPointerConstraintsV1);
delegate_noop!(Events: ZwpRelativePointerManagerV1);

const KEY_LEFT: Keycode = Keycode::new(105 + 8);
const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const PRINT: Keycode = Keycode::new(99 + 8);
const ESCAPE: Keycode = Keycode::new(1 + 8);
const NEW_WORKSPACE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, Keycode::new(32 + 8)];

fn by(x: f64, y: f64) -> Point<f64, Logical> {
    (x, y).into()
}

/// An app with a 400x300 window at (100, 100), the pointer at (200, 200) over it, and a
/// relative pointer.
struct Game {
    app: App,
    constraints: ZwpPointerConstraintsV1,
    log: Log,
}

impl Game {
    fn new(koemawm: &mut Headless) -> Self {
        let mut app = koemawm.open_app(400, 300);
        koemawm.place(&app, 100, 100);
        koemawm.motion(200.0, 200.0);
        let log = Log::default();
        let constraints: ZwpPointerConstraintsV1 = app.client.bind(1);
        let manager: ZwpRelativePointerManagerV1 = app.client.bind(1);
        manager.get_relative_pointer(&app.pointer, &app.client.qh, log.clone());
        koemawm.roundtrip(&mut app.client);
        assert!(app.client.events.pointer_focus.is_some());
        Self {
            app,
            constraints,
            log,
        }
    }

    fn lock(&mut self, koemawm: &mut Headless, lifetime: Lifetime) -> ZwpLockedPointerV1 {
        let locked = self.constraints.lock_pointer(
            &self.app.surface,
            &self.app.pointer,
            None,
            lifetime,
            &self.app.client.qh,
            self.log.clone(),
        );
        koemawm.roundtrip(&mut self.app.client);
        locked
    }

    fn confine(
        &mut self,
        koemawm: &mut Headless,
        region: Option<(i32, i32, i32, i32)>,
        lifetime: Lifetime,
    ) -> ZwpConfinedPointerV1 {
        let compositor: wl_compositor::WlCompositor = self.app.client.bind(6);
        let region = region.map(|(x, y, w, h)| {
            let region: wl_region::WlRegion = compositor.create_region(&self.app.client.qh, ());
            region.add(x, y, w, h);
            region
        });
        let confined = self.constraints.confine_pointer(
            &self.app.surface,
            &self.app.pointer,
            region.as_ref(),
            lifetime,
            &self.app.client.qh,
            self.log.clone(),
        );
        koemawm.roundtrip(&mut self.app.client);
        confined
    }

    /// What the compositor told about the constraint, in order, without the relative motion.
    fn constraint_told(&self) -> Vec<Told> {
        let log = self.log.lock().unwrap();
        log.iter()
            .filter(|told| !matches!(told, Told::Relative(..)))
            .cloned()
            .collect()
    }

    fn relative(&self) -> Vec<(f64, f64, f64, f64)> {
        let log = self.log.lock().unwrap();
        log.iter()
            .filter_map(|told| match told {
                Told::Relative(a, b, c, d) => Some((*a, *b, *c, *d)),
                _ => None,
            })
            .collect()
    }
}

fn pointer_at(koemawm: &Headless) -> (f64, f64) {
    let at = koemawm.state.seat.get_pointer().unwrap().current_location();
    (at.x, at.y)
}

/// Where the window's surface begins in the space.
fn surface_origin(koemawm: &Headless) -> Point<f64, Logical> {
    koemawm.state.surface_under(by(200.0, 200.0)).unwrap().1
}

#[test]
fn both_protocols_are_announced() {
    let mut koemawm = Headless::new();
    let client = koemawm.connect();
    let names = client.global_names();
    assert!(names.contains(&"zwp_pointer_constraints_v1"), "{names:?}");
    assert!(names.contains(&"zwp_relative_pointer_manager_v1"), "{names:?}");
}

#[test]
fn relative_motion_comes_with_every_motion_by_hand_even_with_no_lock_and_says_the_unaccelerated_one() {
    let mut koemawm = Headless::new();
    let mut game = Game::new(&mut koemawm);
    koemawm
        .state
        .pointer_motion_by(by(3.0, 4.0), by(2.0, 2.5), time());
    // a device with no unaccelerated motion to give: the same one twice
    koemawm.state.pointer_motion_relative(by(-1.0, 0.0), time());
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(game.relative(), [(3.0, 4.0, 2.0, 2.5), (-1.0, 0.0, -1.0, 0.0)]);
    assert_eq!(pointer_at(&koemawm), (202.0, 204.0), "and the pointer moved");
}

#[test]
fn a_lock_holds_the_cursor_and_the_app_gets_the_motion() {
    let mut koemawm = Headless::new();
    let mut game = Game::new(&mut koemawm);
    let _locked = game.lock(&mut koemawm, Lifetime::Persistent);
    assert_eq!(game.constraint_told(), [Told::Locked]);
    for _ in 0..3 {
        koemawm
            .state
            .pointer_motion_by(by(10.0, -5.0), by(10.0, -5.0), time());
    }
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(pointer_at(&koemawm), (200.0, 200.0), "the cursor did not move");
    assert_eq!(game.relative().len(), 3);
    assert_eq!(game.relative()[2], (10.0, -5.0, 10.0, -5.0));
}

#[test]
fn a_lock_asked_with_the_pointer_elsewhere_comes_when_it_enters_the_window() {
    let mut koemawm = Headless::new();
    let mut game = Game::new(&mut koemawm);
    koemawm.motion(700.0, 500.0);
    let _locked = game.lock(&mut koemawm, Lifetime::Persistent);
    assert_eq!(game.constraint_told(), [], "the pointer is not in the window");
    koemawm
        .state
        .pointer_motion_by(by(-300.0, -250.0), by(-300.0, -250.0), time());
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(pointer_at(&koemawm), (400.0, 250.0));
    assert_eq!(game.constraint_told(), [Told::Locked]);
}

#[test]
fn the_cursor_goes_to_the_hint_when_the_lock_is_destroyed_if_it_is_inside_the_surface() {
    let mut koemawm = Headless::new();
    let mut game = Game::new(&mut koemawm);
    let locked = game.lock(&mut koemawm, Lifetime::Persistent);
    locked.set_cursor_position_hint(20.0, 30.0);
    game.app.surface.commit();
    koemawm.roundtrip(&mut game.app.client);
    locked.destroy();
    koemawm.roundtrip(&mut game.app.client);
    let origin = surface_origin(&koemawm);
    assert_eq!(pointer_at(&koemawm), (origin.x + 20.0, origin.y + 30.0));
    assert_eq!(game.constraint_told(), [Told::Locked]);
}

#[test]
fn a_hint_outside_the_surface_is_not_honoured() {
    let mut koemawm = Headless::new();
    let mut game = Game::new(&mut koemawm);
    let locked = game.lock(&mut koemawm, Lifetime::Persistent);
    locked.set_cursor_position_hint(5000.0, 5000.0);
    game.app.surface.commit();
    koemawm.roundtrip(&mut game.app.client);
    locked.destroy();
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(pointer_at(&koemawm), (200.0, 200.0));
}

#[test]
fn a_confined_pointer_stays_in_the_window() {
    let mut koemawm = Headless::new();
    let mut game = Game::new(&mut koemawm);
    let _confined = game.confine(&mut koemawm, None, Lifetime::Persistent);
    assert_eq!(game.constraint_told(), [Told::Confined]);
    let size = koemawm.geometry(&game.app);
    for _ in 0..100 {
        koemawm
            .state
            .pointer_motion_by(by(50.0, 40.0), by(50.0, 40.0), time());
    }
    let (x, y) = pointer_at(&koemawm);
    assert!(
        x < (size.loc.x + size.size.w) as f64 && x > 400.0,
        "went to the right edge only: {x}"
    );
    assert!(
        y < (size.loc.y + size.size.h) as f64 && y > 300.0,
        "and down to the bottom: {y}"
    );
    // along the edge it slides
    koemawm
        .state
        .pointer_motion_by(by(-30.0, 0.0), by(-30.0, 0.0), time());
    assert!(pointer_at(&koemawm).0 < x);
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(game.relative().len(), 101, "the app still gets all the motion");
}

#[test]
fn a_confined_pointer_stays_in_the_region_asked() {
    let mut koemawm = Headless::new();
    let mut game = Game::new(&mut koemawm);
    let origin = surface_origin(&koemawm);
    // the pointer is at (100, 100) of the surface: the region is (50, 50) to (150, 150)
    let _confined = game.confine(&mut koemawm, Some((50, 50, 100, 100)), Lifetime::Persistent);
    assert_eq!(game.constraint_told(), [Told::Confined]);
    for _ in 0..50 {
        koemawm
            .state
            .pointer_motion_by(by(20.0, 0.0), by(20.0, 0.0), time());
        koemawm
            .state
            .pointer_motion_by(by(0.0, -20.0), by(0.0, -20.0), time());
    }
    let (x, y) = pointer_at(&koemawm);
    assert!(x >= origin.x + 50.0 && x < origin.x + 150.0, "{x}");
    assert!(y >= origin.y + 50.0 && y < origin.y + 150.0, "{y}");
    assert!(
        x > origin.x + 130.0 && y < origin.y + 70.0,
        "to the corner, not stuck midway"
    );
}

#[test]
fn losing_the_keyboard_frees_the_pointer_and_a_persistent_lock_comes_back_with_it() {
    let mut koemawm = Headless::new();
    let mut game = Game::new(&mut koemawm);
    let _locked = game.lock(&mut koemawm, Lifetime::Persistent);
    // another window gets the keyboard; the pointer is still over the locked one
    let mut other = koemawm.open_app(100, 100);
    koemawm.place(&other, 800, 400);
    koemawm.motion(200.0, 200.0);
    koemawm.roundtrip(&mut other.client);
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(game.constraint_told(), [Told::Locked, Told::Unlocked]);
    koemawm
        .state
        .pointer_motion_by(by(10.0, 0.0), by(10.0, 0.0), time());
    assert_eq!(pointer_at(&koemawm), (210.0, 200.0), "free again");
    // the focus comes back by a click on the window
    koemawm.click(210.0, 200.0);
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(
        game.constraint_told(),
        [Told::Locked, Told::Unlocked, Told::Locked]
    );
    koemawm
        .state
        .pointer_motion_by(by(10.0, 0.0), by(10.0, 0.0), time());
    assert_eq!(pointer_at(&koemawm), (210.0, 200.0), "held again");
}

#[test]
fn a_oneshot_lock_does_not_come_back() {
    let mut koemawm = Headless::new();
    let mut game = Game::new(&mut koemawm);
    let _locked = game.lock(&mut koemawm, Lifetime::Oneshot);
    let mut other = koemawm.open_app(100, 100);
    koemawm.place(&other, 800, 400);
    koemawm.motion(200.0, 200.0);
    koemawm.roundtrip(&mut other.client);
    koemawm.click(210.0, 200.0);
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(game.constraint_told(), [Told::Locked, Told::Unlocked]);
}

#[test]
fn closing_the_window_frees_the_pointer() {
    let mut koemawm = Headless::new();
    let mut game = Game::new(&mut koemawm);
    let _locked = game.lock(&mut koemawm, Lifetime::Persistent);
    koemawm
        .state
        .pointer_motion_by(by(10.0, 0.0), by(10.0, 0.0), time());
    assert_eq!(pointer_at(&koemawm), (200.0, 200.0));
    game.app.toplevel.destroy();
    game.app.xdg_surface.destroy();
    game.app.surface.destroy();
    koemawm.roundtrip(&mut game.app.client);
    koemawm
        .state
        .pointer_motion_by(by(10.0, 0.0), by(10.0, 0.0), time());
    assert_eq!(pointer_at(&koemawm), (210.0, 200.0));
}

#[test]
fn going_to_another_area_de_trabalho_frees_the_pointer_and_coming_back_holds_it_again() {
    let mut koemawm = Headless::new();
    let output = koemawm.output.clone();
    let mut game = Game::new(&mut koemawm);
    let _locked = game.lock(&mut koemawm, Lifetime::Persistent);
    koemawm.chord(&NEW_WORKSPACE);
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(workspaces(&koemawm, &output), (2, 1));
    assert_eq!(game.constraint_told(), [Told::Locked, Told::Unlocked]);
    koemawm
        .state
        .pointer_motion_by(by(10.0, 0.0), by(10.0, 0.0), time());
    assert_eq!(pointer_at(&koemawm), (210.0, 200.0), "free there");
    koemawm.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT]);
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(workspaces(&koemawm, &output), (2, 0));
    assert_eq!(game.constraint_told().last(), Some(&Told::Locked));
}

#[test]
fn the_lock_screen_frees_the_pointer_and_the_unlock_gives_the_lock_back() {
    let mut koemawm = Headless::new();
    let mut game = Game::new(&mut koemawm);
    let _locked = game.lock(&mut koemawm, Lifetime::Persistent);
    let mut screen = koemawm.lock_session();
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(game.constraint_told(), [Told::Locked, Told::Unlocked]);
    koemawm
        .state
        .pointer_motion_by(by(10.0, 0.0), by(10.0, 0.0), time());
    assert_eq!(
        pointer_at(&koemawm),
        (210.0, 200.0),
        "the lock screen's pointer is free"
    );
    // the session is told it is locked once a frame without it is drawn
    render(
        &mut koemawm,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    );
    koemawm.roundtrip(&mut screen.client);
    screen.lock.unlock_and_destroy();
    koemawm.roundtrip(&mut screen.client);
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(game.constraint_told().last(), Some(&Told::Locked));
}

#[test]
fn shortcuts_work_with_the_pointer_locked() {
    let mut koemawm = Headless::new();
    let mut game = Game::new(&mut koemawm);
    let _locked = game.lock(&mut koemawm, Lifetime::Persistent);
    koemawm.chord(&[KEY_LEFTALT, KEY_F4]);
    koemawm.roundtrip(&mut game.app.client);
    assert!(game.app.client.events.close_requested);
}

#[test]
fn the_window_modifier_drags_a_window_whose_pointer_is_locked_and_the_lock_comes_back() {
    let mut koemawm = Headless::new();
    let mut game = Game::new(&mut koemawm);
    let _locked = game.lock(&mut koemawm, Lifetime::Persistent);
    let before = koemawm.geometry(&game.app).loc;
    koemawm.state.key(KEY_LEFTALT, KeyState::Pressed, time());
    koemawm
        .state
        .pointer_button(BTN_LEFT, ButtonState::Pressed, time());
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(
        game.constraint_told(),
        [Told::Locked, Told::Unlocked],
        "the drag is koemaWM's"
    );
    koemawm
        .state
        .pointer_motion_by(by(40.0, 25.0), by(40.0, 25.0), time());
    koemawm
        .state
        .pointer_button(BTN_LEFT, ButtonState::Released, time());
    koemawm.state.key(KEY_LEFTALT, KeyState::Released, time());
    koemawm.roundtrip(&mut game.app.client);
    let after = koemawm.geometry(&game.app).loc;
    assert_eq!(
        (after.x - before.x, after.y - before.y),
        (40, 25),
        "the window went with the hand"
    );
    assert_eq!(pointer_at(&koemawm), (240.0, 225.0));
    assert_eq!(
        game.constraint_told().last(),
        Some(&Told::Locked),
        "locked again once let go"
    );
}

#[test]
fn choosing_a_screenshot_area_is_free_of_the_lock_and_the_escape_gives_it_back() {
    let mut koemawm = Headless::new();
    let mut game = Game::new(&mut koemawm);
    let _locked = game.lock(&mut koemawm, Lifetime::Persistent);
    koemawm.chord(&[KEY_LEFTSHIFT, PRINT]);
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(game.constraint_told(), [Told::Locked, Told::Unlocked]);
    koemawm
        .state
        .pointer_motion_by(by(30.0, 0.0), by(30.0, 0.0), time());
    assert_eq!(pointer_at(&koemawm), (230.0, 200.0), "the crosshair moves");
    assert_eq!(game.relative().len(), 0, "and the app hears nothing");
    koemawm.chord(&[ESCAPE]);
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(game.constraint_told().last(), Some(&Told::Locked));
    koemawm
        .state
        .pointer_motion_by(by(30.0, 0.0), by(30.0, 0.0), time());
    assert_eq!(pointer_at(&koemawm), (230.0, 200.0));
}

#[test]
fn in_the_window_mode_the_places_of_the_host_pointer_give_the_motion_and_a_lock_holds_the_cursor() {
    let mut koemawm = Headless::new();
    let mut game = Game::new(&mut koemawm);
    koemawm.state.window_mode = true;
    // the first place has no motion to give
    koemawm.state.pointer_motion_to(by(200.0, 200.0), time());
    koemawm.state.pointer_motion_to(by(210.0, 205.0), time());
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(game.relative(), [(0.0, 0.0, 0.0, 0.0), (10.0, 5.0, 10.0, 5.0)]);
    assert_eq!(pointer_at(&koemawm), (210.0, 205.0));
    let _locked = game.lock(&mut koemawm, Lifetime::Persistent);
    koemawm.state.pointer_motion_to(by(230.0, 205.0), time());
    koemawm.roundtrip(&mut game.app.client);
    assert_eq!(pointer_at(&koemawm), (210.0, 205.0), "the cursor is held");
    assert_eq!(game.relative().last(), Some(&(20.0, 0.0, 20.0, 0.0)));
}
