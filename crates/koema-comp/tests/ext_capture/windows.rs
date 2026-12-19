//! The screen-sharing portal's list of windows (`ext_foreign_toplevel_list_v1`) and its window
//! source (`ext_foreign_toplevel_image_capture_source_manager_v1`): offered only to the client
//! Koema Comp marked as the portal, and the list is the windows the user has, less the chooser.

use std::sync::{Arc, Mutex};

use super::*;
use wayland_client::{Proxy, event_created_child};
use wayland_protocols::ext::{
    foreign_toplevel_list::v1::client::{
        ext_foreign_toplevel_handle_v1::{self, ExtForeignToplevelHandleV1},
        ext_foreign_toplevel_list_v1::{self, ExtForeignToplevelListV1},
    },
    image_capture_source::v1::client::ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1,
};


/// One window of the list, as the events told it.
#[derive(Default, Debug)]
struct Listed {
    identifier: String,
    title: String,
    app_id: String,
    dones: usize,
    closed: bool,
    /// The object, to make a source of it.
    proxy: Option<ExtForeignToplevelHandleV1>,
}

type Handle = Arc<Mutex<Listed>>;
type List = Arc<Mutex<Vec<Handle>>>;

impl Dispatch<ExtForeignToplevelListV1, List> for Events {
    fn event(
        _: &mut Self,
        _: &ExtForeignToplevelListV1,
        event: ext_foreign_toplevel_list_v1::Event,
        list: &List,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } = event {
            let handle = toplevel.data::<Handle>().unwrap().clone();
            handle.lock().unwrap().proxy = Some(toplevel);
            list.lock().unwrap().push(handle);
        }
    }

    event_created_child!(Events, ExtForeignToplevelListV1, [
        ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, Handle::default()),
    ]);
}

impl Dispatch<ExtForeignToplevelHandleV1, Handle> for Events {
    fn event(
        _: &mut Self,
        _: &ExtForeignToplevelHandleV1,
        event: ext_foreign_toplevel_handle_v1::Event,
        told: &Handle,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use ext_foreign_toplevel_handle_v1::Event;
        let mut told = told.lock().unwrap();
        match event {
            Event::Identifier { identifier } => told.identifier = identifier,
            Event::Title { title } => told.title = title,
            Event::AppId { app_id } => told.app_id = app_id,
            Event::Done => told.dones += 1,
            Event::Closed => told.closed = true,
            _ => {}
        }
    }
}

delegate_noop!(Events: ExtForeignToplevelImageCaptureSourceManagerV1);

/// A portal that bound the list.
fn listening(koema_comp: &mut Headless) -> (TestClient, List, ExtForeignToplevelListV1) {
    let mut c = portal(koema_comp);
    let list = List::default();
    let object: ExtForeignToplevelListV1 = c.bind_with(1, list.clone());
    koema_comp.roundtrip(&mut c);
    (c, list, object)
}

/// The open windows of `list` as (title, app id).
fn open(list: &List) -> Vec<(String, String)> {
    let list = list.lock().unwrap();
    list.iter()
        .map(|handle| handle.lock().unwrap())
        .filter(|handle| !handle.closed)
        .map(|handle| (handle.title.clone(), handle.app_id.clone()))
        .collect()
}

const GLOBALS: [&str; 2] = [
    "ext_foreign_toplevel_list_v1",
    "ext_foreign_toplevel_image_capture_source_manager_v1",
];

#[test]
fn only_the_client_marked_for_it_sees_the_list_and_the_window_source() {
    let mut koema_comp = Headless::new();
    let normal = koema_comp.connect();
    let shell = koema_comp.connect_shell();
    let painel = koema_comp.connect_with(ClientState {
        may_inhibit_shortcuts: true,
        ..ClientState::default()
    });
    let locker = koema_comp.connect_with(ClientState {
        is_locker: true,
        ..ClientState::default()
    });
    for c in [&normal, &shell, &painel, &locker] {
        assert!(GLOBALS.iter().all(|name| !c.global_names().contains(name)));
    }
    let marked = portal(&mut koema_comp);
    assert!(GLOBALS.iter().all(|name| marked.global_names().contains(name)));
}

#[test]
fn the_list_has_the_windows_with_title_and_app_id_and_follows_them() {
    let mut koema_comp = Headless::new();
    let mut before = koema_comp.open_app_with(300, 200, |_, t| {
        t.set_title("Editor".into());
        t.set_app_id("editor".into());
    });
    let (mut c, list, _object) = listening(&mut koema_comp);
    // the window open before the list was bound is told at the bind
    assert_eq!(open(&list), [("Editor".into(), "editor".into())]);
    let identifier = list.lock().unwrap()[0].lock().unwrap().identifier.clone();
    assert!(!identifier.is_empty() && identifier.is_ascii() && identifier.len() <= 32);

    let mut after = koema_comp.open_app_with(300, 200, |_, t| t.set_title("Notas".into()));
    koema_comp.roundtrip(&mut c);
    assert_eq!(
        open(&list),
        [("Editor".into(), "editor".into()), ("Notas".into(), String::new())]
    );

    // a new title is told, with `done`
    let dones = list.lock().unwrap()[1].lock().unwrap().dones;
    after.toplevel.set_title("Notas de hoje".into());
    koema_comp.roundtrip(&mut after.client);
    koema_comp.roundtrip(&mut c);
    assert_eq!(open(&list)[1].0, "Notas de hoje");
    assert_eq!(list.lock().unwrap()[1].lock().unwrap().dones, dones + 1);
    // the identifier stays
    assert_eq!(list.lock().unwrap()[0].lock().unwrap().identifier, identifier);

    // a closed window is told closed
    before.toplevel.destroy();
    before.xdg_surface.destroy();
    before.surface.destroy();
    koema_comp.roundtrip(&mut before.client);
    koema_comp.roundtrip(&mut c);
    assert_eq!(open(&list), [("Notas de hoje".into(), String::new())]);
    assert!(list.lock().unwrap()[0].lock().unwrap().closed);
}

