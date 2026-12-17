//! The look of the Barra de Tarefas, asserted on the pixels the real shell draws and on what its
//! accessibility tree says: the Marcador de aplicativo aberto of each kind of icon, how it changes,
//! the strip that shows the desktop, which is not seen at rest, and the Painéis the bar opens, which
//! float off the monitor's edges and keep the keyboard's ring.

use super::*;

const ACCENT: [u8; 3] = [106, 174, 240];
const SECONDARY: [u8; 3] = [169, 178, 191];
const BAR_NAME: &str = "Barra de Tarefas do monitor headless-1";

/// How many pixels of row `y` of `rgba`, a picture `width` wide, from `from` to `to` are `colour`,
/// give or take 12 in each channel (the mark's ends are rounded and soft).
fn pixels_of(rgba: &[u8], width: i32, y: i32, (from, to): (i32, i32), colour: [u8; 3]) -> i32 {
    (from..to)
        .filter(|&x| {
            let at = ((y * width + x) * 4) as usize;
            (0..3).all(|c| (i32::from(rgba[at + c]) - i32::from(colour[c])).abs() <= 12)
        })
        .count() as i32
}

/// How many pixels of row `y`, from `from` to `to`, are bright, whatever their colour: the mark on
/// its way from one colour to the other, over the dark bar.
fn bright_pixels(rgba: &[u8], width: i32, y: i32, (from, to): (i32, i32)) -> i32 {
    (from..to)
        .filter(|&x| {
            let at = ((y * width + x) * 4) as usize;
            (0..3).map(|c| i32::from(rgba[at + c])).sum::<i32>() > 300
        })
        .count() as i32
}

/// How different, in all three channels summed, the average of the pixels of column `x` is from the
/// average of the pixels of column `other`, over rows `from` to `to`.
fn columns_differ(rgba: &[u8], width: i32, (x, other): (i32, i32), (from, to): (i32, i32)) -> i32 {
    let average = |x: i32| -> [i32; 3] {
        let mut sum = [0; 3];
        for y in from..to {
            let at = ((y * width + x) * 4) as usize;
            for c in 0..3 {
                sum[c] += i32::from(rgba[at + c]);
            }
        }
        sum.map(|s| s / (to - from))
    };
    let (a, b) = (average(x), average(other));
    (0..3).map(|c| (a[c] - b[c]).abs()).sum()
}

/// The marker of the icon `name` as the picture shows it: the width of the longest run of
/// `colour` in the three rows the mark is drawn on, right above the icon's button's bottom.
fn marker_width(
    seen: &Seen,
    rgba: &[u8],
    size: (i32, i32),
    name: &str,
    colour: Option<[u8; 3]>,
) -> Option<i32> {
    let bar = seen.screen().window(BAR_NAME);
    let (x, y, w, h) = seen.place(bar.find("button", name)?)?;
    let top = size.1 - BAR;
    // 3 px high, 3 px above the target's bottom, and 2 px in from the sides, clear of the line the
    // target of the app in front has round it
    Some(
        (h - 6..h - 3)
            .map(|row| match colour {
                Some(colour) => pixels_of(rgba, size.0, top + y + row, (x + 2, x + w - 2), colour),
                None => bright_pixels(rgba, size.0, top + y + row, (x + 2, x + w - 2)),
            })
            .max()
            .unwrap(),
    )
}

/// The icons of three kinds of apps, and a pinned one with no window: the one in front has the
/// long mark in the accent, the ones behind the short one in the secondary text, one with several
/// windows a little longer, and the pinned one with none; a screen reader is told each state.
#[test]
fn the_marcador_de_aplicativo_aberto_is_long_and_in_the_accent_in_front_short_behind_and_gone_without_a_window()
 {
    let runtime_dir = runtime_dir("marcador");
    for app in ["Primeiro", "Segundo", "Terceiro", "Quarto"] {
        install_app(&runtime_dir, app, app);
    }
    pin(
        &runtime_dir,
        &[
            "org.koemaos.Primeiro.desktop",
            "org.koemaos.Segundo.desktop",
            "org.koemaos.Terceiro.desktop",
            "org.koemaos.Quarto.desktop",
        ],
    );
    let seen = Seen::start("shell-marcador");
    let mut koema_comp = KoemaComp::new();
    let size = (1280, 720);
    let output = koema_comp.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    // the third app has two windows, which opened first; the second app's window is the last
    let _windows: Vec<_> = [
        ("Terceiro", "a"),
        ("Terceiro", "b"),
        ("Primeiro", "a"),
        ("Segundo", "a"),
    ]
    .map(|(app, title)| TestWindow::open(&mut koema_comp, &mut shell, &format!("org.koemaos.{app}"), title))
    .into();
    let mut screen = camera::Screen::new(&output);

    // each icon's marker, once the transitions end: (name, colour, how wide)
    let wanted = [
        ("Primeiro", SECONDARY, 8),
        ("Segundo", ACCENT, 16),
        ("Terceiro", SECONDARY, 12),
    ];
    let deadline = Instant::now() + TIMEOUT;
    let widths = loop {
        koema_comp.turn(&mut shell);
        let rgba = screen.frame(&mut koema_comp.state, false);
        let widths: Vec<Option<i32>> = wanted
            .iter()
            .map(|(name, colour, _)| marker_width(&seen, &rgba, size, name, Some(*colour)))
            .collect();
        // the first two pixels of a mark's ends are rounded off: a pixel or two short
        let settled = wanted
            .iter()
            .zip(&widths)
            .all(|((_, _, wide), width)| width.is_some_and(|width| (wide - 3..=*wide).contains(&width)));
        if settled {
            // the pinned one with no window has neither mark
            for colour in [ACCENT, SECONDARY] {
                assert_eq!(
                    marker_width(&seen, &rgba, size, "Quarto", Some(colour)),
                    Some(0),
                    "{colour:?}"
                );
            }
            break widths;
        }
        assert!(
            Instant::now() < deadline,
            "the markers: {widths:?} for {wanted:?}"
        );
        thread::sleep(Duration::from_millis(5));
    };
    assert!(
        widths[1] > widths[2] && widths[2] > widths[0],
        "{widths:?}: in front longer than several, longer than one"
    );

    // what a screen reader says after the name
    let bar = seen.screen().window(BAR_NAME);
    let said = |name: &str| seen.description(bar.find("button", name).unwrap());
    assert_eq!(said("Segundo"), "Em foco");
    assert_eq!(said("Primeiro"), "Aberto");
    assert_eq!(said("Terceiro"), "Aberto");
    assert_eq!(said("Quarto"), "", "a pinned app with no window");
}

