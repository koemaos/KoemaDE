//! The group "Na Loja" of the Menu Iniciar's search, for a person to look at: one installed app and
//! three of the Loja's under it, the group alone (no installed app found) and the keyboard on one of
//! its rows; in both Temas, in alto contraste, with the text 1.5 times larger and on a narrow
//! monitor. The Loja is a script that notes what it is asked and the catalogue a folder of this
//! runtime folder: nothing reaches the machine.
//!
//! The names are `menu-loja-<tema>-papel-<papel>-<scene>`, in the folder `KOEMA_PICTURES` names.

use super::menu_polish::{ALT_S, KEY_ESC, SIZE, session};
use super::*;
use crate::menu_polish::loja::{catalogue, prepare};

const KEY_DOWN: u32 = 108;

/// Each app of the catalogue gets an icon of its own colour, in the folder the index names.
fn icons(runtime_dir: &std::path::Path, records: &mut [koema_shell::loja_index::Record]) {
    for (at, record) in records.iter_mut().enumerate() {
        let file = format!("icons/teste/64x64/{at}.png");
        let path = runtime_dir.join("catalogo").join(&file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let colour = [[210u8, 90, 80], [90, 160, 210], [120, 190, 110], [220, 170, 70], [160, 110, 200], [90, 190, 180]][at % 6];
        let mut image = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(&path).unwrap()), 64, 64);
        image.set_color(png::ColorType::Rgb);
        image.set_depth(png::BitDepth::Eight);
        let mut writer = image.write_header().unwrap();
        let pixels: Vec<u8> = (0..64 * 64).flat_map(|_| colour).collect();
        writer.write_image_data(&pixels).unwrap();
        record.icon = file;
        record.icon_name = String::new();
    }
}

fn take(runtime: &str, size: (i32, i32), looks: &[(&str, &str, &str, &str, &str)]) {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir(runtime);
    let (_system, _logind, _accounts) = session(&runtime_dir);
    let mut records = catalogue();
    icons(&runtime_dir, &mut records);
    prepare(&runtime_dir, &records, true, false);
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", size);
    let mut shell = shell_with_own_apps(&runtime_dir);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[size]));
    for (tema, scheme, papel, image, accessibility) in looks {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n{accessibility}", wallpapers.join(image).display()),
        )
        .unwrap();
        std::fs::write(config.join("shell.toml"), with_scheme(scheme, "taskbar_alignment = \"center\"\nworkspace_switcher = false\n")).unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        let high = accessibility.contains("high_contrast");
        let open = |k: &KoemaComp, s: &ShellSupervisor| (k.panels(s).first()).is_some_and(|panel| panel.keyboard && (high || panel.glass.is_some()));
        let name = |scene: &str| format!("menu-loja-{tema}-papel-{papel}-{scene}");
        let close = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor| {
            while !koema_comp.panels(shell).is_empty() {
                koema_comp.type_key(KEY_ESC);
                koema_comp.idle(shell);
            }
        };
        koema_comp.chord(ALT_S);
        koema_comp.run_until(&mut shell, "the Menu", |k, s| open(k, s).then_some(()));
        // an installed app and, under it, three of the Loja's
        koema_comp.type_text("terminal");
        koema_comp.wait_for_a_second(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, &name("com-instalado"), open);
        // the keyboard goes from the installed app into the group
        koema_comp.type_key(KEY_DOWN);
        koema_comp.picture(&mut shell, &mut camera, &name("teclado-no-grupo"), open);
        close(&mut koema_comp, &mut shell);
        // nothing installed has it: the group alone, and nothing chosen
        koema_comp.chord(ALT_S);
        koema_comp.run_until(&mut shell, "the Menu", |k, s| open(k, s).then_some(()));
        koema_comp.type_text("cofre");
        koema_comp.wait_for_a_second(&mut shell);
        koema_comp.picture(&mut shell, &mut camera, &name("so-a-loja"), open);
        close(&mut koema_comp, &mut shell);
    }
}

impl KoemaComp {
    /// The group comes after a pause of the typing and a search: a second is plenty.
    fn wait_for_a_second(&mut self, shell: &mut ShellSupervisor) {
        let until = Instant::now() + Duration::from_millis(1200);
        while Instant::now() < until {
            self.turn(shell);
            thread::sleep(Duration::from_millis(10));
        }
    }
}

const DARK: &str = "koema-plumagem-escuro-3840x2160.png";
const LIGHT: &str = "koema-plumagem-claro-3840x2160.png";

#[test]
#[ignore]
fn pictures_of_the_group_na_loja_in_both_temas_and_in_alto_contraste() {
    take(
        "fotos-menu-loja",
        SIZE,
        &[
            ("escuro", "dark", "escuro", DARK, ""),
            ("claro", "light", "claro", LIGHT, ""),
            ("escuro-alto-contraste", "dark", "escuro", DARK, "\n[accessibility]\nhigh_contrast = true\n"),
            ("claro-alto-contraste", "light", "claro", LIGHT, "\n[accessibility]\nhigh_contrast = true\n"),
        ],
    );
}

#[test]
#[ignore]
fn pictures_of_the_group_na_loja_with_large_text_and_on_a_narrow_monitor() {
    take("fotos-menu-loja-texto", SIZE, &[("escuro-texto-grande", "dark", "escuro", DARK, "\n[accessibility]\ntext_scale = 1.5\n")]);
    take("fotos-menu-loja-estreito", (520, 900), &[("escuro-estreito", "dark", "escuro", DARK, ""), ("claro-estreito", "light", "claro", LIGHT, "")]);
}
