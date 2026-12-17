//! The Ilha's Widget of the Tiling, its Painel do Widget and the Indicador do Tiling, in both
//! built-in Temas over the light and the dark Plumagem: the Widget with the Tiling off and on in
//! each of the seven layouts (the default Ilha, as it comes from the factory), the Painel do
//! Widget off and on, the Indicador with one window alone, the keyboard on a layout card, the text
//! 1.5 times larger and the alto contraste; and a use from nothing to windows arranged, a picture
//! of the whole monitor at each step.
//!
//! Pictures are `tiling-<scene>-<tema>-<plumagem>.png`; `KOEMA_SCENE` names one scene (or several
//! with a comma between them) to draw, and `KOEMA_LOOK` one of the four looks (0 to 3).

use super::*;
use crate::tiling_widget::{
    CARD, KEY_DOWN, KEY_ENTER, KEY_RIGHT, SWITCH, focus_card, middle_of, on_the_ilha, painel_of, shown_area,
};

const KEY_ESC: u32 = 1;

/// The seven layouts of Koema Comp: its name for each and what the Widget says.
const LAYOUTS: [(&str, &str); 7] = [
    ("bsp", "BSP"),
    ("columns", "Colunas"),
    ("rows", "Linhas"),
    ("vertical_stack", "Pilha vertical"),
    ("horizontal_stack", "Pilha horizontal"),
    ("ultrawide_vertical_stack", "Pilha para ultrawide"),
    ("grid", "Grade"),
];

/// The two Temas over the two Plumagens: the Tema's name, the `color_scheme`, the Plumagem's name
/// and its image.
const LOOKS: [(&str, &str, &str, &str); 4] = [
    (
        "escuro",
        "dark",
        "plumagem-clara",
        "koema-plumagem-claro-3840x2160.png",
    ),
    (
        "escuro",
        "dark",
        "plumagem-escura",
        "koema-plumagem-escuro-3840x2160.png",
    ),
    (
        "claro",
        "light",
        "plumagem-clara",
        "koema-plumagem-claro-3840x2160.png",
    ),
    (
        "claro",
        "light",
        "plumagem-escura",
        "koema-plumagem-escuro-3840x2160.png",
    ),
];

/// What a person's accessibility settings add to `appearance.toml`.
const LARGER_TEXT: &str = "\n[accessibility]\ntext_scale = 1.5\n";
const HIGH_CONTRAST: &str = "\n[accessibility]\nhigh_contrast = true\n";

/// The colours of the windows of the pictures, [B, G, R, A]: a steel blue, an orange and a green.
const COLOURS: [[u8; 4]; 3] = [
    [0xc0, 0x90, 0x60, 0xff],
    [0x50, 0x90, 0xe8, 0xff],
    [0x70, 0xb0, 0x60, 0xff],
];

/// The looks drawn: all four, or those `KOEMA_LOOK` numbers (from 0, a comma between them), to draw
/// them in more than one run at once.
fn looks() -> Vec<(&'static str, &'static str, &'static str, &'static str)> {
    let only = std::env::var("KOEMA_LOOK").ok();
    (LOOKS.iter().enumerate())
        .filter(|(number, _)| {
            only.as_deref()
                .is_none_or(|only| only.split(',').any(|wanted| wanted == number.to_string()))
        })
        .map(|(_, look)| *look)
        .collect()
}

/// Whether the scene `name` is drawn: all of them, or those `KOEMA_SCENE` names.
fn wanted(name: &str) -> bool {
    std::env::var("KOEMA_SCENE")
        .ok()
        .is_none_or(|only| only.split(',').any(|wanted| wanted == name))
}

/// The real shell with the default Ilha of the factory (the Tiling Widget is in it) on a monitor
/// of [`SIZE`], a Koema Comp to drive it and a camera, where the Indicador stays long enough for a
/// picture to be taken of it.
struct Scene {
    runtime_dir: PathBuf,
    seen: Seen,
    koema_comp: KoemaComp,
    shell: ShellSupervisor,
    wallpapers: PathBuf,
}

impl Scene {
    fn new(name: &str) -> Self {
        Self::with_card(name, 6000)
    }