/// A click on the app behind brings it to the front: its mark grows to the long one and the
/// other's shrinks, by transitions that pass through the widths between, and not at all with
/// "Menos movimento".
#[test]
fn the_marcador_changes_by_a_transition_and_by_none_with_menos_movimento() {
    for reduced in [false, true] {
        let runtime_dir = runtime_dir(if reduced {
            "marcador-menos"
        } else {
            "marcador-muda"
        });
        for app in ["Primeiro", "Segundo"] {
            install_app(&runtime_dir, app, app);
        }
        pin(
            &runtime_dir,
            &["org.koemaos.Primeiro.desktop", "org.koemaos.Segundo.desktop"],
        );
        if reduced {
            std::fs::write(
                runtime_dir.join("config/koema/appearance.toml"),
                "[accessibility]\nreduce_motion = true\n",
            )
            .unwrap();
        }
        let seen = Seen::start(if reduced {
            "shell-marcador-menos"
        } else {
            "shell-marcador-muda"
        });
        let mut koema_comp = KoemaComp::new();
        let size = (1280, 720);
        let output = koema_comp.add_monitor("1", size);
        koema_comp.state.load_config(&runtime_dir.join("config/koema"));
        let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
        koema_comp.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
        let _windows: Vec<_> = ["Primeiro", "Segundo"]
            .map(|app| {
                TestWindow::open(
                    &mut koema_comp,
                    &mut shell,
                    &format!("org.koemaos.{app}"),
                    "janela",
                )
            })
            .into();
        let mut screen = camera::Screen::new(&output);
        let width_of = |koema_comp: &mut KoemaComp, screen: &mut camera::Screen, name: &str, colour| {
            let rgba = screen.frame(&mut koema_comp.state, false);
            marker_width(&seen, &rgba, size, name, colour)
        };
        // the second app is in front, the first behind: wait for both marks to be at rest
        let deadline = Instant::now() + TIMEOUT;
        loop {
            koema_comp.turn(&mut shell);
            let (front, behind) = (
                width_of(&mut koema_comp, &mut screen, "Segundo", None),
                width_of(&mut koema_comp, &mut screen, "Primeiro", None),
            );
            if front.is_some_and(|w| w >= 13) && behind.is_some_and(|w| (5..=8).contains(&w)) {
                break;
            }
            assert!(Instant::now() < deadline, "at rest: {front:?} {behind:?}");
            thread::sleep(Duration::from_millis(5));
        }
        // a click on the first app's icon
        let bar = seen.screen().window(BAR_NAME);
        let (x, y, w, h) = seen.place(bar.find("button", "Primeiro").unwrap()).unwrap();
        koema_comp.press_and_release((f64::from(x + w / 2), f64::from(size.1 - BAR + y + h / 2)));
        // the first's mark grows to the long one in the accent; every width it passes through
        let mut seen_widths = std::collections::BTreeSet::new();
        let until = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < until {
            koema_comp.turn(&mut shell);
            if let Some(width) = width_of(&mut koema_comp, &mut screen, "Primeiro", None) {
                seen_widths.insert(width);
            }
            thread::sleep(Duration::from_millis(4));
        }
        let longest = *seen_widths.iter().max().unwrap();
        assert!(longest >= 13, "it became the long mark: {seen_widths:?}");
        let between = seen_widths
            .iter()
            .filter(|&&width| (10..=14).contains(&width))
            .count();
        match reduced {
            // some frames drew it on its way
            false => assert!(
                between >= 1,
                "a transition passes widths between: {seen_widths:?}"
            ),
            true => assert_eq!(between, 0, "no transition with Menos movimento: {seen_widths:?}"),
        }
    }
}

/// How many pixels of `rect` differ between two pictures `width` wide by more than 24 in a channel.
fn changed(before: &[u8], after: &[u8], width: i32, rect: Rectangle<i32, Logical>) -> usize {
    let mut n = 0;
    for y in rect.loc.y..rect.loc.y + rect.size.h {
        for x in rect.loc.x..rect.loc.x + rect.size.w {
            let at = ((y * width + x) * 4) as usize;
            n += usize::from((0..3).any(|c| before[at + c].abs_diff(after[at + c]) > 24));
        }
    }
    n
}

