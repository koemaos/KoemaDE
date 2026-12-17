//! The Ilha's title of the active window: windows as the window list would report them (named
//! by a number, on monitors named by a letter), and the title each monitor's Ilha shows.

use koema_config::island::Widget;
use koema_shell::{
    apps::Window,
    window_title::{Title, shown},
};

fn window(handle: u32, title: &str, monitor: &'static str, active: bool) -> Window<u32, &'static str> {
    Window {
        handle,
        app_id: "org.koemaos.TestApp".into(),
        title: title.into(),
        monitors: vec![monitor],
        active,
        minimized: false,
        attention: false,
    }
}

fn title(shown: &str, whole: &str) -> Option<Title> {
    Some(Title {
        shown: shown.into(),
        whole: whole.into(),
    })
}

#[test]
fn the_active_windows_title_shows_on_its_monitors_ilha_alone() {
    let windows = [
        window(1, "Arquivos", "A", false),
        window(2, "Terminal", "A", true),
        window(3, "Firefox", "B", false),
    ];
    assert_eq!(shown(&windows, &"A", 50), title("Terminal", "Terminal"));
    assert_eq!(
        shown(&windows, &"B", 50),
        None,
        "the other monitor's Ilha shows none"
    );
}

#[test]
fn the_title_follows_the_active_window_its_title_and_its_monitor() {
    let mut windows = [
        window(1, "Arquivos", "A", true),
        window(2, "Terminal", "A", false),
    ];
    assert_eq!(shown(&windows, &"A", 50), title("Arquivos", "Arquivos"));
    (windows[0].active, windows[1].active) = (false, true);
    assert_eq!(shown(&windows, &"A", 50), title("Terminal", "Terminal"));
    windows[1].title = "Terminal: ~/koema".into();
    assert_eq!(
        shown(&windows, &"A", 50),
        title("Terminal: ~/koema", "Terminal: ~/koema")
    );
    windows[1].monitors = vec!["B"];
    assert_eq!(shown(&windows, &"A", 50), None);
    assert_eq!(
        shown(&windows, &"B", 50),
        title("Terminal: ~/koema", "Terminal: ~/koema")
    );
}

#[test]
fn with_no_active_window_or_an_untitled_one_nothing_shows() {
    assert_eq!(shown::<u32, &str>(&[], &"A", 50), None, "no window");
    let windows = [window(1, "Arquivos", "A", false)];
    assert_eq!(shown(&windows, &"A", 50), None, "none active");
    let windows = [window(1, "", "A", true)];
    assert_eq!(shown(&windows, &"A", 50), None, "no title to show");
}

#[test]
fn a_longer_title_is_cut_at_the_maximum_with_an_ellipsis_and_shown_whole_in_the_tooltip() {
    let cut = |whole: &str, max_length| shown(&[window(1, whole, "A", true)], &"A", max_length);
    assert_eq!(
        cut("Arquivos", 8),
        title("Arquivos", "Arquivos"),
        "as long as the maximum"
    );
    assert_eq!(cut("Arquivos", 7), title("Arquivo…", "Arquivos"));
    // letters, not bytes: accents and emoji are one each
    assert_eq!(cut("Ação 🎵 música", 6), title("Ação 🎵…", "Ação 🎵 música"));
    assert_eq!(cut("Ação", 3), title("Açã…", "Ação"));
    // no space left before the ellipsis
    assert_eq!(cut("Janela de teste", 10), title("Janela de…", "Janela de teste"));
    assert_eq!(cut("Arquivos", 1), title("A…", "Arquivos"));
}

#[test]
fn the_maximum_is_30_letters_unless_the_widget_says_otherwise() {
    let Some(Widget::WindowTitle { max_length }) = Widget::of_type("window_title") else {
        panic!("window_title is a type of Widget");
    };
    let whole = "a".repeat(60);
    let windows = [window(1, &whole, "A", true)];
    assert_eq!(
        shown(&windows, &"A", max_length),
        title(&format!("{}…", "a".repeat(30)), &whole)
    );
}