    /// [`Scene::new`] with the Indicador on the screen for `card_ms`: 1300, as a person has it.
    fn with_card(name: &str, card_ms: u64) -> Self {
        // one folder and one bus for each run: the runs of the other looks go at the same time
        let name = match std::env::var("KOEMA_LOOK") {
            Ok(looks) => format!("{name}-{}", looks.replace(',', "-")),
            Err(_) => name.to_owned(),
        };
        let runtime_dir = runtime_dir(&format!("fotos-tiling-{name}"));
        pin(&runtime_dir, &[]);
        // the Ilha from the factory: an empty file is every key at its default
        island(&runtime_dir, "");
        std::fs::write(runtime_dir.join("tiling-card-ms"), card_ms.to_string()).unwrap();
        let seen = Seen::start(&format!("fotos-tiling-{name}"));
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", SIZE);
        let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
        koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
        Self {
            runtime_dir,
            seen,
            koema_comp,
            shell,
            wallpapers: std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers"),
        }
    }

    /// The looks written and read: the Tema, the Plumagem and what accessibility adds.
    fn look(&mut self, (_, scheme, _, image): (&str, &str, &str, &str), accessibility: &str) {
        let config = self.runtime_dir.join("config/koema");
        // claro ou escuro is the Tema's alone; the bar keeps no alternador de Áreas
        std::fs::write(
            config.join("shell.toml"),
            with_scheme(scheme, "workspace_switcher = false\n"),
        )
        .unwrap();
        let appearance = format!(
            "[wallpaper]\nimage = \"{}\"\n{accessibility}",
            self.wallpapers.join(image).display()
        );
        std::fs::write(config.join("appearance.toml"), appearance).unwrap();
        self.koema_comp.state.load_config(&config);
        self.koema_comp.idle(&mut self.shell);
    }

    /// The Widget of the Ilha that says `name`, once it does.
    fn widget(&mut self, name: &str) -> seen::Node {
        self.koema_comp
            .until_screen(&mut self.shell, &self.seen, name, |_, screen| {
                on_the_ilha(screen, name)
            })
    }

    /// What Koema Comp is told, as a script or the shortcut would.
    fn tell(&mut self, request: &str) {
        asked(&mut self.koema_comp, request);
    }

    /// Runs until the card of the Indicador says `text`.
    fn card_says(&mut self, text: &str) {
        self.koema_comp
            .until_screen(&mut self.shell, &self.seen, text, |_, screen| {
                screen.window(CARD).says(text).then_some(())
            });
    }

    /// The picture of the monitor, once drawn.
    fn picture(
        &mut self,
        camera: &mut Camera,
        scene: &str,
        (tema, _, plumagem, _): (&str, &str, &str, &str),
    ) {
        let name = format!("tiling-{scene}-{tema}-{plumagem}");
        self.koema_comp
            .picture(&mut self.shell, camera, &name, |_, _| true);
    }