/// The Painéis the bar opens (the calendar, the Ajustes rápidos) float: 12 px off the monitor's
/// edges, and 12 px above the bar, as the Painéis of the Ilha and the Menu Iniciar do; and the
/// ring of the keyboard stays on what has it, as long as the keyboard is there and not only for
/// the 3 s GTK gives it.
#[test]
fn the_barras_painels_float_12_px_off_the_edges_and_keep_the_keyboards_ring() {
    const KEY_ESC: u32 = 1;
    const KEY_TAB: u32 = 15;
    let runtime_dir = runtime_dir("paineis-da-barra");
    pin(&runtime_dir, &[]);
    let seen = Seen::start("shell-paineis-da-barra");
    let mut koema_comp = KoemaComp::new();
    // narrow, for both Painéis to meet an edge (the calendar is 624 px wide and 12 px off each edge)
    let size = (720, 480);
    let output = koema_comp.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let middle = |name: &dyn Fn(&str) -> bool| {
        let bar = seen.screen().window(BAR_NAME);
        let button = bar.all("button").into_iter().find(|button| name(&button.name))?;
        let (x, y, w, h) = seen.place(button)?;
        Some((
            f64::from(x) + f64::from(w) / 2.0,
            f64::from(size.1 - BAR + y) + f64::from(h) / 2.0,
        ))
    };
    /// What a button's name says of which one it is.
    type Finds = Box<dyn Fn(&str) -> bool>;
    let buttons: [(&str, Finds); 2] = [
        ("the Ajustes rápidos", Box::new(|name| name == "Ajustes rápidos")),
        (
            "the calendar",
            Box::new(|name| name.contains(':') && name.contains('\n')),
        ),
    ];
    let mut panels = Vec::new();
    for (what, finds) in &buttons {
        let at = koema_comp.run_until(&mut shell, what, |_, _| middle(finds.as_ref()));
        koema_comp.press_and_release(at);
        let panel = koema_comp.run_until(&mut shell, what, |k, s| k.panel_with_the_keyboard(s));
        let Rectangle {
            loc,
            size: panel_size,
        } = panel.geometry;
        assert!(loc.x >= 12, "{what}: 12 px from the left edge: {loc:?}");
        assert!(
            loc.x + panel_size.w <= size.0 - 12,
            "{what}: 12 px from the right edge: {loc:?} {panel_size:?}"
        );
        assert_eq!(
            loc.y + panel_size.h,
            size.1 - BAR - 12,
            "{what}: 12 px above the bar"
        );
        panels.push((what, panel.geometry));
        koema_comp.type_key(KEY_ESC);
        koema_comp.run_until(&mut shell, "Esc closes it", |k, s| k.no_panel(s, None));
    }
    // the calendar, by the clock at the right end of a narrow monitor, meets the edge exactly
    let calendar = panels[1].1;
    assert_eq!(
        calendar.loc.x + calendar.size.w,
        size.0 - 12,
        "against the right edge, 12 px off it"
    );

    // the keyboard on the calendar: Tab puts a ring somewhere, and it is still there 4 s later
    let mut screen = camera::Screen::new(&output);
    let at = koema_comp.run_until(&mut shell, "the clock", |_, _| middle(buttons[1].1.as_ref()));
    koema_comp.press_and_release(at);
    koema_comp.run_until(&mut shell, "the calendar", |k, s| k.panel_with_the_keyboard(s));
    let wait = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, screen: &mut camera::Screen, ms| {
        let until = Instant::now() + Duration::from_millis(ms);
        let mut last = screen.frame(&mut koema_comp.state, false);
        while Instant::now() < until {
            koema_comp.turn(shell);
            last = screen.frame(&mut koema_comp.state, false);
            thread::sleep(Duration::from_millis(10));
        }
        last
    };
    let before = wait(&mut koema_comp, &mut shell, &mut screen, 700);
    koema_comp.type_key(KEY_TAB);
    let soon = wait(&mut koema_comp, &mut shell, &mut screen, 700);
    let ring = changed(&before, &soon, size.0, calendar);
    assert!(
        ring > 30,
        "Tab puts the ring on a control of the calendar: {ring} pixels"
    );
    let later = wait(&mut koema_comp, &mut shell, &mut screen, 4500);
    let kept = changed(&before, &later, size.0, calendar);
    assert!(
        kept * 2 >= ring,
        "the ring is still there after 4 s: {ring} pixels at first, {kept} later"
    );
}

/// The strip at the bar's edge is not drawn at rest, though its target is there; with the pointer on
/// it, it shows.
#[test]
fn the_show_desktop_strip_is_not_drawn_at_rest_and_shows_with_the_pointer_on_it() {
    let runtime_dir = runtime_dir("faixa-invisivel");
    pin(&runtime_dir, &[]);
    let mut koema_comp = KoemaComp::new();
    let size = (1280, 720);
    let output = koema_comp.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koema_comp.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let mut screen = camera::Screen::new(&output);
    let rows = (size.1 - BAR + 8, size.1 - 8);
    // the strip's left edge, where its line would be, and the bar a little to the left of it
    let columns = (size.0 - 8, size.0 - 12);
    let mut differ = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor| {
        koema_comp.turn(shell);
        let rgba = screen.frame(&mut koema_comp.state, false);
        columns_differ(&rgba, size.0, columns, rows)
    };
    let time = koema_comp.time();
    koema_comp.state.pointer_motion((640.0, 300.0).into(), time);
    let until = Instant::now() + Duration::from_millis(800);
    while Instant::now() < until {
        let at_rest = differ(&mut koema_comp, &mut shell);
        assert!(at_rest < 12, "nothing marks the strip at rest: {at_rest}");
        thread::sleep(Duration::from_millis(10));
    }
    let time = koema_comp.time();
    koema_comp
        .state
        .pointer_motion(((size.0 - 3) as f64, (size.1 - 26) as f64).into(), time);
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let on_it = differ(&mut koema_comp, &mut shell);
        if on_it > 40 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the strip shows with the pointer on it: {on_it}"
        );
        thread::sleep(Duration::from_millis(10));
    }
    // with the pointer away and the keyboard on the strip (Mod+B, then End to the last item) it shows
    // again: first it is gone from the pointer's leaving
    let time = koema_comp.time();
    koema_comp.state.pointer_motion((640.0, 300.0).into(), time);
    let deadline = Instant::now() + TIMEOUT;
    while differ(&mut koema_comp, &mut shell) >= 12 {
        assert!(Instant::now() < deadline, "the strip fades out");
        thread::sleep(Duration::from_millis(10));
    }
    koema_comp.chord(&[56, 48]); // Alt + B
    koema_comp.run_until(&mut shell, "the bar has the keyboard", |k, s| {
        k.taskbar_with_the_keyboard(s)
    });
    koema_comp.type_key(107); // End
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let focused = differ(&mut koema_comp, &mut shell);
        if focused > 40 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the strip shows with the keyboard on it: {focused}"
        );
        thread::sleep(Duration::from_millis(10));
    }
    koema_comp.type_key(1); // Esc
    koema_comp.run_until(&mut shell, "Esc gives the keyboard back", |k, s| {
        k.taskbar_with_the_keyboard(s).is_none().then_some(())
    });

    // and the corner still shows the desktop
    let window = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.TestApp", "Janela");
    let element = koema_comp.state.space.elements().next().unwrap().clone();
    koema_comp.click_until(
        &mut shell,
        ((size.0 - 1) as f64, (size.1 - 1) as f64),
        "the desktop shown",
        |k| k.state.is_minimized(&element),
    );
    drop(window);
}