#[test]
fn a_minimised_window_is_listed() {
    let mut koema_comp = Headless::new();
    let app = koema_comp.open_app_with(300, 200, |_, t| t.set_title("Guardada".into()));
    let (mut c, list, _object) = listening(&mut koema_comp);
    let window = koema_comp.window(&app);
    koema_comp.state.minimize_window(&window);
    koema_comp.roundtrip(&mut c);
    assert_eq!(open(&list), [("Guardada".into(), String::new())]);
}

#[test]
fn the_bars_and_panels_are_no_windows_and_are_not_listed() {
    let mut koema_comp = Headless::new();
    let (mut c, list, _object) = listening(&mut koema_comp);
    let mut shell = koema_comp.connect_shell();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let mut painel = koema_comp.connect_with(ClientState {
        may_inhibit_shortcuts: true,
        ..ClientState::default()
    });
    let _panel = open_panel(
        &mut koema_comp,
        &mut painel,
        wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::Layer::Overlay,
        wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::KeyboardInteractivity::None,
    );
    koema_comp.roundtrip(&mut c);
    assert_eq!(open(&list), []);
    // a window of the same clients is a window
    let _app = koema_comp.open_app_with(300, 200, |_, t| t.set_title("Uma".into()));
    koema_comp.roundtrip(&mut c);
    assert_eq!(open(&list), [("Uma".into(), String::new())]);
}

#[test]
fn the_chooser_window_is_never_listed_and_a_program_posing_as_it_is() {
    let mut koema_comp = Headless::new();
    let (mut c, list, _object) = listening(&mut koema_comp);
    let painel = koema_comp.connect_with(ClientState {
        may_inhibit_shortcuts: true,
        ..ClientState::default()
    });
    let chooser = koema_comp.open_app_on(painel, 300, 200, |_, _, t| {
        t.set_title("Compartilhar a tela".into());
        t.set_app_id("org.koema.EscolherTela".into());
    });
    // another program of the Painel (its settings window) is an application like any
    let painel = koema_comp.connect_with(ClientState {
        may_inhibit_shortcuts: true,
        ..ClientState::default()
    });
    let _settings = koema_comp.open_app_on(painel, 300, 200, |_, _, t| {
        t.set_title("Configurações".into());
        t.set_app_id("org.koema.PainelDeConfiguracoes".into());
    });
    let impostor = koema_comp.open_app_with(300, 200, |_, t| {
        t.set_title("Impostor".into());
        t.set_app_id("org.koema.EscolherTela".into());
    });
    koema_comp.roundtrip(&mut c);
    let titles: Vec<String> = open(&list).into_iter().map(|(title, _)| title).collect();
    assert_eq!(titles, ["Configurações", "Impostor"]);
    drop((chooser, impostor));
}

// ---- the capture of one window

const GREEN: [u8; 4] = [0, 200, 0, 255];

/// A 400x300 window with a Moldura painted `colour` ([B, G, R, A]), titled `title`, at (x, y).
fn painted(koema_comp: &mut Headless, title: &str, colour: [u8; 4], (x, y): (i32, i32)) -> App {
    let mut app = koema_comp.open_decorated_app(400, 300, None);

    app.toplevel.set_title(title.into());
    koema_comp.roundtrip(&mut app.client);
    koema_comp.place(&app, x, y);
    let buffer = app
        .client
        .painted_buffer(&app.shm, 400, 300, Some(move |_, _| colour));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, 400, 300);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    app
}

/// Paints `app` again with `colour`, as an app does when it changes.
fn repaint(koema_comp: &mut Headless, app: &mut App, colour: [u8; 4], size: (i32, i32)) {
    let buffer = app
        .client
        .painted_buffer(&app.shm, size.0, size.1, Some(move |_, _| colour));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, size.0, size.1);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
}

/// A session on the window titled `title`.
fn share(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    list: &List,
    title: &str,
) -> (Session, ExtImageCopyCaptureSessionV1) {
    share_with(koema_comp, c, list, title, Options::empty())
}

/// A session on the window titled `title`, with `options`.
fn share_with(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    list: &List,
    title: &str,
    options: Options,
) -> (Session, ExtImageCopyCaptureSessionV1) {
    let handle = list
        .lock()
        .unwrap()
        .iter()
        .find_map(|h| {
            let h = h.lock().unwrap();
            (h.title == title && !h.closed).then(|| h.proxy.clone())
        })
        .flatten()
        .unwrap_or_else(|| panic!("no window {title}"));
    let sources: ExtForeignToplevelImageCaptureSourceManagerV1 = c.bind(1);
    let manager: ExtImageCopyCaptureManagerV1 = c.bind(1);
    let source = sources.create_source(&handle, &c.qh, ());
    let told = Session::default();
    let session = manager.create_session(&source, options, &c.qh, told.clone());
    koema_comp.roundtrip(c);
    (told, session)
}

