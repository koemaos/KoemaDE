//! Koema Comp's frame on common X11 windows, with test apps connected to the XWayland of a
//! headless Koema Comp.

mod common;

use common::{x11::*, *};
use koema_comp::{BTN_LEFT, frame::TITLE_BAR_HEIGHT};
use smithay::{
    utils::Rectangle,
    wayland::{
        compositor::{SurfaceAttributes, with_states},
        seat::WaylandFocus,
    },
};
use x11rb::{
    COPY_DEPTH_FROM_PARENT,
    connection::Connection,
    protocol::{
        Event,
        xproto::{
            AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt, CreateWindowAux, EventMask,
            PropMode, WindowClass,
        },
    },
    wrapper::ConnectionExt as _,
};

const BAR: i32 = TITLE_BAR_HEIGHT;

#[test]
fn an_x11_window_gets_the_frame_unless_it_asks_for_none() {
    let mut koema_comp = XHeadless::new();
    let mut app = koema_comp.open_x11_app("Com moldura", false);
    let window = koema_comp.x11_window(&app).unwrap();
    assert!(window.has_frame());
    // the content goes below the title bar, and the app is told so
    koema_comp.wait_for_event(&mut app, "the app to be told it is below the title bar", |e| {
        told(e, (0, BAR as i16, 300, 200))
    });
    assert_eq!(
        koema_comp.state.space.element_geometry(&window),
        Some(Rectangle::new((0, 0).into(), (300, 200 + BAR).into()))
    );

    let mut bare = koema_comp.open_x11_app_without_frame("Sem moldura");
    let window = koema_comp.x11_window(&bare).unwrap();
    assert!(!window.has_frame());
    koema_comp.wait_for_event(&mut bare, "the app to be told its place", |e| {
        told(e, (0, 0, 300, 200))
    });
    assert_eq!(
        koema_comp.state.space.element_geometry(&window),
        Some(Rectangle::new((0, 0).into(), (300, 200).into()))
    );
}

/// Opens an X11 app whose window has the `_NET_WM_WINDOW_TYPE_<kind>` type.
fn open_typed(koema_comp: &mut XHeadless, kind: &'static str) -> X11App {
    koema_comp.open_x11_app_with(kind, false, move |conn, window| {
        let property = intern(conn, "_NET_WM_WINDOW_TYPE");
        let kind = intern(conn, &format!("_NET_WM_WINDOW_TYPE_{kind}"));
        conn.change_property32(PropMode::REPLACE, window, property, AtomEnum::ATOM, &[kind])
            .unwrap();
    })
}

#[test]
fn x11_dialogs_get_the_frame_and_splash_screens_and_managed_menus_do_not() {
    let mut koema_comp = XHeadless::new();
    // kept open: a closed app's window id may go to the next app, and `x11_window` would
    // find the old window Koema Comp has not yet dropped
    let mut apps = Vec::new();
    for (kind, framed) in [
        ("DIALOG", true),
        ("UTILITY", true),
        ("SPLASH", false),
        ("POPUP_MENU", false),
    ] {
        let app = open_typed(&mut koema_comp, kind);
        let window = koema_comp.x11_window(&app).unwrap();
        assert_eq!(window.has_frame(), framed, "{kind}");
        apps.push(app);
    }
}

#[test]
fn an_x11_app_that_asks_for_no_frame_once_open_loses_it_and_is_told_its_new_place() {
    let mut koema_comp = XHeadless::new();
    let mut app = koema_comp.open_x11_app("X11", false);
    let window = koema_comp.x11_window(&app).unwrap();

    let (conn, id) = (app.conn.clone(), app.window);
    koema_comp.run(move || {
        let hints = intern(&conn, "_MOTIF_WM_HINTS");
        conn.change_property32(PropMode::REPLACE, id, hints, hints, &[2, 0, 0, 0, 0])
            .unwrap();
        conn.flush().unwrap();
    });
    koema_comp.pump_until("the frame to go", |_| !window.has_frame());
    koema_comp.wait_for_event(&mut app, "the app to be told its content moved up", |e| {
        told(e, (0, 0, 300, 200))
    });
}

/// The middle of the maximise and the close buttons of an X11 test app's title bar at (0, 0).
const MAXIMIZE: (f64, f64) = (300.0 - 46.0 - 23.0, 16.0);
const CLOSE: (f64, f64) = (300.0 - 23.0, 16.0);

