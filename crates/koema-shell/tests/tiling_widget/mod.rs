//! The Ilha's Widget of the Tiling against Koema Comp and the real shell: the icon says whether the
//! Tiling of the Área de Trabalho of its monitor is on and its layout, a click opens the Painel do
//! Widget (the switch and the layouts, to be driven from the keyboard or by the pointer), the
//! middle button turns the Tiling on and off, a change by another way is seen, and the screen
//! says what changed even with one window alone.
use super::*;
/// The Painel do Widget, as the accessibility tree names its window.
pub(crate) const PAINEL: &str = "Tiling do monitor headless-1";
/// The card that says a change.
pub(crate) const CARD: &str = "Indicador do Tiling";
pub(crate) const SWITCH: &str = "Tiling nesta Área de Trabalho";
pub(crate) const BTN_MIDDLE: u32 = 0x112;
pub(crate) const KEY_TAB: u32 = 15;
pub(crate) const KEY_ENTER: u32 = 28;
pub(crate) const KEY_RIGHT: u32 = 106;
pub(crate) const KEY_DOWN: u32 = 108;
const KEY_T: u32 = 20;
const KEY_LEFTALT: u32 = 56;

impl KoemaComp {
    /// What the accessibility tree shows, read in a thread of its own while Koema Comp keeps running.
    /// A read made by the thread that runs Koema Comp waits for the shell, which waits for Koema Comp
    /// to answer it, until the read gives up, seconds later: every step that reads a window the
    /// shell has just made would take that long, and a card that goes by itself would be gone.
    pub(crate) fn read_screen(&mut self, shell: &mut ShellSupervisor, seen: &Seen) -> seen::Screen {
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
    pub(crate) fn until_screen<T>(
        &mut self,
        shell: &mut ShellSupervisor,
        seen: &Seen,
        what: &str,
        mut found: impl FnMut(&Self, &seen::Screen) -> Option<T>,
    ) -> T {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let screen = self.read_screen(shell, seen);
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
}

/// The Área de Trabalho of the first monitor that is shown, as Koema Comp answers the query.
pub(crate) fn shown_area(koema_comp: &mut KoemaComp) -> serde_json::Value {
    let areas = asked(koema_comp, r#"{"query":"workspaces"}"#);
    let shown = areas
        .as_array()
        .unwrap()
        .iter()
        .find(|area| area["shown"] == true);
    shown.expect("an Área is shown").clone()
}

/// The thing named `name` of the first bar of the Ilha, as `screen` shows it.
pub(crate) fn on_the_ilha(screen: &seen::Screen, name: &str) -> Option<seen::Node> {
    island_window(screen, "main", "headless-1")
        .find("button", name)
        .cloned()
}

/// The Painel do Widget, as `screen` shows it.
pub(crate) fn painel_of(screen: &seen::Screen) -> seen::Screen {
    screen.window(PAINEL)
}

/// Where the middle of `node`, a thing of the first bar of the Ilha, is on the monitor.
pub(crate) fn middle_of(
    koema_comp: &mut KoemaComp,
    shell: &mut ShellSupervisor,
    seen: &Seen,
    node: &seen::Node,
) -> (f64, f64) {
    let bars = koema_comp.run_until(shell, "the bar", |k, s| k.islands(s, 1));
    let bar = bars[0][0].geometry;
    let (x, y, width, height) = seen.extents(node);
    (
        f64::from(bar.loc.x + x + width / 2),
        f64::from(bar.loc.y + y + height / 2),
    )
}

/// Where the middle of `node`, a thing of the open Painel do Widget, is on the monitor.
pub(crate) fn middle_of_in_the_painel(
    koema_comp: &mut KoemaComp,
    shell: &mut ShellSupervisor,
    seen: &Seen,
    node: &seen::Node,
) -> (f64, f64) {
    let panel = koema_comp.run_until(shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    let (x, y, width, height) = seen.extents(node);
    (
        f64::from(panel.geometry.loc.x + x + width / 2),
        f64::from(panel.geometry.loc.y + y + height / 2),
    )
}

/// The name of the card of the picker that has the keyboard, if one has.
fn card_with_the_keyboard(screen: &seen::Screen) -> Option<String> {
    let painel = painel_of(screen);
    let cards = painel.all("grid cell");
    cards
        .iter()
        .find(|card| card.focused)
        .map(|card| card.name.clone())
}

/// Types the keys until the card of the picker named `name` has the keyboard: Tab from the
/// switch reaches the cards, then `keys` in turn go between them. Each key is followed by a
/// reading, up to a second and a half, for the keyboard to have moved.
pub(crate) fn focus_card(
    koema_comp: &mut KoemaComp,
    shell: &mut ShellSupervisor,
    seen: &Seen,
    name: &str,
    keys: [u32; 2],
) {
    let mut now = card_with_the_keyboard(&koema_comp.read_screen(shell, seen));
    let mut arrows = 0;
    for _ in 0..24 {
        if now.as_deref() == Some(name) {
            return;
        }
        // the first arrow is `keys[0]`, whatever the Tabs before it
        koema_comp.type_key(if now.is_none() {
            KEY_TAB
        } else {
            arrows += 1;
            keys[(arrows - 1) % 2]
        });
        let moved_by = Instant::now() + Duration::from_millis(1500);
        let before = now.clone();
        loop {
            now = card_with_the_keyboard(&koema_comp.read_screen(shell, seen));
            if now != before || Instant::now() > moved_by {
                break;
            }
        }
    }
    panic!("{name} not reached, the keyboard is on {now:?}");
}

/// The Widget shows the state and the layout of the Área of its monitor; the middle button turns
/// the Tiling on and off; a click opens the Painel, whose switch turns it and whose cards choose
/// the layout, by the pointer and from the keyboard; what is done by Koema Comp's own commands, or by
/// going to another Área, is seen by the Widget and by the open Painel.
#[test]
fn the_ilhas_tiling_widget_shows_the_state_opens_its_painel_and_turns_with_the_middle_button() {
    let runtime_dir = runtime_dir("ilha-tiling-icone");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"tiling\"]\n",
    );
    let seen = Seen::start("shell-ilha-tiling-icone");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    // an Área that floats: the Widget says so, and there is no layout in force
    let off = koema_comp.until_screen(&mut shell, &seen, "the Widget, off", |_, screen| {
        on_the_ilha(screen, "Tiling desligado")
    });
    assert_eq!(shown_area(&mut koema_comp)["mode"], "floating");
    // the middle button turns the Tiling on, with no Painel, and again turns it off
    let on_widget = middle_of(&mut koema_comp, &mut shell, &seen, &off);
    koema_comp.press_and_release_button(on_widget, BTN_MIDDLE);
    let screen = koema_comp.until_screen(&mut shell, &seen, "the Widget, on", |_, screen| {
        on_the_ilha(screen, "Tiling ligado: BSP").map(|_| ())?;
        Some(screen.window(PAINEL).dump())
    });
    assert_eq!(shown_area(&mut koema_comp)["mode"], "tiling");
    assert_eq!(screen, "", "no Painel was opened by the middle button");
    koema_comp.press_and_release_button(on_widget, BTN_MIDDLE);
    koema_comp.until_screen(&mut shell, &seen, "the Widget, off again", |_, screen| {
        on_the_ilha(screen, "Tiling desligado")
    });
    assert_eq!(shown_area(&mut koema_comp)["mode"], "floating");
    // a click opens the Painel, which says what the Tiling is and gives the keyboard to it
    koema_comp.press_and_release(on_widget);
    koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
    let screen = koema_comp.until_screen(&mut shell, &seen, "its switch and cards", |_, screen| {
        let painel = painel_of(screen);
        let marked = painel.find("grid cell", "BSP").is_some_and(|card| card.chosen);
        (painel.find("switch", SWITCH).is_some() && painel.names("grid cell").len() == 7 && marked)
            .then(|| painel.dump())
    });
    let switch = painel_of(&koema_comp.read_screen(&mut shell, &seen))
        .find("switch", SWITCH)
        .cloned()
        .unwrap();
    assert!(!switch.chosen, "{screen}");
    // the layout an Área gets when the Tiling is turned on is the default, BSP, and it is marked
    assert!(screen.contains("grid cell \"BSP\" (chosen)"), "{screen}");
    // the switch turns the Tiling on, in Koema Comp, at once
    seen.click(&switch);
    koema_comp.until_screen(&mut shell, &seen, "the Tiling on by the switch", |_, screen| {
        on_the_ilha(screen, "Tiling ligado: BSP")
    });
    assert_eq!(shown_area(&mut koema_comp)["mode"], "tiling");
    // a layout chosen with the pointer: a click on its card
    let screen = koema_comp.read_screen(&mut shell, &seen);
    let card = painel_of(&screen).find("grid cell", "Colunas").cloned().unwrap();
    let at = middle_of_in_the_painel(&mut koema_comp, &mut shell, &seen, &card);
    koema_comp.press_and_release(at);
    koema_comp.until_screen(&mut shell, &seen, "Colunas in force", |_, screen| {
        on_the_ilha(screen, "Tiling ligado: Colunas")
    });
    assert_eq!(shown_area(&mut koema_comp)["layout"], "columns");
    koema_comp.until_screen(&mut shell, &seen, "Colunas marked", |_, screen| {
        painel_of(screen)
            .find("grid cell", "Colunas")
            .filter(|card| card.chosen)
            .map(|_| ())
    });
    // a layout chosen from the keyboard: Tab to the cards, the arrows, Enter
    focus_card(
        &mut koema_comp,
        &mut shell,
        &seen,
        "Linhas",
        [KEY_RIGHT, KEY_DOWN],
    );
    koema_comp.type_key(KEY_ENTER);
    koema_comp.until_screen(&mut shell, &seen, "Linhas in force", |_, screen| {
        on_the_ilha(screen, "Tiling ligado: Linhas")
    });
    assert_eq!(shown_area(&mut koema_comp)["layout"], "rows");
    // what Koema Comp's own commands do is seen, with the Painel still open
    asked(&mut koema_comp, r#"{"command":"next-tiling-layout"}"#);
    koema_comp.until_screen(&mut shell, &seen, "the next layout seen", |_, screen| {
        on_the_ilha(screen, "Tiling ligado: Pilha vertical")?;
        painel_of(screen)
            .find("grid cell", "Pilha vertical")
            .filter(|card| card.chosen)
            .map(|_| ())
    });
    asked(&mut koema_comp, r#"{"command":"toggle-tiling"}"#);
    koema_comp.until_screen(&mut shell, &seen, "the switch off, by a command", |_, screen| {
        let switch = painel_of(screen).find("switch", SWITCH).cloned()?;
        (!switch.chosen && on_the_ilha(screen, "Tiling desligado").is_some()).then_some(())
    });
    // the layout is kept while it floats, and the Widget says it is off
    assert_eq!(shown_area(&mut koema_comp)["layout"], "vertical_stack");
    // Esc takes the Painel away; a second Área has a Tiling of its own, off, and the first keeps
    // its own when the user goes back
    koema_comp.type_key(1);
    koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
    asked(&mut koema_comp, r#"{"command":"toggle-tiling"}"#);
    koema_comp.until_screen(&mut shell, &seen, "on in the first", |_, screen| {
        on_the_ilha(screen, "Tiling ligado: Pilha vertical")
    });
    asked(&mut koema_comp, r#"{"command":"new-workspace"}"#);
    koema_comp.until_screen(&mut shell, &seen, "off in the second", |_, screen| {
        on_the_ilha(screen, "Tiling desligado")
    });
    asked(&mut koema_comp, r#"{"command":"previous-workspace"}"#);
    koema_comp.until_screen(&mut shell, &seen, "on in the first again", |_, screen| {
        on_the_ilha(screen, "Tiling ligado: Pilha vertical")
    });
}

/// With one window alone the screen says it: a card at the bottom, "Tiling ligado: BSP" with the
/// layout's icon, and "Tiling desligado"; none when Koema Comp first tells, none for going to
/// another Área, and it goes by itself, taking no click. The first change is made by the shortcut,
/// the keys of a person; the others by Koema Comp's commands.
#[test]
fn with_one_window_alone_the_screen_says_the_tiling_turned_on_and_off() {
    let runtime_dir = runtime_dir("aviso-tiling");
    pin(&runtime_dir, &[]);
    // the card stays long enough to be read from the screen, whatever the load of the machine
    std::fs::write(runtime_dir.join("tiling-card-ms"), "4000").unwrap();
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"tiling\"]\n",
    );
    let seen = Seen::start("shell-aviso-tiling");
    let mut koema_comp = KoemaComp::new();
    koema_comp.state.window_mode = true;
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.until_screen(&mut shell, &seen, "the Widget", |_, screen| {
        on_the_ilha(screen, "Tiling desligado")
    });
    let _one = TestWindow::open(&mut koema_comp, &mut shell, "org.example.One", "Um");
    koema_comp.idle(&mut shell);
    let screen = koema_comp.read_screen(&mut shell, &seen);
    assert!(
        screen.window(CARD).nodes().is_empty(),
        "nothing to say before a change: {}",
        screen.window(CARD).dump()
    );
    // the shortcut, as a person presses it (the window mode, where Mod is the Alt key)
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    // it takes no click: its input region is empty, checked while the card is read
    let takes_no_click = |koema_comp: &KoemaComp| {
        let map = layer_map_for_output(&koema_comp.outputs[0]);
        let layers: Vec<_> = map.layers().filter(|l| l.namespace() == "koema-osd").collect();
        layers.iter().any(|layer| {
            with_states(layer.wl_surface(), |states| {
                let mut attributes = states.cached_state.get::<SurfaceAttributes>();
                attributes.current().input_region.clone()
            })
            .is_some_and(|region| region.rects.is_empty())
        })
    };
    koema_comp.until_screen(&mut shell, &seen, "the card, on, taking no click", |k, screen| {
        (screen.window(CARD).says("Tiling ligado: BSP") && takes_no_click(k)).then_some(())
    });
    assert_eq!(shown_area(&mut koema_comp)["mode"], "tiling");
    // and it goes by itself
    koema_comp.until_screen(&mut shell, &seen, "the card gone", |_, screen| {
        screen.window(CARD).nodes().is_empty().then_some(())
    });
    // off, by another way, says so again
    asked(&mut koema_comp, r#"{"command":"set-tiling","on":false}"#);
    koema_comp.until_screen(&mut shell, &seen, "the card, off", |_, screen| {
        screen.window(CARD).says("Tiling desligado").then_some(())
    });
    // a new layout while it is on is said too
    asked(&mut koema_comp, r#"{"command":"set-tiling","on":true}"#);
    koema_comp.until_screen(&mut shell, &seen, "the card, on again", |_, screen| {
        screen.window(CARD).says("Tiling ligado: BSP").then_some(())
    });
    asked(
        &mut koema_comp,
        r#"{"command":"set-tiling-layout","layout":"grid"}"#,
    );
    koema_comp.until_screen(&mut shell, &seen, "the layout said", |_, screen| {
        screen.window(CARD).says("Layout: Grade").then_some(())
    });
    koema_comp.until_screen(&mut shell, &seen, "the card gone at last", |_, screen| {
        screen.window(CARD).nodes().is_empty().then_some(())
    });
    // another Área is no change of the Tiling: nothing is said
    asked(&mut koema_comp, r#"{"command":"new-workspace"}"#);
    koema_comp.until_screen(&mut shell, &seen, "the Widget of the new Área", |_, screen| {
        on_the_ilha(screen, "Tiling desligado")
    });
    koema_comp.idle(&mut shell);
    let screen = koema_comp.read_screen(&mut shell, &seen);
    assert!(
        screen.window(CARD).nodes().is_empty(),
        "{}",
        screen.window(CARD).dump()
    );
}