/// What the window must look like in a frame, of `width` x `height`, in the memory of `fd`: the
/// whole of its content `colour` ((r, g, b)), and the title bar something else.
fn only_the_window(fd: &OwnedFd, width: i32, height: i32, bar: i32, colour: (u8, u8, u8)) {
    for y in (bar + 12)..(height - 12) {
        for x in 12..(width - 12) {
            assert_eq!(copied(fd, width, x, y), colour, "at ({x}, {y})");
        }
    }
    assert_ne!(copied(fd, width, width / 2, 4), colour, "the Moldura is on top");
}

const ORANGE_RGB: (u8, u8, u8) = (255, 128, 0);

/// A window shared, a frame asked for and taken: its size and the memory it was written to.
fn one_frame(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    session: &(Session, ExtImageCopyCaptureSessionV1),
) -> ((u32, u32), OwnedFd, Frame) {
    let size = *session.0.lock().unwrap().sizes.last().unwrap();
    let (fd, buffer) = buffer_for(c, size.0, size.1);
    let (told, frame) = ask(koema_comp, c, &session.1, &buffer, (size.0 as i32, size.1 as i32));
    draw(koema_comp);
    koema_comp.roundtrip(c);
    // the next one may be asked
    frame.destroy();
    koema_comp.roundtrip(c);
    (size, fd, told)
}

#[test]
fn the_window_chosen_is_all_the_program_gets_covered_or_partly_off_the_monitor_with_its_moldura_and_no_shadow() {
    let mut koema_comp = Headless::new();
    let orange = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let window = koema_comp.window(&orange);
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Laranja");
    let frame = window.geometry().size;
    let bar = window.title_bar_height();
    assert_eq!(*session.0.lock().unwrap().sizes.last().unwrap(), (frame.w as u32, frame.h as u32));

    // another window in front of it, over the whole of it and more
    let _green = painted(&mut koema_comp, "Verde", GREEN, (60, 60));
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
    // the size is the window's, Moldura included and no shadow around it
    assert_eq!(size, (frame.w as u32, frame.h as u32));
    only_the_window(&fd, size.0 as i32, size.1 as i32, bar, ORANGE_RGB);
    assert_eq!(told.lock().unwrap().transform, Some(0));

    // most of it off the monitor: the picture is the same whole
    let mut orange = orange;
    koema_comp.place(&orange, W as i32 - 60, 500);
    repaint(&mut koema_comp, &mut orange, [0, 128, 255, 255], (400, 300));
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
    assert_eq!(size, (frame.w as u32, frame.h as u32));
    only_the_window(&fd, size.0 as i32, size.1 as i32, bar, ORANGE_RGB);
}

#[test]
fn at_a_fractional_scale_the_picture_is_the_window_in_pixels_of_its_monitor() {
    let mut koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    koema_comp.state.set_output_scale(&output, 1.5);
    let mut orange = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let window = koema_comp.window(&orange);
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Laranja");
    let frame = window.geometry().size;
    let wanted = (
        (f64::from(frame.w) * 1.5).round() as u32,
        (f64::from(frame.h) * 1.5).round() as u32,
    );
    assert_eq!(*session.0.lock().unwrap().sizes.last().unwrap(), wanted);
    repaint(&mut koema_comp, &mut orange, [0, 128, 255, 255], (400, 300));
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
    assert_eq!(size, wanted);
    let bar = (f64::from(window.title_bar_height()) * 1.5).ceil() as i32;
    only_the_window(&fd, size.0 as i32, size.1 as i32, bar + 2, ORANGE_RGB);
}

#[test]
fn the_window_is_given_when_minimised_on_a_hidden_workspace_and_at_a_fractional_scale() {
    let mut koema_comp = Headless::new();
    let mut orange = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let window = koema_comp.window(&orange);
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Laranja");
    let bar = window.title_bar_height();

    // minimised: the last picture is what the program gets
    koema_comp.state.minimize_window(&window);
    koema_comp.sync(&mut [&mut orange]);
    koema_comp.roundtrip(&mut c);
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "minimised: {:?}", told.lock().unwrap());
    only_the_window(&fd, size.0 as i32, size.1 as i32, bar, ORANGE_RGB);

    // on a workspace not shown, and the window changing colour while it is
    let reply = koema_comp::query::answer(&mut koema_comp.state, br#"{"command":"new-workspace"}"#);
    assert!(String::from_utf8(reply).unwrap().contains("ok"));
    koema_comp.sync(&mut [&mut orange]);
    repaint(&mut koema_comp, &mut orange, GREEN, (400, 300));
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "hidden: {:?}", told.lock().unwrap());
    only_the_window(&fd, size.0 as i32, size.1 as i32, bar, (0, 200, 0));
}