const WARNING: [u8; 3] = [232, 181, 90];

/// How much light the pixel at (`x`, `y`) of `rgba`, a picture `width` wide, has: the sum of its
/// three channels.
fn light_of(rgba: &[u8], width: i32, (x, y): (i32, i32)) -> i32 {
    let at = ((y * width + x) * 4) as usize;
    (0..3).map(|c| i32::from(rgba[at + c])).sum()
}

/// What the pixels of an icon's target were at each turn of a blink: when, the light of the second
/// pixel of its line, the light of its plate, and the length of its mark.
type Sample = (Instant, i32, i32, i32);

/// The least and the most of what `of` takes from `samples`.
fn range(samples: &[Sample], of: impl Fn(&Sample) -> i32) -> (i32, i32) {
    let values: Vec<i32> = samples.iter().map(of).collect();
    (*values.iter().min().unwrap(), *values.iter().max().unwrap())
}

/// An app that asks for attention without the focus gets its icon lit: its screen reader says so,
/// its mark is in the warning colour, and the line round its target and its mark light up and
/// down three times, by a CSS animation and not at all with "Menos movimento", and then rest;
/// the plate of the target does not blink. The request ends when the window gets the focus: the
/// mark goes back to the accent.
#[test]
fn an_app_that_asks_for_attention_is_lit_blinks_three_times_not_with_menos_movimento_and_stops_with_the_focus()
 {
    // (the folder, `appearance.toml`, whether the target blinks): "Menos movimento" and the level
    // none of `[motion]` stop it, as GTK stops every animation of its CSS; the level reduced, which
    // only takes the bounce of a Painel, leaves it
    for (name, appearance, blinks) in [
        ("atencao", "", true),
        ("atencao-menos", "[accessibility]\nreduce_motion = true\n", false),
        ("atencao-nenhuma", "[motion]\nlevel = \"none\"\n", false),
        ("atencao-reduzidas", "[motion]\nlevel = \"reduced\"\n", true),
    ] {
        let still = !blinks;
        let runtime_dir = runtime_dir(name);
        for app in ["Primeiro", "Segundo", "Terceiro"] {
            install_app(&runtime_dir, app, app);
        }
        pin(
            &runtime_dir,
            &[
                "org.koemaos.Primeiro.desktop",
                "org.koemaos.Segundo.desktop",
                "org.koemaos.Terceiro.desktop",
            ],
        );
        if !appearance.is_empty() {
            std::fs::write(runtime_dir.join("config/koema/appearance.toml"), appearance).unwrap();
        }
        let seen = Seen::start(&format!("shell-{name}"));
        let mut koema_comp = KoemaComp::new();
        let size = (1280, 720);
        let output = koema_comp.add_monitor("1", size);
        koema_comp.state.load_config(&runtime_dir.join("config/koema"));
        let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
        koema_comp.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
        let mut first = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.Primeiro", "janela");
        let _second = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.Segundo", "janela");
        let mut screen = camera::Screen::new(&output);
        let bar = || seen.screen().window(BAR_NAME);
        let said = |name: &str| seen.description(bar().find("button", name).unwrap());
        // both marks at rest, the Segundo in front: nothing asks yet
        let deadline = Instant::now() + TIMEOUT;
        while said("Segundo") != "Em foco" || said("Primeiro") != "Aberto" {
            koema_comp.turn(&mut shell);
            assert!(Instant::now() < deadline, "at rest: {:?}", said("Primeiro"));
            thread::sleep(Duration::from_millis(5));
        }
        // the Primeiro asks, with a token of its own: not granted, so it asks for attention
        let token = first.own_token(&mut koema_comp, &mut shell);
        first.activate(&mut koema_comp, &mut shell, &token);
        let (x, y, w, h) = loop {
            koema_comp.turn(&mut shell);
            // the button is made anew: wait for it to be laid out
            let placed = seen.place(bar().find("button", "Primeiro").unwrap());
            if let Some(place @ (_, _, w, _)) = placed.filter(|_| said("Primeiro") == "Pede atenção")
                && w > 0
            {
                break place;
            }
            assert!(
                Instant::now() < deadline,
                "the Primeiro asks: {:?}",
                said("Primeiro")
            );
            thread::sleep(Duration::from_millis(5));
        };
        // its target, as it shows: the second pixel of the line down its left edge, which the line
        // takes only at the height of its blink, and the plate 4 px in from the top left corner,
        // inside the line and clear of the icon, which the blink leaves as it is
        let line = (x + 1, size.1 - BAR + y + h / 2);
        let plate = (x + 4, size.1 - BAR + y + 4);
        // when, how much light the line has, how much the plate has, how long the mark is
        let mut lights = Vec::new();
        let until = Instant::now() + Duration::from_millis(2600);
        // until it has rested for a while too: with the machine slow a turn takes long (the
        // screen reader is asked at each), and there may be no sample after the blink at 2600 ms
        let still_to_rest = |lights: &[Sample]| {
            let first_at = lights[0].0;
            let resting = lights
                .iter()
                .filter(|l| l.0.duration_since(first_at) > Duration::from_millis(2300))
                .count();
            resting < 3
        };
        loop {
            koema_comp.turn(&mut shell);
            let rgba = screen.frame(&mut koema_comp.state, false);
            let mark = marker_width(&seen, &rgba, size, "Primeiro", Some(WARNING));
            lights.push((
                Instant::now(),
                light_of(&rgba, size.0, line),
                light_of(&rgba, size.0, plate),
                mark.unwrap_or(0),
            ));
            if Instant::now() >= until && !still_to_rest(&lights) {
                break;
            }
            assert!(Instant::now() < deadline, "it rested: {} samples", lights.len());
            thread::sleep(Duration::from_millis(4));
        }
        let (line_low, line_high) = range(&lights, |l| l.1);
        let (plate_low, plate_high) = range(&lights, |l| l.2);
        let (mark_low, mark_high) = range(&lights, |l| l.3);
        // the plate of the target never blinks: it was the plate that turned a muddy brown
        assert!(
            plate_high - plate_low <= 6,
            "{name}: the plate stays: {plate_low}..{plate_high}"
        );
        assert!(
            mark_high >= 13,
            "the mark is the long one, in the warning colour: {mark_high}"
        );
        let first_at = lights[0].0;
        let resting: Vec<_> = (lights.iter())
            .filter(|l| l.0.duration_since(first_at) > Duration::from_millis(2300))
            .copied()
            .collect();
        let (rest_line_low, rest_line_high) = range(&resting, |l| l.1);
        let (rest_mark_low, rest_mark_high) = range(&resting, |l| l.3);
        match still {
            true => {
                assert!(
                    line_high - line_low <= 6 && mark_high - mark_low <= 1,
                    "{name}: the line and the mark do not blink: {line_low}..{line_high}, {mark_low}..{mark_high}"
                );
            }
            false => {
                assert!(
                    line_high - line_low >= 40,
                    "the line lights up and down: {line_low}..{line_high}"
                );
                assert!(
                    mark_high - mark_low >= 4,
                    "the mark gets longer and shorter: {mark_low}..{mark_high}"
                );
                assert!(
                    rest_line_high - rest_line_low <= 6 && rest_mark_high - rest_mark_low <= 1,
                    "and they rest after: {resting:?}"
                );
            }
        }
        // another icon changes (a window opens for the pinned Terceiro): the bar makes its buttons
        // anew, and the one asking does not blink again
        let mut _third = None;
        if blinks {
            _third = Some(TestWindow::open(
                &mut koema_comp,
                &mut shell,
                "org.koemaos.Terceiro",
                "janela",
            ));
            let (x, y, _, h) = loop {
                koema_comp.turn(&mut shell);
                let placed = seen.place(bar().find("button", "Primeiro").unwrap());
                if let Some(place @ (_, _, w, _)) = placed.filter(|_| said("Terceiro") == "Em foco")
                    && w > 0
                {
                    break place;
                }
                assert!(
                    Instant::now() < deadline,
                    "the Terceiro opens: {:?}",
                    said("Terceiro")
                );
                thread::sleep(Duration::from_millis(5));
            };
            assert_eq!(said("Primeiro"), "Pede atenção", "it still asks");
            let line = (x + 1, size.1 - BAR + y + h / 2);
            let mut lights = Vec::new();
            let until = Instant::now() + Duration::from_millis(1500);
            while Instant::now() < until {
                koema_comp.turn(&mut shell);
                let rgba = screen.frame(&mut koema_comp.state, false);
                let mark = marker_width(&seen, &rgba, size, "Primeiro", Some(WARNING));
                lights.push((
                    Instant::now(),
                    light_of(&rgba, size.0, line),
                    0,
                    mark.unwrap_or(0),
                ));
                thread::sleep(Duration::from_millis(4));
            }
            let (line_low, line_high) = range(&lights, |l| l.1);
            let (mark_low, mark_high) = range(&lights, |l| l.3);
            assert!(
                line_high - line_low <= 6 && mark_high - mark_low <= 1,
                "they rest, they do not blink again: {line_low}..{line_high}, {mark_low}..{mark_high}"
            );
        }
        // the click on its icon gives it the focus: the request ends
        koema_comp.press_and_release((f64::from(x + w / 2), f64::from(size.1 - BAR + y + h / 2)));
        let deadline = Instant::now() + TIMEOUT;
        while said("Primeiro") != "Em foco" {
            koema_comp.turn(&mut shell);
            assert!(
                Instant::now() < deadline,
                "the request ends: {:?}",
                said("Primeiro")
            );
            thread::sleep(Duration::from_millis(5));
        }
        loop {
            koema_comp.turn(&mut shell);
            let rgba = screen.frame(&mut koema_comp.state, false);
            let accent = marker_width(&seen, &rgba, size, "Primeiro", Some(ACCENT)).unwrap_or(0);
            let warning = marker_width(&seen, &rgba, size, "Primeiro", Some(WARNING)).unwrap_or(0);
            if accent >= 13 && warning == 0 {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "back to the accent: {accent} {warning}"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }
}

/// What the screen reader says after the name of each number of the alternador de Áreas of the
/// bar of `monitor`, in their order.
fn numbers_said(seen: &Seen, monitor: &str) -> Vec<String> {
    let bar = seen
        .screen()
        .window(&format!("Barra de Tarefas do monitor {monitor}"));
    (bar.all("toggle button").iter())
        .map(|number| seen.description(number))
        .collect()
}

/// An Área de Trabalho that is not shown lights its number in the alternador while a window of it
/// asks for the user's attention, in the warning colour and with the screen reader saying so; the
/// number goes out when the Área is shown and when the request ends, and a bar lights only the
/// Áreas of its own monitor.
#[test]
fn an_area_not_shown_lights_its_number_while_a_window_of_it_asks_and_only_on_its_monitors_bar() {
    const KEY_LEFTCTRL: u32 = 29;
    const KEY_D: u32 = 32;
    const KEY_LEFTALT: u32 = 56;
    const ASKING: &str = "Pede atenção";
    let runtime_dir = runtime_dir("area-atencao");
    for app in ["Primeiro", "Segundo", "Terceiro"] {
        install_app(&runtime_dir, app, app);
    }
    pin(&runtime_dir, &[]);
    with_the_alternador(&runtime_dir);
    let seen = Seen::start("shell-area-atencao");
    let mut koema_comp = KoemaComp::new();
    let size = (1280, 720);
    let first = koema_comp.add_monitor("1", size);
    koema_comp.add_monitor("2", size);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    // the shortcuts act on the pointer's monitor, and so does a window that opens
    let on = |koema_comp: &mut KoemaComp, monitor: usize| {
        let time = koema_comp.time();
        let x = f64::from(size.0) * (monitor as f64 + 0.5);
        koema_comp.state.pointer_motion((x, 360.0).into(), time);
    };
    on(&mut koema_comp, 0);
    koema_comp.run_until(&mut shell, "the bars", |k, s| k.bars_with_blur(s, 3));
    let mut primeiro = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.Primeiro", "janela");
    // another window opens after it and has the focus: showing the Área gives the focus back to
    // the window that had it, and a window that has the focus does not ask
    let _segundo = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.Segundo", "janela");
    // a second Área on the first monitor, which is the one shown: the two windows are on the
    // first, hidden
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_D]);
    let said = |monitor: &str| numbers_said(&seen, monitor);
    let shows =
        |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, what: &str, one: &[&str], two: &[&str]| {
            koema_comp.run_until(shell, what, |_, _| {
                (said("headless-1") == one && said("headless-2") == two).then_some(())
            });
        };
    shows(&mut koema_comp, &mut shell, "no Área asks", &["", ""], &[""]);
    // the Primeiro asks, with a token of its own, which is not granted: its Área is not shown
    let token = primeiro.own_token(&mut koema_comp, &mut shell);
    primeiro.activate(&mut koema_comp, &mut shell, &token);
    shows(
        &mut koema_comp,
        &mut shell,
        "the first Área asks",
        &[ASKING, ""],
        &[""],
    );
    // as it is drawn: the warning colour in the line of its number, which no other number has
    let mut screen = camera::Screen::new(&first);
    let bar = || seen.screen().window("Barra de Tarefas do monitor headless-1");
    let number = |name: &str| bar().find("toggle button", name).cloned().unwrap();
    let amber_of = |koema_comp: &mut KoemaComp, screen: &mut camera::Screen, name: &str| -> i32 {
        let (x, y, _, h) = seen.place(&number(name)).unwrap();
        let rgba = screen.frame(&mut koema_comp.state, false);
        let at = |x: i32| {
            let at = (((size.1 - BAR + y + h / 2) * size.0 + x) * 4) as usize;
            i32::from(rgba[at]) - i32::from(rgba[at + 2])
        };
        (x..x + 2).map(at).max().unwrap()
    };
    let deadline = Instant::now() + TIMEOUT;
    while amber_of(&mut koema_comp, &mut screen, "Área de Trabalho 1") < 60 {
        koema_comp.turn(&mut shell);
        assert!(
            Instant::now() < deadline,
            "the line of the number is in the warning colour"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        amber_of(&mut koema_comp, &mut screen, "Área de Trabalho 2") < 20,
        "the number of the Área shown is not"
    );
    // the Área is shown: the number goes out, and the app's own icon, now on the bar, says it asks
    seen.click(&number("Área de Trabalho 1"));
    shows(
        &mut koema_comp,
        &mut shell,
        "the Área shown does not light its number",
        &["", ""],
        &[""],
    );
    let app = || seen.description(bar().find("button", "Primeiro").unwrap());
    let deadline = Instant::now() + TIMEOUT;
    while app() != ASKING {
        koema_comp.turn(&mut shell);
        assert!(Instant::now() < deadline, "the icon of the app asks: {:?}", app());
        thread::sleep(Duration::from_millis(5));
    }
    // hidden again while it still asks: lit again
    seen.click(&number("Área de Trabalho 2"));
    shows(
        &mut koema_comp,
        &mut shell,
        "hidden again, it asks again",
        &[ASKING, ""],
        &[""],
    );
    // shown, and the request ends with the window's focus: hidden again, it does not light
    seen.click(&number("Área de Trabalho 1"));
    let deadline = Instant::now() + TIMEOUT;
    let (x, y, w, h) = loop {
        koema_comp.turn(&mut shell);
        let placed = bar().find("button", "Primeiro").and_then(|b| seen.place(b));
        if let Some(place) = placed.filter(|_| app() == ASKING) {
            break place;
        }
        assert!(Instant::now() < deadline, "the app's icon on the bar");
        thread::sleep(Duration::from_millis(5));
    };
    koema_comp.press_and_release((f64::from(x + w / 2), f64::from(size.1 - BAR + y + h / 2)));
    let deadline = Instant::now() + TIMEOUT;
    while app() != "Em foco" {
        koema_comp.turn(&mut shell);
        assert!(Instant::now() < deadline, "the request ends: {:?}", app());
        thread::sleep(Duration::from_millis(5));
    }
    seen.click(&number("Área de Trabalho 2"));
    shows(
        &mut koema_comp,
        &mut shell,
        "no request, no light",
        &["", ""],
        &[""],
    );

    // the second monitor: its own Área, its own window, and the first bar is not touched
    on(&mut koema_comp, 1);
    let mut terceiro = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.Terceiro", "janela");
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_D]);
    shows(
        &mut koema_comp,
        &mut shell,
        "two Áreas on the second monitor",
        &["", ""],
        &["", ""],
    );
    let token = terceiro.own_token(&mut koema_comp, &mut shell);
    terceiro.activate(&mut koema_comp, &mut shell, &token);
    shows(
        &mut koema_comp,
        &mut shell,
        "the second monitor's first Área asks, the first monitor's none",
        &["", ""],
        &[ASKING, ""],
    );
    // the window goes: the number goes out
    drop(terceiro);
    shows(
        &mut koema_comp,
        &mut shell,
        "the window is gone",
        &["", ""],
        &["", ""],
    );
}

