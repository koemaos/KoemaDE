//! A timer, a stopwatch and a Pomodoro going in the real Shell: counting by the second, pausing,
//! ending with an Aviso, the clock moved a long way (a machine that slept), the middle click, the
//! keyboard, the times of the Pomodoro kept in `timer.toml`, and the Widget's width.

use super::*;

/// Whether the Shell holds an alarm that is set. A descriptor that rang a moment ago and is
/// being set again also reads as not set, so a test that wants "set" waits for it, and one that
/// wants "off" reads it over a while.
fn armed(pid: u32) -> bool {
    boot_alarms(pid)
        .iter()
        .any(|&(seconds, nanos)| seconds + nanos > 0)
}

/// "mm:ss" or "h:mm:ss" as seconds.
fn seconds_of(text: &str) -> u64 {
    text.split(':')
        .fold(0, |total, part| total * 60 + part.parse::<u64>().unwrap())
}

/// The alarm is off for as long as a few readings over most of a second say so.
fn assert_off(scene: &mut Scene, what: &str) {
    let pid = scene.pid();
    for _ in 0..4 {
        assert!(!armed(pid), "{what}: an alarm is set");
        scene.a_while(Duration::from_millis(350));
    }
}

fn description(scene: &Scene) -> String {
    let widget = widget(&scene.seen).expect("the Widget");
    scene.seen.description(&widget)
}

/// The Aviso with `title`, which names its app as the Galeria de Widgets names the Widget.
fn aviso(seen: &Seen, title: &str) -> seen::Screen {
    seen.screen().window(&format!("Timer e cronômetro: {title}"))
}

/// A timer of one minute counts by the second, by itself: the text goes down one at a time with
/// no program of the test moving anything, and the alarm is set while it does. Paused, the text
/// stays and the alarm is off; continued, it goes again; at its end the Shell tells it with an
/// Aviso that offers a minute more, the Widget reads 00:00 and the alarm is off.
#[test]
fn a_timer_counts_by_the_second_pauses_continues_and_ends_with_an_aviso_that_offers_a_minute_more() {
    let mut scene = Scene::start("timer-conta", "\"timer\"");
    let pid = scene.pid();
    scene.open();
    scene.press("1 minuto");
    scene.press("Iniciar");
    let first = scene.until("the time on the Widget", time);
    assert!(matches!(first.as_str(), "01:00" | "00:59"), "{first}");
    scene.until("the alarm set", |_| armed(pid).then_some(()));
    assert_eq!(description(&scene).split(':').next(), Some("Timer"));

    // it goes down by itself, one second at a time
    let mut counted = vec![seconds_of(&first)];
    while counted.len() < 4 {
        let last = *counted.last().unwrap();
        let next = scene.until("the next second", |seen| {
            time(seen).filter(|text| seconds_of(text) != last)
        });
        counted.push(seconds_of(&next));
    }
    for pair in counted.windows(2) {
        assert_eq!(pair[0] - pair[1], 1, "second by second: {counted:?}");
    }

    // paused: the same time, said paused, and nothing set to ring
    scene.press("Pausar");
    scene.until("paused", |seen| {
        widget(seen).filter(|w| seen.description(w).contains("pausado"))
    });
    let frozen = time(&scene.seen).expect("the time stays");
    scene.a_while(Duration::from_millis(1500));
    assert_eq!(time(&scene.seen), Some(frozen.clone()));
    assert_off(&mut scene, "paused");

    // continued: it goes again
    scene.press("Continuar");
    scene.until("going again", |seen| time(seen).filter(|text| *text != frozen));
    scene.until("the alarm set again", |_| armed(pid).then_some(()));

    // the clock goes past its end: the Shell tells it. The Painel is open, and the Aviso gives way
    // to it, its time held, until it closes
    scene.skew(61_000);
    scene.until("the time at its end", |seen| {
        time(seen).filter(|text| text == "00:00")
    });
    assert!(
        description(&scene).contains("terminado"),
        "{}",
        description(&scene)
    );
    assert_off(&mut scene, "ended");
    scene.a_while(Duration::from_millis(500));
    assert_eq!(
        scene.koema_comp.avisos().len(),
        0,
        "the Aviso waits for the Painel to close"
    );
    scene.type_key(KEY_ESC);
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the Painel gone", |k, s| k.no_panel(s, None));
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the Aviso", |k, _| k.avisos_when(1));
    scene.until("what the Aviso says", |seen| {
        aviso(seen, "Timer encerrado")
            .says("Tempo esgotado: 01:00")
            .then_some(())
    });

    // the Aviso's button gives a minute more
    let more = scene.until("the Aviso's button", |seen| {
        aviso(seen, "Timer encerrado")
            .find("button", "Mais 1 minuto")
            .cloned()
    });
    scene.seen.click(&more);
    let again = scene.until("a minute again", |seen| time(seen).filter(|text| text != "00:00"));
    assert!(matches!(again.as_str(), "01:00" | "00:59"), "{again}");
    scene.until("the alarm set for the minute", |_| armed(pid).then_some(()));
}

