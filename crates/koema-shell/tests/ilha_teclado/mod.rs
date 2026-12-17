//! The Ilha from the keyboard, against Koema Comp and the real shell: the gesture Mod+Shift+B gives
//! the keyboard to the Ilha of the monitor of the active window, Tab and the arrows walk its
//! Widgets in screen order through every bar, Enter does what a click does, up and down turn a
//! Widget's wheel, Esc gives the keyboard back to the window.
use super::*;

pub(crate) const KEY_ESC: u32 = 1;
pub(crate) const KEY_TAB: u32 = 15;
pub(crate) const KEY_ENTER: u32 = 28;
const KEY_LEFTSHIFT: u32 = 42;
const KEY_B: u32 = 48;
const KEY_ALT: u32 = 56;
pub(crate) const KEY_HOME: u32 = 102;
pub(crate) const KEY_UP: u32 = 103;
const KEY_LEFT: u32 = 105;
pub(crate) const KEY_RIGHT: u32 = 106;
const KEY_END: u32 = 107;
pub(crate) const KEY_DOWN: u32 = 108;
/// The Ilha's gesture, Mod+Shift+B with Alt as the Mod of a window.
pub(crate) const GESTURE: &[u32] = &[KEY_ALT, KEY_LEFTSHIFT, KEY_B];

impl KoemaComp {
    /// What the accessibility tree shows, read in a thread of its own while Koema Comp keeps running
    /// (a read made by the thread that runs Koema Comp waits for the shell, which waits for Koema Comp).
    pub(crate) fn read_the_ilha(&mut self, shell: &mut ShellSupervisor, seen: &Seen) -> seen::Screen {
        thread::scope(|scope| {
            let reading = scope.spawn(|| seen.screen());
            while !reading.is_finished() {
                self.turn(shell);
                thread::sleep(Duration::from_millis(5)); // pacing only
            }
            reading.join().unwrap()
        })
    }

    /// Reads the tree again and again, Koema Comp running meanwhile, until `found` gives something
    /// from what it shows; fails after [`TIMEOUT`] with what it showed last.
    pub(crate) fn until_the_ilha_shows<T>(
        &mut self,
        shell: &mut ShellSupervisor,
        seen: &Seen,
        what: &str,
        mut found: impl FnMut(&Self, &seen::Screen) -> Option<T>,
    ) -> T {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let screen = self.read_the_ilha(shell, seen);
            if let Some(value) = found(self, &screen) {
                return value;
            }
            assert!(
                Instant::now() < deadline,
                "{what}: not within {TIMEOUT:?}, in\n{}",
                screen.dump()
            );
        }
    }

    /// Koema Comp's loop for `ms`, for what the shell takes a moment to draw.
    pub(crate) fn pause(&mut self, shell: &mut ShellSupervisor, ms: u64) {
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            self.turn(shell);
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// The bar of the Ilha that has the keyboard itself, in Koema Comp's eyes: its monitor and its
    /// place among that monitor's bars, top to bottom.
    pub(crate) fn island_with_the_keyboard(&self, shell: &ShellSupervisor) -> Option<(usize, usize)> {
        let keyboard = self.state.seat.get_keyboard().unwrap().current_focus();
        let Some(KeyboardFocusTarget::Surface(focus)) = keyboard else {
            return None;
        };
        let bars = self.islands_each(shell, &self.counts(shell))?;
        bars.iter().enumerate().find_map(|(monitor, bars)| {
            let at = bars.iter().position(|bar| bar.surface == focus)?;
            Some((monitor, at))
        })
    }

    /// How many bars of the Ilha each monitor has laid out now.
    fn counts(&self, shell: &ShellSupervisor) -> Vec<usize> {
        let client = shell.client().map(|c| c.id());
        let on = |output: &Output| {
            let map = layer_map_for_output(output);
            map.layers()
                .filter(|l| {
                    l.namespace() == "koema-island" && l.wl_surface().client().map(|c| c.id()) == client
                })
                .count()
        };
        self.outputs.iter().map(on).collect()
    }

    /// What each bar of the Ilha asks of the keyboard, on `monitor`, top to bottom.
    fn islands_ask(&self, shell: &ShellSupervisor, monitor: usize) -> Vec<KeyboardInteractivity> {
        let counts = self.counts(shell);
        match self.islands_each(shell, &counts) {
            Some(bars) => bars[monitor].iter().map(|bar| bar.keyboard).collect(),
            None => Vec::new(),
        }
    }
}

/// The name of the thing with the keyboard in the Ilha's bar named `name` on headless-1, as the
/// accessibility tree says: its role, then its name.
fn held_by(screen: &seen::Screen, name: &str) -> Option<String> {
    let bar = island_window(screen, name, "headless-1");
    let node = bar.nodes().iter().find(|node| node.focused)?;
    Some(format!("{} {}", node.role, node.name))
}

/// The keyboard on the Ilha: which bar has it and what is on, across the bars named `bars`.
fn held(screen: &seen::Screen, bars: &[&str]) -> Option<(usize, String)> {
    bars.iter()
        .enumerate()
        .find_map(|(at, name)| held_by(screen, name).map(|what| (at, what)))
}

/// Two bars: Áreas, the clock and nothing else on the first (the keyboard layout is not there
/// without a layout told), the quick settings and the Tiling on the second.
const TWO_BARS: &str = "[[bar]]\nname = \"top\"\nleft = [\"workspaces\"]\ncenter = [\"clock\"]\n\n\
    [[bar]]\nname = \"second\"\nleft = [\"quick_settings\"]\nright = [\"tiling\"]\n";

/// What the keyboard is on, in the order the Ilha shows it: the bar it is on, and what the screen
/// reader says of it (the clock's text changes, so only its role is told).
const WALK: [(usize, &str); 4] = [
    (0, "toggle button Área de Trabalho 1"),
    (0, "label"),
    (1, "button Ajustes rápidos"),
    (1, "button Tiling desligado"),
];