#[test]
fn dragging_an_x11_windows_title_bar_moves_it_without_reaching_the_app() {
    let mut koema_comp = XHeadless::new();
    let mut app = koema_comp.open_x11_app("X11", false);
    let window = koema_comp.x11_window(&app).unwrap();

    koema_comp.motion(100.0, 16.0);
    koema_comp.press(BTN_LEFT);
    koema_comp.motion(200.0, 116.0);
    koema_comp.release(BTN_LEFT);
    assert_eq!(
        koema_comp.state.space.element_location(&window),
        Some((100, 100).into())
    );
    koema_comp.wait_for_event(&mut app, "the app to be told its new place", |e| {
        told(e, (100, 100 + BAR as i16, 300, 200))
    });
    assert!(
        !app.poll().iter().any(|e| matches!(e, Event::ButtonPress(_))),
        "the title bar is not the app's"
    );
}

#[test]
fn the_maximise_button_and_a_double_click_maximise_an_x11_window_and_restore_it() {
    let mut koema_comp = XHeadless::new();
    let mut app = koema_comp.open_x11_app("X11", false);
    let window = koema_comp.x11_window(&app).unwrap();
    let (width, height) = OUTPUT_SIZE;
    let maximized = (0, BAR as i16, width as u16, (height - BAR) as u16);

    koema_comp.click(MAXIMIZE.0, MAXIMIZE.1);
    assert!(window.is_maximized());
    koema_comp.wait_for_event(&mut app, "the app to fill the monitor below its bar", |e| {
        told(e, maximized)
    });
    app.events.clear();
    // the button is now at the right end of the maximised bar, once drawn there
    koema_comp.pump_until("the window to be drawn maximised", |k| {
        k.state.space.element_geometry(&window).map(|g| g.size.w) == Some(width)
    });
    koema_comp.click(f64::from(width) - 46.0 - 23.0, 16.0);
    assert!(!window.is_maximized());
    koema_comp.wait_for_event(&mut app, "the app to get its size back", |e| {
        told(e, (0, BAR as i16, 300, 200))
    });
    app.events.clear();

    koema_comp.click_at_time(100.0, 16.0, 1000);
    koema_comp.click_at_time(100.0, 16.0, 1200);
    assert!(window.is_maximized(), "a double click on the title");
    koema_comp.wait_for_event(&mut app, "the app to fill the monitor again", |e| {
        told(e, maximized)
    });
}

#[test]
fn a_maximised_x11_window_keeps_filling_the_area_when_the_app_asks_for_another_size() {
    let mut koema_comp = XHeadless::new();
    let mut app = koema_comp.open_x11_app("X11", false);
    let (width, height) = OUTPUT_SIZE;
    let maximized = (0, BAR as i16, width as u16, (height - BAR) as u16);
    koema_comp.click(MAXIMIZE.0, MAXIMIZE.1);
    koema_comp.wait_for_event(&mut app, "the app to fill the area", |e| told(e, maximized));
    app.events.clear();

    let (conn, id) = (app.conn.clone(), app.window);
    koema_comp.run(move || {
        let size = ConfigureWindowAux::new().width(100).height(100);
        conn.configure_window(id, &size).unwrap();
        conn.flush().unwrap();
    });
    koema_comp.wait_for_event(&mut app, "the app to be told it still fills the area", |e| {
        told(e, maximized)
    });
}

#[test]
fn the_close_button_asks_an_x11_app_to_close() {
    let mut koema_comp = XHeadless::new();
    let mut app = koema_comp.open_x11_app("X11", true);
    let window = app.window;

    koema_comp.click(CLOSE.0, CLOSE.1);
    koema_comp.wait_for_event(
        &mut app,
        "the app to be asked to close",
        |e| matches!(e, Event::ClientMessage(m) if m.window == window),
    );
}

/// The app asks Koema Comp to move (`direction` 8) or resize (4, from the bottom right) its
/// window with the left button held at `at`, as an app that draws its own title bar does.
fn ask_move_resize(koema_comp: &mut XHeadless, app: &X11App, at: (u32, u32), direction: u32) {
    let (conn, window) = (app.conn.clone(), app.window);
    koema_comp.run(move || {
        let atom = intern(&conn, "_NET_WM_MOVERESIZE");
        let root = conn.setup().roots[0].root;
        let message = ClientMessageEvent::new(32, window, atom, [at.0, at.1, direction, 1, 1]);
        let to_wm = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        conn.send_event(false, root, to_wm, message).unwrap();
        conn.flush().unwrap();
    });
    koema_comp.pump_until("Koema Comp to take the pointer", |k| {
        k.state.seat.get_pointer().unwrap().is_grabbed()
            && k.state.seat.get_pointer().unwrap().current_focus().is_none()
    });
}