#[test]
fn a_full_screen_window_is_given_without_a_moldura() {
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_decorated_app(400, 300, None);
    app.toplevel.set_title("Jogo".into());
    app.toplevel.set_fullscreen(None);
    koema_comp.sync(&mut [&mut app]);
    let (width, height) = *app.client.events.toplevel_sizes.last().expect("a configure");
    let serial = *app.client.events.xdg_configures.last().expect("a configure");
    app.xdg_surface.ack_configure(serial);
    repaint(&mut koema_comp, &mut app, [0, 128, 255, 255], (width, height));
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Jogo");
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
    assert_eq!((size.0 as i32, size.1 as i32), (width, height));
    assert_eq!(copied(&fd, width, width / 2, 3), ORANGE_RGB, "no title bar");
    assert_eq!(copied(&fd, width, 3, height - 3), ORANGE_RGB);
}

#[test]
fn a_change_of_size_is_told_again_and_the_closing_of_the_window_ends_the_session() {
    let mut koema_comp = Headless::new();
    let mut app = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Laranja");
    let (size, _fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready);
    assert_eq!(session.0.lock().unwrap().sizes, [size]);

    // the window grows: the frame asked fails, the portal is told the new size, and a frame of it
    // is given
    let (fd, buffer) = buffer_for(&c, size.0, size.1);
    let (failed, frame) = ask(&mut koema_comp, &mut c, &session.1, &buffer, (size.0 as i32, size.1 as i32));
    app.toplevel.set_min_size(0, 0);
    repaint(&mut koema_comp, &mut app, [0, 128, 255, 255], (500, 350));
    draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    assert_eq!(failed.lock().unwrap().failed, Some(FailureReason::BufferConstraints));
    let sizes = session.0.lock().unwrap().sizes.clone();
    assert_eq!(sizes.len(), 2, "{sizes:?}");
    assert_eq!(sizes[1].0, 500, "the new width");
    frame.destroy();
    koema_comp.roundtrip(&mut c);
    drop(fd);
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
    assert_eq!(size, sizes[1]);
    assert_eq!(copied(&fd, size.0 as i32, 250, 200), ORANGE_RGB);

    // closed: the session is over
    app.decoration.as_ref().unwrap().destroy();
    app.toplevel.destroy();
    app.xdg_surface.destroy();
    app.surface.destroy();
    koema_comp.roundtrip(&mut app.client);
    koema_comp.roundtrip(&mut c);
    assert!(session.0.lock().unwrap().stopped);
}

#[test]
fn locked_nothing_of_the_window_is_given_and_the_frame_waits_for_the_unlock() {
    let mut koema_comp = Headless::new();
    let _app = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Laranja");
    let size = *session.0.lock().unwrap().sizes.last().unwrap();
    let (fd, buffer) = buffer_for(&c, size.0, size.1);
    let (waiting, _frame) = ask(&mut koema_comp, &mut c, &session.1, &buffer, (size.0 as i32, size.1 as i32));
    let mut screen = koema_comp.lock_session();
    koema_comp.roundtrip(&mut c);
    draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    {
        let told = waiting.lock().unwrap();
        assert!(!told.ready && told.failed.is_none(), "it waits: {told:?}");
    }
    assert_eq!(copied(&fd, size.0 as i32, 200, 200), (0, 0, 0), "nothing was written");
    screen.lock.unlock_and_destroy();
    koema_comp.roundtrip(&mut screen.client);
    draw(&mut koema_comp);
    koema_comp.roundtrip(&mut c);
    assert!(waiting.lock().unwrap().ready);
    assert_eq!(copied(&fd, size.0 as i32, 200, 200), ORANGE_RGB);
}

/// The times the frames of a session were given while an app kept painting, for `millis`.
fn given_while_painting(
    koema_comp: &mut Headless,
    c: &mut TestClient,
    session: &(Session, ExtImageCopyCaptureSessionV1),
    app: &mut App,
    millis: u64,
) -> Vec<std::time::Instant> {
    let size = *session.0.lock().unwrap().sizes.last().unwrap();
    let (_fd, buffer) = buffer_for(c, size.0, size.1);
    let started = std::time::Instant::now();
    let mut given = Vec::new();
    let mut flip = false;
    while started.elapsed().as_millis() < u128::from(millis) {
        flip = !flip;
        let colour = if flip { [0, 128, 255, 255] } else { GREEN };
        repaint(koema_comp, app, colour, (400, 300));
        let (told, frame) = ask(koema_comp, c, &session.1, &buffer, (size.0 as i32, size.1 as i32));
        render(koema_comp, &mut BackgroundEffects::default(), &mut software_renderer());
        koema_comp.roundtrip(c);
        if told.lock().unwrap().ready {
            given.push(std::time::Instant::now());
        }
        frame.destroy();
        koema_comp.roundtrip(c);
    }
    given
}

fn gaps(given: &[std::time::Instant]) -> Vec<std::time::Duration> {
    given.windows(2).map(|pair| pair[1] - pair[0]).collect()
}