/// The stopwatch counts up, and the clock that goes a long way (a machine that slept) shows in
/// it; "Zerar" puts the Widget back to the icon alone and the alarm off. The tab of what is
/// going is marked, and going to another tab stops nothing.
#[test]
fn a_stopwatch_counts_up_through_a_long_jump_of_the_clock_and_a_tab_switch_stops_nothing() {
    let mut scene = Scene::start("timer-cronometro", "\"timer\"");
    let pid = scene.pid();
    scene.open();
    scene.tab("Cronômetro");
    scene.press("Iniciar");
    let first = scene.until("the time", time);
    assert!(matches!(first.as_str(), "00:00" | "00:01"), "{first}");
    scene.until("the alarm", |_| armed(pid).then_some(()));
    // the machine slept ten minutes
    scene.skew(600_000);
    let after = scene.until("the time after the jump", |seen| {
        time(seen).filter(|text| seconds_of(text) >= 600)
    });
    assert!(seconds_of(&after) < 604, "{after}");
    // another tab: the Widget still counts, and the stopwatch's tab says it is going
    scene.tab("Timer");
    scene.until("the stopwatch's tab marked", |seen| {
        painel(seen)
            .all("toggle button")
            .into_iter()
            .any(|tab| tab.name == "Cronômetro, em andamento")
            .then_some(())
    });
    assert!(time(&scene.seen).is_some_and(|text| seconds_of(&text) >= 600));
    assert!(
        armed(pid) || {
            scene.a_while(Duration::from_millis(300));
            armed(pid)
        }
    );
    scene.tab("Cronômetro");
    scene.press("Zerar");
    scene.until("the icon alone", |seen| time(seen).is_none().then_some(()));
    assert_off(&mut scene, "reset");
}

/// A Pomodoro goes from focus to break by itself and tells each change with an Aviso; the break's
/// Aviso offers to skip it; the times are kept in `timer.toml` when they are set, and what the
/// person types in a field is what counts.
/// Whether `text` is the time of a focus of 50 minutes in its first ten seconds: a loaded machine
/// reads it a few seconds after the press, with the timer counting on.
fn just_started_50(text: &str) -> bool {
    text == "50:00"
        || text
            .strip_prefix("49:5")
            .is_some_and(|seconds| seconds.len() == 1)
}

/// Whether `text`, a time as "MM:SS", is within the first 40 seconds of a phase of `minutes`: a
/// loaded machine reads it seconds after the phase began, with the timer counting on, and a window
/// of a few seconds is one it never sees.
fn just_began(text: &str, minutes: u32) -> bool {
    let Some((m, s)) = text.split_once(':') else {
        return false;
    };
    let (Ok(m), Ok(s)) = (m.parse::<u32>(), s.parse::<u32>()) else {
        return false;
    };
    let left = m * 60 + s;
    ((minutes * 60).saturating_sub(40)..=minutes * 60).contains(&left)
}

