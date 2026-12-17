//! The Menu Iniciar open, for a person to look at: both Temas over both papéis de parede, on a
//! monitor as big as the ones people have, with the apps a system has and a user to name.

use super::*;
use crate::{private_accounts::Accounts, private_logind::Logind};

const SIZE: (i32, i32) = (1920, 1080);
const KEY_ESC: u32 = 1;
const KEY_DOWN: u32 = 108;
const KEY_TAB: u32 = 15;
const ALT_S: &[u32] = &[56, 31];

/// The apps these pictures install: the file id after `org.koemaos.`, the name, the icon, what the
/// app is, and the rest of its app file. The first six are what the Menu pins with no key of its
/// own in `pinned.toml`.
pub(crate) const APPS: [(&str, &str, &str, &str, &str); 23] = [
    ("Navegador", "Navegador Web", "firefox", "Navegue na internet", ""),
    (
        "Arquivos",
        "Arquivos",
        "folder",
        "Acesse e organize seus arquivos",
        "",
    ),
    (
        "Terminal",
        "Terminal",
        "utilities-terminal",
        "Use a linha de comando",
        "Categories=System;TerminalEmulator;\n",
    ),
    (
        "Loja",
        "Loja",
        concat!(env!("CARGO_MANIFEST_DIR"), "/../koema-loja/data/org.koema.Loja.svg"),
        "Encontre e instale aplicativos",
        "",
    ),
    ("Editor", "Editor de Texto", "kate", "Edite arquivos de texto", ""),
    (
        "Painel",
        "Painel de Configurações",
        concat!(env!("CARGO_MANIFEST_DIR"), "/../koema-painel/data/org.koema.PainelDeConfiguracoes.svg"),
        "Ajuste a aparência e o sistema",
        "",
    ),
    (
        "Imagens",
        "Visualizador de Imagens",
        "gwenview",
        "Veja suas fotos e imagens",
        "",
    ),
    (
        "Calculadora",
        "Calculadora",
        "accessories-calculator",
        "Faça contas",
        "",
    ),
    (
        "Compactador",
        "Compactador de Arquivos",
        "ark",
        "Crie e abra arquivos compactados",
        "",
    ),
    (
        "Leitor",
        "Leitor de Documentos",
        "okular",
        "Leia PDFs e livros",
        "",
    ),
    ("Videos", "Reprodutor de Vídeo", "mpv", "Assista a vídeos", ""),
    (
        "Musica",
        "Reprodutor de Música",
        "haruna",
        "Ouça suas músicas",
        "",
    ),
    (
        "Particoes",
        "Editor de Partições",
        "gparted",
        "Organize os discos",
        "",
    ),
    (
        "Maquinas",
        "Máquinas Virtuais",
        "org.gnome.Boxes",
        "Rode outros sistemas",
        "",
    ),
    (
        "Comparador",
        "Comparador de Arquivos",
        "org.gnome.Meld",
        "Veja o que mudou entre dois arquivos",
        "",
    ),
    (
        "Disco",
        "Uso do Disco",
        "filelight",
        "Veja o que ocupa o espaço",
        "",
    ),
    (
        "Monitor",
        "Monitor do Sistema",
        "btop",
        "Acompanhe o processador e a memória",
        "",
    ),
    (
        "Jogos",
        "Jogos",
        "net.lutris.Lutris",
        "Seus jogos em um só lugar",
        "",
    ),
    (
        "Contatos",
        "Contatos",
        "x-office-address-book",
        "Seus amigos e conhecidos",
        "",
    ),
    (
        "Calendario",
        "Calendário",
        "x-office-calendar",
        "Compromissos e lembretes",
        "",
    ),
    (
        "Imagem",
        "Editor de Imagens",
        "applications-graphics",
        "Retoque suas fotos",
        "",
    ),
    ("Email", "Correio", "mail-unread", "Leia e escreva mensagens", ""),
    (
        "Camera",
        "Câmera",
        "camera-photo",
        "Tire fotos e grave vídeos",
        "",
    ),
];