#[test]
fn a_session_is_given_at_most_thirty_frames_a_second_or_sixty_if_the_chooser_said_so() {
    let mut koema_comp = Headless::new();
    let mut app = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let (mut c, list, _object) = listening(&mut koema_comp);
    // nobody said: 30, and each one a thirtieth of a second after the one before
    let slow = share(&mut koema_comp, &mut c, &list, "Laranja");
    let given = given_while_painting(&mut koema_comp, &mut c, &slow, &mut app, 600);
    assert!(given.len() >= 3, "{} frames", given.len());
    assert!(gaps(&given).iter().all(|gap| gap.as_millis() >= 28), "{:?}", gaps(&given));

    // the Painel's chooser says 60: the next session has it, and only that one
    let reply = koema_comp::query::answer_from(
        &mut koema_comp.state,
        br#"{"command":"screen-share-rate","fps":60}"#,
        true,
    );
    assert!(String::from_utf8(reply).unwrap().contains("ok"));
    let fast = share(&mut koema_comp, &mut c, &list, "Laranja");
    let later = share(&mut koema_comp, &mut c, &list, "Laranja");
    let given = given_while_painting(&mut koema_comp, &mut c, &fast, &mut app, 600);
    let gaps_fast = gaps(&given);
    assert!(gaps_fast.iter().all(|gap| gap.as_millis() >= 14), "{gaps_fast:?}");
    // sooner than a thirtieth of a second, when this computer draws that fast
    assert!(
        gaps_fast.iter().any(|gap| gap.as_millis() < 28) || gaps_fast.iter().all(|gap| gap.as_millis() > 25),
        "{gaps_fast:?}"
    );
    let given = given_while_painting(&mut koema_comp, &mut c, &later, &mut app, 400);
    assert!(gaps(&given).iter().all(|gap| gap.as_millis() >= 28), "back to 30");
}

#[test]
fn only_the_painel_may_say_the_pace_and_only_thirty_or_sixty() {
    let mut koema_comp = Headless::new();
    let mut app = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let (mut c, list, _object) = listening(&mut koema_comp);
    let refused = koema_comp::query::answer_from(
        &mut koema_comp.state,
        br#"{"command":"screen-share-rate","fps":60}"#,
        false,
    );
    assert!(String::from_utf8(refused).unwrap().contains("error"));
    let odd = koema_comp::query::answer_from(
        &mut koema_comp.state,
        br#"{"command":"screen-share-rate","fps":144}"#,
        true,
    );
    assert!(String::from_utf8(odd).unwrap().contains("error"));
    let session = share(&mut koema_comp, &mut c, &list, "Laranja");
    let given = given_while_painting(&mut koema_comp, &mut c, &session, &mut app, 500);
    assert!(gaps(&given).iter().all(|gap| gap.as_millis() >= 28), "still 30");
}

/// An X11 window, through XWayland.
#[test]
fn an_x11_window_is_given_like_any_other() {
    let mut koema_comp = crate::common::x11::XHeadless::new();
    let app = koema_comp.open_x11_app("X11", true);
    let _window = koema_comp.x11_window(&app).expect("the X11 window");
    let (mut c, list, _object) = listening(&mut koema_comp);
    for _ in 0..20 {
        koema_comp.pump();
    }
    koema_comp.roundtrip(&mut c);
    assert_eq!(open(&list).iter().filter(|(title, _)| title == "X11").count(), 1);
    let session = share(&mut koema_comp, &mut c, &list, "X11");
    let (size, fd, told) = one_frame(&mut koema_comp, &mut c, &session);
    assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
    // the harness paints its background red
    assert_eq!(copied(&fd, size.0 as i32, size.0 as i32 / 2, size.1 as i32 * 2 / 3), (255, 0, 0));
}

/// What a frame of a window costs on the software renderer, over what a redraw check does anyway:
/// printed, to be read with `--nocapture`; only a loose limit is asserted.
#[test]
fn a_frame_of_a_window_is_quick_to_take() {
    let mut koema_comp = Headless::new();
    let mut app = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    let (mut c, list, _object) = listening(&mut koema_comp);
    let session = share(&mut koema_comp, &mut c, &list, "Laranja");
    let size = *session.0.lock().unwrap().sizes.last().unwrap();
    let (_fd, buffer) = buffer_for(&c, size.0, size.1);
    let (mut with, mut without) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    let rounds = 30;
    for round in 0..rounds {
        let colour = if round % 2 == 0 { GREEN } else { [0, 128, 255, 255] };
        repaint(&mut koema_comp, &mut app, colour, (400, 300));
        std::thread::sleep(std::time::Duration::from_millis(40));
        let started = std::time::Instant::now();
        render(&mut koema_comp, &mut BackgroundEffects::default(), &mut software_renderer());
        without += started.elapsed();
        let (told, frame) = ask(&mut koema_comp, &mut c, &session.1, &buffer, (size.0 as i32, size.1 as i32));
        let started = std::time::Instant::now();
        render(&mut koema_comp, &mut BackgroundEffects::default(), &mut software_renderer());
        with += started.elapsed();
        koema_comp.roundtrip(&mut c);
        assert!(told.lock().unwrap().ready);
        frame.destroy();
        koema_comp.roundtrip(&mut c);
    }
    let extra = (with.saturating_sub(without)) / rounds;
    eprintln!(
        "a frame of a 400x300 window on the software renderer: a redraw check takes {:?} without it and {:?} with it ({extra:?} over)",
        without / rounds,
        with / rounds
    );
    assert!(extra.as_millis() < 100, "{extra:?}");
}

// ---- the pointer and the corners of a shared window

/// The whole of a frame of `size` in the memory of `fd`, four bytes a pixel.
fn bytes(fd: &OwnedFd, size: (u32, u32)) -> Vec<u8> {
    let mut file = std::fs::File::from(fd.try_clone().unwrap());
    let mut all = vec![0; (size.0 * size.1 * 4) as usize];
    file.seek(std::io::SeekFrom::Start(0)).unwrap();
    file.read_exact(&mut all).unwrap();
    all
}

