//! X11 menus, lists, tooltips and dialogs, with test apps connected to the XWayland of a
//! headless Koema Comp.

mod common;

use common::{x11::*, *};
use koema_comp::{BTN_LEFT, render::BackgroundEffects};
use smithay::{input::keyboard::Keycode, wayland::seat::WaylandFocus, xwayland::xwm::WmWindowType};
use x11rb::{
    connection::Connection,
    protocol::{
        Event,
        xproto::{AtomEnum, ChangeWindowAttributesAux, ConfigureWindowAux, ConnectionExt, PropMode},
    },
    wrapper::ConnectionExt as _,
};

#[test]
fn an_x11_menu_shows_where_the_app_asks_in_front_and_without_taking_the_focus() {
    let mut koema_comp = XHeadless::new();
    let _app = koema_comp.open_x11_app("X11", false);
    let wayland = koema_comp.open_app(300, 200);
    koema_comp.place(&wayland, 600, 400);
    let focused = koema_comp.window(&wayland);

    // an override-redirect window: XWayland maps it without asking the window manager
    let mut menu = koema_comp.open_x11_app_with("Menu", false, |conn, window| {
        conn.change_window_attributes(window, &ChangeWindowAttributesAux::new().override_redirect(1))
            .unwrap();
        let place = ConfigureWindowAux::new().x(500).y(300).width(100).height(50);
        conn.configure_window(window, &place).unwrap();
    });
    let window = koema_comp.x11_window(&menu).unwrap();
    assert_eq!(
        koema_comp.state.space.element_location(&window),
        Some((500, 300).into())
    );
    assert_eq!(window.geometry().size, (100, 50).into(), "no frame around it");
    assert_eq!(koema_comp.stacking().last(), Some(&window));
    assert_eq!(koema_comp.state.focused_window(), Some(focused.clone()));

    // the app moves it
    let place = ConfigureWindowAux::new().x(600).y(350);
    menu.conn.configure_window(menu.window, &place).unwrap();
    menu.conn.flush().unwrap();
    koema_comp.pump_until("the menu to move", |k| {
        k.state.space.element_location(&window) == Some((600, 350).into())
    });

    // a common window raised by a click stays behind it
    koema_comp.click(800.0, 500.0);
    assert_eq!(koema_comp.stacking().last(), Some(&window));

    // a click on it reaches the app and leaves the keyboard where it was
    koema_comp.click(650.0, 370.0);
    assert_eq!(koema_comp.state.focused_window(), Some(focused));
    assert_eq!(koema_comp.stacking().last(), Some(&window));
    koema_comp.wait_for_event(&mut menu, "the menu to get the click", |e| {
        matches!(e, Event::ButtonPress(_))
    });
}

// "Imagem renderizada" too: needs Mesa's software EGL device.
#[test]
fn an_x11_menu_over_a_fullscreen_window_is_in_front_of_it_and_the_bar_stays_behind() {
    let mut renderer = software_renderer();
    let mut effects = BackgroundEffects::default();
    let mut koema_comp = XHeadless::new();
    let mut shell = koema_comp.connect();
    let _bar = open_bar(&mut koema_comp, &mut shell);
    let mut app = koema_comp.open_app(400, 300);
    app.toplevel.set_fullscreen(None);
    koema_comp.sync(&mut [&mut app]);
    koema_comp.redraw_at_configured_size(&mut app);
    let fullscreen = koema_comp.window(&app);

    // over the bar's strip
    let menu = koema_comp.open_x11_app_with("Menu", false, |conn, window| {
        conn.change_window_attributes(window, &ChangeWindowAttributesAux::new().override_redirect(1))
            .unwrap();
        let place = ConfigureWindowAux::new().x(600).y(680).width(100).height(30);
        conn.configure_window(window, &place).unwrap();
    });

    let output = koema_comp.output.clone();
    assert_eq!(koema_comp.state.fullscreen_on(&output), Some(fullscreen));
    let menu_surface = koema_comp
        .x11_window(&menu)
        .unwrap()
        .wl_surface()
        .unwrap()
        .into_owned();
    assert_eq!(
        koema_comp
            .state
            .surface_under((650.0, 700.0).into())
            .map(|(s, _)| s),
        Some(menu_surface)
    );
    let image = render(&mut koema_comp, &mut effects, &mut renderer);
    assert_eq!(red_at(&image, 650, 700), 255, "the menu's red background");
}