/// Whether `held` is the `at`-th stop of the walk.
fn is_stop(held: &Option<(usize, String)>, at: usize) -> bool {
    let (bar, what) = WALK[at];
    held.as_ref().is_some_and(|(held_bar, held)| {
        *held_bar == bar && (held == what || what == "label" && held.starts_with("label "))
    })
}

/// Waits until the keyboard is on the `at`-th stop of the walk, and says on which bar Koema Comp
/// has it.
fn on_stop(
    koema_comp: &mut KoemaComp,
    shell: &mut ShellSupervisor,
    seen: &Seen,
    at: usize,
) -> Option<(usize, usize)> {
    koema_comp.until_the_ilha_shows(
        shell,
        seen,
        &format!("the keyboard on stop {at} {:?}", WALK[at]),
        |_, screen| is_stop(&held(screen, &["top", "second"]), at).then_some(()),
    );
    koema_comp.island_with_the_keyboard(shell)
}

/// The gesture gives the keyboard to the first Widget of the Ilha of the active window's
/// monitor; Right and Tab go along the Widgets, from the last of a bar to the first of the next;
/// Left and Shift+Tab go back; Home and End go to the ends; Esc gives the keyboard back to the
/// window, and with it gone every bar has stopped asking; the gesture again gives it back too.
#[test]
fn the_ilha_gesture_gives_the_keyboard_and_the_keys_walk_every_bar_in_screen_order() {
    let runtime_dir = runtime_dir("ilha-teclado-andar");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, TWO_BARS);
    let seen = Seen::start("shell-ilha-teclado-andar");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the two bars", |k, s| k.islands(s, 2));
    let mut app = TestWindow::open(
        &mut koema_comp,
        &mut shell,
        "org.koemaos.TestApp",
        "Janela de teste",
    );
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    koema_comp
        .state
        .space
        .map_element(window.clone(), (100, 100), false);
    assert!(app.sync(&mut koema_comp, &mut shell).keyboard);

    // a bar asks for nothing before the gesture
    assert_eq!(
        koema_comp.islands_ask(&shell, 0),
        [KeyboardInteractivity::None; 2]
    );
    koema_comp.chord(GESTURE);
    let at = koema_comp.run_until(&mut shell, "the gesture gives a bar the keyboard", |k, s| {
        k.island_with_the_keyboard(s)
    });
    assert_eq!(at, (0, 0), "the first bar of the active window's monitor");
    // the gesture's own Alt and Shift went to the window, as every shortcut's does
    assert!(!app.sync(&mut koema_comp, &mut shell).keyboard);
    assert_eq!(on_stop(&mut koema_comp, &mut shell, &seen, 0), Some((0, 0)));

    // Right along the whole Ilha, from a bar to the next; at the end it does not go on
    for (stop, bar) in [(1, 0), (2, 1), (3, 1)] {
        koema_comp.type_key(KEY_RIGHT);
        assert_eq!(
            on_stop(&mut koema_comp, &mut shell, &seen, stop),
            Some((0, bar)),
            "Right to {stop}"
        );
    }
    koema_comp.type_key(KEY_RIGHT);
    koema_comp.read_the_ilha(&mut shell, &seen);
    thread::sleep(Duration::from_millis(300));
    let screen = koema_comp.read_the_ilha(&mut shell, &seen);
    assert!(is_stop(&held(&screen, &["top", "second"]), 3), "not past the end");

    // and back: Left, Shift+Tab (across the bars), Tab
    koema_comp.type_key(KEY_LEFT);
    assert_eq!(on_stop(&mut koema_comp, &mut shell, &seen, 2), Some((0, 1)));
    koema_comp.chord(&[KEY_LEFTSHIFT, KEY_TAB]);
    assert_eq!(
        on_stop(&mut koema_comp, &mut shell, &seen, 1),
        Some((0, 0)),
        "Shift+Tab to the first bar"
    );
    koema_comp.type_key(KEY_TAB);
    assert_eq!(
        on_stop(&mut koema_comp, &mut shell, &seen, 2),
        Some((0, 1)),
        "Tab to the second bar"
    );
    koema_comp.type_key(KEY_HOME);
    assert_eq!(
        on_stop(&mut koema_comp, &mut shell, &seen, 0),
        Some((0, 0)),
        "Home"
    );
    koema_comp.type_key(KEY_END);
    assert_eq!(
        on_stop(&mut koema_comp, &mut shell, &seen, 3),
        Some((0, 1)),
        "End"
    );
    // no bar but the one with the keyboard asks for it now
    koema_comp.run_until(&mut shell, "the bar left stops asking", |k, s| {
        (k.islands_ask(s, 0) == [KeyboardInteractivity::None, KeyboardInteractivity::OnDemand]).then_some(())
    });

    // Esc: the window has the keyboard again, and no bar asks
    koema_comp.type_key(KEY_ESC);
    koema_comp.run_until(&mut shell, "Esc gives it back", |k, _| {
        (k.state.focused_window().as_ref() == Some(&window)).then_some(())
    });
    koema_comp.run_until(&mut shell, "no bar asks", |k, s| {
        (k.islands_ask(s, 0) == [KeyboardInteractivity::None; 2]).then_some(())
    });
    assert!(app.sync(&mut koema_comp, &mut shell).keyboard);

    // the gesture once more starts at the first Widget, and the gesture again gives it back
    koema_comp.chord(GESTURE);
    koema_comp.run_until(&mut shell, "the gesture again", |k, s| {
        k.island_with_the_keyboard(s)
    });
    assert_eq!(on_stop(&mut koema_comp, &mut shell, &seen, 0), Some((0, 0)));
    koema_comp.chord(GESTURE);
    koema_comp.run_until(&mut shell, "the gesture gives it back", |k, _| {
        (k.state.focused_window().as_ref() == Some(&window)).then_some(())
    });
    koema_comp.run_until(&mut shell, "no bar asks", |k, s| {
        (k.islands_ask(s, 0) == [KeyboardInteractivity::None; 2]).then_some(())
    });
    let _ = (KEY_ENTER, KEY_UP, KEY_DOWN);
}