    /// A click on the Widget of the Ilha, which opens its Painel with the keyboard on it.
    fn open_painel(&mut self, widget: &seen::Node) {
        let at = middle_of(&mut self.koema_comp, &mut self.shell, &self.seen, widget);
        self.koema_comp.press_and_release(at);
        self.koema_comp
            .run_until(&mut self.shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        self.koema_comp
            .until_screen(&mut self.shell, &self.seen, "its switch", |_, screen| {
                painel_of(screen).find("switch", SWITCH).cloned()
            });
        self.koema_comp.idle(&mut self.shell);
    }

    fn close_painel(&mut self) {
        self.koema_comp.type_key(KEY_ESC);
        // the keyboard goes back to a window, if there is one: only the Painel is waited for
        self.koema_comp
            .run_until(&mut self.shell, "the Painel closed", |k, s| {
                k.panels(s).is_empty().then_some(())
            });
    }

    /// The switch of the Painel, clicked.
    fn click_the_switch(&mut self) {
        let switch = self
            .koema_comp
            .until_screen(&mut self.shell, &self.seen, "the switch", |_, screen| {
                painel_of(screen).find("switch", SWITCH).cloned()
            });
        self.seen.click(&switch);
    }
}

/// The Widget in the default Ilha: off, and on in each layout, with the Indicador at the foot of
/// the monitor when it says so, and the Painel do Widget off and on.
#[test]
#[ignore]
fn pictures_of_the_tiling_widget_painel_and_indicador_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    if !wanted("widget") {
        return;
    }
    let mut scene = Scene::new("widget");
    let mut window = TestWindow::open(&mut scene.koema_comp, &mut scene.shell, "org.example.One", "Um");
    for look in looks() {
        scene.look(look, "");
        // the Tiling off, with one window alone
        scene.widget("Tiling desligado");
        scene.picture(&mut camera, "widget-desligado", look);
        // the Painel do Widget with the Tiling off, and what a click on the switch does
        let widget = scene.widget("Tiling desligado");
        scene.open_painel(&widget);
        scene.picture(&mut camera, "painel-desligado", look);
        scene.click_the_switch();
        scene.widget("Tiling ligado: BSP");
        scene.card_says("Tiling ligado: BSP");
        window.fit(&mut scene.koema_comp, &mut scene.shell, COLOURS[0]);
        scene.picture(&mut camera, "painel-ligado-bsp", look);
        scene.close_painel();
        // each layout, as the Widget draws it and the Indicador says it
        for (layout, label) in &LAYOUTS[1..] {
            scene.tell(&format!(
                r#"{{"command":"set-tiling-layout","layout":"{layout}"}}"#
            ));
            scene.widget(&format!("Tiling ligado: {label}"));
            scene.card_says(&format!("Layout: {label}"));
            window.fit(&mut scene.koema_comp, &mut scene.shell, COLOURS[0]);
            scene.picture(&mut camera, &format!("widget-{layout}"), look);
        }
        scene.tell(r#"{"command":"set-tiling-layout","layout":"bsp"}"#);
        scene.widget("Tiling ligado: BSP");
        scene.picture(&mut camera, "widget-bsp", look);
        // off by a command: the Indicador says so, and the window is a floating one again
        scene.tell(r#"{"command":"set-tiling","on":false}"#);
        scene.card_says("Tiling desligado");
        scene.widget("Tiling desligado");
        window.fit(&mut scene.koema_comp, &mut scene.shell, COLOURS[0]);
        scene.picture(&mut camera, "indicador-desligado", look);
        // on again, and the Indicador for it
        scene.tell(r#"{"command":"set-tiling","on":true}"#);
        scene.card_says("Tiling ligado: BSP");
        window.fit(&mut scene.koema_comp, &mut scene.shell, COLOURS[0]);
        scene.picture(&mut camera, "indicador-ligado", look);
        scene.tell(r#"{"command":"set-tiling","on":false}"#);
        scene.widget("Tiling desligado");
    }
}

/// The Painel do Widget with the keyboard on a layout card, the text 1.5 times larger and the alto
/// contraste, each with the Ilha and the Indicador.
#[test]
#[ignore]
fn pictures_of_the_tiling_painel_with_the_keyboard_larger_text_and_high_contrast() {
    let Some(mut camera) = Camera::new() else { return };
    let mut scene = Scene::new("acessibilidade");
    let mut window = TestWindow::open(&mut scene.koema_comp, &mut scene.shell, "org.example.One", "Um");
    for (name, accessibility) in [
        ("teclado", ""),
        ("texto-grande", LARGER_TEXT),
        ("alto-contraste", HIGH_CONTRAST),
    ] {
        if !wanted(name) {
            continue;
        }
        for look in looks() {
            scene.look(look, accessibility);
            // in Colunas, so that the card with the keyboard is not the first
            scene.tell(r#"{"command":"set-tiling","on":true}"#);
            scene.tell(r#"{"command":"set-tiling-layout","layout":"columns"}"#);
            let widget = scene.widget("Tiling ligado: Colunas");
            window.fit(&mut scene.koema_comp, &mut scene.shell, COLOURS[0]);
            scene.open_painel(&widget);
            if name == "teclado" {
                focus_card(
                    &mut scene.koema_comp,
                    &mut scene.shell,
                    &scene.seen,
                    "Grade",
                    [KEY_RIGHT, KEY_DOWN],
                );
                // longer than the 3 s after which GTK takes the ring off by itself is not waited for:
                // the ring is there with a key just pressed
                scene.koema_comp.idle(&mut scene.shell);
            }
            scene.picture(&mut camera, &format!("painel-{name}"), look);
            scene.close_painel();
            // the Indicador in this look, said by the Tiling off
            scene.tell(r#"{"command":"set-tiling","on":false}"#);
            scene.card_says("Tiling desligado");
            scene.widget("Tiling desligado");
            window.fit(&mut scene.koema_comp, &mut scene.shell, COLOURS[0]);
            scene.picture(&mut camera, &format!("ilha-{name}"), look);
        }
    }
}

/// A person from nothing to windows arranged: three windows on an Área de Trabalho that floats,
/// the Tiling turned on with the switch of the Painel do Widget, another layout chosen from its
/// cards, and the Tiling turned off again; the whole monitor at each step.
#[test]
#[ignore]
fn pictures_of_the_tiling_in_use_from_windows_loose_to_arranged_and_back() {
    let Some(mut camera) = Camera::new() else { return };
    if !wanted("sequencia") {
        return;
    }
    let mut scene = Scene::new("sequencia");
    let mut windows: Vec<TestWindow> = ["Um", "Dois", "Três"]
        .iter()
        .enumerate()
        .map(|(n, title)| {
            let id = format!("org.example.N{n}");
            let mut window = TestWindow::open(&mut scene.koema_comp, &mut scene.shell, &id, title);
            window.fit(&mut scene.koema_comp, &mut scene.shell, COLOURS[n]);
            window
        })
        .collect();
    // loose on the Área, one over the other a little: the mess that Tiling cleans
    let elements: Vec<_> = scene.koema_comp.state.space.elements().cloned().collect();
    for (n, element) in elements.into_iter().enumerate() {
        scene
            .koema_comp
            .state
            .space
            .map_element(element, (120 + 150 * n as i32, 170 + 70 * n as i32), false);
    }
    for look in looks() {
        scene.look(look, "");
        // the Área keeps the layout it had: each look starts from BSP, the one a first turning on gets
        scene.tell(r#"{"command":"set-tiling-layout","layout":"bsp"}"#);
        let fit = |scene: &mut Scene, windows: &mut Vec<TestWindow>| {
            for (n, window) in windows.iter_mut().enumerate() {
                window.fit(&mut scene.koema_comp, &mut scene.shell, COLOURS[n]);
            }
            scene.koema_comp.idle(&mut scene.shell);
        };
        // 1: the Tiling off
        scene.widget("Tiling desligado");
        fit(&mut scene, &mut windows);
        scene.picture(&mut camera, "sequencia-1-desligado", look);
        // 2: on, from the switch of the Painel do Widget
        let widget = scene.widget("Tiling desligado");
        scene.open_painel(&widget);
        scene.click_the_switch();
        scene.widget("Tiling ligado: BSP");
        assert_eq!(shown_area(&mut scene.koema_comp)["mode"], "tiling");
        fit(&mut scene, &mut windows);
        scene.picture(&mut camera, "sequencia-2-ligado-pelo-interruptor", look);
        // 3: another layout, from the cards, with the keyboard
        focus_card(
            &mut scene.koema_comp,
            &mut scene.shell,
            &scene.seen,
            "Colunas",
            [KEY_RIGHT, KEY_DOWN],
        );
        scene.koema_comp.type_key(KEY_ENTER);
        scene.widget("Tiling ligado: Colunas");
        assert_eq!(shown_area(&mut scene.koema_comp)["layout"], "columns");
        fit(&mut scene, &mut windows);
        scene.picture(&mut camera, "sequencia-3-layout-colunas", look);
        // 4: off again, from the same switch
        scene.click_the_switch();
        scene.widget("Tiling desligado");
        assert_eq!(shown_area(&mut scene.koema_comp)["mode"], "floating");
        fit(&mut scene, &mut windows);
        scene.picture(&mut camera, "sequencia-4-desligado-de-novo", look);
        scene.close_painel();
    }
}

/// What `film` records: the milliseconds since the film began and the monitor's pixels.
type Frames = Vec<(u64, Vec<u8>)>;

/// Draws the monitor over and over for `millis`, as the real clock runs, and keeps the pictures at
/// least 16 ms apart (a film of 60 frames a second), each with how long after `began` it was drawn.
fn film(scene: &mut Scene, screen: &mut camera::Screen, began: Instant, millis: u64, frames: &mut Frames) {
    let until = Instant::now() + Duration::from_millis(millis);
    while Instant::now() < until {
        scene.koema_comp.turn(&mut scene.shell);
        let frame = screen.frame(&mut scene.koema_comp.state, false);
        let at = began.elapsed().as_millis() as u64;
        if frames.last().is_none_or(|(last, _)| at >= last + 16) {
            frames.push((at, frame));
        }
    }
}

/// The Tiling turned on from the Widget of the Ilha, as a film: three windows loose on the Área, a
/// click on the Widget opens its Painel, a click on the switch turns the Tiling on, and the
/// Indicador comes and goes. The frames are the monitor drawn one after the other as the clock runs
/// (the real clock, so how often depends on how fast this machine draws): `filme-<tema>-<ms>.png`,
/// `<ms>` the milliseconds from the first frame, five digits.
#[test]
#[ignore]
fn pictures_of_the_tiling_turned_on_from_the_widget_as_a_film() {
    let Some(folder) = std::env::var_os("KOEMA_PICTURES").map(PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&folder).unwrap();
    let mut scene = Scene::with_card("filme", 1300);
    let mut windows: Vec<TestWindow> = ["Um", "Dois", "Três"]
        .iter()
        .enumerate()
        .map(|(n, title)| {
            let id = format!("org.example.N{n}");
            let mut window = TestWindow::open(&mut scene.koema_comp, &mut scene.shell, &id, title);
            window.fit(&mut scene.koema_comp, &mut scene.shell, COLOURS[n]);
            window
        })
        .collect();
    // loose on the Área, one over the other a little, as in the sequence of stills
    let elements: Vec<_> = scene.koema_comp.state.space.elements().cloned().collect();
    for (n, element) in elements.into_iter().enumerate() {
        scene
            .koema_comp
            .state
            .space
            .map_element(element, (120 + 150 * n as i32, 170 + 70 * n as i32), false);
    }
    let output = scene.koema_comp.outputs[0].clone();
    // the dark Tema over the dark Plumagem and the light over the light, as in a first start
    for look in [LOOKS[1], LOOKS[2]] {
        scene.look(look, "");
        scene.tell(r#"{"command":"set-tiling-layout","layout":"bsp"}"#);
        scene.tell(r#"{"command":"set-tiling","on":false}"#);
        let widget = scene.widget("Tiling desligado");
        for (n, window) in windows.iter_mut().enumerate() {
            window.fit(&mut scene.koema_comp, &mut scene.shell, COLOURS[n]);
        }
        scene.koema_comp.idle(&mut scene.shell);
        let mut screen = camera::Screen::new(&output);
        screen.frame(&mut scene.koema_comp.state, true);
        // a new Koema Comp animates nothing: the real clock makes the Painel grow and the windows move
        scene.koema_comp.state.clock = animation::Clock::Monotonic;
        let mut frames = Frames::new();
        let began = Instant::now();
        film(&mut scene, &mut screen, began, 300, &mut frames);
        // the click on the Widget: its Painel opens
        let at = middle_of(&mut scene.koema_comp, &mut scene.shell, &scene.seen, &widget);
        scene.koema_comp.press_and_release(at);
        film(&mut scene, &mut screen, began, 900, &mut frames);
        scene
            .koema_comp
            .run_until(&mut scene.shell, "the Painel", |k, s| {
                k.panel_with_the_keyboard(s)
            });
        // the click on the switch: the Tiling comes on, the windows are arranged, the Indicador shows
        scene.click_the_switch();
        film(&mut scene, &mut screen, began, 2200, &mut frames);
        let (tema, ..) = look;
        for (ms, frame) in &frames {
            camera::save(&folder.join(format!("filme-{tema}-{ms:05}.png")), SIZE, frame);
        }
        eprintln!(
            "filme-{tema}: {} frames in {} ms",
            frames.len(),
            frames.last().map_or(0, |f| f.0)
        );
        scene.koema_comp.state.clock = animation::Clock::Off;
        scene.close_painel();
        scene.tell(r#"{"command":"set-tiling","on":false}"#);
        scene.widget("Tiling desligado");
    }
}
