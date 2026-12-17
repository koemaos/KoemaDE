//! The pinned and open apps: windows as the window list would report them (named by a number,
//! on monitors named by a letter), apps as the system's app files would describe them, and the
//! pinned apps as the pinned file lists them.

use koema_shell::apps::{Action, App, Click, Icon, Marker, Window, actions, click, icons, marker};

/// A window open on monitor `"A"`, neither active nor minimised.
fn window(handle: u32, app_id: &str, title: &str) -> Window<u32, &'static str> {
    Window {
        handle,
        app_id: app_id.into(),
        title: title.into(),
        monitors: vec!["A"],
        active: false,
        minimized: false,
        attention: false,
    }
}

fn active(window: Window<u32, &'static str>) -> Window<u32, &'static str> {
    Window {
        active: true,
        ..window
    }
}

fn minimized(window: Window<u32, &'static str>) -> Window<u32, &'static str> {
    Window {
        minimized: true,
        ..window
    }
}

fn on(monitor: &'static str, window: Window<u32, &'static str>) -> Window<u32, &'static str> {
    Window {
        monitors: vec![monitor],
        ..window
    }
}

fn app(id: &str, name: &str, wm_class: Option<&str>) -> App {
    App {
        id: id.into(),
        name: name.into(),
        wm_class: wm_class.map(Into::into),
    }
}

fn installed() -> Vec<App> {
    vec![
        app("org.gnome.Nautilus.desktop", "Arquivos", None),
        app("firefox.desktop", "Firefox", None),
        app("code.desktop", "Visual Studio Code", Some("Code")),
    ]
}

fn icon(app: Option<&str>, name: &str, windows: &[u32], active: bool) -> Icon<u32> {
    Icon {
        app: app.map(Into::into),
        name: name.into(),
        windows: windows.to_vec(),
        active,
        attention: false,
        pinned: false,
    }
}

/// The icon of open windows of Firefox, not pinned.
fn open(windows: &[u32]) -> Icon<u32> {
    icon(Some("firefox.desktop"), "Firefox", windows, false)
}

#[test]
fn a_window_takes_the_icon_and_name_of_the_app_whose_file_name_is_its_app_id() {
    let windows = [window(1, "org.gnome.Nautilus", "Downloads")];
    assert_eq!(
        icons(&windows, &installed(), &[], &"A"),
        [icon(Some("org.gnome.Nautilus.desktop"), "Arquivos", &[1], false)]
    );
}

#[test]
fn an_app_id_that_names_no_file_is_matched_by_the_window_class_the_file_declares() {
    // an X11 window's class comes as its app id; Electron apps report such a class too
    let windows = [window(1, "Code", "main.rs - koema")];
    assert_eq!(
        icons(&windows, &installed(), &[], &"A"),
        [icon(Some("code.desktop"), "Visual Studio Code", &[1], false)]
    );
}

#[test]
fn matching_ignores_case() {
    let windows = [window(1, "Firefox", "Início"), window(2, "code", "x")];
    assert_eq!(
        icons(&windows, &installed(), &[], &"A"),
        [
            icon(Some("firefox.desktop"), "Firefox", &[1], false),
            icon(Some("code.desktop"), "Visual Studio Code", &[2], false)
        ]
    );
}

#[test]
fn a_window_of_no_known_app_gets_the_generic_icon_and_its_title_as_name() {
    let windows = [window(1, "my-script", "Meu script"), window(2, "", "Sem app id")];
    assert_eq!(
        icons(&windows, &installed(), &[], &"A"),
        [
            icon(None, "Meu script", &[1], false),
            icon(None, "Sem app id", &[2], false)
        ]
    );
}

#[test]
fn the_windows_of_one_app_share_one_icon_in_the_order_they_opened_placed_where_the_first_opened() {
    let windows = [
        window(1, "firefox", "a"),
        window(2, "org.gnome.Nautilus", "b"),
        window(3, "firefox", "c"),
        // a dialog is listed as any window, under its app
        window(4, "org.gnome.Nautilus", "Propriedades"),
    ];
    assert_eq!(
        icons(&windows, &installed(), &[], &"A"),
        [
            icon(Some("firefox.desktop"), "Firefox", &[1, 3], false),
            icon(Some("org.gnome.Nautilus.desktop"), "Arquivos", &[2, 4], false)
        ]
    );
}

#[test]
fn windows_of_one_unknown_app_id_share_an_icon_named_after_the_first_window() {
    let windows = [
        window(1, "my-script", "Primeira"),
        window(2, "", "Uma"),
        window(3, "my-script", "Segunda"),
        window(4, "", "Outra"),
    ];
    assert_eq!(
        icons(&windows, &installed(), &[], &"A"),
        [
            icon(None, "Primeira", &[1, 3], false),
            icon(None, "Uma", &[2], false),
            icon(None, "Outra", &[4], false)
        ],
        "an empty app id groups nothing"
    );
}

#[test]
fn an_icon_is_active_when_one_of_its_windows_is_and_minimised_windows_stay_listed() {
    let windows = [
        minimized(window(1, "firefox", "a")),
        active(window(2, "firefox", "b")),
        minimized(window(3, "org.gnome.Nautilus", "c")),
    ];
    assert_eq!(
        icons(&windows, &installed(), &[], &"A"),
        [
            icon(Some("firefox.desktop"), "Firefox", &[1, 2], true),
            icon(Some("org.gnome.Nautilus.desktop"), "Arquivos", &[3], false)
        ]
    );
}

#[test]
fn each_monitors_bar_shows_only_the_windows_on_that_monitor() {
    let windows = [
        on("A", window(1, "firefox", "a")),
        on("B", active(window(2, "firefox", "b"))),
        on("B", window(3, "org.gnome.Nautilus", "c")),
        // a window kept while its monitor is gone is on no bar
        Window {
            monitors: vec![],
            ..window(4, "firefox", "d")
        },
    ];
    assert_eq!(
        icons(&windows, &installed(), &[], &"A"),
        [icon(Some("firefox.desktop"), "Firefox", &[1], false)]
    );
    assert_eq!(
        icons(&windows, &installed(), &[], &"B"),
        [
            icon(Some("firefox.desktop"), "Firefox", &[2], true),
            icon(Some("org.gnome.Nautilus.desktop"), "Arquivos", &[3], false)
        ]
    );
}

#[test]
fn a_changed_title_app_id_or_monitor_shows_at_once() {
    let mut windows = vec![window(1, "my-script", "Antes"), window(2, "firefox", "x")];
    windows[0].title = "Depois".into();
    assert_eq!(
        icons(&windows, &installed(), &[], &"A")[0],
        icon(None, "Depois", &[1], false)
    );
    // an app that sets its app id after mapping joins its app's icon
    windows[0].app_id = "firefox".into();
    assert_eq!(
        icons(&windows, &installed(), &[], &"A"),
        [icon(Some("firefox.desktop"), "Firefox", &[1, 2], false)]
    );
    windows[1].monitors = vec!["B"];
    assert_eq!(
        icons(&windows, &installed(), &[], &"A"),
        [icon(Some("firefox.desktop"), "Firefox", &[1], false)]
    );
    windows.remove(0); // closed
    assert_eq!(icons(&windows, &installed(), &[], &"A"), []);
}

#[test]
fn a_click_on_the_icon_of_a_window_not_active_activates_it() {
    let windows = [window(1, "firefox", "a"), active(window(2, "code", "b"))];
    assert_eq!(click(&windows, &open(&[1])), Some(Click::Activate(1)));
}

#[test]
fn a_click_on_the_icon_of_the_active_window_minimises_it() {
    let windows = [active(window(1, "firefox", "a"))];
    assert_eq!(click(&windows, &open(&[1])), Some(Click::Minimize(1)));
}

#[test]
fn a_click_on_the_icon_of_a_minimised_window_activates_it_which_restores_it() {
    let windows = [minimized(window(1, "firefox", "a"))];
    assert_eq!(click(&windows, &open(&[1])), Some(Click::Activate(1)));
}

#[test]
fn with_several_windows_a_click_passes_to_the_next_in_the_order_they_opened() {
    let windows = |active_one: u32| {
        [1, 2, 3].map(|h| {
            let w = window(h, "firefox", "x");
            if h == active_one { active(w) } else { w }
        })
    };
    assert_eq!(click(&windows(1), &open(&[1, 2, 3])), Some(Click::Activate(2)));
    assert_eq!(click(&windows(2), &open(&[1, 2, 3])), Some(Click::Activate(3)));
    assert_eq!(
        click(&windows(3), &open(&[1, 2, 3])),
        Some(Click::Activate(1)),
        "after the last, the first"
    );
    // a minimised one in turn is restored by its activation
    let mut with_minimized = windows(1);
    with_minimized[1].minimized = true;
    assert_eq!(
        click(&with_minimized, &open(&[1, 2, 3])),
        Some(Click::Activate(2))
    );
}

#[test]
fn with_several_windows_and_none_active_a_click_activates_the_first_that_opened() {
    let windows = [
        minimized(window(1, "firefox", "a")),
        window(2, "firefox", "b"),
        active(window(3, "code", "c")),
    ];
    assert_eq!(click(&windows, &open(&[1, 2])), Some(Click::Activate(1)));
}

#[test]
fn a_click_decides_on_the_windows_as_they_are_now() {
    // the icon was shown when window 1 was active; it has since been minimised, and 2 closed
    let windows = [minimized(window(1, "firefox", "a"))];
    assert_eq!(click(&windows, &open(&[1, 2])), Some(Click::Activate(1)));
    assert_eq!(
        click(&windows, &open(&[2])),
        None,
        "every window of the icon gone: nothing to do"
    );
}

fn pinned(icon: Icon<u32>) -> Icon<u32> {
    Icon { pinned: true, ..icon }
}

fn ids(ids: &[&str]) -> Vec<String> {
    ids.iter().map(|id| id.to_string()).collect()
}

#[test]
fn pinned_apps_come_first_in_the_files_order_then_the_open_ones_in_the_order_they_opened() {
    let windows = [
        window(1, "code", "main.rs"),
        window(2, "xterm", "~"),
        active(window(3, "firefox", "Koema")),
    ];
    let pinned_apps = ids(&["firefox.desktop", "org.gnome.Nautilus.desktop"]);
    assert_eq!(
        icons(&windows, &installed(), &pinned_apps, &"A"),
        [
            pinned(icon(Some("firefox.desktop"), "Firefox", &[3], true)),
            pinned(icon(Some("org.gnome.Nautilus.desktop"), "Arquivos", &[], false)),
            icon(Some("code.desktop"), "Visual Studio Code", &[1], false),
            icon(None, "~", &[2], false),
        ]
    );
}

#[test]
fn a_pinned_app_not_installed_now_is_not_shown_and_one_pinned_twice_once() {
    let pinned_apps = ids(&["gone.desktop", "firefox.desktop", "firefox.desktop"]);
    assert_eq!(
        icons::<u32, &str>(&[], &installed(), &pinned_apps, &"A"),
        [pinned(icon(Some("firefox.desktop"), "Firefox", &[], false))]
    );
}

#[test]
fn a_click_on_a_pinned_app_without_a_window_launches_it() {
    let closed = pinned(icon(Some("firefox.desktop"), "Firefox", &[], false));
    assert_eq!(click::<u32, &str>(&[], &closed), Some(Click::Launch));
}

#[test]
fn a_click_on_a_pinned_app_whose_windows_are_all_on_another_area_launches_it() {
    // the bar was shown when window 1 was on the visible Área; the user has since gone to
    // another one, whose windows are all the bar is given
    let on_the_visible_area = [window(2, "code", "main.rs")];
    let shown = pinned(icon(Some("firefox.desktop"), "Firefox", &[1], false));
    assert_eq!(click(&on_the_visible_area, &shown), Some(Click::Launch));
    // and the icons of the visible Área show it closed
    let pinned_apps = ids(&["firefox.desktop"]);
    assert_eq!(
        icons(&on_the_visible_area, &installed(), &pinned_apps, &"A")[0],
        pinned(icon(Some("firefox.desktop"), "Firefox", &[], false))
    );
}

#[test]
fn a_click_on_a_pinned_app_with_a_window_activates_it_as_for_an_open_one() {
    let windows = [window(1, "firefox", "a")];
    let shown = pinned(icon(Some("firefox.desktop"), "Firefox", &[1], false));
    assert_eq!(click(&windows, &shown), Some(Click::Activate(1)));
}

#[test]
fn the_menu_of_an_app_offers_a_new_window_pinning_or_unpinning_and_closing_its_windows() {
    let open_one = icon(Some("firefox.desktop"), "Firefox", &[1, 2], false);
    assert_eq!(
        actions(&open_one),
        [Action::NewWindow, Action::Pin, Action::CloseAll]
    );
    assert_eq!(
        actions(&pinned(open_one)),
        [Action::NewWindow, Action::Unpin, Action::CloseAll]
    );
    let closed = pinned(icon(Some("firefox.desktop"), "Firefox", &[], false));
    assert_eq!(actions(&closed), [Action::NewWindow, Action::Unpin]);
}

#[test]
fn a_window_of_no_known_app_cannot_be_pinned_nor_launched_again() {
    let unknown = icon(None, "~", &[2], false);
    assert_eq!(actions(&unknown), [Action::CloseAll]);
}

#[test]
fn only_an_icon_with_a_window_has_a_marker_and_the_focused_one_and_the_one_of_several_windows_say_so() {
    let marked = |focused, several| Some(Marker { focused, several });
    // a pinned app with no window: nothing marks it
    assert_eq!(
        marker(&pinned(icon(Some("firefox.desktop"), "Firefox", &[], false))),
        None
    );
    assert_eq!(marker(&open(&[1])), marked(false, false));
    assert_eq!(
        marker(&icon(Some("firefox.desktop"), "Firefox", &[1], true)),
        marked(true, false)
    );
    assert_eq!(marker(&open(&[1, 2, 3])), marked(false, true));
    // the window list's own icons: the active window's app has the focus
    let windows = [window(1, "firefox", "a"), active(window(2, "firefox", "b"))];
    assert_eq!(
        marker(&icons(&windows, &installed(), &[], &"A")[0]),
        marked(true, true)
    );
}

fn asking(window: Window<u32, &'static str>) -> Window<u32, &'static str> {
    Window {
        attention: true,
        ..window
    }
}

#[test]
fn an_icon_asks_for_attention_when_one_of_its_windows_does() {
    let windows = [
        window(1, "firefox", "a"),
        asking(window(2, "firefox", "b")),
        window(3, "org.gnome.Nautilus", "c"),
    ];
    let shown = icons(&windows, &installed(), &[], &"A");
    assert!(shown[0].attention, "one of Firefox's two windows asks");
    assert!(!shown[1].attention);
    // a pinned app without a window has nothing to ask with
    let none: [Window<u32, &str>; 0] = [];
    let pinned = icons(&none, &installed(), &["firefox.desktop".to_owned()], &"A");
    assert!(!pinned[0].attention);
}

#[test]
fn a_koema_comp_that_does_not_tell_of_attention_leaves_every_icon_as_it_was() {
    // the windows of a Koema Comp older than the event never have the flag
    let windows = [
        window(1, "firefox", "a"),
        active(window(2, "org.gnome.Nautilus", "b")),
    ];
    assert!(
        icons(&windows, &installed(), &[], &"A")
            .iter()
            .all(|icon| !icon.attention)
    );
}
