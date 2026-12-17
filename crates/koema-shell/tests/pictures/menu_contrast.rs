//! The contrast of what the Menu Iniciar draws to say where the pointer or the keyboard is: the
//! highlight of the pointer over an app, the user or a button, the highlight of the result
//! chosen, and the focus ring on each; against what is under them and, for the text on a
//! highlight, against the highlight. Measured in the pictures, as the contrast of the Tema's text
//! is: a state against the Menu at rest (the results, the second chosen against the first), and
//! the text against the same state in a copy of the Tema whose text is transparent.

use std::collections::HashMap;

use super::glass::{Mark, TEMAS, marks, without_text};
use super::menu_polish::{ALT_S, KEY_ESC, KEY_TAB, SIZE, session};
use super::*;

const KEY_DOWN: u32 = 108;

/// A state of the Menu that is pictured: where the pointer is, in the Menu (`(x, y)` from its top
/// left, or from its bottom right when negative), the keys that follow its opening, and a search typed.
struct State {
    name: &'static str,
    pointer: Option<(i32, i32)>,
    keys: &'static [u32],
    typed: &'static str,
}

/// At rest (the baseline), the pointer over a pinned app, an app of the list, the user and a button
/// of the foot; the keyboard on each of them; the results of a search with the first one chosen,
/// and with the second.
const STATES: [State; 11] = [
    State {
        name: "repouso",
        pointer: None,
        keys: &[],
        typed: "",
    },
    State {
        name: "mouse-grade",
        pointer: Some((12 + 2 * 104 + 52, 97 + 50)),
        keys: &[],
        typed: "",
    },
    State {
        name: "mouse-lista",
        pointer: Some((12 + 100, 283)),
        keys: &[],
        typed: "",
    },
    State {
        name: "mouse-usuario",
        pointer: Some((100, -38)),
        keys: &[],
        typed: "",
    },
    State {
        name: "mouse-botao",
        pointer: Some((-164, -38)),
        keys: &[],
        typed: "",
    },
    State {
        name: "foco-grade",
        pointer: None,
        keys: &[KEY_DOWN],
        typed: "",
    },
    State {
        name: "foco-lista",
        pointer: None,
        keys: &[KEY_DOWN, KEY_TAB],
        typed: "",
    },
    State {
        name: "foco-usuario",
        pointer: None,
        keys: &[KEY_DOWN, KEY_TAB, KEY_TAB],
        typed: "",
    },
    State {
        name: "foco-botao",
        pointer: None,
        keys: &[KEY_DOWN, KEY_TAB, KEY_TAB, KEY_TAB],
        typed: "",
    },
    State {
        name: "resultado-1",
        pointer: None,
        keys: &[],
        typed: "ed",
    },
    State {
        name: "resultado-2",
        pointer: None,
        keys: &[KEY_DOWN],
        typed: "ed",
    },
];

/// The monitor in each of [`STATES`], by name, and where the Menu is.
fn pictured(
    koema_comp: &mut KoemaComp,
    shell: &mut ShellSupervisor,
    camera: &mut Camera,
    output: &smithay::output::Output,
    name: &str,
) -> (HashMap<&'static str, Vec<u8>>, Rectangle<i32, Logical>) {
    let open = |k: &KoemaComp, s: &ShellSupervisor| {
        (k.panels(s).first()).is_some_and(|panel| panel.keyboard && panel.glass.is_some())
    };
    let mut shots = HashMap::new();
    let mut menu = Rectangle::default();
    for state in &STATES {
        koema_comp.chord(ALT_S);
        koema_comp.run_until(shell, state.name, |k, s| open(k, s).then_some(()));
        menu = koema_comp.panels(shell)[0].geometry;
        // the pointer away from every control, or on the one the state is of
        let place = |at: i32, from: i32, size: i32| f64::from(from + if at < 0 { size + at } else { at });
        let (x, y) = match state.pointer {
            Some((x, y)) => (
                place(x, menu.loc.x, menu.size.w),
                place(y, menu.loc.y, menu.size.h),
            ),
            None => (1700.0, 300.0),
        };
        let time = koema_comp.time();
        koema_comp.state.pointer_motion((x, y).into(), time);
        koema_comp.type_text(state.typed);
        for key in state.keys {
            koema_comp.type_key(*key);
        }
        koema_comp.idle(shell);
        let picture = camera.take(&mut koema_comp.state, output, &format!("{name}-{}", state.name));
        shots.insert(state.name, picture);
        // Esc empties a search, and then closes the Menu
        while !koema_comp.panels(shell).is_empty() {
            koema_comp.type_key(KEY_ESC);
            koema_comp.idle(shell);
        }
    }
    (shots, menu)
}