/// Installs `APPS` for the shell of `runtime_dir`, and makes them what the system opens by default.
/// Opening one writes `opened-<its id>` in `runtime_dir`.
pub(crate) fn install_apps(runtime_dir: &std::path::Path) {
    let files = runtime_dir.join("data/applications");
    std::fs::create_dir_all(&files).unwrap();
    for (id, name, icon, comment, more) in APPS {
        let file_id = match id {
            "Painel" => "org.koema.PainelDeConfiguracoes".to_owned(),
            "Loja" => "org.koema.Loja".to_owned(),
            id => format!("org.koemaos.{id}"),
        };
        let script = runtime_dir.join(format!("{id}.sh"));
        let opened = runtime_dir.join(format!("opened-{id}"));
        executable_file::write_executable(&script, format!("#!/bin/sh\ntouch \"{}\"\n", opened.display()));
        let file = format!(
            "[Desktop Entry]\nType=Application\nName={name}\nComment={comment}\nIcon={icon}\nExec=\"{}\"\n{more}",
            script.display()
        );
        std::fs::write(files.join(format!("{file_id}.desktop")), file).unwrap();
    }
    std::fs::write(
        runtime_dir.join("config/mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/https=org.koemaos.Navegador.desktop\n\
         inode/directory=org.koemaos.Arquivos.desktop\ntext/plain=org.koemaos.Editor.desktop\n\
         image/png=org.koemaos.Imagens.desktop\n",
    )
    .unwrap();
}

/// The Menu open, in both Temas over both papéis de parede, on a 1920 by 1080 monitor with two
/// dozen apps and a user called Maria: at rest, with a search typed, with one that finds nothing,
/// with the keyboard on an app, and with the bar at the left.
#[test]
#[ignore]
fn pictures_of_the_menu_iniciar_in_both_temas_over_both_papeis_de_parede() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-menu-iniciar");
    pin(&runtime_dir, &[]);
    install_apps(&runtime_dir);
    let system = Bus::system(&runtime_dir);
    let _logind = Logind::start(&system.address);
    let icons = runtime_dir.join("icons");
    std::fs::create_dir_all(&icons).unwrap();
    let uid = rustix::process::getuid().as_raw();
    let accounts = Accounts::start(&system.address, uid, "maria", "Maria Exemplo", false, &icons);

    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = shell_with_own_apps(&runtime_dir);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let open = |k: &KoemaComp, s: &ShellSupervisor| {
        (k.panels(s).first()).is_some_and(|panel| panel.keyboard && panel.glass.is_some())
    };
    let temas = [
        ("escuro", "dark", "escuro", "koema-plumagem-escuro-3840x2160.png"),
        ("escuro", "dark", "claro", "koema-plumagem-claro-3840x2160.png"),
        ("claro", "light", "claro", "koema-plumagem-claro-3840x2160.png"),
        ("claro", "light", "escuro", "koema-plumagem-escuro-3840x2160.png"),
    ];
    for (tema, scheme, papel, image) in temas {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        let name = |scene: &str| format!("menu-{tema}-papel-{papel}-{scene}");
        // Esc empties the search, and then closes the Menu
        let close = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor| {
            while !koema_comp.panels(shell).is_empty() {
                koema_comp.type_key(KEY_ESC);
                koema_comp.idle(shell);
            }
        };
        for alignment in ["center", "left"] {
            std::fs::write(
                config.join("shell.toml"),
                with_scheme(
                    scheme,
                    &format!("taskbar_alignment = \"{alignment}\"\nworkspace_switcher = false\n"),
                ),
            )
            .unwrap();
            koema_comp.idle(&mut shell);
            koema_comp.chord(ALT_S);
            let scene = if alignment == "left" {
                "barra-a-esquerda"
            } else {
                "repouso"
            };
            koema_comp.picture(&mut shell, &mut camera, &name(scene), open);
            if alignment == "left" {
                close(&mut koema_comp, &mut shell);
                continue;
            }
            // the pointer on a pinned app, on an app of the list, and away
            for (scene, at) in [
                ("mouse-na-grade", (908.0, 470.0)),
                ("mouse-na-lista", (900.0, 726.0)),
            ] {
                let time = koema_comp.time();
                koema_comp.state.pointer_motion(at.into(), time);
                koema_comp.picture(&mut shell, &mut camera, &name(scene), open);
            }
            let time = koema_comp.time();
            koema_comp.state.pointer_motion((1700.0, 300.0).into(), time);
            koema_comp.type_text("ed");
            koema_comp.picture(&mut shell, &mut camera, &name("busca"), open);
            koema_comp.type_key(KEY_ESC);
            koema_comp.type_text("zz");
            koema_comp.picture(&mut shell, &mut camera, &name("sem-resultado"), open);
            koema_comp.type_key(KEY_ESC);
            koema_comp.type_key(KEY_DOWN);
            koema_comp.picture(&mut shell, &mut camera, &name("foco-no-teclado"), open);
            koema_comp.type_key(KEY_TAB);
            koema_comp.picture(&mut shell, &mut camera, &name("segundo-tab"), open);
            close(&mut koema_comp, &mut shell);
        }
    }

    // a user with a photo: the avatar takes the circle's shape
    let photo = icons.join("maria.png");
    let rgba: Vec<u8> = (0..256 * 256)
        .flat_map(|i| {
            let (x, y) = ((i % 256) as f64, (i / 256) as f64);
            let head = ((x - 128.0).powi(2) + (y - 100.0).powi(2)).sqrt() < 46.0;
            let shoulders = ((x - 128.0) / 96.0).powi(2) + ((y - 250.0) / 84.0).powi(2) < 1.0;
            match head || shoulders {
                true => [244, 246, 250, 255],
                false => [(70.0 + x * 0.3) as u8, (120.0 + y * 0.2) as u8, 200, 255],
            }
        })
        .collect();
    crate::camera::save(&photo, (256, 256), &rgba);
    accounts.set_photo(&photo);
    std::fs::write(
        config.join("shell.toml"),
        "taskbar_alignment = \"center\"\nworkspace_switcher = false\n",
    )
    .unwrap();
    koema_comp.idle(&mut shell);
    koema_comp.chord(ALT_S);
    koema_comp.picture(
        &mut shell,
        &mut camera,
        "menu-claro-papel-escuro-usuario-com-foto",
        open,
    );
    koema_comp.type_key(KEY_ESC);
    koema_comp.idle(&mut shell);

    // the Acessibilidade page's largest text: the names in the grid in two lines, the rows taller
    std::fs::write(
        config.join("appearance.toml"),
        format!(
            "[wallpaper]\nimage = \"{}\"\n\n[accessibility]\ntext_scale = 1.5\n",
            wallpapers.join("koema-plumagem-escuro-3840x2160.png").display()
        ),
    )
    .unwrap();
    std::fs::write(
        config.join("shell.toml"),
        "taskbar_alignment = \"center\"\nworkspace_switcher = false\n",
    )
    .unwrap();
    koema_comp.state.load_config(&config);
    koema_comp.idle(&mut shell);
    koema_comp.chord(ALT_S);
    koema_comp.picture(
        &mut shell,
        &mut camera,
        "menu-escuro-papel-escuro-texto-grande",
        open,
    );
    koema_comp.type_key(KEY_ESC);
    koema_comp.idle(&mut shell);
}