// "Imagem renderizada" too: needs Mesa's software EGL device.
#[test]
fn an_x11_menu_that_drops_over_the_bar_is_in_front_of_it() {
    let mut renderer = software_renderer();
    let mut effects = BackgroundEffects::default();
    let mut koema_comp = XHeadless::new();
    let mut shell = koema_comp.connect();
    let bar = open_bar(&mut koema_comp, &mut shell);
    let bar_surface = koema_comp.server_surface(&shell, &bar.surface);
    let _app = koema_comp.open_x11_app("X11", false);

    let mut menu = koema_comp.open_x11_app_with("Menu", false, |conn, window| {
        conn.change_window_attributes(window, &ChangeWindowAttributesAux::new().override_redirect(1))
            .unwrap();
        let place = ConfigureWindowAux::new().x(600).y(650).width(100).height(60);
        conn.configure_window(window, &place).unwrap();
    });
    let menu_surface = koema_comp
        .x11_window(&menu)
        .unwrap()
        .wl_surface()
        .unwrap()
        .into_owned();

    for (x, y, expected) in [(650.0, 700.0, &menu_surface), (550.0, 700.0, &bar_surface)] {
        assert_eq!(
            koema_comp.state.surface_under((x, y).into()).map(|(s, _)| s),
            Some(expected.clone()),
            "at ({x}, {y})"
        );
    }
    let image = render(&mut koema_comp, &mut effects, &mut renderer);
    assert_eq!(red_at(&image, 650, 700), 255, "the menu's red background");
    koema_comp.click(650.0, 700.0);
    koema_comp.wait_for_event(&mut menu, "the menu to get the click", |e| {
        matches!(e, Event::ButtonPress(_))
    });
}

#[test]
fn an_x11_menu_closed_while_its_area_de_trabalho_was_hidden_does_not_come_back() {
    let mut koema_comp = XHeadless::new();
    let app = koema_comp.open_x11_app("X11", false);
    let menu = koema_comp.open_x11_app_with("Menu", false, |conn, window| {
        conn.change_window_attributes(window, &ChangeWindowAttributesAux::new().override_redirect(1))
            .unwrap();
    });
    let ctrl = Keycode::new(29 + 8);
    // a new Área de Trabalho, shown
    koema_comp.chord(&[KEY_LEFTALT, ctrl, Keycode::new(32 + 8)]);
    menu.conn.unmap_window(menu.window).unwrap();
    menu.conn.flush().unwrap();
    for _ in 0..20 {
        koema_comp.pump();
    }

    koema_comp.chord(&[KEY_LEFTALT, ctrl, KEY_LEFT]);
    assert!(koema_comp.x11_window(&app).is_some());
    assert_eq!(koema_comp.x11_window(&menu), None);
}

#[test]
fn an_x11_dialog_stays_in_front_of_its_parent() {
    let mut koema_comp = XHeadless::new();
    let parent = koema_comp.open_x11_app("Mãe", false);
    let parent_id = parent.window;
    let dialog = koema_comp.open_x11_app_with("Diálogo", false, move |conn, window| {
        conn.change_property32(
            PropMode::REPLACE,
            window,
            AtomEnum::WM_TRANSIENT_FOR,
            AtomEnum::WINDOW,
            &[parent_id],
        )
        .unwrap();
    });
    let wayland = koema_comp.open_app(300, 200);
    koema_comp.place(&wayland, 600, 400);
    let (parent, dialog) = (
        koema_comp.x11_window(&parent).unwrap(),
        koema_comp.x11_window(&dialog).unwrap(),
    );
    // both open at the same place: move the dialog off its parent
    koema_comp.modifier_drag(BTN_LEFT, (50.0, 50.0), (250.0, 250.0));

    koema_comp.click(50.0, 50.0);
    assert_eq!(koema_comp.state.focused_window(), Some(parent.clone()));
    let stacking = koema_comp.stacking();
    assert_eq!(stacking[stacking.len() - 2..], [parent.clone(), dialog.clone()]);

    // and while the parent is dragged
    koema_comp.modifier_drag(BTN_LEFT, (50.0, 50.0), (60.0, 60.0));
    let stacking = koema_comp.stacking();
    assert_eq!(stacking[stacking.len() - 2..], [parent, dialog]);
}

