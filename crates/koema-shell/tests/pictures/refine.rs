//! Pictures of what the Koema Shell's surfaces and hints look like, for a person to look at, in both
//! Temas over both papéis de parede, at the text 1.5 times larger and in alto contraste where it
//! matters:
//!
//! - the Ilha, a Painel of the Ilha, the Menu Iniciar and a Painel of the Barra, with their sizes
//!   written down, to see what the outline of a light surface does and does not change;
//! - the hint of each kind of item of the Barra and of the Ilha, one picture each;
//! - an Área de Trabalho that is not shown with a window that asks for attention, in the
//!   alternador de Áreas of the Barra.
//!
//! The names are `<what>-<tema>-papel-<papel>-<scene>`, in the folder `KOEMA_PICTURES` names.

use super::barra::{PINNED, middle_of, tray_app};
use super::menu::install_apps;
use super::menu_polish::ALT_S;
use super::*;

const SIZE: (i32, i32) = (1920, 1080);
const KEY_ESC: u32 = 1;
const MEDIUM: i32 = 52;

/// What a picture is taken with: the names, the Plumagem behind the Tema and the accessibility.
struct Look {
    tema: &'static str,
    scheme: &'static str,
    papel: &'static str,
    image: &'static str,
    /// `[accessibility]` of `appearance.toml`, if any, and what the picture's name says of it.
    accessibility: &'static str,
    variant: &'static str,
}

const DARK: &str = "koema-plumagem-escuro-3840x2160.png";
const LIGHT: &str = "koema-plumagem-claro-3840x2160.png";

fn looks(with_variants: bool) -> Vec<Look> {
    let mut looks: Vec<Look> = [
        ("escuro", "dark", "escuro", DARK),
        ("escuro", "dark", "claro", LIGHT),
        ("claro", "light", "claro", LIGHT),
        ("claro", "light", "escuro", DARK),
    ]
    .into_iter()
    .map(|(tema, scheme, papel, image)| Look {
        tema,
        scheme,
        papel,
        image,
        accessibility: "",
        variant: "",
    })
    .collect();
    if with_variants {
        for (tema, scheme, papel, image) in [
            ("escuro", "dark", "escuro", DARK),
            ("claro", "light", "claro", LIGHT),
        ] {
            for (accessibility, variant) in [
                ("\n[accessibility]\ntext_scale = 1.5\n", "-texto-grande"),
                ("\n[accessibility]\nhigh_contrast = true\n", "-alto-contraste"),
            ] {
                looks.push(Look {
                    tema,
                    scheme,
                    papel,
                    image,
                    accessibility,
                    variant,
                });
            }
        }
    }
    looks
}

/// Puts `look` in force: its Tema, its Plumagem and its accessibility.
fn put_in_force(koema_comp: &mut KoemaComp, config: &std::path::Path, look: &Look, shell_toml: &str) {
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    std::fs::write(config.join("shell.toml"), with_scheme(look.scheme, shell_toml)).unwrap();
    std::fs::write(
        config.join("appearance.toml"),
        format!(
            "[wallpaper]\nimage = \"{}\"\n{}",
            wallpapers.join(look.image).display(),
            look.accessibility
        ),
    )
    .unwrap();
    koema_comp.state.load_config(config);
}

/// A moment for the shell to draw, running Koema Comp's loop.
fn wait(koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, millis: u64) {
    let until = Instant::now() + Duration::from_millis(millis);
    while Instant::now() < until {
        koema_comp.turn(shell);
        thread::sleep(Duration::from_millis(10));
    }
}

/// Where the number `name` of the alternador de Áreas, a toggle button, is on the monitor (its
/// middle).
fn middle_of_number(seen: &Seen, name: &str) -> Option<(f64, f64)> {
    let screen = seen.screen().window("Barra de Tarefas do monitor headless-1");
    let number = screen
        .all("toggle button")
        .into_iter()
        .find(|number| number.name == name)?;
    let (x, y, width, height) = seen.place(number)?;
    Some((
        f64::from(x) + f64::from(width) / 2.0,
        f64::from(SIZE.1 - MEDIUM + y) + f64::from(height) / 2.0,
    ))
}

fn point(koema_comp: &mut KoemaComp, at: (f64, f64)) {
    let time = koema_comp.time();
    koema_comp.state.pointer_motion(at.into(), time);
}

