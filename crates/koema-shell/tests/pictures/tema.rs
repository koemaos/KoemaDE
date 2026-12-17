//! Pictures of the whole session when the Tema is switched with everything open: the Barra de
//! Tarefas and the Ilha of the real shell, the real Painel de Configurações on the Temas page, and
//! two windows with the Moldura of Koema Comp, one active and one not, before and after the switch,
//! over the Plumagem and over the papel de parede of the other scheme, with alto contraste, and at
//! the two levels of quality. `#[ignore]`d, and nothing is asserted on the pixels; run with the
//! folder for the PNGs in `KOEMA_PICTURES`, after `cargo build -p koema-painel`.

use std::{
    os::fd::OwnedFd,
    os::unix::net::UnixStream,
    process::{Child, Command, Stdio},
};

use super::*;
use koema_config::koema_comp::Level;

/// Big enough for the Painel (1120 x 700) and two windows beside it.
const SCREEN: (i32, i32) = (1600, 900);

/// The real Painel, ended with the test.
struct Painel(Child);

impl Drop for Painel {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The real Painel on `config`, at `page`, on its own connection to Koema Comp and with an
/// environment of this runtime folder alone, as the Painel's own tests start it.
fn painel_on(
    koema_comp: &mut KoemaComp,
    runtime_dir: &std::path::Path,
    config: &std::path::Path,
    page: &str,
) -> Painel {
    let binary = std::path::Path::new(env!("CARGO_BIN_EXE_koema-shell")).with_file_name("koema-painel");
    assert!(
        binary.is_file(),
        "{} is not built: `cargo build -p koema-painel`",
        binary.display()
    );
    let (server_end, client_end) = UnixStream::pair().unwrap();
    let data = ClientState {
        may_inhibit_shortcuts: true,
        ..ClientState::default()
    };
    koema_comp
        .state
        .display_handle
        .insert_client(server_end, Arc::new(data))
        .unwrap();
    let home = runtime_dir.join("home");
    let cache = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("cache");
    let child = Command::new("env")
        .args([
            "-u",
            "WAYLAND_DISPLAY",
            "-u",
            "DISPLAY",
            "-u",
            "GDK_BACKEND",
            "-u",
            "GSK_RENDERER",
        ])
        .arg("WAYLAND_SOCKET=0")
        .arg(format!("XDG_RUNTIME_DIR={}", runtime_dir.display()))
        .arg(format!(
            "DBUS_SESSION_BUS_ADDRESS=unix:path={}",
            runtime_dir.join("no-bus").display()
        ))
        .arg(format!(
            "XDG_CONFIG_HOME={}",
            runtime_dir.join("config").display()
        ))
        // nor the settings of the session the tests run in (GTK takes its icon theme from the folders of `XDG_CONFIG_DIRS`)
        .arg(format!(
            "XDG_CONFIG_DIRS={}",
            runtime_dir.join("config-dirs").display()
        ))
        .arg(format!("XDG_DATA_HOME={}", runtime_dir.join("data").display()))
        .arg(format!("HOME={}", home.display()))
        .arg(format!("XDG_CACHE_HOME={}", cache.display()))
        .arg(format!("XDG_STATE_HOME={}", home.join(".local/state").display()))
        .arg("LC_ALL=C.UTF-8")
        .arg("GTK_A11Y=none")
        .arg("GSETTINGS_BACKEND=memory")
        .arg("XDG_CURRENT_DESKTOP=Koema")
        .args(["sh", "-c", r#"exec "$0" --config-dir "$1" --pagina "$2" 2>"$3""#])
        .arg(binary)
        .arg(config)
        .arg(page)
        .arg(runtime_dir.join("painel.log"))
        .stdin(Stdio::from(OwnedFd::from(client_end)))
        .spawn()
        .unwrap();
    Painel(child)
}

#[test]
#[ignore]
fn pictures_of_the_session_when_the_tema_is_switched_with_everything_open() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-tema-trocado");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    // the default Ilha
    std::fs::remove_file(config.join("island.toml")).unwrap();
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SCREEN);
    // the lower level of quality, as in a machine with no video acceleration
    koema_comp.state.quality = Level::Low;
    let mut shell = real_shell(&runtime_dir, None, None, None);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| {
        k.wallpapers_over(s, &[SCREEN])
    });
    let painel = painel_on(&mut koema_comp, &runtime_dir, &config, "themes");
    koema_comp.run_until(&mut shell, "the Painel's window", |k, _| {
        k.state
            .space
            .elements()
            .any(|window| window.geometry().size.w > 1000)
            .then_some(())
    });
    // the Painel opens in the middle of the monitor; here it is at the left, with the two
    // windows right of it
    let painel_window = koema_comp
        .state
        .space
        .elements()
        .find(|window| window.geometry().size.w > 1000)
        .cloned()
        .unwrap();
    let monitor = koema_comp.state.output_of(&painel_window).unwrap();
    let corner = koema_comp.state.usable_area(&monitor).loc;
    koema_comp.state.relocate_window(&painel_window, corner);
    // two windows with Koema Comp's Moldura, the second in front: one active, one not
    let _behind = TestWindow::open_framed(
        &mut koema_comp,
        &mut shell,
        "org.koemaos.TestApp",
        "Janela de trás",
        (420, 240),
    );
    let _front = TestWindow::open_framed(
        &mut koema_comp,
        &mut shell,
        "org.koemaos.TestApp",
        "Janela em foco",
        (420, 240),
    );
    let small: Vec<_> = koema_comp
        .state
        .space
        .elements()
        .filter(|window| window.geometry().size.w < 1000)
        .cloned()
        .collect();
    for (window, at) in small.into_iter().zip([(1150, 90), (1150, 420)]) {
        koema_comp.state.space.map_element(window, at, false);
    }