/// Where a window's frame has something other than `ORANGE_RGB` in the box of `radius` pixels
/// around (x, y): the smallest rectangle (left, top, right, bottom), if any.
fn not_orange(fd: &OwnedFd, size: (u32, u32), (x, y): (i32, i32), radius: i32) -> Option<(i32, i32, i32, i32)> {
    let mut found: Option<(i32, i32, i32, i32)> = None;
    for py in (y - radius).max(0)..(y + radius).min(size.1 as i32) {
        for px in (x - radius).max(0)..(x + radius).min(size.0 as i32) {
            if copied(fd, size.0 as i32, px, py) != ORANGE_RGB {
                let (l, t, r, b) = found.unwrap_or((px, py, px, py));
                found = Some((l.min(px), t.min(py), r.max(px), b.max(py)));
            }
        }
    }
    found
}

/// A window shared by two sessions, one painting the pointer and one not, and the monitor too:
/// what each gave of the same moment.
struct Pair {
    koema_comp: Headless,
    c: TestClient,
    with: (Session, ExtImageCopyCaptureSessionV1),
    without: (Session, ExtImageCopyCaptureSessionV1),
    window: koema_comp::window::WindowElement,
    app: App,
    list: List,
    _object: ExtForeignToplevelListV1,
}

/// The orange window at (100, 100) of a monitor at `scale`, the pointer drawn by Koema Comp itself.
fn pair(scale: f64) -> Pair {
    let mut koema_comp = Headless::new();
    if scale != 1.0 {
        let output = koema_comp.output.clone();
        koema_comp.state.set_output_scale(&output, scale);
    }
    koema_comp.state.cursor.draw(Some("koema-no-such-theme"), 24);
    let mut app = painted(&mut koema_comp, "Laranja", [0, 128, 255, 255], (100, 100));
    repaint(&mut koema_comp, &mut app, [0, 128, 255, 255], (400, 300));
    let window = koema_comp.window(&app);
    let (mut c, list, object) = listening(&mut koema_comp);
    let with = share_with(&mut koema_comp, &mut c, &list, "Laranja", Options::PaintCursors);
    let without = share(&mut koema_comp, &mut c, &list, "Laranja");
    Pair { koema_comp, c, with, without, window, app, list, _object: object }
}

impl Pair {
    /// The window's top left corner on the monitor.
    fn corner(&self) -> (i32, i32) {
        let at = self.koema_comp.state.space.element_geometry(&self.window).unwrap().loc;
        (at.x, at.y)
    }

    /// The pointer at `(x, y)` from the window's top left corner.
    fn point(&mut self, (x, y): (f64, f64)) {
        let (cx, cy) = self.corner();
        self.koema_comp.motion(f64::from(cx) + x, f64::from(cy) + y);
    }

    /// A frame of a new session of each kind (a session is given a frame only when something
    /// changed since its last), and the size.
    fn frames(&mut self) -> ((u32, u32), OwnedFd, OwnedFd) {
        let with = share_with(&mut self.koema_comp, &mut self.c, &self.list, "Laranja", Options::PaintCursors);
        let without = share(&mut self.koema_comp, &mut self.c, &self.list, "Laranja");
        let (size, with, told) = one_frame(&mut self.koema_comp, &mut self.c, &with);
        assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
        let (_, without, told) = one_frame(&mut self.koema_comp, &mut self.c, &without);
        assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
        (size, with, without)
    }

    /// The first frame of the sessions the pair was made with.
    fn first_frames(&mut self) -> ((u32, u32), OwnedFd) {
        let (size, with, told) = one_frame(&mut self.koema_comp, &mut self.c, &self.with);
        assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
        let (_, _, told) = one_frame(&mut self.koema_comp, &mut self.c, &self.without);
        assert!(told.lock().unwrap().ready, "{:?}", told.lock().unwrap());
        (size, with)
    }
}

/// Whether the two frames are the same pixel for pixel.
fn same(size: (u32, u32), a: &OwnedFd, b: &OwnedFd) -> bool {
    bytes(a, size) == bytes(b, size)
}

fn the_pointer_over_the_window_is_in_its_frame_in_the_right_place_and_size(scale: f64) {
    let mut p = pair(scale);
    // over the content, 200 x 150 from the window's corner; the monitor is asked in the same draw
    let monitor = session(&mut p.koema_comp, &mut p.c, Options::PaintCursors);
    p.point((200.0, 150.0));
    let (mfd, mbuffer) = buffer_for(&p.c, W, H);
    let (mtold, _mframe) = ask(&mut p.koema_comp, &mut p.c, &monitor.1, &mbuffer, (W as i32, H as i32));
    let (size, with, without) = p.frames();
    assert!(mtold.lock().unwrap().ready);
    let (cx, cy) = p.corner();
    let (ox, oy) = ((f64::from(cx) * scale).round() as i32, (f64::from(cy) * scale).round() as i32);
    let hot = ((200.0 * scale).round() as i32, (150.0 * scale).round() as i32);

    assert_eq!(not_orange(&without, size, hot, 60), None, "the session that did not ask has none");
    let (l, t, r, b) = not_orange(&with, size, hot, 60).expect("the pointer is in the frame");
    // the pointer's picture is a few dozen logical pixels and its hotspot is inside it
    let reach = (40.0 * scale).ceil() as i32;
    assert!(l >= hot.0 - reach && t >= hot.1 - reach, "starts at ({l}, {t}) for {hot:?}");
    assert!(r <= hot.0 + reach && b <= hot.1 + reach, "ends at ({r}, {b}) for {hot:?}");
    assert!(l <= hot.0 && t <= hot.1 && r >= hot.0 && b >= hot.1, "the hotspot is in it: ({l}, {t}, {r}, {b})");
    // exactly the pointer the monitor shows, at the same pixels
    for y in (hot.1 - 40)..(hot.1 + 40) {
        for x in (hot.0 - 40)..(hot.0 + 40) {
            assert_eq!(
                copied(&with, size.0 as i32, x, y),
                copied(&mfd, W as i32, x + ox, y + oy),
                "at ({x}, {y})"
            );
        }
    }
}