/// The Ilha's Widget of the Áreas de Trabalho does what the Barra's alternador does: the number of
/// an Área that is not shown is said to ask while a window of it asks for the user's attention,
/// goes out when the Área is shown, and lights again when it is hidden while the window still asks.
#[test]
fn an_area_not_shown_lights_its_number_in_the_ilhas_widget_while_a_window_of_it_asks() {
    const KEY_LEFTCTRL: u32 = 29;
    const KEY_D: u32 = 32;
    const KEY_LEFTALT: u32 = 56;
    const ASKING: &str = "Pede atenção";
    let runtime_dir = runtime_dir("ilha-area-atencao");
    for app in ["Primeiro", "Segundo"] {
        install_app(&runtime_dir, app, app);
    }
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\n",
    );
    let seen = Seen::start("shell-ilha-area-atencao");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the Ilha", |k, s| k.islands(s, 1).map(drop));
    let mut primeiro = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.Primeiro", "janela");
    // another window opens after it and has the focus: a window that has the focus does not ask
    let _segundo = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.Segundo", "janela");
    // a second Área, the one shown: the two windows are on the first, hidden
    koema_comp.chord(&[KEY_LEFTALT, KEY_LEFTCTRL, KEY_D]);
    let said = || -> Vec<String> {
        let ilha = island_window(&seen.screen(), "main", "headless-1");
        ilha.all("toggle button")
            .iter()
            .map(|number| seen.description(number))
            .collect()
    };
    let shows = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, what: &str, wanted: [&str; 2]| {
        koema_comp.run_until(shell, what, |_, _| (said() == wanted).then_some(()));
    };
    let number = |name: &str| {
        island_window(&seen.screen(), "main", "headless-1")
            .find("toggle button", name)
            .cloned()
            .unwrap()
    };
    shows(&mut koema_comp, &mut shell, "no Área asks", ["", ""]);
    // the Primeiro asks, with a token of its own, which is not granted: its Área is not shown
    let token = primeiro.own_token(&mut koema_comp, &mut shell);
    primeiro.activate(&mut koema_comp, &mut shell, &token);
    shows(&mut koema_comp, &mut shell, "the first Área asks", [ASKING, ""]);
    // the Área is shown: its number goes out
    seen.click(&number("Área de Trabalho 1"));
    shows(
        &mut koema_comp,
        &mut shell,
        "the Área shown does not light",
        ["", ""],
    );
    // hidden again while it still asks: lit again
    seen.click(&number("Área de Trabalho 2"));
    shows(
        &mut koema_comp,
        &mut shell,
        "hidden again, it asks again",
        [ASKING, ""],
    );
}