/// A monitor without an Ilha, or whose Ilha has nothing the keyboard reaches, keeps the keyboard
/// in the window: the gesture does nothing there.
#[test]
fn the_gesture_with_no_ilha_for_the_keyboard_to_reach_leaves_it_in_the_window() {
    let runtime_dir = runtime_dir("ilha-teclado-sem-ilha");
    pin(&runtime_dir, &[]);
    // the window title shows nothing with no window; nothing else is on this Ilha
    island(
        &runtime_dir,
        "[[bar]]\nname = \"top\"\nleft = [\"window_title\"]\n",
    );
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koema_comp.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1));
    // no window: the monitor is the pointer's
    koema_comp.chord(GESTURE);
    let until = Instant::now() + Duration::from_secs(2);
    while Instant::now() < until {
        koema_comp.turn(&mut shell);
        thread::sleep(Duration::from_millis(5));
        assert_eq!(koema_comp.island_with_the_keyboard(&shell), None);
        assert_eq!(koema_comp.islands_ask(&shell, 0), [KeyboardInteractivity::None]);
    }
    let _ = (KEY_ESC,);
}

/// How many pixels of `box_` (left, top, right, bottom, on the monitor) are `accent`, within 25
/// in each channel, in `rgba`, a frame of the monitor `width` wide.
fn accent_in(
    rgba: &[u8],
    width: i32,
    accent: (i32, i32, i32),
    (left, top, right, bottom): (i32, i32, i32, i32),
) -> usize {
    let mut n = 0;
    for y in top..bottom {
        for x in left..right {
            let i = ((y * width + x) * 4) as usize;
            let near = |at: usize, to: i32| (i32::from(rgba[i + at]) - to).abs() < 25;
            n += usize::from(near(0, accent.0) && near(1, accent.1) && near(2, accent.2));
        }
    }
    n
}

/// With the keyboard on each Widget of the Ilha in turn, that Widget's own box has the outline of
/// the Tema's accent, and has it no more once the keyboard is on the next: pixels of the frame
/// Koema Comp draws, in the Tema `scheme` ("dark" or "light"), whose accent is `accent`.
fn the_outline_is_on_the_widget_with_the_keyboard(name: &str, scheme: &str, accent: (i32, i32, i32)) {
    let runtime_dir = runtime_dir(name);
    pin(&runtime_dir, &[]);
    island(&runtime_dir, TWO_BARS);
    pictures::choose_scheme(&runtime_dir.join("config/koema"), scheme);
    let seen = Seen::start(&format!("shell-{name}"));
    let mut koema_comp = KoemaComp::new();
    let size = (1280, 720);
    let output = koema_comp.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the two bars", |k, s| k.islands(s, 2));
    let _app = TestWindow::open(
        &mut koema_comp,
        &mut shell,
        "org.koemaos.TestApp",
        "Janela de teste",
    );
    let screen = std::cell::RefCell::new(camera::Screen::new(&output));
    // the fewest accent pixels in `area` over `ms`, frame by frame
    let fewest = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, area, ms| {
        let until = Instant::now() + Duration::from_millis(ms);
        let mut fewest = usize::MAX;
        while Instant::now() < until {
            koema_comp.turn(shell);
            let frame = screen.borrow_mut().frame(&mut koema_comp.state, false);
            fewest = fewest.min(accent_in(&frame, size.0, accent, area));
            thread::sleep(Duration::from_millis(5));
        }
        fewest
    };
    // where each stop is on the monitor, found by walking to it once
    koema_comp.chord(GESTURE);
    koema_comp.run_until(&mut shell, "the gesture", |k, s| k.island_with_the_keyboard(s));
    let mut boxes = Vec::new();
    for stop in 0..WALK.len() {
        if stop > 0 {
            koema_comp.type_key(KEY_RIGHT);
        }
        on_stop(&mut koema_comp, &mut shell, &seen, stop);
        let screen = koema_comp.read_the_ilha(&mut shell, &seen);
        let bar = island_window(&screen, ["top", "second"][WALK[stop].0], "headless-1");
        let node = bar
            .nodes()
            .iter()
            .find(|node| node.focused)
            .expect("the Widget with the keyboard");
        let (x, y, width, height) = seen.extents(node);
        // read here: a bar is centred again as its Widgets come
        let bars = koema_comp.run_until(&mut shell, "the two bars", |k, s| k.islands(s, 2));
        let at = bars[0][WALK[stop].0].geometry.loc;
        boxes.push((at.x + x, at.y + y, at.x + x + width, at.y + y + height));
    }
    // each Widget outlined with the keyboard on it, and not with the keyboard on the one before
    for stop in 0..WALK.len() {
        koema_comp.type_key(KEY_HOME);
        on_stop(&mut koema_comp, &mut shell, &seen, 0);
        if stop > 0 {
            for _ in 0..stop {
                koema_comp.type_key(KEY_RIGHT);
            }
        }
        on_stop(&mut koema_comp, &mut shell, &seen, stop);
        let area = boxes[stop];
        let deadline = Instant::now() + TIMEOUT;
        let outlined = loop {
            let seen_now = fewest(&mut koema_comp, &mut shell, area, 400);
            if seen_now > 40 {
                break seen_now;
            }
            assert!(
                Instant::now() < deadline,
                "no outline on stop {stop} {:?}, in {area:?}",
                WALK[stop]
            );
        };
        // the keyboard moves to a neighbour: the outline is gone from this box
        koema_comp.type_key(if stop + 1 < WALK.len() {
            KEY_RIGHT
        } else {
            KEY_LEFT
        });
        let neighbour = if stop + 1 < WALK.len() { stop + 1 } else { stop - 1 };
        on_stop(&mut koema_comp, &mut shell, &seen, neighbour);
        let deadline = Instant::now() + TIMEOUT;
        let gone = loop {
            let now = fewest(&mut koema_comp, &mut shell, area, 400);
            if now + 40 < outlined {
                break now;
            }
            assert!(
                Instant::now() < deadline,
                "the outline stays on stop {stop} {:?}: {outlined} → {now}",
                WALK[stop]
            );
        };
        eprintln!("outline on stop {stop} {:?}: {gone} → {outlined}", WALK[stop]);
    }
}