#[test]
fn an_x11_app_drawing_its_own_title_bar_moves_and_resizes_its_window() {
    let mut koema_comp = XHeadless::new();
    let mut app = koema_comp.open_x11_app_without_frame("Barra própria");

    koema_comp.motion(100.0, 10.0);
    koema_comp.press(BTN_LEFT);
    koema_comp.wait_for_event(&mut app, "the app to get the press", |e| {
        matches!(e, Event::ButtonPress(_))
    });
    ask_move_resize(&mut koema_comp, &app, (100, 10), 8);
    koema_comp.motion(200.0, 110.0);
    koema_comp.release(BTN_LEFT);
    koema_comp.wait_for_event(&mut app, "the app to be told its new place", |e| {
        told(e, (100, 100, 300, 200))
    });

    koema_comp.motion(390.0, 290.0);
    koema_comp.press(BTN_LEFT);
    ask_move_resize(&mut koema_comp, &app, (390, 290), 4);
    koema_comp.motion(440.0, 330.0);
    koema_comp.release(BTN_LEFT);
    koema_comp.wait_for_event(&mut app, "the app to be told its new size", |e| {
        told(e, (100, 100, 350, 240))
    });
}

#[test]
fn the_strip_around_an_x11_window_resizes_it() {
    let mut koema_comp = XHeadless::new();
    let mut app = koema_comp.open_x11_app("X11", false);

    // just outside the bottom right corner
    koema_comp.motion(304.0, f64::from(200 + BAR) + 4.0);
    koema_comp.press(BTN_LEFT);
    koema_comp.motion(354.0, f64::from(200 + BAR) + 44.0);
    koema_comp.release(BTN_LEFT);
    koema_comp.wait_for_event(&mut app, "the app to be told its new size", |e| {
        told(e, (0, BAR as i16, 350, 240))
    });
}

/// The size in pixels of the X11 screen, as an X11 app sees it.
fn x_screen_size(koema_comp: &mut XHeadless) -> (u16, u16) {
    let display = koema_comp.display();
    koema_comp.run(move || {
        let (conn, screen) = x11rb::connect(Some(&display)).unwrap();
        let screen = &conn.setup().roots[screen];
        (screen.width_in_pixels, screen.height_in_pixels)
    })
}

/// The XSETTINGS an X11 app reads, as `(name, value)` of the whole numbers in them.
fn xsettings(koema_comp: &mut XHeadless) -> Vec<(String, i32)> {
    let display = koema_comp.display();
    koema_comp.run(move || {
        let (conn, _) = x11rb::connect(Some(&display)).unwrap();
        let selection = intern(&conn, "_XSETTINGS_S0");
        let property = intern(&conn, "_XSETTINGS_SETTINGS");
        let owner = conn
            .get_selection_owner(selection)
            .unwrap()
            .reply()
            .unwrap()
            .owner;
        let data = conn
            .get_property(false, owner, property, AtomEnum::ANY, 0, 4096)
            .unwrap()
            .reply()
            .unwrap()
            .value;
        let word = |at: usize| u32::from_ne_bytes(data[at..at + 4].try_into().unwrap());
        let (mut at, mut found) = (12, Vec::new());
        for _ in 0..word(8) {
            let kind = data[at];
            let name_len = u16::from_ne_bytes(data[at + 2..at + 4].try_into().unwrap()) as usize;
            let name = String::from_utf8_lossy(&data[at + 4..at + 4 + name_len]).into_owned();
            at += 4 + name_len.div_ceil(4) * 4 + 4;
            match kind {
                0 => {
                    found.push((name, word(at) as i32));
                    at += 4;
                }
                1 => at += 4 + (word(at) as usize).div_ceil(4) * 4,
                _ => at += 8,
            }
        }
        found
    })
}

fn xsetting(settings: &[(String, i32)], name: &str) -> Option<i32> {
    settings.iter().find(|(n, _)| n == name).map(|&(_, v)| v)
}

/// The size an X11 test app's window has in the space (its frame included), and the red
/// pixels of it on the output: the left and right of the content on the row `y`.
fn content_span(koema_comp: &mut XHeadless, y: i32) -> (i32, i32) {
    let image = render(koema_comp, &mut Default::default(), &mut software_renderer());
    let red: Vec<i32> = (0..OUTPUT_SIZE.0)
        .filter(|&x| pixel(&image, x, y)[..3] == [255, 0, 0])
        .collect();
    (*red.first().unwrap(), *red.last().unwrap() + 1)
}