    // a moment for everything to draw, then the picture
    let shoot = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, camera: &mut Camera, name: &str| {
        let until = Instant::now() + Duration::from_secs(3);
        while Instant::now() < until {
            koema_comp.turn(shell);
            thread::sleep(Duration::from_millis(10));
        }
        koema_comp.picture(shell, camera, name, |_, _| true);
    };
    // what a person does: the Tema in the Painel, which the shell, the Painel and Koema Comp read
    // again by themselves (Koema Comp here by the explicit read, the harness has no file watch)
    let configure = |koema_comp: &mut KoemaComp, theme: &str, appearance: &str| {
        std::fs::write(config.join("shell.toml"), format!("theme = \"{theme}\"\n")).unwrap();
        std::fs::write(config.join("appearance.toml"), appearance).unwrap();
        koema_comp.state.load_config(&config);
    };
    let image = |name: &str| format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(name).display());
    let light_paper = image("koema-plumagem-claro-3840x2160.png");
    let dark_paper = image("koema-plumagem-escuro-3840x2160.png");
    let both = [
        ("01-escuro-plumagem-escura-tudo-aberto", "Koema Escuro", ""),
        ("02-claro-plumagem-clara-depois-da-troca", "Koema Claro", ""),
        ("03-escuro-plumagem-escura-depois-da-troca", "Koema Escuro", ""),
        (
            "04-escuro-sobre-papel-claro",
            "Koema Escuro",
            light_paper.as_str(),
        ),
        (
            "05-claro-sobre-papel-claro-depois-da-troca",
            "Koema Claro",
            light_paper.as_str(),
        ),
        ("06-claro-sobre-papel-escuro", "Koema Claro", dark_paper.as_str()),
        (
            "07-escuro-sobre-papel-escuro-depois-da-troca",
            "Koema Escuro",
            dark_paper.as_str(),
        ),
    ];
    for (name, theme, appearance) in both {
        configure(&mut koema_comp, theme, appearance);
        shoot(&mut koema_comp, &mut shell, &mut camera, name);
    }
    // alto contraste, switched with it on
    let high = "\n[accessibility]\nhigh_contrast = true\n";
    for (name, theme) in [
        ("08-alto-contraste-escuro", "Koema Escuro"),
        ("09-alto-contraste-claro-depois-da-troca", "Koema Claro"),
    ] {
        configure(&mut koema_comp, theme, high);
        shoot(&mut koema_comp, &mut shell, &mut camera, name);
    }
    // and with the video acceleration: the higher level of quality
    koema_comp.state.quality = Level::High;
    for (name, theme) in [
        ("10-nivel-alto-escuro", "Koema Escuro"),
        ("11-nivel-alto-claro-depois-da-troca", "Koema Claro"),
    ] {
        configure(&mut koema_comp, theme, "");
        shoot(&mut koema_comp, &mut shell, &mut camera, name);
    }
    drop(painel);
}