/// Makes `child` transient for `parent`.
fn set_transient_for(conn: &impl Connection, child: u32, parent: u32) {
    conn.change_property32(
        PropMode::REPLACE,
        child,
        AtomEnum::WM_TRANSIENT_FOR,
        AtomEnum::WINDOW,
        &[parent],
    )
    .unwrap();
}

#[test]
fn an_x11_dialog_goes_along_with_its_parent_to_another_area_de_trabalho() {
    let ctrl = Keycode::new(29 + 8);
    let new = [KEY_LEFTALT, ctrl, Keycode::new(32 + 8)];
    let previous = [KEY_LEFTALT, ctrl, KEY_LEFT];
    let move_next = [KEY_LEFTALT, ctrl, KEY_LEFTSHIFT, KEY_RIGHT];
    let mut koema_comp = XHeadless::new();
    koema_comp.chord(&new);
    koema_comp.chord(&previous);
    let parent = koema_comp.open_x11_app("Mãe", false);
    let parent_id = parent.window;
    let dialog = koema_comp.open_x11_app_with("Diálogo", false, move |conn, window| {
        set_transient_for(conn, window, parent_id)
    });
    // both open at the same place: move the dialog off its parent
    koema_comp.modifier_drag(BTN_LEFT, (50.0, 50.0), (250.0, 250.0));
    koema_comp.click(50.0, 50.0);

    koema_comp.chord(&move_next);
    assert!(koema_comp.x11_window(&parent).is_some() && koema_comp.x11_window(&dialog).is_some());
    koema_comp.chord(&previous);
    assert!(koema_comp.x11_window(&parent).is_none() && koema_comp.x11_window(&dialog).is_none());
}

#[test]
fn two_x11_windows_each_others_parent_do_not_hang_koema_comp() {
    let ctrl = Keycode::new(29 + 8);
    let mut koema_comp = XHeadless::new();
    let a = koema_comp.open_x11_app("A", false);
    let a_id = a.window;
    let b = koema_comp.open_x11_app_with("B", false, move |conn, window| {
        set_transient_for(conn, window, a_id)
    });
    set_transient_for(a.conn.as_ref(), a.window, b.window);
    a.conn.flush().unwrap();
    let b_id = b.window;
    koema_comp.pump_until("A to be transient for B", |k| {
        k.x11_window(&a)
            .is_some_and(|w| w.x11_surface().unwrap().is_transient_for() == Some(b_id))
    });

    koema_comp.chord(&[KEY_LEFTALT, ctrl, Keycode::new(32 + 8)]);
    koema_comp.chord(&[KEY_LEFTALT, ctrl, KEY_LEFT]);
    assert!(koema_comp.x11_window(&a).is_some() && koema_comp.x11_window(&b).is_some());
}

#[test]
fn koema_comp_knows_the_type_of_an_x11_window_and_whether_it_asks_for_no_frame() {
    let mut koema_comp = XHeadless::new();
    let bare = koema_comp.open_x11_app_with("Sem moldura", false, |conn, window| {
        let window_type = intern(conn, "_NET_WM_WINDOW_TYPE");
        let dialog = intern(conn, "_NET_WM_WINDOW_TYPE_DIALOG");
        conn.change_property32(PropMode::REPLACE, window, window_type, AtomEnum::ATOM, &[dialog])
            .unwrap();
        // flags: decorations; decorations: none
        let hints = intern(conn, "_MOTIF_WM_HINTS");
        conn.change_property32(PropMode::REPLACE, window, hints, hints, &[2, 0, 0, 0, 0])
            .unwrap();
    });
    let common = koema_comp.open_x11_app("Comum", false);

    let bare = koema_comp.x11_window(&bare).unwrap();
    assert_eq!(bare.window_type(), Some(WmWindowType::Dialog));
    assert!(bare.asks_for_no_frame());
    let common = koema_comp.x11_window(&common).unwrap();
    assert_ne!(common.window_type(), Some(WmWindowType::Dialog));
    assert!(!common.asks_for_no_frame());
}