#[test]
fn the_outline_is_on_the_widget_with_the_keyboard_in_koema_escuro() {
    the_outline_is_on_the_widget_with_the_keyboard("ilha-teclado-anel-escuro", "dark", (106, 174, 240));
}

#[test]
fn the_outline_is_on_the_widget_with_the_keyboard_in_koema_claro() {
    the_outline_is_on_the_widget_with_the_keyboard("ilha-teclado-anel-claro", "light", (31, 95, 168));
}

const KEY_SPACE: u32 = 57;

/// The window of a Painel do Widget, as the accessibility tree names it, on headless-1.
fn painel_window(screen: &seen::Screen, name: &str) -> seen::Screen {
    screen.window(&format!("{name} do monitor headless-1"))
}

/// What of the Widget `name` of the bar `bar` the screen shows: `(expanded, focused)`.
fn widget_state(screen: &seen::Screen, bar: &str, role: &str, name: &str) -> Option<(bool, bool)> {
    let node = island_window(screen, bar, "headless-1")
        .find(role, name)
        .cloned()?;
    Some((node.expanded, node.focused))
}

/// Enter, and Space, do what a click does: the Widget's Painel opens, and has the keyboard, where
/// Tab walks; Esc closes it and the keyboard is back on the Widget, which a second Esc gives, with
/// the whole Ilha, to the window.
#[test]
fn enter_opens_the_widgets_painel_the_keyboard_walks_it_and_esc_goes_back_to_the_widget() {
    let runtime_dir = runtime_dir("ilha-teclado-painel");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"top\"\nleft = [\"tiling\"]\nright = [\"quick_settings\"]\n",
    );
    let seen = Seen::start("shell-ilha-teclado-painel");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1));
    let mut app = TestWindow::open(
        &mut koema_comp,
        &mut shell,
        "org.koemaos.TestApp",
        "Janela de teste",
    );
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    koema_comp
        .state
        .space
        .map_element(window.clone(), (100, 100), false);
    assert!(app.sync(&mut koema_comp, &mut shell).keyboard);

    koema_comp.chord(GESTURE);
    koema_comp.run_until(&mut shell, "the gesture", |k, s| k.island_with_the_keyboard(s));
    // the Widget with the keyboard, closed
    koema_comp.until_the_ilha_shows(&mut shell, &seen, "the first Widget", |_, screen| {
        (widget_state(screen, "top", "button", "Tiling desligado") == Some((false, true))).then_some(())
    });

    // Enter: its Painel opens and has the keyboard, and the Widget says it is open
    koema_comp.type_key(KEY_ENTER);
    let panel = koema_comp.run_until(&mut shell, "the Painel with the keyboard", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    assert_eq!(panel.monitor, 0);
    koema_comp.until_the_ilha_shows(&mut shell, &seen, "the Widget open", |_, screen| {
        (widget_state(screen, "top", "button", "Tiling desligado")?.0).then_some(())
    });
    // the keys now are the Painel's: Tab puts the keyboard on something in it, and not on the bar
    koema_comp.type_key(KEY_TAB);
    let inside =
        koema_comp.until_the_ilha_shows(&mut shell, &seen, "the keyboard in the Painel", |_, screen| {
            let painel = painel_window(screen, "Tiling");
            painel
                .nodes()
                .iter()
                .find(|node| node.focused)
                .map(|node| node.name.clone())
        });
    assert!(!inside.is_empty());
    let screen = koema_comp.read_the_ilha(&mut shell, &seen);
    assert_eq!(
        widget_state(&screen, "top", "button", "Tiling desligado").map(|(_, focused)| focused),
        Some(false),
        "the bar's Widget no longer has the outline"
    );

    // Esc: the Painel goes, and the keyboard is on the Widget again, which is closed
    koema_comp.type_key(KEY_ESC);
    koema_comp.run_until(&mut shell, "the Painel gone, the keyboard on the bar", |k, s| {
        (k.panels(s).is_empty())
            .then(|| k.island_with_the_keyboard(s))
            .flatten()
    });
    koema_comp.until_the_ilha_shows(
        &mut shell,
        &seen,
        "the Widget has it again, closed",
        |_, screen| {
            (widget_state(screen, "top", "button", "Tiling desligado") == Some((false, true))).then_some(())
        },
    );
    assert!(
        !app.sync(&mut koema_comp, &mut shell).keyboard,
        "the window has not got it"
    );

    // Right to the next Widget, whose Painel Space opens; the Painel is the one of that Widget
    koema_comp.type_key(KEY_RIGHT);
    koema_comp.until_the_ilha_shows(&mut shell, &seen, "the quick settings", |_, screen| {
        (widget_state(screen, "top", "button", "Ajustes rápidos")?.1).then_some(())
    });
    koema_comp.type_key(KEY_SPACE);
    koema_comp.run_until(&mut shell, "Space opens its Painel", |k, s| {
        k.panel_with_the_keyboard(s)
    });
    koema_comp.until_the_ilha_shows(&mut shell, &seen, "that Widget open", |_, screen| {
        (widget_state(screen, "top", "button", "Ajustes rápidos")?.0).then_some(())
    });
    koema_comp.type_key(KEY_ESC);
    koema_comp.run_until(&mut shell, "back on the bar", |k, s| {
        (k.panels(s).is_empty())
            .then(|| k.island_with_the_keyboard(s))
            .flatten()
    });
    koema_comp.until_the_ilha_shows(
        &mut shell,
        &seen,
        "the quick settings have it again",
        |_, screen| {
            (widget_state(screen, "top", "button", "Ajustes rápidos") == Some((false, true))).then_some(())
        },
    );

    // a second Esc gives the keyboard to the window, and no bar asks
    koema_comp.type_key(KEY_ESC);
    koema_comp.run_until(&mut shell, "the window has it", |k, _| {
        (k.state.focused_window().as_ref() == Some(&window)).then_some(())
    });
    koema_comp.run_until(&mut shell, "no bar asks", |k, s| {
        (k.islands_ask(s, 0) == [KeyboardInteractivity::None]).then_some(())
    });
    assert!(app.sync(&mut koema_comp, &mut shell).keyboard);
}

