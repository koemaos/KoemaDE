//! The Painéis: which one is open in the session after what the user does, and where it goes.
//! A widget that opens a Painel is a name here, as `"clock on the left bar"`.

use koema_shell::panel::{self, Panels};

const LEFT_CLOCK: &str = "clock on the left bar";
const RIGHT_CLOCK: &str = "clock on the right bar";
const START: &str = "Menu Iniciar button on the left bar";

/// A press on the bar landing on `widget`.
fn on(widget: &'static str) -> impl Fn(&&str) -> bool {
    move |w| *w == widget
}

#[test]
fn a_click_on_a_widget_opens_its_painel_and_a_second_click_closes_it() {
    let mut panels = Panels::default();
    assert_eq!(panels.open(), None);
    panels.clicked(LEFT_CLOCK);
    assert_eq!(panels.open(), Some(&LEFT_CLOCK));
    panels.clicked(LEFT_CLOCK);
    assert_eq!(panels.open(), None);
}

#[test]
fn only_one_painel_is_open_in_the_session() {
    let mut panels = Panels::default();
    panels.clicked(LEFT_CLOCK);
    panels.clicked(RIGHT_CLOCK);
    assert_eq!(
        panels.open(),
        Some(&RIGHT_CLOCK),
        "the other bar's clock takes it over"
    );
    panels.clicked(START);
    assert_eq!(
        panels.open(),
        Some(&START),
        "another widget's Painel takes it over"
    );
}

#[test]
fn esc_and_losing_the_keyboard_close_it() {
    let mut panels = Panels::default();
    panels.clicked(LEFT_CLOCK);
    panels.close();
    assert_eq!(panels.open(), None);
    panels.close();
    assert_eq!(panels.open(), None, "with none open, nothing happens");
}

#[test]
fn a_press_elsewhere_on_a_bar_closes_it() {
    let mut panels = Panels::default();
    panels.clicked(LEFT_CLOCK);
    panels.pressed_on_bar(|_| false);
    assert_eq!(panels.open(), None, "on the bar outside any widget");

    panels.clicked(LEFT_CLOCK);
    panels.pressed_on_bar(on(RIGHT_CLOCK));
    assert_eq!(panels.open(), None, "on the same widget on another bar");
}

/// GTK reports a press on the bar and then the widget's click, in that order, for the same
/// click: together they do what the click alone does.
#[test]
fn a_press_on_a_widget_and_its_click_count_once() {
    let mut panels = Panels::default();
    panels.pressed_on_bar(on(LEFT_CLOCK));
    panels.clicked(LEFT_CLOCK);
    assert_eq!(panels.open(), Some(&LEFT_CLOCK), "opens");

    panels.pressed_on_bar(on(LEFT_CLOCK));
    panels.clicked(LEFT_CLOCK);
    assert_eq!(
        panels.open(),
        None,
        "the second click closes it, not close and open again"
    );

    panels.clicked(LEFT_CLOCK);
    panels.pressed_on_bar(on(START));
    panels.clicked(START);
    assert_eq!(
        panels.open(),
        Some(&START),
        "another widget's click moves it there"
    );
}

#[test]
fn the_painel_is_centred_on_its_widget() {
    // a 300 wide Painel over a widget from 800 to 900 on a 1920 wide monitor
    assert_eq!(panel::left_margin(1920, (800, 100), 300), 700);
}

#[test]
fn the_painel_never_leaves_the_monitor() {
    assert_eq!(
        panel::left_margin(1920, (1840, 80), 300),
        1620,
        "a clock at the right edge: the Painel's right edge on the monitor's"
    );
    assert_eq!(
        panel::left_margin(1920, (0, 48), 300),
        0,
        "a button at the left edge: the Painel's left edge on the monitor's"
    );
    assert_eq!(
        panel::left_margin(200, (150, 50), 300),
        0,
        "wider than the monitor: from its left edge"
    );
}