/// Written, in the folder `KOEMA_PICTURES` names, as `contraste-realce-e-anel.txt`: for each Tema
/// over each Plumagem, each highlight and each ring with its contrast against what is under it
/// (the least of its pixels, the 10th percentile and the median) and the contrast of the text
/// on each highlight.
#[test]
#[ignore]
fn pictures_of_the_menu_iniciars_highlights_and_focus_ring_with_their_contrast() {
    let Some(mut camera) = Camera::new() else { return };
    let folder = std::path::PathBuf::from(std::env::var_os("KOEMA_PICTURES").unwrap());
    let runtime_dir = runtime_dir("fotos-menu-realce");
    let (_system, _logind, _accounts) = session(&runtime_dir);
    let config = runtime_dir.join("config/koema");
    let themes = config.join("themes");
    std::fs::create_dir_all(&themes).unwrap();
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = shell_with_own_apps(&runtime_dir);
    let mut table =
        String::from("tema | papel | estado | o quê | mínimo | 10º pct | mediana | cor | caixa\n");
    for (tema, scheme, css, symbol) in TEMAS {
        for (papel, image) in [
            ("escuro", "koema-plumagem-escuro-3840x2160.png"),
            ("claro", "koema-plumagem-claro-3840x2160.png"),
        ] {
            choose_scheme(&config, scheme);
            std::fs::write(
                config.join("appearance.toml"),
                format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
            )
            .unwrap();
            std::fs::write(themes.join("sem-texto.css"), without_text(css, symbol)).unwrap();
            koema_comp.state.load_config(&config);
            let mut taken = Vec::new();
            for hidden in [false, true] {
                let theme = if hidden { "theme = \"sem-texto.css\"\n" } else { "" };
                let shell_toml =
                    format!("taskbar_alignment = \"center\"\nworkspace_switcher = false\n{theme}");
                std::fs::write(config.join("shell.toml"), with_scheme(scheme, &shell_toml)).unwrap();
                // a new shell, with new buffers: one changed in place keeps the ink GTK drew
                drop(shell);
                shell = shell_with_own_apps(&runtime_dir);
                koema_comp.run_until(&mut shell, "the new shell's wallpaper", |k, s| {
                    k.wallpapers_over(s, &[SIZE])
                });
                koema_comp.idle(&mut shell);
                let suffix = if hidden { "-sem-texto" } else { "" };
                let name = format!("{tema}-papel-{papel}{suffix}");
                taken.push(pictured(&mut koema_comp, &mut shell, &mut camera, &output, &name));
            }
            let ((with, menu), (without, _)) = (&taken[0], &taken[1]);
            let surfaces = [("menu", *menu)];
            // what changes at the Menu's top is its search field, which the keyboard leaves; at its
            // right edge, the scroll bar that shows when the pointer is on a list
            let apart = |mark: &Mark| {
                mark.bbox.1 as i32 >= menu.loc.y + 56 && (mark.bbox.0 as i32) < menu.loc.x + menu.size.w - 16
            };
            let mut row = |state: &str, what: &str, found: Vec<Mark>| {
                for m in found.iter().filter(|m| apart(m)) {
                    table += &format!(
                        "{tema} | {papel} | {state} | {what} | {:.2} | {:.2} | {:.2} | {:?} | {:?}\n",
                        m.min, m.p10, m.median, m.colour, m.bbox
                    );
                }
            };
            let wide = |inner: &Mark, outer: &Mark| {
                let (a, b) = (inner.bbox, outer.bbox);
                a.0 >= b.0 && a.1 >= b.1 && a.0 + a.2 <= b.0 + b.2 && a.1 + a.3 <= b.1 + b.3
            };
            for state in STATES
                .iter()
                .skip(1)
                .filter(|state| !state.name.starts_with("resultado"))
            {
                let highlight = marks(&with[state.name], &with["repouso"], SIZE, &surfaces);
                if state.name.starts_with("mouse") {
                    // the text on the highlight: the picture with text over the one without
                    let text = marks(&with[state.name], &without[state.name], SIZE, &surfaces);
                    let on: Vec<Mark> = (text.into_iter())
                        .filter(|t| highlight.iter().any(|h| wide(t, h)))
                        .collect();
                    row(state.name, "texto sobre o realce", on);
                    row(state.name, "realce", highlight);
                } else {
                    row(state.name, "anel", highlight);
                }
            }
            // the result chosen: the first row's highlight goes when the second is chosen
            let highlight = marks(&with["resultado-1"], &with["resultado-2"], SIZE, &surfaces);
            let text = marks(&with["resultado-1"], &without["resultado-1"], SIZE, &surfaces);
            let on: Vec<Mark> = (text.into_iter())
                .filter(|t| highlight.iter().any(|h| wide(t, h)))
                .collect();
            row("resultado-1", "texto sobre o escolhido", on);
            row("resultado-1", "realce do escolhido", highlight);
        }
    }
    eprintln!("{table}");
    std::fs::write(folder.join("contraste-realce-e-anel.txt"), table).unwrap();
}