#[test]
fn a_pomodoro_changes_phase_with_an_aviso_and_keeps_the_times_set_in_its_file() {
    let mut scene = Scene::start("timer-pomodoro", "\"timer\"");
    let config = scene.runtime_dir.join("config/koema/timer.toml");
    scene.open();
    scene.tab("Pomodoro");
    scene.until("the first focus", |seen| {
        painel(seen).says("Foco, 1 de 4").then_some(())
    });
    // the times, set under "Ajustar tempos": 50 minutes of focus, typed
    scene.press("Ajustar tempos");
    scene.until("the fields", |seen| {
        painel(seen).find("spin button", "Foco").map(|_| ())
    });
    scene.focus("spin button", "Foco");
    scene.koema_comp.chord(&[KEY_LEFTCTRL, KEY_A]);
    scene.type_key(KEY_5);
    scene.type_key(KEY_0);
    scene.type_key(KEY_TAB);
    let deadline = Instant::now() + Duration::from_secs(10);
    while !std::fs::read_to_string(&config).is_ok_and(|text| text.contains("focus = 50")) {
        assert!(
            Instant::now() < deadline,
            "the file: {:?}",
            std::fs::read_to_string(&config)
        );
        scene.a_while(Duration::from_millis(100));
    }
    let text = std::fs::read_to_string(&config).unwrap();
    assert!(!text.contains("short_break"), "only what differs: {text}");
    scene.until("the time of the new focus", |seen| {
        painel(seen).says("50:00").then_some(())
    });

    // started, it counts the new time; its first focus ends and the break begins with an Aviso
    scene.press("Iniciar");
    let first = scene.until("the time", time);
    assert!(just_started_50(&first), "{first}");
    assert!(
        description(&scene).starts_with("Pomodoro, Foco, 1 de 4"),
        "{}",
        description(&scene)
    );
    scene.skew(50 * 60 * 1000 + 200);
    scene.until("the break's time", |seen| {
        time(seen).filter(|text| just_began(text, 5))
    });
    assert!(
        description(&scene).starts_with("Pomodoro, Pausa curta"),
        "{}",
        description(&scene)
    );
    scene.until("the Painel's line", |seen| {
        painel(seen).says("Pausa curta").then_some(())
    });
    // the Painel is open, and the break's Aviso waits for it to close
    scene.a_while(Duration::from_millis(500));
    assert_eq!(
        scene.koema_comp.avisos().len(),
        0,
        "the Aviso waits for the Painel to close"
    );
    scene.type_key(KEY_ESC);
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the Painel gone", |k, s| k.no_panel(s, None));
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the Aviso", |k, _| k.avisos_when(1));
    scene.until("the break's Aviso", |seen| {
        aviso(seen, "Pausa curta")
            .says("Foco concluído. Descanse 5 min.")
            .then_some(())
    });
    // the Aviso's button skips the break: back to a focus, whole
    let skip = scene.until("the Aviso's button", |seen| {
        aviso(seen, "Pausa curta")
            .find("button", "Pular a pausa")
            .cloned()
    });
    scene.seen.click(&skip);
    scene.open();
    scene.until("the second focus", |seen| {
        painel(seen)
            .says("Foco, 2 de 4")
            .then_some(())
            .filter(|_| time(seen).is_some_and(|text| just_started_50(&text)))
    });
    // "Pular fase" does it from the Painel; "Zerar" goes back to the first focus
    scene.press("Pular fase");
    scene.until("a break by the button", |seen| {
        painel(seen).says("Pausa curta").then_some(())
    });
    scene.press("Zerar");
    scene.until("the first focus again", |seen| {
        painel(seen).says("Foco, 1 de 4").then_some(())
    });
    scene.until("the icon alone", |seen| time(seen).is_none().then_some(()));
}

/// Where the middle of the Widget is on the screen, read once the Ilha has stopped changing. The bar
/// is centred on the screen and its width follows what the Widgets show (the time appears on this
/// one), so where the bar is and where the Widget is in it are read together, and again a little
/// later, until the two readings are the same: one click then lands where the Widget is. The time
/// is waited for first: a Shell that has not yet drawn it would show the same old layout twice.
fn middle_of_the_widget(scene: &mut Scene) -> (f64, f64) {
    scene.until("the time on the Widget", |seen| time(seen).map(|_| ()));
    let mut before = None;
    for _ in 0..50 {
        let bar = scene
            .koema_comp
            .run_until(&mut scene.shell, "the bar", |k, s| k.islands(s, 1))[0][0]
            .geometry;
        let button = scene.until("the Widget", widget);
        let (x, y, width, height) = scene.seen.extents(&button);
        let middle = (
            f64::from(bar.loc.x + x + width / 2),
            f64::from(bar.loc.y + y + height / 2),
        );
        if before == Some(middle) {
            return middle;
        }
        before = Some(middle);
        scene.a_while(Duration::from_millis(200));
    }
    panic!("the Widget never stopped moving");
}