/// The hints on the surface of the Ilha, or of the Barra de Tarefas.
fn hints(koema_comp: &KoemaComp, shell: &ShellSupervisor, on_island: bool) -> usize {
    let surface = if on_island {
        koema_comp
            .islands(shell, 1)
            .map(|bars| bars[0][0].surface.clone())
    } else {
        let output = koema_comp.outputs[0].clone();
        let map = layer_map_for_output(&output);
        map.layers()
            .find(|layer| layer.namespace() == "koema-taskbar")
            .map(|layer| layer.wl_surface().clone())
    };
    surface.map_or(0, |surface| PopupManager::popups_for_surface(&surface).count())
}

/// The Ilha, the Painéis and the Menu Iniciar of both Temas: what each is, its size, and a picture.
/// `tamanhos.txt` holds the sizes, one line for each picture.
#[test]
#[ignore]
fn pictures_of_the_surfaces_over_both_papeis_de_parede_with_their_sizes() {
    let Some(mut camera) = Camera::new() else { return };
    let folder = std::path::PathBuf::from(std::env::var_os("KOEMA_PICTURES").unwrap());
    let runtime_dir = runtime_dir("fotos-superficies");
    // the Menu's foot names a user: the fake accounts service's, never this machine's
    let (_system, _logind, _accounts) = super::menu_polish::session(&runtime_dir);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\ncenter = [\"clock\", \"calendar\"]\n\
         right = [\"volume\", \"quick_settings\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    let seen = Seen::start("fotos-superficies");
    let data_dirs = format!(
        "XDG_DATA_DIRS={}",
        system_data_without_apps(&runtime_dir).display()
    );
    let command = [
        data_dirs.as_str(),
        "LC_ALL=pt_BR.UTF-8",
        env!("CARGO_BIN_EXE_koema-shell"),
    ];
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = started_as_the_shell(&runtime_dir, None, None, Some(&seen), &command);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let away = (f64::from(SIZE.0) / 2.0, 400.0);
    let clock = (f64::from(SIZE.0) - 30.0, f64::from(SIZE.1) - 24.0);
    let mut sizes = String::new();
    for look in looks(true) {
        put_in_force(&mut koema_comp, &config, &look, "");
        koema_comp.idle(&mut shell);
        point(&mut koema_comp, away);
        let island = koema_comp.run_until(&mut shell, "the Ilha", |k, s| k.islands(s, 1));
        koema_comp.idle(&mut shell);
        let name = |scene: &str| {
            format!(
                "superficie-{}-papel-{}{}-{scene}",
                look.tema, look.papel, look.variant
            )
        };
        camera.take(&mut koema_comp.state, &output, &name("ilha"));
        sizes += &format!("{} ilha {:?}\n", name("ilha"), island[0][0].geometry);
        // a Painel of the Ilha: the Ajustes rápidos, from its button
        let button = koema_comp.run_until(&mut shell, "the Ilha's button", |_, _| {
            island_window(&seen.screen(), "main", "headless-1")
                .find("button", "Ajustes rápidos")
                .cloned()
        });
        seen.click(&button);
        let panel = koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        point(&mut koema_comp, away);
        koema_comp.idle(&mut shell);
        camera.take(&mut koema_comp.state, &output, &name("painel"));
        sizes += &format!("{} painel {:?}\n", name("painel"), panel.geometry);
        while !koema_comp.panels(&shell).is_empty() {
            koema_comp.type_key(KEY_ESC);
            koema_comp.idle(&mut shell);
        }
        // the Painel of the clock, of the Barra
        koema_comp.press_and_release(clock);
        let panel = koema_comp.run_until(&mut shell, "the calendar", |k, s| k.panel_with_the_keyboard(s));
        point(&mut koema_comp, away);
        koema_comp.idle(&mut shell);
        camera.take(&mut koema_comp.state, &output, &name("calendario"));
        sizes += &format!("{} calendario {:?}\n", name("calendario"), panel.geometry);
        while !koema_comp.panels(&shell).is_empty() {
            koema_comp.type_key(KEY_ESC);
            koema_comp.idle(&mut shell);
        }
        // the Menu Iniciar
        koema_comp.chord(ALT_S);
        let panel = koema_comp.run_until(&mut shell, "the Menu", |k, s| k.panel_with_the_keyboard(s));
        point(&mut koema_comp, away);
        koema_comp.idle(&mut shell);
        camera.take(&mut koema_comp.state, &output, &name("menu"));
        sizes += &format!("{} menu {:?}\n", name("menu"), panel.geometry);
        while !koema_comp.panels(&shell).is_empty() {
            koema_comp.type_key(KEY_ESC);
            koema_comp.idle(&mut shell);
        }
    }
    std::fs::write(folder.join("tamanhos.txt"), sizes).unwrap();
}

/// The hint of each kind of item of the Barra de Tarefas and of the Ilha: the pointer rests on the
/// item until the hint shows, and one picture is taken. `dicas.txt` holds, for each picture, where
/// the item is on the monitor, to cut it out.
#[test]
#[ignore]
fn pictures_of_the_hint_of_each_item_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    let folder = std::path::PathBuf::from(std::env::var_os("KOEMA_PICTURES").unwrap());
    let runtime_dir = runtime_dir("fotos-dicas");
    pin(&runtime_dir, &PINNED);
    install_apps(&runtime_dir);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"tiling\"]\ncenter = [\"clock\", \"calendar\"]\n\
         right = [\"cpu_memory\", \"keyboard_layout\", \"volume\", \"quick_settings\"]\n",
    );
    let bus = Bus::start("fotos-dicas-sessao");
    let _tray: Vec<_> = [
        (
            "nm-applet",
            "Rede: conectada",
            "network-wireless-symbolic",
            "Active",
        ),
        (
            "update-notifier",
            "Atualizações",
            "dialog-warning-symbolic",
            "NeedsAttention",
        ),
    ]
    .map(|(id, tooltip, icon, status)| tray_app(&bus.address, id, tooltip, icon, status))
    .into();
    let config = runtime_dir.join("config/koema");
    let seen = Seen::start("fotos-dicas");
    let data_dirs = format!(
        "XDG_DATA_DIRS={}",
        system_data_without_apps(&runtime_dir).display()
    );
    let command = [
        data_dirs.as_str(),
        "LC_ALL=pt_BR.UTF-8",
        env!("CARGO_BIN_EXE_koema-shell"),
    ];
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = started_as_the_shell(&runtime_dir, None, Some(&bus), Some(&seen), &command);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    // two Áreas, and an open window to give the app's icon its Marcador
    koema_comp.chord(&[56, 29, 32]);
    koema_comp.chord(&[56, 29, 105]);
    let _window = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.Arquivos", "Documentos");
    let away = (f64::from(SIZE.0) / 2.0, 500.0);
    let mut table = String::new();
    // what is on the Barra: (the picture's name, the name of the button)
    let barra: [(&str, &str); 5] = [
        ("app", "Arquivos"),
        ("pre-fixado", "Calculadora"),
        ("menu", "Menu Iniciar"),
        ("bandeja", "Rede: conectada"),
        ("bandeja-atencao", "Atualizações"),
    ];
    for look in looks(true) {
        // the Barra's hint is not tied to a size: the medium one
        put_in_force(&mut koema_comp, &config, &look, "taskbar_size = \"medium\"\n");
        koema_comp.idle(&mut shell);
        point(&mut koema_comp, away);
        wait(&mut koema_comp, &mut shell, 800);
        let name = |what: &str| format!("dica-{}-papel-{}{}-{what}", look.tema, look.papel, look.variant);
        let mut rest = |koema_comp: &mut KoemaComp,
                        shell: &mut ShellSupervisor,
                        label: &str,
                        at: (f64, f64),
                        on_island: bool| {
            let shown = rest_on(koema_comp, shell, at, away, on_island);
            if shown {
                camera.take(&mut koema_comp.state, &output, &name(label));
                table += &format!("{} {} {}\n", name(label), at.0 as i32, at.1 as i32);
            } else {
                table += &format!("# {}: no hint\n", name(label));
            }
        };
        for (label, button) in barra {
            let Some(at) = middle_of(&seen, MEDIUM, |name| name == button) else {
                eprintln!("{label}: no such item");
                continue;
            };
            rest(&mut koema_comp, &mut shell, label, at, false);
        }
        // the number of an Área de Trabalho, a toggle button
        if let Some(at) = middle_of_number(&seen, "Área de Trabalho 2") {
            rest(&mut koema_comp, &mut shell, "area", at, false);
        }
        // the clock: a button of two lines, found as the other test finds it
        if let Some(at) = middle_of(&seen, MEDIUM, |name| name.contains(':') && name.contains('\n')) {
            rest(&mut koema_comp, &mut shell, "relogio", at, false);
        }
        // the strip that shows the desktop, at the corner
        rest(
            &mut koema_comp,
            &mut shell,
            "faixa",
            (f64::from(SIZE.0 - 2), f64::from(SIZE.1 - 26)),
            false,
        );
        // the Ilha: each button and each toggle button of it, as the screen reader names them
        let island = koema_comp.run_until(&mut shell, "the Ilha", |k, s| k.islands(s, 1));
        let origin = island[0][0].geometry.loc;
        let items: Vec<(String, (i32, i32, i32, i32))> = {
            let screen = island_window(&seen.screen(), "main", "headless-1");
            let mut nodes: Vec<_> = screen.all("button");
            nodes.extend(screen.all("toggle button"));
            nodes
                .into_iter()
                .map(|node| (node.name.clone(), seen.extents(node)))
                .collect()
        };
        for (n, (item, (x, y, w, h))) in items.iter().enumerate().take(8) {
            let at = (f64::from(origin.x + x + w / 2), f64::from(origin.y + y + h / 2));
            let label = format!("ilha-{n}");
            rest(&mut koema_comp, &mut shell, &label, at, true);
            eprintln!("{label} is {item:?}");
        }
    }
    std::fs::write(folder.join("dicas.txt"), table).unwrap();
}

