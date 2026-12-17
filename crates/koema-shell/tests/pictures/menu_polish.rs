//! The Menu Iniciar's finishing touches, for a person to look at: the foot with its five buttons
//! at rest and with the keyboard on each one, a search that finds an app only by its description,
//! the grid with the text 1.5 times larger and a user whose name is too long for the foot; both
//! Temas over both Plumagens, and in alto contraste. The power buttons are the fake logind's: no
//! picture is taken of a click, and nothing here reaches the machine's own session.
//!
//! The names are `menu-<tema>-papel-<papel>-<scene>`, in the folder `KOEMA_PICTURES` names.

use super::menu::install_apps;
use super::*;
use crate::{private_accounts::Accounts, private_logind::Logind};

pub(super) const SIZE: (i32, i32) = (1920, 1080);
pub(super) const KEY_ESC: u32 = 1;
pub(super) const KEY_TAB: u32 = 15;
pub(super) const ALT_S: &[u32] = &[56, 31];
/// A name that does not fit in the foot beside the five buttons.
const LONG_NAME: &str = "Maria Aparecida de Albuquerque e Souza Exemplo Cavalcanti";

/// What a picture of a Tema is taken with: its names, the Plumagem behind it and the
/// accessibility it is in.
struct Look {
    tema: String,
    scheme: &'static str,
    papel: &'static str,
    image: &'static str,
    /// `[accessibility]` of `appearance.toml`, if any.
    accessibility: &'static str,
}

const NORMAL: &str = "";
const LARGE: &str = "\n[accessibility]\ntext_scale = 1.5\n";
const HIGH: &str = "\n[accessibility]\nhigh_contrast = true\n";
const HIGH_LARGE: &str = "\n[accessibility]\ntext_scale = 1.5\nhigh_contrast = true\n";

fn looks(accessibility: &'static str, high: &'static str) -> Vec<Look> {
    let (dark, light) = (
        "koema-plumagem-escuro-3840x2160.png",
        "koema-plumagem-claro-3840x2160.png",
    );
    let mut looks: Vec<Look> = [
        ("escuro", "dark", "escuro", dark),
        ("escuro", "dark", "claro", light),
        ("claro", "light", "claro", light),
        ("claro", "light", "escuro", dark),
    ]
    .into_iter()
    .map(|(tema, scheme, papel, image)| Look {
        tema: tema.to_owned(),
        scheme,
        papel,
        image,
        accessibility,
    })
    .collect();
    for (tema, scheme, image) in [("escuro", "dark", dark), ("claro", "light", light)] {
        looks.push(Look {
            tema: format!("{tema}-alto-contraste"),
            scheme,
            papel: if scheme == "dark" { "escuro" } else { "claro" },
            image,
            accessibility: high,
        });
    }
    looks
}

/// The Menu of `look`, one picture after another: at rest, with the keyboard on the user and on
/// each button of the foot that takes it (Bloquear is dimmed here: this Koema Comp cannot lock), and
/// with a search that finds apps by name and, after them, by description.
fn scenes(
    koema_comp: &mut KoemaComp,
    shell: &mut ShellSupervisor,
    camera: &mut Camera,
    look: &Look,
    scale: &str,
) {
    // the alto contraste has no glass: the Tema goes opaque
    let high = look.accessibility.contains("high_contrast");
    let open = |k: &KoemaComp, s: &ShellSupervisor| {
        (k.panels(s).first()).is_some_and(|panel| panel.keyboard && (high || panel.glass.is_some()))
    };
    let name = |scene: &str| format!("menu-{}-papel-{}-{scale}{scene}", look.tema, look.papel);
    let close = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor| {
        while !koema_comp.panels(shell).is_empty() {
            koema_comp.type_key(KEY_ESC);
            koema_comp.idle(shell);
        }
    };
    koema_comp.chord(ALT_S);
    koema_comp.picture(shell, camera, &name("rodape-repouso"), open);
    // from the search field to the grid and the list; each next Tab is the user and then a button
    // of the foot
    for _ in 0..2 {
        koema_comp.type_key(KEY_TAB);
    }
    for scene in [
        "foco-usuario",
        "foco-suspender",
        "foco-reiniciar",
        "foco-desligar",
        "foco-sair",
    ] {
        koema_comp.type_key(KEY_TAB);
        koema_comp.picture(shell, camera, &name(scene), open);
    }
    close(koema_comp, shell);
    // by name first, then the ones whose description has the word
    koema_comp.chord(ALT_S);
    koema_comp.run_until(shell, "the Menu", |k, s| open(k, s).then_some(()));
    koema_comp.type_text("arquivo");
    koema_comp.picture(shell, camera, &name("busca-descricao"), open);
    close(koema_comp, shell);
    // a word of two letters is a piece of a word of most descriptions: only the names are looked in
    koema_comp.chord(ALT_S);
    koema_comp.run_until(shell, "the Menu", |k, s| open(k, s).then_some(()));
    koema_comp.type_text("de");
    koema_comp.picture(shell, camera, &name("busca-duas-letras"), open);
    close(koema_comp, shell);
}