/// What a GTK menu does: a press on a managed window makes the app map an override-redirect
/// window and grab the pointer on it; the pointer then goes over that window and clicks an item.
/// The menu must get the press and the release, and it must open again the second time.
#[test]
fn a_click_on_an_item_of_an_x11_menu_that_grabs_the_pointer_reaches_the_app_and_it_opens_again() {
    use x11rb::protocol::xproto::{EventMask, GrabMode, GrabStatus};

    let mut koema_comp = XHeadless::new();
    let mut parent = koema_comp.open_x11_app("Parent", false);
    let window = koema_comp.x11_window(&parent).unwrap();
    let at = koema_comp.state.space.element_location(&window).unwrap();
    let inside = ((at.x + 40) as f64, (at.y + 40) as f64);

    for round in 1..=2 {
        // the press on the app's window opens its menu, to the right of the press, and grabs
        koema_comp.motion(inside.0, inside.1);
        koema_comp.press(BTN_LEFT);
        let menu_at = (at.x + 200, at.y + 20);
        let menu = koema_comp.open_x11_app_with("Menu", false, move |conn, window| {
            conn.change_window_attributes(window, &ChangeWindowAttributesAux::new().override_redirect(1))
                .unwrap();
            let place = ConfigureWindowAux::new()
                .x(menu_at.0)
                .y(menu_at.1)
                .width(100)
                .height(80);
            conn.configure_window(window, &place).unwrap();
        });
        let events = EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::ENTER_WINDOW
            | EventMask::LEAVE_WINDOW;
        // the app that got the press holds the implicit grab, so it takes the pointer, as GTK does
        let (conn, id) = (parent.conn.clone(), menu.window);
        let status = koema_comp.run(move || {
            conn.grab_pointer(
                true,
                id,
                events,
                GrabMode::ASYNC,
                GrabMode::ASYNC,
                x11rb::NONE,
                x11rb::NONE,
                x11rb::CURRENT_TIME,
            )
            .unwrap()
            .reply()
            .unwrap()
            .status
        });
        assert_eq!(status, GrabStatus::SUCCESS);
        // the button of the first press is let go, then the user goes to an item and clicks
        koema_comp.release(BTN_LEFT);
        let item = ((menu_at.0 + 50) as f64, (menu_at.1 + 40) as f64);
        // in one jump, as a mouse moved fast does: XWayland hears of the relative
        // motion too, and adds it to where the pointer came in unless it is told a place after
        let from = koema_comp.state.seat.get_pointer().unwrap().current_location();
        let by = smithay::utils::Point::from((item.0 - from.x, item.1 - from.y));
        koema_comp.state.pointer_motion_by(by, by, time());
        koema_comp.press(BTN_LEFT);
        koema_comp.release(BTN_LEFT);
        for _ in 0..20 {
            koema_comp.pump();
        }
        let got: Vec<String> = parent
            .poll()
            .iter()
            .filter_map(|e| match e {
                Event::ButtonPress(b) => Some(format!(
                    "press {},{} state {:#x}",
                    b.event_x,
                    b.event_y,
                    u16::from(b.state)
                )),
                Event::ButtonRelease(b) => Some(format!(
                    "release {},{} state {:#x}",
                    b.event_x,
                    b.event_y,
                    u16::from(b.state)
                )),
                Event::EnterNotify(b) => Some(format!(
                    "enter {},{} state {:#x}",
                    b.event_x,
                    b.event_y,
                    u16::from(b.state)
                )),
                Event::LeaveNotify(b) => Some(format!(
                    "leave {},{} state {:#x}",
                    b.event_x,
                    b.event_y,
                    u16::from(b.state)
                )),
                _ => None,
            })
            .collect();
        eprintln!("round {round}: {got:?}");
        assert!(
            got.iter().any(|e| e.starts_with("press 50,40"))
                && got.iter().any(|e| e.starts_with("release 50,40")),
            "round {round}: the menu got {got:?}"
        );
        // the app closes the menu: it goes away with the app
        drop(menu);
        koema_comp.pump_until("the menu to go", |k| k.state.space.elements().count() == 1);
    }
}