/// The pointer goes to `at` from `away` and rests there until a hint shows on the Ilha or on the
/// Barra, which comes after half a second; whether one did.
fn rest_on(
    koema_comp: &mut KoemaComp,
    shell: &mut ShellSupervisor,
    at: (f64, f64),
    away: (f64, f64),
    on_island: bool,
) -> bool {
    point(koema_comp, away);
    let until = Instant::now() + Duration::from_secs(3);
    while hints(koema_comp, shell, on_island) != 0 && Instant::now() < until {
        koema_comp.turn(shell);
        thread::sleep(Duration::from_millis(10));
    }
    point(koema_comp, at);
    let until = Instant::now() + Duration::from_millis(3500);
    while hints(koema_comp, shell, on_island) == 0 && Instant::now() < until {
        koema_comp.turn(shell);
        thread::sleep(Duration::from_millis(10));
    }
    let shown = hints(koema_comp, shell, on_island) > 0;
    if shown {
        // it fades in
        wait(koema_comp, shell, 400);
    }
    shown
}

/// An Área de Trabalho that is not shown, with a window of an app that asks for the user's
/// attention, in the alternador de Áreas of the Barra: the Área hidden with the request, the same
/// with the pointer on its number, and the request on the Área that is shown.
#[test]
#[ignore]
fn pictures_of_an_area_that_is_not_shown_with_a_window_that_asks_for_attention() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-area-atencao");
    pin(&runtime_dir, &PINNED);
    install_apps(&runtime_dir);
    let config = runtime_dir.join("config/koema");
    let seen = Seen::start("fotos-area-atencao");
    let data_dirs = format!(
        "XDG_DATA_DIRS={}",
        system_data_without_apps(&runtime_dir).display()
    );
    let command = [data_dirs.as_str(), env!("CARGO_BIN_EXE_koema-shell")];
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    // the alternador is on the Barra, and nothing on the Ilha
    std::fs::write(config.join("shell.toml"), "").unwrap();
    let mut shell = started_as_the_shell(&runtime_dir, None, None, Some(&seen), &command);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    // three Áreas, the first one shown, with the windows of two apps on it
    for _ in 0..2 {
        koema_comp.chord(&[56, 29, 32]);
    }
    koema_comp.chord(&[56, 29, 105]);
    koema_comp.chord(&[56, 29, 105]);
    let mut windows: Vec<_> = [
        ("org.koemaos.Arquivos", "Documentos"),
        ("org.koemaos.Navegador", "Página inicial"),
    ]
    .map(|(app, title)| TestWindow::open(&mut koema_comp, &mut shell, app, title))
    .into();
    let away = (960.0, 300.0);
    for look in looks(true) {
        put_in_force(&mut koema_comp, &config, &look, "taskbar_size = \"medium\"\n");
        koema_comp.idle(&mut shell);
        point(&mut koema_comp, away);
        let name = |scene: &str| format!("area-{}-papel-{}{}-{scene}", look.tema, look.papel, look.variant);
        let ready = |k: &KoemaComp, s: &ShellSupervisor| k.bars(s).pop().flatten().is_some();
        // the Áreas as they are at rest
        koema_comp.picture(&mut shell, &mut camera, &name("em-repouso"), ready);
        // the second Área is shown, and the Arquivos, on the first, asks for attention
        koema_comp.chord(&[56, 29, 106]);
        koema_comp.idle(&mut shell);
        let token = windows[0].own_token(&mut koema_comp, &mut shell);
        windows[0].activate(&mut koema_comp, &mut shell, &token);
        wait(&mut koema_comp, &mut shell, 3000);
        koema_comp.picture(&mut shell, &mut camera, &name("escondida-pede"), ready);
        // the pointer on its number: the hint is the Área's name
        if let Some(at) = middle_of_number(&seen, "Área de Trabalho 1") {
            point(&mut koema_comp, at);
            wait(&mut koema_comp, &mut shell, 1200);
            koema_comp.picture(&mut shell, &mut camera, &name("escondida-pede-mouse"), ready);
            point(&mut koema_comp, away);
        }
        // the Área that asks is shown: the app's button says it, the number does not
        koema_comp.chord(&[56, 29, 105]);
        wait(&mut koema_comp, &mut shell, 3000);
        koema_comp.picture(&mut shell, &mut camera, &name("visivel-pede"), ready);
        // the request ends with the focus on the window
        if let Some(at) = middle_of(&seen, MEDIUM, |name| name == "Arquivos") {
            koema_comp.press_and_release(at);
            point(&mut koema_comp, away);
            koema_comp.idle(&mut shell);
        }
    }
}