pub(super) fn session(runtime_dir: &std::path::Path) -> (Bus, Logind, Accounts) {
    pin(runtime_dir, &[]);
    install_apps(runtime_dir);
    let system = Bus::system(runtime_dir);
    let logind = Logind::start(&system.address);
    let icons = runtime_dir.join("icons");
    std::fs::create_dir_all(&icons).unwrap();
    let uid = rustix::process::getuid().as_raw();
    let accounts = Accounts::start(&system.address, uid, "maria", "Maria Exemplo", false, &icons);
    (system, logind, accounts)
}

/// Both Temas over both Plumagens and in alto contraste, with the text at its normal size
/// (`scale` is the picture names' own) or 1.5 times larger.
fn take(runtime: &str, accessibility: &'static str, high: &'static str, scale: &str, long_name: bool) {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir(runtime);
    let (_system, _logind, accounts) = session(&runtime_dir);
    if long_name {
        accounts.rename_elsewhere(LONG_NAME);
    }
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = shell_with_own_apps(&runtime_dir);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    for look in looks(accessibility, high) {
        choose_scheme(&config, look.scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!(
                "[wallpaper]\nimage = \"{}\"\n{}",
                wallpapers.join(look.image).display(),
                look.accessibility
            ),
        )
        .unwrap();
        std::fs::write(
            config.join("shell.toml"),
            with_scheme(
                look.scheme,
                "taskbar_alignment = \"center\"\nworkspace_switcher = false\n",
            ),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        scenes(&mut koema_comp, &mut shell, &mut camera, &look, scale);
    }
}

/// The foot and the search, in each Tema over each Plumagem and in alto contraste, at the normal
/// text size.
#[test]
#[ignore]
fn pictures_of_the_menu_iniciar_foot_and_the_search_by_description() {
    take("fotos-menu-acabamento", NORMAL, HIGH, "", false);
}

/// The same with the text 1.5 times larger, the grid's names at their largest, and a user whose
/// name is longer than the foot.
#[test]
#[ignore]
fn pictures_of_the_menu_iniciar_with_large_text_and_a_long_user_name() {
    take(
        "fotos-menu-texto-grande",
        LARGE,
        HIGH_LARGE,
        "texto-grande-",
        true,
    );
}

/// Two names with a word wider than their cell, at the largest text, pinned among others: one line
/// each, cut with an ellipsis, and the Menu as wide as it is with no long name:
/// `menu-escuro-papel-escuro-nomes-longos`.
#[test]
#[ignore]
fn pictures_of_the_menu_iniciar_with_names_wider_than_their_cell() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-menu-nomes-longos");
    let (_system, _logind, _accounts) = session(&runtime_dir);
    let config = runtime_dir.join("config/koema");
    install_app(&runtime_dir, "Longa", "Supercalifragilisticoespialidoso Teste");
    install_app(&runtime_dir, "Longa2", "Hiperextraordinariamente");
    let ids = [
        "org.koemaos.Navegador",
        "org.koemaos.Longa",
        "org.koemaos.Imagens",
        "org.koemaos.Longa2",
        "org.koemaos.Terminal",
        "org.koema.PainelDeConfiguracoes",
    ];
    let listed: Vec<String> = ids.iter().map(|id| format!("\"{id}.desktop\"")).collect();
    std::fs::write(
        config.join("pinned.toml"),
        format!("apps = []\nstart_apps = [{}]\n", listed.join(", ")),
    )
    .unwrap();
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    std::fs::write(
        config.join("appearance.toml"),
        format!(
            "[wallpaper]\nimage = \"{}\"\n{LARGE}",
            wallpapers.join("koema-plumagem-escuro-3840x2160.png").display()
        ),
    )
    .unwrap();
    std::fs::write(
        config.join("shell.toml"),
        with_scheme(
            "dark",
            "taskbar_alignment = \"center\"\nworkspace_switcher = false\n",
        ),
    )
    .unwrap();
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = shell_with_own_apps(&runtime_dir);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    koema_comp.idle(&mut shell);
    koema_comp.chord(ALT_S);
    koema_comp.picture(
        &mut shell,
        &mut camera,
        "menu-escuro-papel-escuro-nomes-longos",
        |k, s| (k.panels(s).first()).is_some_and(|panel| panel.keyboard && panel.glass.is_some()),
    );
}