/// Opens an override-redirect window at X's (500, 300), 100x60 X pixels, green all over with a
/// red content area inside the shadow `extents` (left, right, top, bottom, in X pixels) that
/// it declares as `_GTK_FRAME_EXTENTS`, as a GTK 3 menu does; `None` declares none and is all
/// content. Checks that the red appears on the output where X puts it, the shadow around it,
/// and that a click on a point of the content reaches the app at that point of its window,
/// all with X at `scale`.
fn check_an_override_redirect_window_with_a_shadow_is_where_x_puts_it(scale: f64, extents: Option<[u32; 4]>) {
    use x11rb::protocol::xproto::{CreateWindowAux, EventMask, WindowClass};

    let [left, right, top, bottom] = extents.unwrap_or_default();
    let mut renderer = software_renderer();
    let mut koema_comp = XHeadless::new();
    let output = koema_comp.output.clone();
    koema_comp.state.set_output_scale(&output, scale);
    // made override-redirect from the start, as an app's own menu is: XWayland and Koema Comp
    // take a window made otherwise and changed later as a common one
    let display = koema_comp.display();
    let (conn, window) = koema_comp.run(move || {
        let (conn, screen) = x11rb::connect(Some(&display)).unwrap();
        let root = conn.setup().roots[screen].root;
        let window = conn.generate_id().unwrap();
        let aux = CreateWindowAux::new()
            .override_redirect(1)
            .background_pixel(0x00ff00)
            .event_mask(EventMask::BUTTON_PRESS);
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            window,
            root,
            500,
            300,
            100,
            60,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &aux,
        )
        .unwrap();
        if extents.is_some() {
            let atom = intern(&conn, "_GTK_FRAME_EXTENTS");
            conn.change_property32(
                PropMode::REPLACE,
                window,
                atom,
                AtomEnum::CARDINAL,
                &[left, right, top, bottom],
            )
            .unwrap();
        }
        let child = conn.generate_id().unwrap();
        conn.create_window(
            x11rb::COPY_DEPTH_FROM_PARENT,
            child,
            window,
            left as i16,
            top as i16,
            100 - (left + right) as u16,
            60 - (top + bottom) as u16,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new().background_pixel(0xff0000),
        )
        .unwrap();
        conn.map_window(child).unwrap();
        conn.map_window(window).unwrap();
        conn.flush().unwrap();
        (std::sync::Arc::new(conn), window)
    });
    let mut menu = X11App {
        conn,
        window,
        events: Vec::new(),
    };
    // the pixels of the output are X's pixels
    let (left, top) = (left as i32, top as i32);
    let mut at = |koema_comp: &mut XHeadless, x: i32, y: i32| {
        let image = render(koema_comp, &mut Default::default(), &mut renderer);
        let at = ((y * OUTPUT_SIZE.0 + x) * 4) as usize;
        [image[at], image[at + 1], image[at + 2]]
    };
    koema_comp.pump_until("the content to be drawn", |k| {
        at(k, 500 + left + 10, 300 + top + 10) == [255, 0, 0]
    });
    // the content's corner is where X puts it, and nothing of it is left of it
    assert_eq!(
        at(&mut koema_comp, 500 + left, 300 + top),
        [255, 0, 0],
        "content's top left"
    );
    assert_ne!(
        at(&mut koema_comp, 499 + left, 300 + top),
        [255, 0, 0],
        "left of the content"
    );
    assert_ne!(
        at(&mut koema_comp, 500 + left, 299 + top),
        [255, 0, 0],
        "above the content"
    );
    if extents.is_some() {
        assert_eq!(
            at(&mut koema_comp, 502, 302),
            [0, 255, 0],
            "the shadow, where X puts it"
        );
    }

    // a click on a point of the content reaches the app at that point of its window
    koema_comp.click(
        f64::from(500 + left + 10) / scale,
        f64::from(300 + top + 10) / scale,
    );
    let (x, y) = (left + 10, top + 10);
    koema_comp.wait_for_event(
        &mut menu,
        "the click at that point of the window",
        |e| matches!(e, Event::ButtonPress(p) if (i32::from(p.event_x), i32::from(p.event_y)) == (x, y)),
    );
}

#[test]
fn an_x11_menu_with_a_shadow_is_drawn_with_its_content_where_x_puts_it() {
    check_an_override_redirect_window_with_a_shadow_is_where_x_puts_it(1.0, Some([6, 6, 4, 8]));
}

#[test]
fn an_x11_menu_with_a_shadow_is_drawn_with_its_content_where_x_puts_it_at_scale_2() {
    check_an_override_redirect_window_with_a_shadow_is_where_x_puts_it(2.0, Some([6, 6, 4, 8]));
}

#[test]
fn an_x11_menu_without_a_shadow_is_drawn_where_x_puts_it() {
    check_an_override_redirect_window_with_a_shadow_is_where_x_puts_it(1.0, None);
}