/// An Área de Trabalho that is not shown, with a window of an app that asks for the user's
/// attention, in the Ilha's Widget of the Áreas and in the alternador of the Barra, one over the
/// other: the Áreas as they are at rest, and the first one hidden with the request, in both Temas
/// over their own papel de parede, at the text 1.5 times larger and in alto contraste. Pictures are
/// `ilha-area-<tema>-papel-<papel>[-texto-grande|-alto-contraste]-<scene>.png`.
#[test]
#[ignore]
fn pictures_of_the_ilhas_areas_when_a_window_of_a_hidden_area_asks_for_attention() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-ilha-area-atencao");
    pin(&runtime_dir, &PINNED);
    install_apps(&runtime_dir);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    let seen = Seen::start("fotos-ilha-area-atencao");
    let data_dirs = format!(
        "XDG_DATA_DIRS={}",
        system_data_without_apps(&runtime_dir).display()
    );
    let command = [data_dirs.as_str(), env!("CARGO_BIN_EXE_koema-shell")];
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    std::fs::write(config.join("shell.toml"), "").unwrap();
    let mut shell = started_as_the_shell(&runtime_dir, None, None, Some(&seen), &command);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    // three Áreas, the first one shown, with the windows of two apps on it
    for _ in 0..2 {
        koema_comp.chord(&[56, 29, 32]);
    }
    koema_comp.chord(&[56, 29, 105]);
    koema_comp.chord(&[56, 29, 105]);
    let mut windows: Vec<_> = [
        ("org.koemaos.Arquivos", "Documentos"),
        ("org.koemaos.Navegador", "Página inicial"),
    ]
    .map(|(app, title)| TestWindow::open(&mut koema_comp, &mut shell, app, title))
    .into();
    let away = (960.0, 300.0);
    for look in looks(true).iter().filter(|look| look.tema == look.papel) {
        put_in_force(&mut koema_comp, &config, look, "taskbar_size = \"medium\"\n");
        koema_comp.idle(&mut shell);
        point(&mut koema_comp, away);
        let name = |scene: &str| {
            format!(
                "ilha-area-{}-papel-{}{}-{scene}",
                look.tema, look.papel, look.variant
            )
        };
        let ready = |k: &KoemaComp, s: &ShellSupervisor| {
            k.bars(s).pop().flatten().is_some() && k.islands(s, 1).is_some()
        };
        koema_comp.picture(&mut shell, &mut camera, &name("em-repouso"), ready);
        // the second Área is shown, and the Arquivos, on the first, asks for attention
        koema_comp.chord(&[56, 29, 106]);
        koema_comp.idle(&mut shell);
        let token = windows[0].own_token(&mut koema_comp, &mut shell);
        windows[0].activate(&mut koema_comp, &mut shell, &token);
        wait(&mut koema_comp, &mut shell, 3000);
        koema_comp.picture(&mut shell, &mut camera, &name("escondida-pede"), ready);
        // the Área that asks is shown, and the request ends with the focus on the window
        koema_comp.chord(&[56, 29, 105]);
        wait(&mut koema_comp, &mut shell, 3000);
        if let Some(at) = middle_of(&seen, MEDIUM, |name| name == "Arquivos") {
            koema_comp.press_and_release(at);
            point(&mut koema_comp, away);
            koema_comp.idle(&mut shell);
        }
    }
}