/// With the text at 1,5 times (the Acessibilidade's biggest) the bar is as high as its size says,
/// at the three sizes, and the clock still shows the hour and the date: the text grows, the bar
/// does not.
#[test]
fn with_the_text_at_one_and_a_half_the_bar_is_no_taller_than_its_size() {
    the_bar_at_the_large_text(false);
}

/// The same, with the text made larger while the bar is up, as the Acessibilidade page does.
#[test]
fn with_the_text_made_larger_the_bar_is_no_taller_than_its_size() {
    the_bar_at_the_large_text(true);
}

/// The bar at each size with the text at 1,5 times, from the start or, with `live`, made so after
/// the bar was drawn at the normal text.
fn the_bar_at_the_large_text(live: bool) {
    let name = if live { "texto-aumentado" } else { "texto-grande" };
    let runtime_dir = runtime_dir(name);
    pin(&runtime_dir, &[]);
    with_the_alternador(&runtime_dir);
    let large = "[accessibility]\ntext_scale = 1.5\n";
    if !live {
        std::fs::write(runtime_dir.join("config/koema/appearance.toml"), large).unwrap();
    }
    let seen = Seen::start(&format!("shell-{name}"));
    let mut koema_comp = KoemaComp::new();
    let size = (1280, 720);
    koema_comp.add_monitor("1", size);
    koema_comp.state.load_config(&runtime_dir.join("config/koema"));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let config = runtime_dir.join("config/koema");
    if live {
        // the bar is first drawn at the normal text, then the text grows
        std::fs::write(config.join("appearance.toml"), large).unwrap();
        koema_comp.state.load_config(&config);
    }
    for (name, height) in [("small", 44), ("large", 64), ("medium", 52)] {
        std::fs::write(config.join("shell.toml"), format!("taskbar_size = \"{name}\"\n")).unwrap();
        // the bar is the size, and stays so while the Tema's changes settle
        koema_comp.run_until(&mut shell, &format!("the {name} bar"), |k, s| {
            let bar = k.bars(s).pop()??;
            (bar.geometry.size.h == height).then_some(())
        });
        let until = Instant::now() + Duration::from_millis(600);
        while Instant::now() < until {
            koema_comp.turn(&mut shell);
            let bar = koema_comp.bars(&shell).pop().flatten().unwrap();
            assert_eq!(bar.geometry.size.h, height, "the {name} bar at text 1,5");
            thread::sleep(Duration::from_millis(5));
        }
        // the clock has both its lines
        let screen = seen.screen().window(BAR_NAME);
        let clock = screen
            .all("button")
            .into_iter()
            .find(|button| button.name.contains(':'))
            .unwrap_or_else(|| panic!("the clock: {}", screen.dump()));
        let (_, _, _, clock_height) = seen.place(clock).unwrap();
        assert!(
            clock_height <= height - 8,
            "{name}: the clock's target fits the bar: {clock_height}"
        );
    }
}