/// The Menu Iniciar opening from the Barra's button and closing back into it, as frames
/// (`painel_in_motion`): `menu-abre-<tema>-<ms>.png` and `menu-fecha-<tema>-<ms>.png`, in each
/// Tema over the other one's papel de parede, with the apps and the user of the pictures above.
/// The part of the monitor is the whole Menu and the Barra under it, the same in every frame.
#[test]
#[ignore]
fn pictures_of_the_menu_iniciar_opening_and_closing() {
    let Some(folder) = std::env::var_os("KOEMA_PICTURES").map(std::path::PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&folder).unwrap();
    let runtime_dir = runtime_dir("fotos-menu-iniciar-movimento");
    pin(&runtime_dir, &[]);
    install_apps(&runtime_dir);
    let system = Bus::system(&runtime_dir);
    let _logind = Logind::start(&system.address);
    let icons = runtime_dir.join("icons");
    std::fs::create_dir_all(&icons).unwrap();
    let uid = rustix::process::getuid().as_raw();
    let _accounts = Accounts::start(&system.address, uid, "maria", "Maria Exemplo", false, &icons);
    let config = runtime_dir.join("config/koema");
    std::fs::write(
        config.join("shell.toml"),
        "taskbar_alignment = \"center\"\nworkspace_switcher = false\n",
    )
    .unwrap();
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = shell_with_own_apps(&runtime_dir);
    let mut screen = camera::Screen::new(&output);
    let temas = [
        ("escuro", "dark", "koema-plumagem-claro-3840x2160.png"),
        ("claro", "light", "koema-plumagem-escuro-3840x2160.png"),
    ];
    for (n, (tema, scheme, image)) in temas.into_iter().enumerate() {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        // a new shell, so the papel de parede of this Tema is the one behind
        drop(shell);
        shell = shell_with_own_apps(&runtime_dir);
        koema_comp.run_until(&mut shell, "the new shell's wallpaper", |k, s| {
            k.wallpapers_over(s, &[SIZE])
        });
        koema_comp.idle(&mut shell);
        painel_in_motion(
            &mut koema_comp,
            &mut shell,
            &mut screen,
            SIZE,
            (&folder, "menu", tema),
            Duration::from_secs(1000 + 10 * n as u64),
            (
                &[0, 17, 33, 50, 67, 83, 100, 133, 167, 200, 250],
                &[0, 17, 33, 50, 83, 117, 167, 200, 233, 250],
            ),
            |_, _, panel| {
                // the Menu, its button and the Barra under them, and room for the shadow
                let around = panel.geometry.merge(panel.origin.unwrap());
                let (left, right) = (around.loc.x - 40, around.loc.x + around.size.w + 40);
                let top = around.loc.y - 24;
                Rectangle::new((left, top).into(), (right - left, SIZE.1 - top).into())
            },
            |k, _| k.chord(ALT_S),
            |k, _| k.type_key(KEY_ESC),
            |k, s| {
                k.panel_with_the_keyboard(s)
                    .is_some_and(|panel| panel.glass.is_some())
            },
        );
    }
}