#[test]
fn an_x11_app_draws_at_scale_2_and_looks_the_size_of_a_wayland_app_on_a_scale_2_monitor() {
    let mut koema_comp = XHeadless::new();
    let output = koema_comp.output.clone();
    koema_comp.state.set_output_scale(&output, 2.0);
    // XWayland works in the monitor's own pixels
    assert_eq!(
        x_screen_size(&mut koema_comp),
        (OUTPUT_SIZE.0 as u16, OUTPUT_SIZE.1 as u16)
    );

    let mut app = koema_comp.open_x11_app("X11", false);
    let window = koema_comp.x11_window(&app).unwrap();
    // it asked for 300x200 pixels of its own: half of that in the space, the same on screen
    assert_eq!(
        koema_comp.state.space.element_geometry(&window),
        Some(Rectangle::new((0, 0).into(), (150, 100 + BAR).into()))
    );
    // and it is told its place in its own pixels
    koema_comp.wait_for_event(&mut app, "the app to be told its place in its own pixels", |e| {
        told(e, (0, 2 * BAR as i16, 300, 200))
    });

    let image = render(&mut koema_comp, &mut Default::default(), &mut software_renderer());
    // one X11 pixel for each pixel of the monitor: sharp
    let top = 2 * BAR;
    assert_eq!(pixel(&image, 150, top + 199)[..3], [255, 0, 0]);
    assert_ne!(pixel(&image, 150, top + 201)[..3], [255, 0, 0]);
    assert_eq!(content_span(&mut koema_comp, top + 100), (0, 300));
}

#[test]
fn an_x11_app_draws_at_scale_2_and_koema_comp_shrinks_it_on_a_scale_1_5_monitor() {
    let mut koema_comp = XHeadless::new();
    let output = koema_comp.output.clone();
    koema_comp.state.set_output_scale(&output, 1.5);
    // its screen is the monitor's logical size, 853x480, in its own pixels of twice that
    assert_eq!(x_screen_size(&mut koema_comp), (1707, 960));
    let settings = xsettings(&mut koema_comp);
    assert_eq!(
        xsetting(&settings, "Xft/DPI"),
        Some(96 * 1024 * 2),
        "{settings:?}"
    );

    let mut app = koema_comp.open_x11_app("X11", false);
    let window = koema_comp.x11_window(&app).unwrap();
    let surface = window.wl_surface().unwrap().into_owned();
    let buffer_scale = with_states(&surface, |states| {
        states
            .cached_state
            .get::<SurfaceAttributes>()
            .current()
            .buffer_scale
    });
    assert_eq!(buffer_scale, 1, "the app's buffer is in its own pixels");
    assert_eq!(
        koema_comp.state.space.element_geometry(&window),
        Some(Rectangle::new((0, 0).into(), (150, 100 + BAR).into())),
        "half of its pixels in the space, where one pixel is 1.5 of the monitor's"
    );
    koema_comp.wait_for_event(&mut app, "the app to be told its place in its own pixels", |e| {
        told(e, (0, 2 * BAR as i16, 300, 200))
    });
    // shrunk: 300 of its pixels are 225 of the monitor's
    let top = (f64::from(BAR) * 1.5) as i32;
    assert_eq!(content_span(&mut koema_comp, top + 50), (0, 225));
}

#[test]
fn x11_follows_the_monitor_with_the_largest_scale_as_monitors_come_and_go_and_change() {
    let mut koema_comp = XHeadless::new();
    let first = koema_comp.output.clone();
    let settings = xsettings(&mut koema_comp);
    assert_eq!(xsetting(&settings, "Xft/DPI"), Some(96 * 1024));
    assert_eq!(xsetting(&settings, "Gtk/CursorThemeSize"), Some(24));

    let mut app = koema_comp.open_x11_app("X11", false);
    let window = koema_comp.x11_window(&app).unwrap();
    koema_comp.wait_for_event(&mut app, "the app to be told its place", |e| {
        told(e, (0, BAR as i16, 300, 200))
    });

    // a second monitor at scale 2 gives all of X11 scale 2, a window that is open too
    let second = koema_comp.add_output(OUTPUT_SIZE);
    koema_comp.state.set_output_scale(&second, 2.0);
    let settings = xsettings(&mut koema_comp);
    assert_eq!(
        xsetting(&settings, "Xft/DPI"),
        Some(96 * 1024 * 2),
        "{settings:?}"
    );
    assert_eq!(xsetting(&settings, "Gtk/CursorThemeSize"), Some(48));
    // the app is asked for the same logical size in the new pixels
    koema_comp.wait_for_event(&mut app, "the app to be told its size in the new pixels", |e| {
        told(e, (0, 2 * BAR as i16, 600, 400))
    });
    assert_eq!(
        koema_comp.state.space.element_geometry(&window).map(|g| g.size),
        Some((300, 200 + BAR).into())
    );

    // the first monitor goes up: still the largest wins
    koema_comp.state.set_output_scale(&first, 3.0);
    assert_eq!(
        xsetting(&xsettings(&mut koema_comp), "Xft/DPI"),
        Some(96 * 1024 * 3)
    );
    // and goes back down, with the other still at 2
    koema_comp.state.set_output_scale(&first, 1.0);
    assert_eq!(
        xsetting(&xsettings(&mut koema_comp), "Xft/DPI"),
        Some(96 * 1024 * 2)
    );
    // the monitor with the largest scale goes away
    koema_comp.state.remove_output(&second);
    assert_eq!(xsetting(&xsettings(&mut koema_comp), "Xft/DPI"), Some(96 * 1024));
    koema_comp.wait_for_event(&mut app, "the app to be told its first size again", |e| {
        told(e, (0, BAR as i16, 300, 200))
    });
}