/// Up and down turn the wheel of the Widget that has one, from the keyboard: the volume goes 5%
/// a step, up to 100% and no further; on a Widget without a wheel they do nothing, and do not go
/// to another bar.
#[test]
fn up_and_down_change_the_volume_of_the_widget_with_the_keyboard() {
    let runtime_dir = runtime_dir("ilha-teclado-volume");
    let Some(sound) = private_sound::Sound::start("runtime-ilha-teclado-volume", &["a"]) else {
        return;
    };
    let volume = |sink: &str| sound.pactl(&["get-sink-volume", sink]);
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"top\"\nleft = [\"clock\"]\nright = [\"volume\"]\n",
    );
    let seen = Seen::start("shell-ilha-teclado-volume");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    sound.pactl(&["set-sink-volume", "a", "90%"]);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let widget = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, tooltip: &str| {
        koema_comp.until_the_ilha_shows(shell, &seen, tooltip, |_, screen| {
            let bar = island_window(screen, "top", "headless-1");
            let button = bar.find("button", "Volume").cloned()?;
            (seen.description(&button) == tooltip).then_some(button)
        })
    };
    widget(&mut koema_comp, &mut shell, "Volume: 90%");
    let _app = TestWindow::open(
        &mut koema_comp,
        &mut shell,
        "org.koemaos.TestApp",
        "Janela de teste",
    );

    koema_comp.chord(GESTURE);
    koema_comp.run_until(&mut shell, "the gesture", |k, s| k.island_with_the_keyboard(s));
    // on the clock first: up and down change nothing there
    koema_comp.until_the_ilha_shows(&mut shell, &seen, "the clock has it", |_, screen| {
        held(screen, &["top"])
            .filter(|(_, what)| what.starts_with("label "))
            .map(|_| ())
    });
    koema_comp.type_key(KEY_UP);
    koema_comp.type_key(KEY_DOWN);
    koema_comp.idle(&mut shell);
    assert!(volume("a").contains(" 90% "), "the clock has no wheel");
    // Right to the volume; its state is told by the accessibility tree
    koema_comp.type_key(KEY_RIGHT);
    koema_comp.until_the_ilha_shows(&mut shell, &seen, "the volume has it", |_, screen| {
        held(screen, &["top"])
            .filter(|(_, what)| what == "button Volume")
            .map(|_| ())
    });
    koema_comp.type_key(KEY_UP);
    koema_comp.run_until(&mut shell, "95% on the server", |_, _| {
        volume("a").contains(" 95% ").then_some(())
    });
    widget(&mut koema_comp, &mut shell, "Volume: 95%");
    koema_comp.type_key(KEY_UP);
    koema_comp.run_until(&mut shell, "100% on the server", |_, _| {
        volume("a").contains(" 100% ").then_some(())
    });
    koema_comp.type_key(KEY_UP);
    koema_comp.idle(&mut shell);
    assert!(volume("a").contains(" 100% "), "stops at 100%");
    koema_comp.type_key(KEY_DOWN);
    koema_comp.run_until(&mut shell, "95% again", |_, _| {
        volume("a").contains(" 95% ").then_some(())
    });
    widget(&mut koema_comp, &mut shell, "Volume: 95%");
    // the keyboard did not leave the volume
    assert!(koema_comp.island_with_the_keyboard(&shell).is_some());
}

/// An Ilha whose first Widget is wider than its monitor scrolls, and the Widget that gets the
/// keyboard is brought into view: End shows the last it has, Home the first. The Widgets the room
/// hid are not reached by the keyboard.
#[test]
fn an_ilha_that_does_not_fit_its_monitor_scrolls_to_the_widget_with_the_keyboard() {
    let runtime_dir = runtime_dir("ilha-teclado-rola");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"top\"\nleft = [\"workspaces\"]\nright = [\"quick_settings\", \"tiling\"]\n",
    );
    let seen = Seen::start("shell-ilha-teclado-rola");
    let mut koema_comp = KoemaComp::new();
    // three Áreas, which make the first Widget wider than the monitor
    let config = runtime_dir.join("config/koema");
    std::fs::write(config.join("koema-comp.toml"), "[workspaces]\ninitial = 3\n").unwrap();
    koema_comp.state.load_config(&config);
    // a monitor narrower than the first Widget: the bar is as wide as it, less the gaps
    koema_comp.add_monitor("1", (90, 400));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1));
    let _app = TestWindow::open(
        &mut koema_comp,
        &mut shell,
        "org.koemaos.TestApp",
        "Janela de teste",
    );
    koema_comp.until_the_ilha_shows(&mut shell, &seen, "the last area", |_, screen| {
        island_window(screen, "top", "headless-1")
            .find("toggle button", "Área de Trabalho 3")
            .map(|_| ())
    });
    // the Widgets after the first are hidden, not out of sight: the tree has no trace of them
    let screen = koema_comp.read_the_ilha(&mut shell, &seen);
    assert!(
        island_window(&screen, "top", "headless-1")
            .find("button", "Tiling desligado")
            .is_none(),
        "the hidden Widget is not in the tree"
    );

    // where the Widget with the keyboard is in its bar, whole inside it or not
    let inside = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor| -> Option<(String, bool)> {
        let screen = koema_comp.read_the_ilha(shell, &seen);
        let ilha = island_window(&screen, "top", "headless-1");
        let node = ilha.nodes().iter().find(|node| node.focused)?;
        let (x, _, width, _) = seen.extents(node);
        let bar = koema_comp.islands(shell, 1)?[0][0].geometry;
        Some((node.name.clone(), x >= 0 && x + width <= bar.size.w))
    };
    koema_comp.chord(GESTURE);
    koema_comp.run_until(&mut shell, "the gesture", |k, s| k.island_with_the_keyboard(s));
    koema_comp.type_key(KEY_END);
    let deadline = Instant::now() + TIMEOUT;
    loop {
        // the scroll comes a moment after the keyboard, so it is waited for
        let at = inside(&mut koema_comp, &mut shell);
        if at
            .as_ref()
            .is_some_and(|(name, whole)| name == "Área de Trabalho 3" && *whole)
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "End put the keyboard on the last Widget, in view: {at:?}"
        );
    }
    // and a second after, still in view
    thread::sleep(Duration::from_millis(500));
    assert!(inside(&mut koema_comp, &mut shell).is_some_and(|(_, whole)| whole));
    koema_comp.type_key(KEY_HOME);
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let at = inside(&mut koema_comp, &mut shell);
        if at
            .as_ref()
            .is_some_and(|(name, whole)| name == "Área de Trabalho 1" && *whole)
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "Home put the keyboard on the first Widget, in view: {at:?}"
        );
    }
}

