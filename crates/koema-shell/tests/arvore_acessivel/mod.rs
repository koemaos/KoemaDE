//! What the screen reader finds in the Shell, with no screen and no Orca: the real Shell against
//! Koema Comp, the accessibility tree read over the test's own private accessibility bus. A
//! widget of the bars or of a panel that takes the keyboard (or is a control) must have an
//! accessible name, or Orca has nothing to say when the keyboard gets there.
use super::*;

const KEY_ESC: u32 = 1;

/// The roles whose widgets are controls: they need a name even if the toolkit does not say that
/// the keyboard reaches them.
const CONTROLS: &[&str] = &[
    "button",
    "toggle button",
    "check box",
    "radio button",
    "slider",
    "spin button",
    "text box",
    "password text",
    "combo box",
    "menu item",
    "list item",
    "grid cell",
    "page tab",
    "switch",
    "link",
    "scroll pane",
    "list",
    "grid",
];

/// A thing that takes the keyboard, or is a control, with no name: told with the named things
/// around it, to find it by.
fn nameless(screen: &seen::Screen, what: &str) -> Vec<String> {
    let nodes = screen.nodes();
    let mut found = Vec::new();
    for (at, node) in nodes.iter().enumerate() {
        // a label with no text (the title of no window) is no stop of the keyboard: the bars leave it out
        let blank_label = node.role == "label";
        if !(node.focusable && !blank_label || CONTROLS.contains(&node.role.as_str())) || !node.name.trim().is_empty() {
            continue;
        }
        // the nearest ancestors that have a name: the nodes before it that are less deep
        let mut depth = node.depth();
        let mut inside = Vec::new();
        for before in nodes[..at].iter().rev() {
            if before.depth() < depth {
                depth = before.depth();
                if !before.name.is_empty() {
                    inside.push(format!("{} {:?}", before.role, before.name));
                }
            }
        }
        inside.truncate(3);
        let around: Vec<_> = nodes[at.saturating_sub(2)..(at + 3).min(nodes.len())]
            .iter()
            .map(|n| format!("{} {:?}", n.role, n.name))
            .collect();
        found.push(format!(
            "{what}: a {} with no name (focusable: {}), inside {}; around it {}",
            node.role,
            node.focusable,
            inside.join(" in "),
            around.join(", ")
        ));
    }
    found
}

/// A bar with every Widget of the Ilha, so that every Widget's button is in the tree.
fn every_widget() -> String {
    let all = koema_config::island::Widget::TYPES.map(|widget| format!("\"{}\"", widget.type_name())).join(", ");
    format!("[[bar]]\nname = \"main\"\nleft = [{all}]\n")
}

/// The windows (surfaces of the Shell) the tree shows now, by name.
fn windows(screen: &seen::Screen) -> Vec<String> {
    screen
        .nodes()
        .iter()
        .filter(|node| node.role == "window")
        .map(|node| node.name.clone())
        .collect()
}

/// The button names of the bars that open a panel (the others change the desktop or the tiling).
const OPENERS: &[&str] = &["Ajustes rápidos", "Relógio", "Rede", "Volume", "Notificações", "Clima"];
const ALT_S: &[u32] = &[56, 31];

#[test]
fn every_control_of_the_bars_the_ilha_and_their_panels_has_a_name_and_the_keyboard_finds_it() {
    let runtime_dir = runtime_dir("arvore-acessivel");
    pin(&runtime_dir, &[]);
    island(&runtime_dir, &every_widget());
    let seen = Seen::start("shell-arvore-acessivel");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1920, 1080));
    let mut shell = real_shell(&runtime_dir, Some("cairo"), None, Some(&seen));
    koema_comp.run_until(&mut shell, "the bars", |k, s| k.bars_with_blur(s, 3));
    koema_comp.pause(&mut shell, 1500);

    let mut wrong = Vec::new();
    let mut seen_windows = std::collections::BTreeSet::new();
    let screen = koema_comp.read_the_ilha(&mut shell, &seen);
    wrong.extend(nameless(&screen, "the bars at rest"));
    let bar = screen.window("Barra de Tarefas do monitor headless-1");
    for (role, name) in [
        ("button", "Menu Iniciar"),
        ("button", "Ajustes rápidos"),
        ("button", "Mostrar a área de trabalho"),
    ] {
        assert!(bar.find(role, name).is_some(), "{role} {name:?}: {}", bar.dump());
    }
    let named: Vec<String> = bar.names("button").iter().map(|name| name.to_string()).collect();

    // the Menu Iniciar: the shortcut opens it (its button is a picture with a click and has no action
    // for a screen reader to call, which the first panel below would need)
    koema_comp.chord(ALT_S);
    koema_comp.run_until(&mut shell, "the Menu", |_, _| {
        seen.screen().window("Menu Iniciar do monitor headless-1").find("button", "Desligar").map(|_| ())
    });
    let screen = koema_comp.read_the_ilha(&mut shell, &seen);
    seen_windows.extend(windows(&screen));
    wrong.extend(nameless(&screen, "the Menu Iniciar"));
    koema_comp.type_key(KEY_ESC);
    koema_comp.pause(&mut shell, 600);

    // each panel a button opens: its controls too
    for name in OPENERS {
        let screen = koema_comp.read_the_ilha(&mut shell, &seen);
        // the clock's name is the time and the date
        let is = |node: &seen::Node| {
            node.role == "button"
                && (node.name == *name || *name == "Relógio" && node.name.starts_with(|c: char| c.is_ascii_digit()))
        };
        let Some(button) = screen.nodes().iter().find(|node| is(node)) else {
            continue;
        };
        seen.click(button);
        koema_comp.pause(&mut shell, 1200);
        let screen = koema_comp.read_the_ilha(&mut shell, &seen);
        seen_windows.extend(windows(&screen));
        wrong.extend(nameless(&screen, &format!("after {name:?}")));
        if *name == "Ajustes rápidos" {
            // the panel the keyboard walks: each power button by its name and role
            let panel = screen.window("Ajustes rápidos do monitor headless-1");
            for button in ["Bloquear", "Suspender", "Reiniciar", "Desligar", "Sair"] {
                assert!(panel.find("button", button).is_some(), "{button}: {}", panel.dump());
            }
        }
        koema_comp.type_key(KEY_ESC);
        koema_comp.pause(&mut shell, 600);
    }
    // the panels were really open when they were read: a panel that did not open has no controls to lack a name
    for panel in ["Menu Iniciar", "Ajustes rápidos", "Calendário", "Volume"] {
        let window = format!("{panel} do monitor headless-1");
        assert!(seen_windows.contains(&window), "{window} never showed: {seen_windows:?}");
    }
    wrong.sort();
    wrong.dedup();
    assert!(wrong.is_empty(), "{}\nthe bar's buttons: {named:?}", wrong.join("\n"));
}