#[test]
fn the_pointer_over_the_window_is_in_its_frame_at_scale_one() {
    the_pointer_over_the_window_is_in_its_frame_in_the_right_place_and_size(1.0);
}

#[test]
fn the_pointer_over_the_window_is_in_its_frame_at_a_fractional_scale() {
    the_pointer_over_the_window_is_in_its_frame_in_the_right_place_and_size(1.5);
}

#[test]
fn the_pointer_outside_the_window_tells_nothing_not_even_by_its_picture_reaching_in() {
    let mut p = pair(1.0);
    let reference = {
        p.point((200.0, 150.0));
        let (_, _, without) = p.frames();
        without
    };
    // far from it, just off each edge (its picture would reach in from the left and the top), and
    // on the monitor's far corner
    for (x, y) in [(-3.0, 100.0), (100.0, -3.0), (-1.0, -1.0), (-300.0, 400.0), (900.0, 500.0)] {
        p.point((x, y));
        let (size, with, without) = p.frames();
        assert!(same(size, &with, &without), "the pointer at ({x}, {y}) is in the frame");
        assert!(same(size, &without, &reference));
    }
    // right of and below it, past the edge
    let (w, h) = (p.window.geometry().size.w, p.window.geometry().size.h);
    for (x, y) in [(f64::from(w) + 1.0, 100.0), (100.0, f64::from(h) + 1.0)] {
        p.point((x, y));
        let (size, with, without) = p.frames();
        assert!(same(size, &with, &without), "the pointer at ({x}, {y}) is in the frame");
    }
    // and the control: inside it, it is
    p.point((200.0, 150.0));
    let (size, with, without) = p.frames();
    assert!(!same(size, &with, &without));
}

#[test]
fn the_pointer_over_a_window_that_covers_the_shared_one_is_not_in_its_frame() {
    let mut p = pair(1.0);
    // a green window in front, over a part of the orange one and beyond
    let _green = painted(&mut p.koema_comp, "Verde", GREEN, (150, 150));
    p.koema_comp.roundtrip(&mut p.c);
    // the pointer over the green one, where the orange one is under it too
    p.point((200.0, 150.0));
    let (size, with, without) = p.frames();
    assert!(same(size, &with, &without), "the pointer is over the green window");
    // over the part of the orange one that nothing covers
    p.point((20.0, 150.0));
    let (size, with, without) = p.frames();
    assert!(!same(size, &with, &without), "nothing covers it there: the pointer is shown");
}

#[test]
fn the_pointer_over_the_moldura_is_in_the_frame_and_a_bar_in_front_covers_it() {
    let mut p = pair(1.0);
    p.point((100.0, 4.0));
    let (size, with, without) = p.frames();
    assert!(!same(size, &with, &without), "over the title bar");
    // a panel of the shell in front of the window, over it
    let mut shell = p.koema_comp.connect_shell();
    let _bar = open_bar(&mut p.koema_comp, &mut shell);
    let (bar_x, bar_y) = (f64::from(p.corner().0) + 100.0, 700.0);
    p.koema_comp.motion(bar_x, bar_y);
    let (size, with, without) = p.frames();
    assert!(same(size, &with, &without), "nothing is shown for a pointer off the window");
}