/// A Widget the room hides while it has the keyboard leaves the keyboard on a Widget that is
/// left, not nowhere: the text grows, the last Widgets no longer fit, and the one with the
/// keyboard was the last.
#[test]
fn a_widget_the_room_hides_with_the_keyboard_on_it_leaves_the_keyboard_on_a_widget_that_is_left() {
    use super::ilha_larga::{FOUR_MORE, World};
    let mut world = World::start("ilha-teclado-aperta", (1024, 768), "1.0", FOUR_MORE);
    let seen = &world.seen;
    let whole = world.koema_comp.read_the_ilha(&mut world.shell, seen);
    assert!(
        island_window(&whole, "main", "headless-1")
            .find("button", "Timer")
            .is_some(),
        "everything fits at the normal size"
    );
    world.koema_comp.chord(GESTURE);
    world
        .koema_comp
        .run_until(&mut world.shell, "the gesture", |k, s| {
            k.island_with_the_keyboard(s)
        });
    world.koema_comp.type_key(KEY_END);
    world.koema_comp.until_the_ilha_shows(
        &mut world.shell,
        seen,
        "the keyboard on the last Widget",
        |_, screen| {
            held(screen, &["main"])
                .filter(|(_, what)| what == "button Timer")
                .map(|_| ())
        },
    );
    // the text grows: the last Widgets no longer fit
    std::fs::write(
        world.config.join("appearance.toml"),
        "[accessibility]\ntext_scale = 1.5\n",
    )
    .unwrap();
    world.koema_comp.state.load_config(&world.config);
    let left = world.koema_comp.until_the_ilha_shows(
        &mut world.shell,
        seen,
        "the keyboard on a Widget that is left",
        |_, screen| {
            let ilha = island_window(screen, "main", "headless-1");
            let (_, what) = held(screen, &["main"])?;
            // the Timer is gone from the tree, and the keyboard is on something else
            (ilha.find("button", "Timer").is_none() && what != "button Timer").then_some(what)
        },
    );
    eprintln!("the keyboard went to {left}");
    // and it walks on from there: Right does not go to what is hidden
    world.koema_comp.type_key(KEY_RIGHT);
    world.koema_comp.idle(&mut world.shell);
    let screen = world.koema_comp.read_the_ilha(&mut world.shell, seen);
    let at = held(&screen, &["main"])
        .expect("the keyboard is still on the Ilha")
        .1;
    assert_ne!(at, "button Timer", "the keyboard did not reach the hidden Widget");
}

/// A Widget that goes while it has the keyboard does not leave it nowhere: the one beside it has
/// it; and what comes back does not take it.
#[test]
fn a_widget_that_goes_with_the_keyboard_on_it_leaves_the_keyboard_on_its_neighbour() {
    use super::battery_widget::{Machine, World};
    let mut world = World::start(
        "ilha-teclado-some",
        "\"workspaces\", \"battery\", \"tiling\"",
        &Machine::notebook(),
    );
    let _app = TestWindow::open(
        &mut world.koema_comp,
        &mut world.shell,
        "org.koemaos.TestApp",
        "Janela de teste",
    );
    let seen = &world.seen;
    // the three Widgets are there before the keyboard goes to the Ilha
    world
        .koema_comp
        .until_the_ilha_shows(&mut world.shell, seen, "the Tiling Widget", |_, screen| {
            island_window(screen, "main", "headless-1")
                .find("button", "Tiling desligado")
                .map(|_| ())
        });
    let held_name = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor| {
        let screen = koema_comp.read_the_ilha(shell, seen);
        let ilha = island_window(&screen, "main", "headless-1");
        ilha.nodes()
            .iter()
            .find(|node| node.focused)
            .map(|node| node.name.clone())
    };
    world.koema_comp.chord(GESTURE);
    world
        .koema_comp
        .run_until(&mut world.shell, "the gesture", |k, s| {
            k.island_with_the_keyboard(s)
        });
    // Right to the battery
    world.koema_comp.type_key(KEY_RIGHT);
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let name = held_name(&mut world.koema_comp, &mut world.shell);
        if name.as_deref().is_some_and(|name| name.starts_with("Bateria")) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the battery has the keyboard: {name:?}"
        );
    }
    // the battery goes (the machine has none), and the keyboard is on a Widget still
    world.upower.as_ref().expect("a fake UPower").show(None);
    let deadline = Instant::now() + TIMEOUT;
    let neighbour = loop {
        let name = held_name(&mut world.koema_comp, &mut world.shell);
        if let Some(name) = name.filter(|name| !name.starts_with("Bateria")) {
            break name;
        }
        assert!(Instant::now() < deadline, "the keyboard is left on no Widget");
    };
    assert!(
        neighbour.starts_with("Tiling"),
        "the one at its place, the Tiling: {neighbour:?}"
    );
    assert!(
        world.koema_comp.island_with_the_keyboard(&world.shell).is_some(),
        "still on the Ilha"
    );
    // the battery is back, and the keyboard stays where it was
    world
        .upower
        .as_ref()
        .unwrap()
        .show(Some(super::battery_widget::battery(60.0, 2, 3600, 0)));
    world.koema_comp.idle(&mut world.shell);
    assert_eq!(
        held_name(&mut world.koema_comp, &mut world.shell),
        Some(neighbour)
    );
}