#[test]
fn x11_pointer_menus_and_the_app_s_own_move_work_in_the_apps_pixels_at_scale_2() {
    let mut koema_comp = XHeadless::new();
    let output = koema_comp.output.clone();
    koema_comp.state.set_output_scale(&output, 2.0);
    let mut app = koema_comp.open_x11_app("X11", false);
    let window = koema_comp.x11_window(&app).unwrap();
    // a press on the content, at (100, 50) of the app's pixels: (50, 25 + BAR) in the space
    koema_comp.motion(50.0, f64::from(BAR) + 25.0);
    koema_comp.press(BTN_LEFT);
    koema_comp.wait_for_event(
        &mut app,
        "the press, in the app's pixels",
        |e| matches!(e, Event::ButtonPress(p) if (p.event_x, p.event_y) == (100, 50)),
    );
    koema_comp.release(BTN_LEFT);

    // a menu the app places at (40, 60) of its own pixels, 80x40
    let conn = app.conn.clone();
    koema_comp.run(move || {
        let id = conn.generate_id().unwrap();
        let root = conn.setup().roots[0].root;
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            id,
            root,
            40,
            60 + 2 * BAR as i16,
            80,
            40,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new()
                .background_pixel(0x00ff00)
                .override_redirect(1),
        )
        .unwrap();
        conn.map_window(id).unwrap();
        conn.flush().unwrap();
    });
    koema_comp.pump_until("the menu to be placed", |k| {
        k.state.space.elements().any(|w| {
            w.x11_surface().is_some_and(|s| s.is_override_redirect())
                && k.state
                    .space
                    .element_geometry(w)
                    .is_some_and(|g| g.loc == (20, 30 + BAR).into())
        })
    });
    assert_eq!(
        koema_comp.state.space.element_geometry(&window).unwrap().size,
        (150, 100 + BAR).into()
    );
}

/// The RGBA pixel of an output image at (`x`, `y`).
fn pixel(image: &[u8], x: i32, y: i32) -> [u8; 4] {
    let at = ((y * OUTPUT_SIZE.0 + x) * 4) as usize;
    image[at..at + 4].try_into().unwrap()
}

#[test]
fn an_x11_window_is_drawn_with_the_title_bar_corners_border_and_shadow() {
    let mut koema_comp = XHeadless::new();
    let _app = koema_comp.open_x11_app("Janela X11", false);
    koema_comp.modifier_drag(BTN_LEFT, (50.0, 50.0), (150.0, 130.0));
    let image = render(&mut koema_comp, &mut Default::default(), &mut software_renderer());
    let (left, top) = (100, 80);

    let bar = pixel(&image, left + 4, top + 16);
    assert_eq!(bar, [26, 31, 39, 255], "the title bar's colour");
    assert_ne!(pixel(&image, left, top), bar, "a rounded corner");
    let title = (left + 12..left + 120)
        .flat_map(|x| (top + 8..top + 24).map(move |y| (x, y)))
        .map(|(x, y)| pixel(&image, x, y)[0])
        .max()
        .unwrap();
    assert!(title > bar[0] + 100, "the title in light letters");
    assert_eq!(
        pixel(&image, left + 150, top + BAR + 100)[..3],
        [255, 0, 0],
        "the app's content"
    );
    let [r, g, b, _] = pixel(&image, left - 1, top + 100);
    assert!(b > r + 60 && b > g + 40, "the active border, not ({r}, {g}, {b})");
    let shadow = pixel(&image, left - 4, top + 100);
    assert!(shadow[..3].iter().all(|&c| c < 26), "a shadow, not {shadow:?}");
}