/// A shell that starts with apps already open shows their Marcadores ready: the marks are there at
/// their widths from the first frame the buttons are drawn, and do not grow from nothing as the mark
/// of an app opened later does.
#[test]
fn the_marcadores_of_the_apps_open_when_the_shell_starts_are_there_at_once() {
    let runtime_dir = runtime_dir("marcador-inicial");
    for app in ["Primeiro", "Segundo"] {
        install_app(&runtime_dir, app, app);
    }
    pin(
        &runtime_dir,
        &["org.koemaos.Primeiro.desktop", "org.koemaos.Segundo.desktop"],
    );
    let seen = Seen::start("shell-marcador-inicial");
    let mut koema_comp = KoemaComp::new();
    let size = (1280, 720);
    let output = koema_comp.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    // the Primeiro behind, the Segundo in front
    let _windows: Vec<_> = ["Primeiro", "Segundo"]
        .map(|app| {
            TestWindow::open(
                &mut koema_comp,
                &mut shell,
                &format!("org.koemaos.{app}"),
                "janela",
            )
        })
        .into();
    let mut screen = camera::Screen::new(&output);
    let bar = || seen.screen().window(BAR_NAME);
    let said = |name: &str| Some(seen.description(bar().find("button", name)?));
    let deadline = Instant::now() + TIMEOUT;
    while said("Segundo").as_deref() != Some("Em foco") || said("Primeiro").as_deref() != Some("Aberto") {
        koema_comp.turn(&mut shell);
        assert!(Instant::now() < deadline, "the marks at rest");
        thread::sleep(Duration::from_millis(5));
    }
    // a restart: the shell reads the windows that are open
    let first = shell.pid().unwrap();
    kill_process(Pid::from_raw(first as i32).unwrap(), Signal::KILL).unwrap();
    // every width each mark has in the pictures from its button's first frame to the settled one
    let (mut behind, mut front) = (
        std::collections::BTreeSet::new(),
        std::collections::BTreeSet::new(),
    );
    let mut settled_at = None;
    let deadline = Instant::now() + TIMEOUT;
    loop {
        koema_comp.turn(&mut shell);
        let restarted = shell.pid().is_some_and(|pid| pid != first);
        let rgba = screen.frame(&mut koema_comp.state, false);
        let widths = (
            marker_width(&seen, &rgba, size, "Primeiro", None),
            marker_width(&seen, &rgba, size, "Segundo", None),
        );
        if let (true, Some(a), Some(b)) = (restarted, widths.0, widths.1) {
            // the marks drawn, wide or not, once the button is laid out
            if a > 0 || b > 0 || settled_at.is_some() {
                behind.insert(a);
                front.insert(b);
                let at = *settled_at.get_or_insert_with(Instant::now);
                if at.elapsed() > Duration::from_millis(800) {
                    break;
                }
            }
        }
        assert!(
            Instant::now() < deadline,
            "the restarted shell draws the marks: {widths:?}"
        );
        thread::sleep(Duration::from_millis(3));
    }
    // at rest the mark behind is 8 px and the one in front 16 (and 2 px off at the ends of a rounded mark)
    let growing = |widths: &std::collections::BTreeSet<i32>, rest: i32| {
        widths
            .iter()
            .copied()
            .filter(|&w| w > 0 && w < rest - 3)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        growing(&behind, 8),
        Vec::<i32>::new(),
        "the mark behind never grows: {behind:?}"
    );
    assert_eq!(
        growing(&front, 16),
        Vec::<i32>::new(),
        "the mark in front never grows: {front:?}"
    );
    assert!(
        front.iter().any(|&w| w >= 13) && behind.iter().any(|&w| w >= 5),
        "{behind:?} {front:?}"
    );
}