/// The title of the window is a Widget that always shows, and says nothing with no window: with
/// the keyboard on it, the title going leaves the keyboard on the Widget beside it.
#[test]
fn a_title_that_goes_blank_with_the_keyboard_on_it_leaves_the_keyboard_on_its_neighbour() {
    let runtime_dir = runtime_dir("ilha-teclado-titulo");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"top\"\nleft = [\"workspaces\"]\nright = [\"window_title\"]\n",
    );
    let seen = Seen::start("shell-ilha-teclado-titulo");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1));
    let app = TestWindow::open(
        &mut koema_comp,
        &mut shell,
        "org.koemaos.TestApp",
        "Janela de teste",
    );
    koema_comp.until_the_ilha_shows(&mut shell, &seen, "the title", |_, screen| {
        island_window(screen, "top", "headless-1")
            .says("Janela de teste")
            .then_some(())
    });
    koema_comp.chord(GESTURE);
    koema_comp.run_until(&mut shell, "the gesture", |k, s| k.island_with_the_keyboard(s));
    koema_comp.type_key(KEY_END);
    koema_comp.until_the_ilha_shows(&mut shell, &seen, "the title has the keyboard", |_, screen| {
        held(screen, &["top"])
            .filter(|(_, what)| what.contains("Janela de teste"))
            .map(|_| ())
    });
    drop(app); // the app closes its window
    koema_comp.until_the_ilha_shows(&mut shell, &seen, "the keyboard on the Áreas", |_, screen| {
        held(screen, &["top"])
            .filter(|(_, what)| what.starts_with("toggle button"))
            .map(|_| ())
    });
    assert!(koema_comp.island_with_the_keyboard(&shell).is_some());
}

/// GTK takes the ring of the keyboard off a few seconds after the last key, unless the session
/// tells it not to (`gtk-keyboard-focus-visible-timeout`, which every program of the session that
/// goes through the shell's accessibility settings sets to 0): with no key for 9 s, longer than any
/// timeout GTK has, the Widget with the keyboard has its ring still. In the Ilha, and on the Barra
/// de Tarefas by its own gesture.
#[test]
fn the_outline_stays_nine_seconds_with_no_key_on_the_ilha_and_on_the_barra_de_tarefas() {
    const ALT_B: &[u32] = &[KEY_ALT, KEY_B];
    let runtime_dir = runtime_dir("ilha-teclado-anel-longo");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, TWO_BARS);
    let mut koema_comp = KoemaComp::new();
    let size = (1280, 720);
    let output = koema_comp.add_monitor("1", size);
    let mut shell = real_shell(&runtime_dir, None, None, None);
    let bars = koema_comp.run_until(&mut shell, "the two bars", |k, s| k.islands(s, 2));
    let _app = TestWindow::open(
        &mut koema_comp,
        &mut shell,
        "org.koemaos.TestApp",
        "Janela de teste",
    );
    let taskbar = koema_comp.bar(&shell, &output).unwrap().geometry;
    let accent = (106, 174, 240);
    let screen = std::cell::RefCell::new(camera::Screen::new(&output));
    // the fewest accent pixels in `area` over `ms`, frame by frame
    let fewest = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, area, ms| {
        let until = Instant::now() + Duration::from_millis(ms);
        let mut fewest = usize::MAX;
        while Instant::now() < until {
            koema_comp.turn(shell);
            let frame = screen.borrow_mut().frame(&mut koema_comp.state, false);
            fewest = fewest.min(accent_in(&frame, size.0, accent, area));
            thread::sleep(Duration::from_millis(5));
        }
        fewest
    };
    let settle = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, area, above| {
        let deadline = Instant::now() + TIMEOUT;
        while fewest(koema_comp, shell, area, 300) <= above {
            assert!(Instant::now() < deadline, "the outline came, in {area:?}");
        }
    };
    // the first bar of the Ilha, all of it: the first Widget has the keyboard, and has the ring
    let top = bars[0][0].geometry;
    let island = (
        top.loc.x,
        top.loc.y,
        top.loc.x + top.size.w,
        top.loc.y + top.size.h,
    );
    let unseen = fewest(&mut koema_comp, &mut shell, island, 300);
    koema_comp.chord(GESTURE);
    koema_comp.run_until(&mut shell, "the gesture", |k, s| k.island_with_the_keyboard(s));
    settle(&mut koema_comp, &mut shell, island, unseen + 40);
    let held = fewest(&mut koema_comp, &mut shell, island, 9000);
    assert!(
        held > unseen + 40,
        "the Ilha's ring stays 9 s with no key: {unseen} → {held}"
    );
    koema_comp.type_key(KEY_ESC);
    koema_comp.run_until(&mut shell, "Esc lets the keyboard go", |k, s| {
        k.island_with_the_keyboard(s).is_none().then_some(())
    });

    // the Barra de Tarefas, by its own gesture
    let items = (0, taskbar.loc.y, size.0, taskbar.loc.y + taskbar.size.h / 2);
    let unseen = fewest(&mut koema_comp, &mut shell, items, 300);
    koema_comp.chord(ALT_B);
    koema_comp.run_until(&mut shell, "Mod+B gives the bar the keyboard", |k, s| {
        k.taskbar_with_the_keyboard(s)
    });
    settle(&mut koema_comp, &mut shell, items, unseen + 50);
    let held = fewest(&mut koema_comp, &mut shell, items, 9000);
    assert!(
        held > unseen + 50,
        "the Barra de Tarefas' ring stays 9 s with no key: {unseen} → {held}"
    );
}

