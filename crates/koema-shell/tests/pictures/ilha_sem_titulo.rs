//! The factory Ilha, which has no title of the window in the centre, and the Widget of the title
//! put back by whoever wants it, in both built-in Temas over the light and the dark Plumagem, with
//! the text 1.5 times larger and in alto contraste.
//!
//! Pictures are `ilha-fabrica-<scene>-<tema>-<plumagem>.png` and
//! `ilha-titulo-<scene>-<tema>-<plumagem>.png`; each prints where the volume and the keyboard
//! layout are, to show that the title does not push them.

use super::*;

/// The two Temas over the two Plumagens: the Tema's name, the `color_scheme`, the Plumagem's name
/// and its image.
pub(super) const LOOKS: [(&str, &str, &str, &str); 4] = [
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
pub(super) const LARGER_TEXT: &str = "\n[accessibility]\ntext_scale = 1.5\n";
pub(super) const HIGH_CONTRAST: &str = "\n[accessibility]\nhigh_contrast = true\n";

/// Puts a look and the accessibility settings in force.
pub(super) fn dress(
    koema_comp: &mut KoemaComp,
    shell: &mut ShellSupervisor,
    config: &std::path::Path,
    (scheme, image): (&str, &str),
    accessibility: &str,
) {
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    choose_scheme(config, scheme);
    std::fs::write(
        config.join("appearance.toml"),
        format!(
            "[wallpaper]\nimage = \"{}\"\n{accessibility}",
            wallpapers.join(image).display()
        ),
    )
    .unwrap();
    koema_comp.state.load_config(config);
    koema_comp.idle(shell);
}

/// Where the Widgets beside the title are on the screen, as `name: volume x=…, layout x=…`.
fn places(koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, seen: &Seen, name: &str) {
    let bar = koema_comp.run_until(shell, "the bar", |k, s| k.islands(s, 1))[0][0].geometry;
    let ilha = island_window(&seen.screen(), "main", "headless-1");
    let at = |kind: &str, what: &str| {
        let node = ilha.find(kind, what).unwrap();
        bar.loc.x + seen.extents(node).0
    };
    let first = ilha.all("toggle button")[0];
    eprintln!(
        "{name}: bar x={} w={}, first Área x={}, volume x={}, layout x={}",
        bar.loc.x,
        bar.size.w,
        bar.loc.x + seen.extents(first).0,
        at("button", "Volume"),
        ilha.all("button")
            .iter()
            .find(|button| button.name == "br" || button.name == "us")
            .map_or(-1, |button| bar.loc.x + seen.extents(button).0),
    );
}

/// The Ilha as it comes from the factory, with a player and without one.
#[test]
#[ignore]
fn pictures_of_the_factory_ilha_without_the_title_in_both_temas() {
    use fake_player::{FakePlayer, State, song};
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-ilha-fabrica");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    std::fs::remove_file(config.join("island.toml")).unwrap();
    std::fs::write(
        config.join("koema-comp.toml"),
        "[keyboard]\nlayouts = [{ layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }]\n\n[workspaces]\ninitial = 3\n",
    )
    .unwrap();
    let sound = private_sound::Sound::start("runtime-fotos-ilha-fabrica", &["saida"])
        .expect("a private sound server");
    sound.pactl(&["set-sink-volume", "saida", "65%"]);
    let bus = Bus::start("fotos-ilha-fabrica-sessao");
    let player = FakePlayer::start(
        &bus.address,
        "org.mpris.MediaPlayer2.fake",
        State {
            can_go_previous: false,
            ..song("Águas de Março", &["Elis Regina", "Tom Jobim"], "Playing")
        },
    );
    let seen = Seen::start("fotos-ilha-fabrica");
    let mut koema_comp = KoemaComp::new();
    koema_comp.state.load_config(&config);
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    // a window with a title, which the Ilha does not repeat
    let title = "Relatório trimestral";
    let mut app = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.TestApp", title);
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    koema_comp.state.space.map_element(window, (440, 240), false);
    app.sync(&mut koema_comp, &mut shell);
    let song = "Águas de Março – Elis Regina, Tom Jobim";
    let ilha = || island_window(&seen.screen(), "main", "headless-1");
    let playing = |_: &KoemaComp, _: &ShellSupervisor| {
        ilha().find("label", song).is_some() && ilha().find("button", "Volume").is_some()
    };
    let idle = |_: &KoemaComp, _: &ShellSupervisor| {
        ilha().find("label", song).is_none() && ilha().find("button", "Volume").is_some()
    };
    let scenes = [
        ("repouso", ""),
        ("texto-grande", LARGER_TEXT),
        ("alto-contraste", HIGH_CONTRAST),
    ];
    for (scene, accessibility) in scenes {
        for (tema, scheme, background, image) in LOOKS {
            dress(
                &mut koema_comp,
                &mut shell,
                &config,
                (scheme, image),
                accessibility,
            );
            let name = format!("ilha-fabrica-{scene}-{tema}-{background}");
            koema_comp.picture(&mut shell, &mut camera, &name, playing);
            places(&mut koema_comp, &mut shell, &seen, &name);
        }
    }
    // no player: the media Widget goes and the right Zona shrinks
    player.quit();
    for (scene, accessibility) in [("sem-midia", ""), ("sem-midia-texto-grande", LARGER_TEXT)] {
        for (tema, scheme, background, image) in LOOKS {
            dress(
                &mut koema_comp,
                &mut shell,
                &config,
                (scheme, image),
                accessibility,
            );
            let name = format!("ilha-fabrica-{scene}-{tema}-{background}");
            koema_comp.picture(&mut shell, &mut camera, &name, idle);
            places(&mut koema_comp, &mut shell, &seen, &name);
        }
    }
}

/// The Widget of the title of the window, put back in the centre: a short title, a very long
/// one, the text larger, alto contraste, and no window; the Widgets beside it stay where they are.
#[test]
#[ignore]
fn pictures_of_the_window_title_put_back_in_both_temas() {
    use fake_player::{FakePlayer, State, song};
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-ilha-titulo");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"tiling\"]\ncenter = [\"window_title\"]\nright = [\"media\", \"volume\", \"keyboard_layout\"]\n",
    );
    std::fs::write(
        config.join("koema-comp.toml"),
        "[keyboard]\nlayouts = [{ layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }]\n\n[workspaces]\ninitial = 3\n",
    )
    .unwrap();
    let sound =
        private_sound::Sound::start("runtime-fotos-ilha-titulo", &["saida"]).expect("a private sound server");
    sound.pactl(&["set-sink-volume", "saida", "65%"]);
    let bus = Bus::start("fotos-ilha-titulo-sessao");
    let _player = FakePlayer::start(
        &bus.address,
        "org.mpris.MediaPlayer2.fake",
        State {
            can_go_previous: false,
            ..song("Águas de Março", &["Elis Regina", "Tom Jobim"], "Playing")
        },
    );
    let seen = Seen::start("fotos-ilha-titulo");
    let mut koema_comp = KoemaComp::new();
    koema_comp.state.load_config(&config);
    koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let short = "Terminal";
    let long =
        "Relatório trimestral de vendas e metas da equipe comercial — versão final revisada pela diretoria";
    let mut app = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.TestApp", short);
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    koema_comp
        .state
        .space
        .map_element(window.clone(), (440, 240), false);
    app.sync(&mut koema_comp, &mut shell);
    let song = "Águas de Março – Elis Regina, Tom Jobim";
    let ilha = || island_window(&seen.screen(), "main", "headless-1");
    let says = |start: &'static str| {
        move |_: &KoemaComp, _: &ShellSupervisor| {
            let ilha = ilha();
            ilha.names("label").iter().any(|label| label.starts_with(start))
                && ilha.find("label", song).is_some()
                && ilha.find("button", "Volume").is_some()
        }
    };
    let scenes = [
        ("curto", "", short, "Terminal"),
        ("longo", "", long, "Relatório"),
        ("longo-texto-grande", LARGER_TEXT, long, "Relatório"),
        ("longo-alto-contraste", HIGH_CONTRAST, long, "Relatório"),
    ];
    for (scene, accessibility, title, start) in scenes {
        app.toplevel.set_title(title.into());
        app.sync(&mut koema_comp, &mut shell);
        for (tema, scheme, background, image) in LOOKS {
            dress(
                &mut koema_comp,
                &mut shell,
                &config,
                (scheme, image),
                accessibility,
            );
            let name = format!("ilha-titulo-{scene}-{tema}-{background}");
            koema_comp.picture(&mut shell, &mut camera, &name, says(start));
            places(&mut koema_comp, &mut shell, &seen, &name);
        }
    }
    // no window: the title is empty and its room stays
    koema_comp.state.minimize_window(&window);
    for (tema, scheme, background, image) in LOOKS {
        dress(&mut koema_comp, &mut shell, &config, (scheme, image), "");
        let name = format!("ilha-titulo-sem-janela-{tema}-{background}");
        koema_comp.picture(&mut shell, &mut camera, &name, |_, _| {
            let ilha = ilha();
            !ilha
                .names("label")
                .iter()
                .any(|label| label.starts_with("Relatório"))
                && ilha.find("button", "Volume").is_some()
        });
        places(&mut koema_comp, &mut shell, &seen, &name);
    }
}