/// The hint of the strip at the bar's edge ("Mostrar a área de trabalho") shows above the bar, where
/// it covers nothing of it, and not over the clock beside it, wherever along the strip the pointer is.
#[test]
fn the_hint_of_the_show_desktop_strip_covers_nothing_of_the_bar() {
    let runtime_dir = runtime_dir("dica-do-canto");
    pin(&runtime_dir, &[]);
    let seen = Seen::start("shell-dica-do-canto");
    let mut koema_comp = KoemaComp::new();
    let size = (1280, 720);
    koema_comp.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
    let bar_top = size.1 - BAR;
    let clock = koema_comp.run_until(&mut shell, "the clock", |_, _| {
        let bar = seen.screen().window(BAR_NAME);
        let clock = bar
            .all("button")
            .into_iter()
            .find(|button| button.name.contains(':') && button.name.contains('\n'))?;
        seen.place(clock).filter(|(_, _, w, _)| *w > 0)
    });
    let clock =
        Rectangle::<i32, Logical>::new((clock.0, bar_top + clock.1).into(), (clock.2, clock.3).into());
    // the pointer along the strip, from its top to its bottom
    for along in [2, BAR / 2, BAR - 2] {
        let away = (f64::from(size.0) / 2.0, 300.0);
        let time = koema_comp.time();
        koema_comp.state.pointer_motion(away.into(), time);
        koema_comp.run_until(&mut shell, "no hint", |k, s| {
            k.bar_popups(s).is_empty().then_some(())
        });
        let time = koema_comp.time();
        koema_comp
            .state
            .pointer_motion((f64::from(size.0 - 3), f64::from(bar_top + along)).into(), time);
        let hints = koema_comp.run_until(&mut shell, "the hint", |k, s| {
            Some(k.bar_popups(s)).filter(|popups| !popups.is_empty())
        });
        // let it settle where it goes
        koema_comp.idle(&mut shell);
        let hints = koema_comp
            .bar_popups(&shell)
            .into_iter()
            .chain(hints)
            .collect::<Vec<_>>();
        for hint in &hints {
            assert!(
                !hint.overlaps(clock),
                "pointer {along} px down the strip: the hint {hint:?} covers the clock {clock:?}"
            );
            assert!(
                hint.loc.y + hint.size.h <= bar_top,
                "pointer {along} px down the strip: the hint {hint:?} is over the bar (top at {bar_top})"
            );
            assert!(
                hint.loc.x >= 0 && hint.loc.x + hint.size.w <= size.0,
                "the hint {hint:?} is inside the monitor"
            );
        }
    }
}