/// Every type of Widget, on two bars, as an Ilha that shows them all would have them.
const EVERY_WIDGET: &str = "[[bar]]\nname = \"top\"\n\
    left = [\"workspaces\", \"window_title\", \"tiling\", \"tiling_layout\", \"stack\", \"tiling_control\"]\n\
    center = [\"clock\", \"calendar\", \"timer\", \"weather\"]\n\
    right = [\"cpu_memory\", \"network_speed\", \"volume\", \"brightness\"]\n\n\
    [[bar]]\nname = \"second\"\n\
    left = [\"media\", \"keyboard_layout\", \"notifications\", \"do_not_disturb\"]\n\
    right = [\"quick_settings\", \"bluetooth\", \"network\", \"privacy\", \"battery\"]\n";

/// Walks the keyboard through every Widget the Ilha shows, and tells what the screen reader
/// is told at each stop: its role, its name and its description.
#[test]
fn every_widget_the_keyboard_reaches_has_a_name_and_a_state_for_the_screen_reader() {
    let runtime_dir = runtime_dir("ilha-teclado-nomes");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, EVERY_WIDGET);
    let seen = Seen::start("shell-ilha-teclado-nomes");
    let mut koema_comp = KoemaComp::new();
    // wide enough for every Widget: what does not fit is hidden, and this walks them all
    koema_comp.add_monitor("1", (3840, 2160));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the two bars", |k, s| k.islands(s, 2));
    let _app = TestWindow::open(
        &mut koema_comp,
        &mut shell,
        "org.koemaos.TestApp",
        "Janela de teste",
    );
    // the Widgets are all there before the keyboard goes to the Ilha: the last of each bar
    koema_comp.until_the_ilha_shows(&mut shell, &seen, "the last Widgets", |_, screen| {
        let last = |bar: &str, name: &str| {
            island_window(screen, bar, "headless-1")
                .find("button", name)
                .map(drop)
        };
        last("top", "Brilho")?;
        last("second", "Rede")
    });
    koema_comp.chord(GESTURE);
    koema_comp.run_until(&mut shell, "the gesture", |k, s| k.island_with_the_keyboard(s));
    let mut stops: Vec<(usize, String, String, String, bool)> = Vec::new();
    let mut now =
        koema_comp.until_the_ilha_shows(&mut shell, &seen, "a Widget has the keyboard", |_, screen| {
            held(screen, &["top", "second"]).map(|_| koema_comp_screen(screen))
        });
    for _ in 0..60 {
        let (bar, node) = &now;
        let stop = (
            *bar,
            node.role.clone(),
            node.name.clone(),
            seen.description(node),
            node.expanded,
        );
        stops.push(stop.clone());
        koema_comp.type_key(KEY_RIGHT);
        // the keyboard goes to the next Widget, which is waited for; only a keyboard that is on the
        // same one at the deadline is at the end of the Ilha
        let deadline = Instant::now() + Duration::from_secs(5);
        let next = loop {
            let screen = koema_comp.read_the_ilha(&mut shell, &seen);
            if held(&screen, &["top", "second"]).is_some() {
                let (bar, node) = koema_comp_screen(&screen);
                if (bar, &node.role, &node.name) != (stop.0, &stop.1, &stop.2) {
                    break Some((bar, node));
                }
            }
            if Instant::now() > deadline {
                break None;
            }
        };
        match next {
            Some(next) => now = next,
            None => break,
        }
    }
    // every Widget with something to show or do, in screen order: the bar of the top, its three
    // Zonas, then the second bar; the ones that need a service this test does not run (the media
    // player, the privacy, the battery, the layout of the keyboard, the notifications) are not there
    let names: Vec<(usize, &str, &str)> = stops
        .iter()
        .map(|(bar, role, name, _, _)| (*bar, role.as_str(), name.as_str()))
        .collect();
    let expected: [(usize, &str, &str); 15] = [
        (0, "toggle button", "Área de Trabalho 1"),
        (0, "label", "Janela de teste"),
        (0, "button", "Tiling desligado"),
        (0, "toggle button", "Tiling"),
        (0, "label", ""),
        (0, "button", "Calendário"),
        (0, "button", "Timer"),
        (0, "button", "Clima"),
        (0, "button", "Processador e memória"),
        (0, "button", "Velocidade da rede"),
        (0, "button", "Volume"),
        (0, "button", "Brilho"),
        (1, "button", "Ajustes rápidos"),
        (1, "button", "Bluetooth"),
        (1, "button", "Rede"),
    ];
    assert_eq!(
        names.len(),
        expected.len(),
        "the Widgets the keyboard reaches: {stops:#?}"
    );
    for ((bar, role, name), (want_bar, want_role, want_name)) in names.iter().zip(expected) {
        // the clock says the time, which changes: it is the label with a digit
        let named = *name == want_name || (want_name.is_empty() && name.chars().any(|c| c.is_ascii_digit()));
        assert!(
            *bar == want_bar && *role == want_role && named,
            "{:?} is not {:?}: {stops:#?}",
            (bar, role, name),
            (want_bar, want_role, want_name)
        );
        assert!(!name.is_empty(), "every Widget has a name: {stops:#?}");
    }
    // what a value says, the screen reader is told after the name
    for (_, _, name, description, _) in &stops {
        let has_value = [
            "Tiling desligado",
            "Calendário",
            "Timer",
            "Clima",
            "Processador e memória",
            "Velocidade da rede",
            "Volume",
            "Brilho",
            "Bluetooth",
            "Rede",
        ];
        assert!(
            !has_value.contains(&name.as_str()) || !description.is_empty(),
            "{name} says its state: {stops:#?}"
        );
    }
}

/// The node with the keyboard, and the bar it is on.
fn koema_comp_screen(screen: &seen::Screen) -> (usize, seen::Node) {
    for (at, name) in ["top", "second"].iter().enumerate() {
        let bar = island_window(screen, name, "headless-1");
        if let Some(node) = bar.nodes().iter().find(|node| node.focused) {
            return (at, node.clone());
        }
    }
    unreachable!("a Widget has the keyboard")
}