#[test]
fn the_pointer_moving_over_the_window_brings_a_frame_at_the_pace_and_leaving_it_brings_the_last() {
    let mut p = pair(1.0);
    p.point((100.0, 100.0));
    let (size, first) = p.first_frames();
    let shape = (size.0 as i32, size.1 as i32);
    let (fd, buffer) = buffer_for(&p.c, size.0, size.1);
    let (_other, buffer_other) = buffer_for(&p.c, size.0, size.1);
    let (still, f_with) = ask(&mut p.koema_comp, &mut p.c, &p.with.1, &buffer, shape);
    let (still_without, f_without) = ask(&mut p.koema_comp, &mut p.c, &p.without.1, &buffer_other, shape);
    draw(&mut p.koema_comp);
    p.koema_comp.roundtrip(&mut p.c);
    assert!(!still.lock().unwrap().ready, "the pointer did not move: nothing to give");
    // it moves over the window
    p.point((220.0, 160.0));
    draw(&mut p.koema_comp);
    p.koema_comp.roundtrip(&mut p.c);
    assert!(still.lock().unwrap().ready, "a new frame for the pointer moving");
    assert!(!still_without.lock().unwrap().ready, "and none for the session that does not paint it");
    assert!(!same(size, &fd, &first), "it is somewhere else");
    f_with.destroy();
    f_without.destroy();
    p.koema_comp.roundtrip(&mut p.c);
    // it leaves the window: the next frame has no pointer
    let (fd, buffer) = buffer_for(&p.c, size.0, size.1);
    let (gone, f_gone) = ask(&mut p.koema_comp, &mut p.c, &p.with.1, &buffer, shape);
    p.point((-200.0, 150.0));
    draw(&mut p.koema_comp);
    p.koema_comp.roundtrip(&mut p.c);
    assert!(gone.lock().unwrap().ready, "the pointer that left is gone from the next frame");
    assert_eq!(not_orange(&fd, size, (220, 160), 60), None, "no pointer in it");
    f_gone.destroy();
    p.koema_comp.roundtrip(&mut p.c);
    // and once gone, moving outside gives nothing more
    let (_, buffer) = buffer_for(&p.c, size.0, size.1);
    let (more, _f) = ask(&mut p.koema_comp, &mut p.c, &p.with.1, &buffer, shape);
    p.point((-250.0, 160.0));
    draw(&mut p.koema_comp);
    p.koema_comp.roundtrip(&mut p.c);
    assert!(!more.lock().unwrap().ready, "a pointer moving off the window is not told");
}

#[test]
fn locked_the_pointer_is_not_drawn_and_nothing_is_given_for_a_window() {
    let mut p = pair(1.0);
    p.point((200.0, 150.0));
    let size = *p.with.0.lock().unwrap().sizes.last().unwrap();
    let (fd, buffer) = buffer_for(&p.c, size.0, size.1);
    let (waiting, _frame) = ask(&mut p.koema_comp, &mut p.c, &p.with.1, &buffer, (size.0 as i32, size.1 as i32));
    let mut screen = p.koema_comp.lock_session();
    p.koema_comp.roundtrip(&mut p.c);
    draw(&mut p.koema_comp);
    p.koema_comp.roundtrip(&mut p.c);
    assert!(!waiting.lock().unwrap().ready);
    assert!(bytes(&fd, size).iter().all(|byte| *byte == 0), "nothing was written");
    screen.lock.unlock_and_destroy();
    p.koema_comp.roundtrip(&mut screen.client);
    draw(&mut p.koema_comp);
    p.koema_comp.roundtrip(&mut p.c);
    assert!(waiting.lock().unwrap().ready);
    let _ = (&p.list, &p.app);
}

fn corners_are_the_windows_own(scale: f64) {
    let mut p = pair(scale);
    p.point((-100.0, -100.0));
    let monitor = session(&mut p.koema_comp, &mut p.c, Options::empty());
    let (mfd, mbuffer) = buffer_for(&p.c, W, H);
    let (_mtold, _mframe) = ask(&mut p.koema_comp, &mut p.c, &monitor.1, &mbuffer, (W as i32, H as i32));
    let (size, _, frame) = p.frames();
    let (w, h) = (size.0 as i32, size.1 as i32);
    let at = |x, y| copied(&frame, w, x, y);
    let black = (0, 0, 0);
    // each tip is what the edge it ends is, and not black: the border (or the title bar) goes to it
    for (tip, along) in [
        ((0, 0), (20, 0)),
        ((w - 1, 0), (w - 21, 0)),
        ((0, h - 1), (0, h - 21)),
        ((w - 1, h - 1), (w - 1, h - 21)),
    ] {
        assert_ne!(at(tip.0, tip.1), black, "the tip {tip:?} is black");
        assert_eq!(at(tip.0, tip.1), at(along.0, along.1), "the tip {tip:?} is not what its edge is");
    }
    // on the screen the window keeps its rounded corners: the tip there is not the window's
    let (cx, cy) = p.corner();
    let (ox, oy) = ((f64::from(cx) * scale).round() as i32, (f64::from(cy) * scale).round() as i32);
    assert_ne!(copied(&mfd, W as i32, ox + w - 1, oy + h - 1), at(w - 1, h - 1), "the screen shows it rounded");
}

#[test]
fn the_corners_of_a_shared_window_are_square_and_not_black() {
    corners_are_the_windows_own(1.0);
}

#[test]
fn the_corners_of_a_shared_window_are_square_and_not_black_at_a_fractional_scale() {
    corners_are_the_windows_own(1.5);
}

#[test]
fn a_window_at_rest_is_given_a_frame_now_and_then_for_a_program_that_came_late() {
    let mut p = pair(1.0);
    let (size, _) = p.first_frames();
    let (_fd, buffer) = buffer_for(&p.c, size.0, size.1);
    let (told, _frame) = ask(&mut p.koema_comp, &mut p.c, &p.with.1, &buffer, (size.0 as i32, size.1 as i32));
    draw(&mut p.koema_comp);
    p.koema_comp.roundtrip(&mut p.c);
    assert!(!told.lock().unwrap().ready, "nothing changed and it is early");
    // a timer queues the check at which it is due, with nothing else happening
    std::thread::sleep(std::time::Duration::from_millis(1100));
    draw(&mut p.koema_comp);
    p.koema_comp.roundtrip(&mut p.c);
    assert!(told.lock().unwrap().ready, "a window at rest is still given a frame a second later");
}