/// A window that opens has the keyboard from the start, before its toolkit has told the
/// accessibility bus of itself, and the screen reader never hears its title. With the reader
/// running, Koema Comp takes the keyboard from the window a moment after it opens and gives it
/// back, once: the toolkit announces the window again, now that it is on the bus.
#[test]
fn a_window_that_opens_is_announced_by_taking_the_keyboard_and_giving_it_back_once() {
    use koema_comp::screen_reader::ScreenReader;
    let runtime_dir = runtime_dir("arvore-janela-nova");
    pin(&runtime_dir, &[]);
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koema_comp.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));

    // a reader that runs (any program that stays: it is never spoken to)
    let config = runtime_dir.join("config/koema");
    std::fs::write(config.join("appearance.toml"), "[accessibility]\nscreen_reader = true\n").unwrap();
    koema_comp.state.screen_reader = Some(ScreenReader::new(
        "sleep".into(),
        vec!["30".into()],
        Vec::new(),
        koema_comp::shell::RestartPolicy::default(),
    ));
    koema_comp.state.load_config(&config);
    koema_comp.state.poll_screen_reader(Instant::now());

    let mut app = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.TestApp", "Janela de teste");
    assert!(app.sync(&mut koema_comp, &mut shell).keyboard, "the window opens with the keyboard");
    let after = |seconds: u64| Instant::now() + Duration::from_secs(seconds);

    koema_comp.state.poll_screen_reader(after(1));
    assert!(app.sync(&mut koema_comp, &mut shell).keyboard, "not yet: the toolkit is still starting");
    koema_comp.state.poll_screen_reader(after(2));
    assert!(!app.sync(&mut koema_comp, &mut shell).keyboard, "the keyboard taken for a moment");
    koema_comp.state.poll_screen_reader(after(3));
    assert!(app.sync(&mut koema_comp, &mut shell).keyboard, "and given back to the same window");
    koema_comp.state.poll_screen_reader(after(10));
    assert!(app.sync(&mut koema_comp, &mut shell).keyboard, "only once");

    // with no reader, a window keeps the keyboard all the time
    koema_comp.state.screen_reader.as_mut().unwrap().set_wanted(false, Instant::now(), false);
    let mut other = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.TestApp2", "Outra");
    koema_comp.state.poll_screen_reader(after(20));
    assert!(other.sync(&mut koema_comp, &mut shell).keyboard, "no reader, no nudge");
}

/// The capture bar, with Vídeo marked so that its switches are there, and the sign of a recording
/// on the Barra de Tarefas: every control has a name and a role, and the keyboard finds them.
#[test]
fn the_capture_bar_and_the_sign_of_a_recording_have_names_for_the_screen_reader() {
    use super::captura::{Rig, recording_sign};
    let mut rig = Rig::new("arvore-captura", &[(1280, 720)]);
    rig.open_the_bar();
    rig.press("toggle button", "Vídeo");
    let bar = rig.bar_where("the switches", |bar| bar.find("toggle button", "Microfone").is_some());
    let mut wrong = nameless(&bar, "the capture bar");
    for (role, name) in [
        ("toggle button", "Área"),
        ("toggle button", "Tela inteira"),
        ("toggle button", "Janela"),
        ("toggle button", "Foto"),
        ("toggle button", "Vídeo"),
        ("toggle button", "Som do computador"),
        ("toggle button", "Microfone"),
        ("toggle button", "30 quadros por segundo"),
        ("toggle button", "60 quadros por segundo"),
        ("button", "Fechar a barra de captura"),
    ] {
        assert!(bar.find(role, name).is_some(), "{role} {name:?}: {}", bar.dump());
    }
    // Janela is dimmed for Vídeo, and says why to the screen reader
    assert!(!bar.find("toggle button", "Janela").unwrap().sensitive);

    rig.press("toggle button", "Tela inteira");
    let sign = rig.until("the sign", |_, screen| recording_sign(screen));
    assert_eq!(sign.role, "button");
    assert!(sign.name.starts_with("Parar a gravação da tela 0"), "{sign:?}");
    assert!(sign.focusable, "{sign:?}");
    wrong.extend(nameless(&rig.read(), "the sign of the recording"));
    assert!(wrong.is_empty(), "{wrong:#?}");
}