/// The middle button pauses what the Widget shows and a second one continues it.
#[test]
fn the_middle_button_pauses_and_continues_what_the_widget_shows() {
    let mut scene = Scene::start("timer-meio", "\"timer\"");
    scene.open();
    scene.press("5 minutos");
    scene.press("Iniciar");
    scene.type_key(KEY_ESC);
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the Painel gone", |k, s| k.no_panel(s, None));
    let on_widget = middle_of_the_widget(&mut scene);
    scene.koema_comp.press_and_release_button(on_widget, BTN_MIDDLE);
    scene.until(
        &format!("paused by the middle button clicked at {on_widget:?}"),
        |seen| widget(seen).filter(|w| seen.description(w).contains("pausado")),
    );
    // no Painel opened by it
    scene
        .koema_comp
        .run_until(&mut scene.shell, "still no Painel", |k, s| k.no_panel(s, None));
    let frozen = time(&scene.seen);
    scene.a_while(Duration::from_millis(1300));
    assert_eq!(time(&scene.seen), frozen);
    let on_widget = middle_of_the_widget(&mut scene);
    scene.koema_comp.press_and_release_button(on_widget, BTN_MIDDLE);
    scene.until(
        &format!("going again by the middle button clicked at {on_widget:?}"),
        |seen| widget(seen).filter(|w| !seen.description(w).contains("pausado")),
    );
}

/// The keyboard does all of it: Tab to the main button, Space starts, Space pauses, and the
/// button that has the keyboard says it.
#[test]
fn the_keyboard_starts_and_pauses_with_space_and_shows_where_it_is() {
    let mut scene = Scene::start("timer-teclado", "\"timer\"");
    scene.open();
    scene.focus("button", "Iniciar");
    scene.type_key(KEY_SPACE);
    scene.until("started by Space", |seen| {
        painel(seen).find("button", "Pausar").map(|_| ())
    });
    scene.until("the Widget counts", |seen| time(seen).map(|_| ()));
    // the button that was pressed has the keyboard still, and is now the pause
    assert!(
        painel(&scene.seen)
            .find("button", "Pausar")
            .is_some_and(|button| button.focused)
    );
    scene.type_key(KEY_SPACE);
    scene.until("paused by Space", |seen| {
        painel(seen).find("button", "Continuar").map(|_| ())
    });
    scene.type_key(KEY_ENTER);
    scene.until("continued by Enter", |seen| {
        painel(seen).find("button", "Pausar").map(|_| ())
    });
}

/// The Widget does not tremble: whatever the digits, its width is the same, and it only grows
/// when the time gets an hour.
#[test]
fn the_widget_keeps_its_width_whatever_the_digits_are() {
    let mut scene = Scene::start("timer-largura", "\"timer\"");
    scene.open();
    scene.press("30 minutos");
    scene.press("Iniciar");
    let started = Instant::now();
    scene.type_key(KEY_ESC);
    let mut widths = Vec::new();
    // each time is asked for as the minutes and seconds left, give or take what the real clock
    // took since the start
    for left in [
        29 * 60 + 11,
        21 * 60 + 8,
        18 * 60 + 18,
        10 * 60 + 1,
        9 * 60 + 59,
        7 * 60 + 47,
        71,
    ] {
        let real = started.elapsed().as_millis() as u64;
        scene.skew((30 * 60 - left) * 1000 - real);
        let text = scene.until("the time", |seen| {
            time(seen).filter(|text| seconds_of(text).abs_diff(left) <= 3)
        });
        let button = widget(&scene.seen).unwrap();
        let (_, _, width, _) = scene.seen.extents(&button);
        widths.push((text, width));
    }
    let first = widths[0].1;
    assert!(
        widths.iter().all(|(_, width)| *width == first),
        "the same width for every time: {widths:?}"
    );
}

/// A file with an error says so and the usual times hold; a change made in the Painel does not
/// write over the file that has the error.
#[test]
fn a_timer_file_with_an_error_is_told_the_usual_times_hold_and_the_file_is_not_written_over() {
    const BROKEN: &str = "[pomodoro\nfocus = 50\n";
    let mut scene = Scene::start_with("timer-arquivo", "\"timer\"", |runtime_dir| {
        std::fs::write(runtime_dir.join("config/koema/timer.toml"), BROKEN).unwrap();
    });
    let file = scene.runtime_dir.join("config/koema/timer.toml");
    scene.until("the faixa de erros says which file", |seen| {
        let screen = seen.screen();
        screen
            .names("label")
            .into_iter()
            .any(|text| text.contains("timer.toml"))
            .then_some(())
    });
    scene.open();
    scene.tab("Pomodoro");
    scene.until("the usual focus", |seen| painel(seen).says("25:00").then_some(()));
    // a time changed in the Painel is used, and the file stays as it was
    scene.press("Ajustar tempos");
    scene.focus("spin button", "Pausa curta");
    scene.type_key(KEY_UP);
    scene.until("the field one up", |seen| {
        let field = painel(seen).find("spin button", "Pausa curta").cloned()?;
        (seen.value(&field) == 6.0).then_some(())
    });
    scene.a_while(Duration::from_millis(500));
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        BROKEN,
        "never written over"
    );
}
