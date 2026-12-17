//! "Koema Comp sem tela": the full-screen window that goes to the monitor as it is, behind
//! `KOEMA_COMP_DIRECT_SCANOUT`. The decision is one function (`koema_comp::direct::verdict`) and
//! the frame asks it on the list it is about to draw, so each thing that forbids the direct way
//! is tried here on a real scene: it must show in the very next frame drawn, and go away in the
//! next one after it is gone. The video card's own path (`tty.rs`) does not run in tests.

mod common;

use std::{
    io::{Read, Seek},
    os::fd::{AsFd, OwnedFd},
    sync::{Arc, Mutex},
    time::Duration,
};

use koema_comp::{
    ClientState,
    animation::Clock,
    direct::{Facts, Front, Veto, verdict},
    render::BackgroundEffects,
};
use koema_protocol::client::{
    koema_effects_manager_v1::KoemaEffectsManagerV1,
    koema_toplevel_capture_v1::{self, KoemaToplevelCaptureV1},
};
use smithay::{
    backend::{
        allocator::{Format, Fourcc, Modifier, format::FormatSet},
        input::KeyState,
        renderer::gles::GlesRenderer,
    },
    input::keyboard::Keycode,
    utils::Transform,
};
use wayland_client::{
    Connection, Dispatch, QueueHandle, delegate_noop, event_created_child,
    protocol::{
        wl_buffer, wl_compositor, wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source,
        wl_shm,
    },
};
use wayland_protocols::ext::{
    image_capture_source::v1::client::{
        ext_image_capture_source_v1::ExtImageCaptureSourceV1,
        ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
    },
    image_copy_capture::v1::client::{
        ext_image_copy_capture_frame_v1::ExtImageCopyCaptureFrameV1,
        ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
        ext_image_copy_capture_session_v1::ExtImageCopyCaptureSessionV1,
    },
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::{
    zwp_linux_dmabuf_feedback_v1::{self, ZwpLinuxDmabufFeedbackV1},
    zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
};
use wayland_protocols::xdg::shell::client::xdg_wm_base;
use wayland_protocols_wlr::layer_shell::v1::client::{
    zwlr_layer_shell_v1::Layer, zwlr_layer_surface_v1::KeyboardInteractivity,
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::ZwlrScreencopyFrameV1, zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

use common::*;

const FULLSCREEN: u32 = 2;
const KEY_TAB: Keycode = Keycode::new(15 + 8);

/// One monitor's frames: the compositor, the renderer and the effects kept across frames.
struct Screen {
    koema_comp: Headless,
    effects: BackgroundEffects,
    renderer: GlesRenderer,
}

impl Screen {
    /// With the switch on, as `KOEMA_COMP_DIRECT_SCANOUT=1` leaves it.
    fn new() -> Self {
        let mut koema_comp = Headless::new();
        koema_comp.state.direct_scanout = true;
        Self {
            koema_comp,
            effects: BackgroundEffects::default(),
            renderer: software_renderer(),
        }
    }

    /// Draws one frame, the whole of it, and says what it would do with the primary plane.
    fn frame(&mut self) -> (Result<(), Veto>, Vec<u8>) {
        let image = render(&mut self.koema_comp, &mut self.effects, &mut self.renderer);
        (self.effects.direct_verdict(), image)
    }

    fn verdict(&mut self) -> Result<(), Veto> {
        self.frame().0
    }
}

/// What a game does: asks for tela cheia and paints every pixel of the monitor, opaque.
fn game(koema_comp: &mut Headless) -> App {
    let client = koema_comp.connect();
    game_of(koema_comp, client)
}

/// [`game`] from `client`.
fn game_of(koema_comp: &mut Headless, client: TestClient) -> App {
    let mut app = koema_comp.open_app_on(client, 400, 300, |_, _, _| {});
    app.toplevel.set_fullscreen(None);
    koema_comp.sync(&mut [&mut app]);
    assert!(app.client.events.toplevel_states.contains(&FULLSCREEN));
    let serial = *app.client.events.xdg_configures.last().expect("a configure");
    app.xdg_surface.ack_configure(serial);
    paint(koema_comp, &mut app, [20, 200, 40]);
    app
}

/// A buffer of `rgb` with no alpha channel at the size the app was last told, whose configure
/// it has acked.
fn paint(koema_comp: &mut Headless, app: &mut App, rgb: [u8; 3]) {
    let (width, height) = *app.client.events.toplevel_sizes.last().expect("a configure");
    let [r, g, b] = rgb;
    let buffer = app.client.painted_buffer_in(
        &app.shm,
        wl_shm::Format::Xrgb8888,
        width,
        height,
        Some(move |_, _| [b, g, r, 255]),
    );
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, width, height);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
}

#[test]
fn a_whole_opaque_window_alone_on_the_monitor_is_allowed() {
    let mut screen = Screen::new();
    let _game = game(&mut screen.koema_comp);
    assert_eq!(screen.verdict(), Ok(()));
}

// the function itself: each fact alone, from a scene that is allowed

#[test]
fn each_thing_that_forbids_the_direct_way_forbids_it_alone_and_in_this_order() {
    assert_eq!(verdict(&Facts::ALLOWED), Ok(()));
    let cases: [(Facts, Veto); 15] = [
        (
            Facts {
                on: false,
                ..Facts::ALLOWED
            },
            Veto::Off,
        ),
        (
            Facts {
                locked: true,
                ..Facts::ALLOWED
            },
            Veto::Locked,
        ),
        (
            Facts {
                mirrored: true,
                ..Facts::ALLOWED
            },
            Veto::Mirrored,
        ),
        (
            Facts {
                captured: true,
                ..Facts::ALLOWED
            },
            Veto::Captured,
        ),
        (
            Facts {
                switching: true,
                ..Facts::ALLOWED
            },
            Veto::Switching,
        ),
        (
            Facts {
                upright: false,
                ..Facts::ALLOWED
            },
            Veto::Rotated,
        ),
        (
            Facts {
                fullscreen: false,
                ..Facts::ALLOWED
            },
            Veto::NoWindow,
        ),
        (
            Facts {
                effect: true,
                ..Facts::ALLOWED
            },
            Veto::Effect,
        ),
        (
            Facts {
                animating: true,
                ..Facts::ALLOWED
            },
            Veto::Animating,
        ),
        (
            Facts {
                front: Front::Nothing,
                ..Facts::ALLOWED
            },
            Veto::InFront,
        ),
        (
            Facts {
                front: Front::Other,
                ..Facts::ALLOWED
            },
            Veto::InFront,
        ),
        (window(|w| w.0 = false), Veto::NotWhole),
        (window(|w| w.1 = false), Veto::Scaled),
        (window(|w| w.2 = false), Veto::NotOpaque),
        (window(|w| w.3 = false), Veto::Faded),
    ];
    for (facts, veto) in cases {
        assert_eq!(verdict(&facts), Err(veto), "{facts:?}");
    }
    // with several at once the first of the list is told, and none of them is let through
    let everything = Facts {
        on: true,
        locked: true,
        mirrored: true,
        captured: true,
        switching: true,
        upright: false,
        fullscreen: false,
        effect: true,
        animating: true,
        front: Front::Other,
    };
    assert_eq!(verdict(&everything), Err(Veto::Locked));
}

/// The facts of a window whose (whole, unscaled, opaque, solid) `change` edits.
fn window(change: impl Fn(&mut (bool, bool, bool, bool))) -> Facts {
    let mut parts = (true, true, true, true);
    change(&mut parts);
    Facts {
        front: Front::Window {
            whole: parts.0,
            unscaled: parts.1,
            opaque: parts.2,
            solid: parts.3,
        },
        ..Facts::ALLOWED
    }
}

// the switch

#[test]
fn without_the_switch_no_frame_is_ever_allowed_and_the_picture_is_the_same() {
    let mut screen = Screen::new();
    let _game = game(&mut screen.koema_comp);
    let (on, with_it) = screen.frame();
    assert_eq!(on, Ok(()));

    screen.koema_comp.state.direct_scanout = false;
    let (off, without) = screen.frame();
    assert_eq!(off, Err(Veto::Off));
    assert!(
        with_it == without,
        "the switch changes what is drawn, not the picture"
    );
    // told apart from a verdict that was only never asked: nothing is evaluated with it off
    assert!(screen.koema_comp.state.direct_scanout == false);
}

// what is in front of the window, or the window is not

#[test]
fn a_window_that_is_not_in_full_screen_is_never_allowed() {
    let mut screen = Screen::new();
    let mut app = screen.koema_comp.open_app(1280, 720);
    assert_eq!(screen.verdict(), Err(Veto::NoWindow));

    app.toplevel.set_fullscreen(None);
    screen.koema_comp.sync(&mut [&mut app]);
    let serial = *app.client.events.xdg_configures.last().unwrap();
    app.xdg_surface.ack_configure(serial);
    paint(&mut screen.koema_comp, &mut app, [20, 200, 40]);
    assert_eq!(screen.verdict(), Ok(()));

    app.toplevel.unset_fullscreen();
    screen.koema_comp.sync(&mut [&mut app]);
    screen.koema_comp.redraw_at_configured_size(&mut app);
    assert_eq!(screen.verdict(), Err(Veto::NoWindow), "back from tela cheia");
}

#[test]
fn the_bar_behind_a_full_screen_window_does_not_forbid_it_and_one_in_front_does() {
    let mut screen = Screen::new();
    let mut shell = screen.koema_comp.connect();
    let _bar = open_bar(&mut screen.koema_comp, &mut shell);
    let _game = game(&mut screen.koema_comp);
    assert_eq!(screen.verdict(), Ok(()), "the Barra de Tarefas is behind it");

    // an Aviso, the Ilha, a Painel: Overlay-layer surfaces
    let mut other = screen.koema_comp.connect();
    let panel = open_panel(
        &mut screen.koema_comp,
        &mut other,
        Layer::Overlay,
        KeyboardInteractivity::None,
    );
    assert_eq!(screen.verdict(), Err(Veto::InFront), "the first frame with it");
    assert_eq!(screen.verdict(), Err(Veto::InFront), "and the next");
    panel.layer.destroy();
    panel.surface.destroy();
    screen.koema_comp.roundtrip(&mut other);
    assert_eq!(screen.verdict(), Ok(()), "gone, the first frame without it");
}

#[test]
fn another_window_raised_over_the_game_takes_the_direct_way_away() {
    let mut screen = Screen::new();
    let _game = game(&mut screen.koema_comp);
    assert_eq!(screen.verdict(), Ok(()));
    let other = screen.koema_comp.open_app(300, 200);
    screen.koema_comp.place(&other, 100, 100);
    assert_eq!(screen.verdict(), Err(Veto::NoWindow));
}

#[test]
fn a_window_that_lets_what_is_behind_show_or_does_not_fill_the_monitor_is_not_allowed() {
    let mut screen = Screen::new();
    let mut app = game(&mut screen.koema_comp);
    assert_eq!(screen.verdict(), Ok(()));

    // with an alpha channel the pixels may be see-through, whatever they hold
    let (width, height) = *app.client.events.toplevel_sizes.last().unwrap();
    let see_through = app.client.shm_buffer(&app.shm, width, height);
    app.surface.attach(Some(&see_through), 0, 0);
    app.surface.damage_buffer(0, 0, width, height);
    app.surface.commit();
    screen.koema_comp.roundtrip(&mut app.client);
    assert_eq!(screen.verdict(), Err(Veto::NotOpaque));

    // a picture smaller than the monitor
    let small = app.client.painted_buffer_in(
        &app.shm,
        wl_shm::Format::Xrgb8888,
        640,
        360,
        Some(|_, _| [0, 0, 0, 255]),
    );
    app.surface.attach(Some(&small), 0, 0);
    app.surface.damage_buffer(0, 0, 640, 360);
    app.surface.commit();
    screen.koema_comp.roundtrip(&mut app.client);
    assert_eq!(screen.verdict(), Err(Veto::NotWhole));

    paint(&mut screen.koema_comp, &mut app, [20, 200, 40]);
    assert_eq!(screen.verdict(), Ok(()), "whole and opaque again");
}

#[test]
fn a_monitor_turned_on_its_side_is_not_allowed() {
    let mut screen = Screen::new();
    let _game = game(&mut screen.koema_comp);
    assert_eq!(screen.verdict(), Ok(()));
    let output = screen.koema_comp.output.clone();
    output.change_current_state(None, Some(Transform::_90), None, None);
    assert_eq!(screen.verdict(), Err(Veto::Rotated));
    output.change_current_state(None, Some(Transform::Normal), None, None);
    assert_eq!(screen.verdict(), Ok(()));
}

#[test]
fn the_pointer_drawn_over_the_monitor_forbids_it_and_one_on_the_next_monitor_does_not() {
    let mut screen = Screen::new();
    let second = screen.koema_comp.add_output((1920, 1080));
    let _game = game(&mut screen.koema_comp);
    // as the real session does: Koema Comp draws the pointer itself
    screen
        .koema_comp
        .state
        .cursor
        .draw(Some("koema-no-such-theme"), 24);
    screen.koema_comp.motion(300.0, 250.0);
    assert_eq!(screen.verdict(), Err(Veto::InFront), "over the game's monitor");
    screen.koema_comp.motion(2000.0, 500.0);
    assert_eq!(screen.verdict(), Ok(()), "over the other one");
    drop(second);
}

#[test]
fn the_night_light_and_a_window_with_an_effect_forbid_it() {
    let mut screen = Screen::new();
    let shell = screen.koema_comp.connect_shell();
    let mut app = game_of(&mut screen.koema_comp, shell);
    assert_eq!(screen.verdict(), Ok(()));

    // a Desfoque asked for by the game's own surface
    let manager: KoemaEffectsManagerV1 = app.client.bind(2);
    let effects = manager.get_surface_effects(&app.surface, &app.client.qh, ());
    effects.set_blur(0, 0, 200, 100, 0, 3);
    app.surface.commit();
    screen.koema_comp.roundtrip(&mut app.client);
    assert_eq!(screen.verdict(), Err(Veto::Effect));
    effects.unset_blur();
    app.surface.commit();
    screen.koema_comp.roundtrip(&mut app.client);
    assert_eq!(screen.verdict(), Ok(()), "the effect asked away");

    screen.koema_comp.configure(
        "direct-night",
        "[night_light]\nmode = \"on\"\ntemperature = 4000\n",
    );
    assert_eq!(
        screen.verdict(),
        Err(Veto::InFront),
        "the colour filter is in front of it"
    );
    screen
        .koema_comp
        .configure("direct-night", "[night_light]\nmode = \"off\"\n");
    assert_eq!(screen.verdict(), Ok(()));
}

#[test]
fn alt_tab_open_forbids_it_until_the_modifier_is_let_go() {
    let mut screen = Screen::new();
    screen
        .koema_comp
        .configure("direct-switch", "[shortcuts]\nswitch_windows = \"Alt+Tab\"\n");
    let _game = game(&mut screen.koema_comp);
    let _other = screen.koema_comp.open_app(300, 200);
    assert_eq!(
        screen.verdict(),
        Err(Veto::NoWindow),
        "the other window is in front"
    );
    // the game is raised again by the switcher itself: hold Alt, tap Tab twice, let go
    screen
        .koema_comp
        .state
        .key(KEY_LEFTALT, KeyState::Pressed, time());
    screen.koema_comp.state.key(KEY_TAB, KeyState::Pressed, time());
    screen.koema_comp.state.key(KEY_TAB, KeyState::Released, time());
    assert!(screen.koema_comp.state.is_switching(), "the switcher is open");
    assert_eq!(screen.verdict(), Err(Veto::Switching));
    screen
        .koema_comp
        .state
        .key(KEY_LEFTALT, KeyState::Released, time());
    assert!(!screen.koema_comp.state.is_switching());
    assert_ne!(screen.verdict(), Err(Veto::Switching));
}

#[test]
fn a_locked_session_forbids_it() {
    let mut screen = Screen::new();
    let _game = game(&mut screen.koema_comp);
    assert_eq!(screen.verdict(), Ok(()));
    let lock = screen.koema_comp.lock_session();
    assert_eq!(screen.verdict(), Err(Veto::Locked));
    drop(lock);
}

// the mirror

fn dir(name: &str) -> std::path::PathBuf {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("direct-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn a_monitor_mirrored_by_another_and_the_mirror_itself_are_never_allowed() {
    let mut screen = Screen::new();
    let mirror = screen.koema_comp.add_monitor("1", (1024, 768));
    let _game = game(&mut screen.koema_comp);
    assert_eq!(screen.verdict(), Ok(()), "two monitors side by side");

    let dir = dir("mirror");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[[arrangement]]\n[[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Headless\"\nserial = \"0\"\n\
         [[arrangement.monitor]]\nmake = \"Koema\"\nmodel = \"Headless\"\nserial = \"1\"\nx = 1280\n\
         mirror = { make = \"Koema\", model = \"Headless\", serial = \"0\" }\n",
    )
    .unwrap();
    screen.koema_comp.state.load_config(&dir);
    assert_eq!(screen.koema_comp.state.config_errors, vec![]);
    assert_eq!(screen.verdict(), Err(Veto::Mirrored), "the source of a mirror");

    // the mirror's own frame is the source's picture on bars: always the common drawing
    let source = screen.koema_comp.output.clone();
    let mut mirror_effects = BackgroundEffects::default();
    mirror_effects
        .draw_mirror(
            &mut screen.koema_comp.state,
            &mirror,
            &source,
            &mut screen.renderer,
            |_, _, _| Ok::<(), ()>(()),
        )
        .unwrap();
    assert_eq!(mirror_effects.direct_verdict(), Err(Veto::Mirrored));
}

// the capture: what it takes is the game's, and the frame it is asked in is not direct

/// The orange of the proofs is the game's own green here: (red, green, blue) at (x, y) of the
/// PPM the picture query writes.
fn ppm_at(path: &std::path::Path, x: usize, y: usize) -> [u8; 3] {
    let bytes = std::fs::read(path).unwrap();
    let header = b"P6\n1280 720\n255\n";
    assert!(bytes.starts_with(header));
    let at = header.len() + (y * 1280 + x) * 3;
    [bytes[at], bytes[at + 1], bytes[at + 2]]
}

#[test]
fn the_picture_asked_while_the_window_would_be_on_the_plane_is_the_games_and_not_direct() {
    let mut screen = Screen::new();
    let _game = game(&mut screen.koema_comp);
    assert_eq!(screen.verdict(), Ok(()));

    let path = dir("picture").join("shot.ppm");
    screen.koema_comp.state.picture_asked = Some(path.clone());
    assert_eq!(screen.verdict(), Err(Veto::Captured), "the frame it is asked in");
    assert_eq!(ppm_at(&path, 640, 360), [20, 200, 40], "the game, not black");
    assert_eq!(ppm_at(&path, 3, 3), [20, 200, 40]);
    // nothing asks any more, but one was given a moment ago: the portal asks again at once
    assert_eq!(screen.verdict(), Ok(()), "a picture of a file is one shot");
}

delegate_noop!(Events: ExtImageCopyCaptureManagerV1);
delegate_noop!(Events: ExtOutputImageCaptureSourceManagerV1);
delegate_noop!(Events: ExtImageCaptureSourceV1);
delegate_noop!(Events: ignore ExtImageCopyCaptureSessionV1);
delegate_noop!(Events: ignore ExtImageCopyCaptureFrameV1);
delegate_noop!(Events: ZwlrScreencopyManagerV1);
delegate_noop!(Events: ignore ZwlrScreencopyFrameV1);

/// What a window thumbnail was told: `ready` with its size, or `failed`.
type Told = Arc<Mutex<Vec<Option<(u32, u32)>>>>;

impl Dispatch<KoemaToplevelCaptureV1, Told> for Events {
    fn event(
        _: &mut Self,
        _: &KoemaToplevelCaptureV1,
        event: koema_toplevel_capture_v1::Event,
        told: &Told,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use koema_toplevel_capture_v1::Event;
        told.lock().unwrap().push(match event {
            Event::Ready { width, height } => Some((width, height)),
            Event::Failed => None,
            _ => return,
        });
    }
}

/// A `width` x `height` memory buffer of `format` that pictures are copied into, kept open to
/// be read.
fn room(c: &TestClient, width: i32, height: i32, format: wl_shm::Format) -> (OwnedFd, wl_buffer::WlBuffer) {
    let shm: wl_shm::WlShm = c.bind(1);
    let size = width * height * 4;
    let fd = rustix::fs::memfd_create("koema-test-direct-room", rustix::fs::MemfdFlags::CLOEXEC).unwrap();
    rustix::fs::ftruncate(&fd, size as u64).unwrap();
    let pool = shm.create_pool(fd.as_fd(), size, &c.qh, ());
    let buffer = pool.create_buffer(0, width, height, width * 4, format, &c.qh, ());
    pool.destroy();
    (fd, buffer)
}

/// (red, green, blue) at (x, y) of a picture `width` wide in `fd`, memory order blue, green, red.
fn copied(fd: &OwnedFd, width: i32, x: i32, y: i32) -> [u8; 3] {
    let mut file = std::fs::File::from(fd.try_clone().unwrap());
    let mut pixel = [0; 4];
    file.seek(std::io::SeekFrom::Start(((y * width + x) * 4) as u64))
        .unwrap();
    file.read_exact(&mut pixel).unwrap();
    [pixel[2], pixel[1], pixel[0]]
}

const GAME: [u8; 3] = [20, 200, 40];

#[test]
fn a_screen_sharing_session_forbids_it_while_it_lasts_and_what_it_gets_is_the_game() {
    let mut screen = Screen::new();
    let _game = game(&mut screen.koema_comp);
    assert_eq!(screen.verdict(), Ok(()));

    let mut portal = screen.koema_comp.connect_with(ClientState {
        may_capture: true,
        ..ClientState::default()
    });
    let sources: ExtOutputImageCaptureSourceManagerV1 = portal.bind(1);
    let manager: ExtImageCopyCaptureManagerV1 = portal.bind(1);
    let output = portal.bind_output(0);
    let source = sources.create_source(&output, &portal.qh, ());
    let session = manager.create_session(&source, Options::empty(), &portal.qh, ());
    screen.koema_comp.roundtrip(&mut portal);
    // no frame asked yet: the session alone is the capture, so no frame flaps in and out
    assert_eq!(screen.verdict(), Err(Veto::Captured), "a session is open");
    assert_eq!(screen.verdict(), Err(Veto::Captured), "and still");

    let (fd, buffer) = room(&portal, 1280, 720, wl_shm::Format::Xrgb8888);
    let frame = session.create_frame(&portal.qh, ());
    frame.attach_buffer(&buffer);
    frame.damage_buffer(0, 0, 1280, 720);
    frame.capture();
    screen.koema_comp.roundtrip(&mut portal);
    assert_eq!(screen.verdict(), Err(Veto::Captured), "the frame it is asked in");
    assert_eq!(copied(&fd, 1280, 640, 360), GAME, "the game's, not black");
    assert_eq!(copied(&fd, 1280, 5, 5), GAME);

    session.destroy();
    screen.koema_comp.roundtrip(&mut portal);
    // the session is over and what it was given is old
    screen.koema_comp.state.last_capture = None;
    assert_eq!(
        screen.verdict(),
        Ok(()),
        "over, the very next frame is direct again"
    );
}

#[test]
fn a_picture_given_lately_keeps_the_monitor_captured_for_a_few_seconds() {
    let mut screen = Screen::new();
    let _game = game(&mut screen.koema_comp);
    let mut tool = screen.koema_comp.connect_with(ClientState {
        may_capture: true,
        ..ClientState::default()
    });
    let manager: ZwlrScreencopyManagerV1 = tool.bind(3);
    let output = tool.bind_output(0);
    let (fd, buffer) = room(&tool, 1280, 720, wl_shm::Format::Xrgb8888);
    let frame = manager.capture_output(0, &output, &tool.qh, ());
    frame.copy(&buffer);
    screen.koema_comp.roundtrip(&mut tool);
    assert_eq!(screen.verdict(), Err(Veto::Captured), "the frame it is asked in");
    assert_eq!(copied(&fd, 1280, 640, 360), GAME, "the game's, not black");
    // nobody asks now, but a portal asks again at once after each picture
    assert_eq!(screen.verdict(), Err(Veto::Captured), "the next frame too");
    screen.koema_comp.state.last_capture = None;
    assert_eq!(screen.verdict(), Ok(()), "a few seconds on");
}

#[test]
fn the_thumbnail_the_shell_asks_for_is_the_games_and_that_frame_is_not_direct() {
    let mut screen = Screen::new();
    let (mut shell, koema_shell) = screen.koema_comp.connect_shell_with_lists_at(11, false);
    let client = screen.koema_comp.connect();
    let mut app = game_of(&mut screen.koema_comp, client);
    app.toplevel.set_title("Jogo".into());
    app.surface.commit();
    screen.koema_comp.roundtrip(&mut app.client);
    screen.koema_comp.roundtrip(&mut shell);
    assert_eq!(screen.verdict(), Ok(()));

    let (fd, buffer) = room(&shell, 240, 150, wl_shm::Format::Argb8888);
    let handle = shell.toplevel("Jogo").handle.clone();
    let told = Told::default();
    koema_shell.capture_toplevel(&handle, &buffer, &shell.qh, told.clone());
    screen.koema_comp.roundtrip(&mut shell);
    assert_eq!(screen.verdict(), Err(Veto::Captured), "the frame it is asked in");
    screen.koema_comp.roundtrip(&mut shell);
    assert_eq!(told.lock().unwrap().len(), 1, "told once");
    assert!(told.lock().unwrap()[0].is_some(), "ready, not failed");
    let [r, g, b] = copied(&fd, 240, 120, 75);
    assert!(
        g > r && g > b && g > 100,
        "the game's green, not black: {:?}",
        [r, g, b]
    );
    // nothing asks now: the next frame is direct again
    assert_eq!(screen.verdict(), Ok(()));
}

#[test]
fn a_screenshot_is_the_games_and_the_frame_it_is_taken_in_is_not_direct() {
    let mut screen = Screen::new();
    let folder = std::env::temp_dir().join(format!("koema-comp-direct-{}-print", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    screen.koema_comp.state.screenshots.folder = Some(folder.clone());
    let _game = game(&mut screen.koema_comp);
    assert_eq!(screen.verdict(), Ok(()));

    screen.koema_comp.chord(&[Keycode::new(99 + 8)]);
    assert_eq!(screen.verdict(), Err(Veto::Captured), "the frame it is taken in");
    let mut files: Vec<_> = std::fs::read_dir(folder.join("Capturas de tela"))
        .map(|dir| dir.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    files.sort();
    assert_eq!(files.len(), 1, "one picture: {files:?}");
    let mut reader = png::Decoder::new(std::io::Cursor::new(std::fs::read(&files[0]).unwrap()))
        .read_info()
        .unwrap();
    let mut data = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut data).unwrap();
    assert_eq!((info.width, info.height), (1280, 720));
    let channels = data.len() / (1280 * 720);
    let at = (360 * 1280 + 640) * channels;
    assert_eq!(data[at..at + 3], GAME, "the game's, not black");
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn a_window_opening_with_its_animation_is_not_allowed_until_it_is_over() {
    let mut screen = Screen::new();
    // the animations run on a clock; the tests give them one that stands still
    screen.koema_comp.state.clock = Clock::Fixed(Duration::ZERO);
    let _game = game(&mut screen.koema_comp);
    let first = screen.verdict();
    assert_eq!(first, Err(Veto::Animating), "the first frame of its opening");
    screen.koema_comp.state.clock = Clock::Fixed(Duration::from_secs(10));
    assert_eq!(screen.verdict(), Ok(()), "the animation is over");
}

// a popup of the game itself, and the image of a drag that starts in it

#[test]
fn a_popup_of_the_game_in_front_of_it_forbids_it_until_it_closes() {
    let mut screen = Screen::new();
    let mut app = game(&mut screen.koema_comp);
    assert_eq!(screen.verdict(), Ok(()));

    let wm_base: xdg_wm_base::XdgWmBase = app.client.bind(6);
    let compositor: wl_compositor::WlCompositor = app.client.bind(6);
    let positioner = wm_base.create_positioner(&app.client.qh, ());
    positioner.set_size(200, 100);
    positioner.set_anchor_rect(10, 10, 1, 1);
    let surface = compositor.create_surface(&app.client.qh, ());
    let xdg_surface = wm_base.get_xdg_surface(&surface, &app.client.qh, ());
    let popup = xdg_surface.get_popup(Some(&app.xdg_surface), &positioner, &app.client.qh, ());
    surface.commit();
    screen.koema_comp.roundtrip(&mut app.client);
    let serial = *app
        .client
        .events
        .xdg_configures
        .last()
        .expect("the popup's configure");
    xdg_surface.ack_configure(serial);
    let buffer = app.client.painted_buffer_in(
        &app.shm,
        wl_shm::Format::Xrgb8888,
        200,
        100,
        Some(|_, _| [0, 0, 255, 255]),
    );
    surface.attach(Some(&buffer), 0, 0);
    surface.commit();
    screen.koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        screen.verdict(),
        Err(Veto::InFront),
        "the first frame with the menu"
    );

    popup.destroy();
    xdg_surface.destroy();
    surface.destroy();
    screen.koema_comp.roundtrip(&mut app.client);
    assert_eq!(screen.verdict(), Ok(()), "the first frame without it");
}

type Received = Arc<Mutex<Vec<&'static str>>>;

delegate_noop!(Events: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(Events: ignore wl_data_source::WlDataSource);
delegate_noop!(Events: ignore wl_data_offer::WlDataOffer);

impl Dispatch<wl_data_device::WlDataDevice, Received> for Events {
    fn event(
        _: &mut Self,
        _: &wl_data_device::WlDataDevice,
        _: wl_data_device::Event,
        _: &Received,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }

    event_created_child!(Events, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, ()),
    ]);
}

#[test]
fn the_image_of_a_drag_in_front_of_the_game_forbids_it_until_the_drop() {
    let mut screen = Screen::new();
    let mut app = game(&mut screen.koema_comp);
    assert_eq!(screen.verdict(), Ok(()));

    let manager: wl_data_device_manager::WlDataDeviceManager = app.client.bind(3);
    let device = manager.get_data_device(&app.seat, &app.client.qh, Received::default());
    screen.koema_comp.roundtrip(&mut app.client);
    screen.koema_comp.motion(200.0, 200.0);
    screen.koema_comp.press(koema_comp::BTN_LEFT);
    screen.koema_comp.roundtrip(&mut app.client);
    let (serial, _) = *app
        .client
        .events
        .button_presses
        .last()
        .expect("the press reached the app");
    let source = manager.create_data_source(&app.client.qh, ());
    source.offer("text/plain".into());
    source.set_actions(wl_data_device_manager::DndAction::Copy);
    let compositor: wl_compositor::WlCompositor = app.client.bind(6);
    let icon = compositor.create_surface(&app.client.qh, ());
    device.start_drag(Some(&source), &app.surface, Some(&icon), serial);
    let red = app
        .client
        .painted_buffer(&app.shm, 8, 8, Some(|_, _| [0, 0, 255, 255]));
    icon.attach(Some(&red), 0, 0);
    icon.commit();
    screen.koema_comp.roundtrip(&mut app.client);
    screen.koema_comp.motion(300.0, 250.0);
    screen.koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        screen.verdict(),
        Err(Veto::InFront),
        "the image follows the pointer"
    );

    screen.koema_comp.release(koema_comp::BTN_LEFT);
    screen.koema_comp.roundtrip(&mut app.client);
    assert_eq!(screen.verdict(), Ok(()), "dropped");
}

// the linux-dmabuf feedback of the window that is the candidate

/// What a surface's feedback said at each `done`: its tranches, each as (flags, formats).
type Dones = Arc<Mutex<(Vec<(u32, usize)>, Vec<Vec<(u32, usize)>>)>>;

impl Dispatch<ZwpLinuxDmabufFeedbackV1, Dones> for Events {
    fn event(
        _: &mut Self,
        _: &ZwpLinuxDmabufFeedbackV1,
        event: zwp_linux_dmabuf_feedback_v1::Event,
        told: &Dones,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_linux_dmabuf_feedback_v1::Event;
        let mut told = told.lock().unwrap();
        let (tranches, dones) = &mut *told;
        match event {
            Event::TrancheFlags { flags } => tranches.push((u32::from(flags), 0)),
            Event::TrancheFormats { indices } => {
                if let Some(last) = tranches.last_mut() {
                    last.1 = indices.len() / 2;
                }
            }
            Event::Done => dones.push(std::mem::take(tranches)),
            _ => {}
        }
    }
}

const SCANOUT: u32 = 1;

/// The formats the renderer takes, and the ones the primary plane takes: one in common.
fn offer_dmabuf(screen: &mut Screen) {
    let linear = |code| Format {
        code,
        modifier: Modifier::Linear,
    };
    let renderer: FormatSet = [Fourcc::Argb8888, Fourcc::Xrgb8888, Fourcc::Abgr8888]
        .into_iter()
        .map(linear)
        .collect();
    screen
        .koema_comp
        .state
        .create_dmabuf_global_for(Some(0x1234), renderer, |_| false);
    let name = screen.koema_comp.output.name();
    screen.koema_comp.state.set_scanout_formats(
        &name,
        0x1200,
        [linear(Fourcc::Xrgb8888), linear(Fourcc::Nv12)],
    );
}

/// A surface's feedback, asked for by `app`, and what it says now.
fn feedback_of(screen: &mut Screen, app: &mut App) -> (Dones, ZwpLinuxDmabufFeedbackV1) {
    let dmabuf: ZwpLinuxDmabufV1 = app.client.bind(4);
    let told = Dones::default();
    let feedback = dmabuf.get_surface_feedback(&app.surface, &app.client.qh, told.clone());
    screen.koema_comp.roundtrip(&mut app.client);
    (told, feedback)
}

fn last_told(told: &Dones) -> Vec<(u32, usize)> {
    told.lock()
        .unwrap()
        .1
        .last()
        .cloned()
        .expect("a feedback was sent")
}

#[test]
fn the_candidate_is_told_the_formats_the_monitor_takes_and_the_default_again_when_it_stops_being_one() {
    let mut screen = Screen::new();
    offer_dmabuf(&mut screen);
    let mut app = screen.koema_comp.open_app(400, 300);
    let (told, _feedback) = feedback_of(&mut screen, &mut app);
    let default = last_told(&told);
    assert!(
        default.iter().all(|(flags, _)| *flags != SCANOUT),
        "no scanout tranche: {default:?}"
    );

    // in tela cheia and drawn: the first frame tells it
    app.toplevel.set_fullscreen(None);
    screen.koema_comp.sync(&mut [&mut app]);
    let serial = *app.client.events.xdg_configures.last().unwrap();
    app.xdg_surface.ack_configure(serial);
    paint(&mut screen.koema_comp, &mut app, GAME);
    screen.frame();
    screen.koema_comp.roundtrip(&mut app.client);
    let candidate = last_told(&told);
    assert_eq!(
        candidate[0],
        (SCANOUT, 1),
        "the scanout tranche is first, with the one format in common"
    );
    assert!(candidate.len() > 1, "the formats of the renderer follow it");
    let sent = told.lock().unwrap().1.len();

    // the same candidate again: nothing is sent
    screen.frame();
    screen.koema_comp.roundtrip(&mut app.client);
    assert_eq!(
        told.lock().unwrap().1.len(),
        sent,
        "nothing new while it stays the candidate"
    );

    // out of tela cheia: the default, in the first frame after
    app.toplevel.unset_fullscreen();
    screen.koema_comp.sync(&mut [&mut app]);
    screen.koema_comp.redraw_at_configured_size(&mut app);
    screen.frame();
    screen.koema_comp.roundtrip(&mut app.client);
    assert_eq!(last_told(&told), default);
}

#[test]
fn an_app_that_asks_while_it_is_the_candidate_is_told_the_scanout_tranche_at_once() {
    let mut screen = Screen::new();
    offer_dmabuf(&mut screen);
    let mut app = game(&mut screen.koema_comp);
    screen.frame();
    let (told, _feedback) = feedback_of(&mut screen, &mut app);
    assert_eq!(last_told(&told)[0], (SCANOUT, 1));
}

#[test]
fn without_the_switch_nobody_is_told_anything_about_the_monitor() {
    let mut screen = Screen::new();
    offer_dmabuf(&mut screen);
    screen.koema_comp.state.direct_scanout = false;
    let mut app = screen.koema_comp.open_app(400, 300);
    let (told, _feedback) = feedback_of(&mut screen, &mut app);
    let default = last_told(&told);
    app.toplevel.set_fullscreen(None);
    screen.koema_comp.sync(&mut [&mut app]);
    let serial = *app.client.events.xdg_configures.last().unwrap();
    app.xdg_surface.ack_configure(serial);
    paint(&mut screen.koema_comp, &mut app, GAME);
    screen.frame();
    screen.koema_comp.roundtrip(&mut app.client);
    assert_eq!(told.lock().unwrap().1.len(), 1, "one feedback, the first");
    assert_eq!(last_told(&told), default);
    // and one asked for now is the default too
    let (again, _other) = feedback_of(&mut screen, &mut app);
    assert_eq!(last_told(&again), default);
}