/// A Painel opened from the Ilha keeps 12 px from both edges of the monitor, with room for its
/// shadow; one opened from the Barra de Tarefas keeps none (an edge of 0 is `left_margin`).
#[test]
fn a_painel_of_the_ilha_keeps_its_distance_from_both_edges_of_the_monitor() {
    let edge = panel::EDGE;
    assert_eq!(edge, 12);
    // centred, far from both edges: the distance changes nothing
    assert_eq!(panel::left_margin_apart(1920, (800, 100), 300, edge), 700);
    // a Widget at the right end: the Painel stops 12 px short of the monitor's edge
    assert_eq!(
        panel::left_margin_apart(1920, (1840, 80), 300, edge),
        1920 - 300 - 12
    );
    // one at the left end: 12 px from it
    assert_eq!(panel::left_margin_apart(1920, (0, 48), 300, edge), 12);
    // wider than the monitor allows: from the left distance, never beyond it
    assert_eq!(panel::left_margin_apart(200, (150, 50), 300, edge), 12);
    assert_eq!(
        panel::left_margin_apart(1920, (1840, 80), 300, 0),
        panel::left_margin(1920, (1840, 80), 300)
    );
}

/// An Aviso hangs from the Ilha as a tab of it: centred on what it comes from, and not past the
/// ends of the bar when the bar is wider than it; under a bar that is narrower it is centred on
/// the bar. The monitor's edges still hold.
#[test]
fn an_aviso_hangs_inside_the_ilha_when_the_ilha_is_wider_and_centred_on_it_when_it_is_not() {
    let edge = panel::EDGE;
    // a bar of 886 from 197 on a monitor of 1280, and an Aviso of 360
    let bar = (197, 886);
    // the Widget at the right end: the Aviso ends where the bar does
    assert_eq!(
        panel::left_margin_under(1280, (1005, 30), 360, bar, edge),
        197 + 886 - 360
    );
    // the Widget at the left end: it starts where the bar does
    assert_eq!(panel::left_margin_under(1280, (200, 30), 360, bar, edge), 197);
    // the Widget in the middle: centred on it, as a Painel is
    assert_eq!(
        panel::left_margin_under(1280, (620, 40), 360, bar, edge),
        640 - 180
    );
    // a bar that is as wide as the monitor: the monitor's edge holds
    assert_eq!(
        panel::left_margin_under(1280, (1250, 30), 360, (0, 1280), edge),
        1280 - 360 - 12
    );
    assert_eq!(panel::left_margin_under(1280, (0, 30), 360, (0, 1280), edge), 12);
    // a bar narrower than the Aviso: the Aviso is centred on the bar, whatever the Widget
    assert_eq!(
        panel::left_margin_under(1280, (700, 30), 360, (590, 100), edge),
        640 - 180
    );
    // and inside the monitor too
    assert_eq!(panel::left_margin_under(400, (0, 30), 360, (0, 100), edge), 12);
}

/// A bar anchored to the left edge starts there; one as wide as its Widgets
/// is in the middle of its monitor, where a Painel opened from it must look for its widget.
#[test]
fn a_bar_starts_at_the_edge_or_in_the_middle_of_its_monitor() {
    assert_eq!(panel::bar_left(1920, 1920, true), 0);
    assert_eq!(panel::bar_left(1920, 300, false), 810);
    // as Koema Comp centres it: each half rounded down, so an odd width goes a pixel to the right
    assert_eq!(panel::bar_left(1280, 481, false), 400);
    assert_eq!(panel::bar_left(1280, 480, false), 400);
    // a widget 200 into such a bar, 40 wide, with a Painel of 336
    let widget = (panel::bar_left(1920, 300, false) + 200, 40);
    assert_eq!(panel::left_margin(1920, widget, 336), 1030 - 168);
}

/// An Aviso under the Ilha follows its width: never wider than its own, never narrower than the
/// minimum, even where that leaves it wider than a narrow Ilha.
#[test]
fn an_aviso_is_as_wide_as_the_ilha_between_its_minimum_and_its_own_width() {
    assert_eq!(panel::width_under(886, 280, 360), 360);
    assert_eq!(panel::width_under(360, 280, 360), 360);
    assert_eq!(panel::width_under(300, 280, 360), 300);
    assert_eq!(panel::width_under(165, 280, 360), 280);
}
