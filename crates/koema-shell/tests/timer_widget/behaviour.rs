//! What the timer Widget and its Painel do, in the real Shell: the Widget with nothing going
//! and no alarm set, a click that opens the Painel below it, and a timer, a stopwatch and a
//! Pomodoro going, pausing, ending and telling of it.

use super::*;

/// Whether the Shell holds an alarm that is set. A descriptor that rang a moment ago and is
/// being set again also reads as not set, so a test that wants "set" waits for it, and one that
/// wants "off" reads it over a while.
fn armed(scene: &Scene) -> bool {
    boot_alarms(scene.pid())
        .iter()
        .any(|&(seconds, nanos)| seconds + nanos > 0)
}

/// Nothing counts: the Widget is the icon alone, and the Shell holds an alarm that is not set,
/// for a second and more, with the Painel open and closed.
#[test]
fn with_nothing_going_the_widget_is_the_icon_alone_and_no_alarm_is_set() {
    let mut scene = Scene::start("timer-parado", "\"timer\", \"quick_settings\"");
    let widget = scene.until("the Widget", widget);
    assert_eq!(widget.name, "Timer");
    assert_eq!(
        time(&scene.seen),
        None,
        "no time shown: {}",
        ilha(&scene.seen).dump()
    );
    assert!(
        !boot_alarms(scene.pid()).is_empty(),
        "the Shell has its alarm on the boot clock"
    );
    for _ in 0..4 {
        assert!(!armed(&scene), "no alarm is set with nothing counting");
        scene.a_while(Duration::from_millis(400));
    }
    // the Painel open is the same: the idle values are not a count
    scene.open();
    for _ in 0..3 {
        assert!(
            !armed(&scene),
            "no alarm is set with the Painel open and nothing counting"
        );
        scene.a_while(Duration::from_millis(400));
    }
}

/// A click opens the Painel below the Ilha, centred on the Widget and 12 px from the edges, with
/// Koema Comp told where it opens from; the Widget says it is open; Esc, a second click and another
/// Widget's Painel close it: one at a time.
#[test]
fn a_click_opens_the_painel_anchored_to_the_top_and_centred_and_esc_and_a_second_click_close_it() {
    let mut scene = Scene::start("timer-painel", "\"timer\", \"quick_settings\"");
    let timer = scene.until("the Widget", widget);
    let quick = scene.until("the other Widget", |seen| {
        ilha(seen).find("button", "Ajustes rápidos").cloned()
    });
    assert!(!timer.expanded, "closed at first");
    let bars = scene
        .koema_comp
        .run_until(&mut scene.shell, "the bar", |k, s| k.islands(s, 1));
    let bar = bars[0][0].geometry;

    scene.seen.click(&timer);
    let origin = scene
        .koema_comp
        .run_until(&mut scene.shell, "the first buffer", |k, s| {
            k.origin_when_shown(s)
        });
    let panel = scene
        .koema_comp
        .run_until(&mut scene.shell, "the Painel", |k, s| {
            k.panel_with_the_keyboard(s)
        });
    let geometry = panel.geometry;
    assert_eq!(geometry.loc.y, bar.loc.y + bar.size.h + 8, "below the Ilha");
    assert!(
        geometry.loc.x >= 12 && geometry.loc.x + geometry.size.w <= 1280 - 12,
        "12 px from the edges: {geometry:?}"
    );
    let (x, _, width, _) = scene.seen.extents(&timer);
    let centre = bar.loc.x + x + width / 2;
    assert!(
        (geometry.loc.x + geometry.size.w / 2 - centre).abs() <= 16,
        "centred on its Widget: {geometry:?} for {centre}"
    );
    assert!(
        panel.from_the_top,
        "anchored to the top, as Koema Comp tells a Painel of the Ilha"
    );
    let origin = origin.expect("the Widget's place");
    assert!(origin.loc.x <= centre && centre <= origin.loc.x + origin.size.w);
    scene.until("the content and the Widget open", |seen| {
        painel(seen).find("button", "Iniciar")?;
        widget(seen).filter(|button| button.expanded).map(|_| ())
    });

    // Esc closes it, and the Widget with it
    scene.type_key(KEY_ESC);
    scene
        .koema_comp
        .run_until(&mut scene.shell, "closed by Esc", |k, s| k.no_panel(s, None));
    scene.until("the Widget closed", |seen| {
        widget(seen).filter(|button| !button.expanded)
    });

    // a second click, the pointer's, closes it
    scene.seen.click(&timer);
    scene
        .koema_comp
        .run_until(&mut scene.shell, "open again", |k, s| {
            k.panel_with_the_keyboard(s)
        });
    let (x, y, width, height) = scene.seen.extents(&timer);
    let on_widget = (
        f64::from(bar.loc.x + x + width / 2),
        f64::from(bar.loc.y + y + height / 2),
    );
    scene.koema_comp.press_and_release(on_widget);
    scene
        .koema_comp
        .run_until(&mut scene.shell, "closed by a second click", |k, s| {
            k.no_panel(s, None)
        });

    // another Widget's Painel takes its place
    scene.seen.click(&timer);
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the timer's Painel", |k, s| {
            k.panel_with_the_keyboard(s)
        });
    scene.seen.click(&quick);
    scene.until("the Ajustes rápidos instead", |seen| {
        let screen = seen.screen();
        (!screen
            .window("Ajustes rápidos do monitor headless-1")
            .nodes()
            .is_empty()
            && screen.window(PAINEL).nodes().is_empty())
        .then_some(())
    });
}

/// The Painel is as high on one tab as on another, with nothing going and with a timer counting,
/// so that it does not jump when a person changes tab.
#[test]
fn the_painel_is_as_high_on_every_tab_with_nothing_going_and_with_a_timer_counting() {
    let mut scene = Scene::start("timer-altura", "\"timer\", \"quick_settings\"");
    scene.open();
    let height = |scene: &mut Scene| {
        scene.a_while(Duration::from_millis(400));
        scene
            .koema_comp
            .run_until(&mut scene.shell, "the Painel", |k, s| {
                k.panel_with_the_keyboard(s)
            })
            .geometry
            .size
            .h
    };
    let first = height(&mut scene);
    assert!(first >= 200, "a Painel with its content: {first}");
    for tab in ["Cronômetro", "Pomodoro", "Timer"] {
        scene.tab(tab);
        assert_eq!(height(&mut scene), first, "the {tab} tab, with nothing going");
    }
    scene.press("Iniciar");
    for tab in ["Cronômetro", "Pomodoro", "Timer"] {
        scene.tab(tab);
        assert_eq!(
            height(&mut scene),
            first,
            "the {tab} tab, with the timer counting"
        );
    }
    // the one place it grows, and the proof that what is measured is the height
    scene.tab("Pomodoro");
    scene.press("Ajustar tempos");
    assert!(height(&mut scene) > first, "the times of the Pomodoro, open");
}
