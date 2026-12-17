//! The factory Ilha beside the same Ilha with the Widgets that the Galeria offers and the factory
//! does not have: the processor and memory and the network speed, the calendar and the timer, and
//! all four. For the person who decides which of them go into the factory's Ilha: each scene prints
//! how wide the Ilha is, to compare with the monitor. The machine has no battery and no
//! notifications, so the Widgets of those two are not on the screen (the factory's Ilha measures
//! more with them: `factory_ilha`).
//!
//! Pictures are `candidatos-<scene>-<tema>[-texto-grande].png`.

use super::*;
use crate::usage_widgets::{Machine, usual};

/// The Ilha of each scene: its name and the right Zona, over the factory's left Zona (Áreas de
/// Trabalho and Tiling) and its centre (the media).
const SCENES: [(&str, &str); 4] = [
    (
        "fabrica",
        "\"network\", \"volume\", \"battery\", \"notifications\", \"keyboard_layout\"",
    ),
    (
        "com-processador-e-rede",
        "\"network\", \"cpu_memory\", \"network_speed\", \"volume\", \"battery\", \"notifications\", \"keyboard_layout\"",
    ),
    (
        "com-calendario-e-timer",
        "\"network\", \"volume\", \"battery\", \"notifications\", \"keyboard_layout\", \"calendar\", \"timer\"",
    ),
    (
        "com-os-quatro",
        "\"network\", \"cpu_memory\", \"network_speed\", \"volume\", \"battery\", \"notifications\", \"keyboard_layout\", \"calendar\", \"timer\"",
    ),
];

/// The Tema's name, its `color_scheme`, the Plumagem it is looked at over and its image.
const LOOKS: [(&str, &str, &str); 2] = [
    ("escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
    ("claro", "light", "koema-plumagem-claro-3840x2160.png"),
];

#[test]
#[ignore]
fn pictures_of_the_factory_ilha_with_the_widgets_that_could_join_it() {
    use fake_player::{FakePlayer, State, song};
    let Some(mut camera) = Camera::new() else { return };
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    for (scene, right) in SCENES {
        let name = format!("fotos-candidatos-{scene}");
        let runtime_dir = runtime_dir(&name);
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            &format!(
                "[[bar]]\nname = \"main\"\nleft = [\"workspaces\", \"tiling\"]\ncenter = [\"media\"]\nright = [{right}]\n"
            ),
        );
        let config = runtime_dir.join("config/koema");
        std::fs::write(
            config.join("koema-comp.toml"),
            "[keyboard]\nlayouts = [{ layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }]\n\n[workspaces]\ninitial = 3\n",
        )
        .unwrap();
        Machine::new().write(&runtime_dir, &usual());
        let sound = private_sound::Sound::start(&format!("runtime-{name}"), &["saida"])
            .expect("a private sound server");
        sound.pactl(&["set-sink-volume", "saida", "65%"]);
        let bus = Bus::start(&format!("{name}-sessao"));
        let _player = FakePlayer::start(
            &bus.address,
            "org.mpris.MediaPlayer2.fake",
            State {
                can_go_previous: false,
                ..song("Águas de Março", &["Elis Regina", "Tom Jobim"], "Playing")
            },
        );
        let seen = Seen::start(&name);
        let mut koema_comp = KoemaComp::new();
        koema_comp.state.load_config(&config);
        koema_comp.add_monitor("1", SIZE);
        let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
        koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
        let song = "Águas de Março – Elis Regina, Tom Jobim";
        for (accessibility, suffix) in [
            ("", ""),
            ("\n[accessibility]\ntext_scale = 1.5\n", "-texto-grande"),
        ] {
            for (tema, scheme, image) in LOOKS {
                if !suffix.is_empty() && tema == "claro" {
                    continue;
                }
                choose_scheme(&config, scheme);
                std::fs::write(
                    config.join("appearance.toml"),
                    format!(
                        "[wallpaper]\nimage = \"{}\"\n{accessibility}",
                        wallpapers.join(image).display()
                    ),
                )
                .unwrap();
                koema_comp.state.load_config(&config);
                koema_comp.idle(&mut shell);
                let picture = format!("candidatos-{scene}-{tema}{suffix}");
                koema_comp.picture(&mut shell, &mut camera, &picture, |_, _| {
                    let ilha = island_window(&seen.screen(), "main", "headless-1");
                    ilha.find("label", song).is_some() && ilha.find("button", "Volume").is_some()
                });
                let bar = koema_comp.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1))[0][0].geometry;
                eprintln!(
                    "{picture}: the Ilha is {} px wide, from x={}",
                    bar.size.w, bar.loc.x
                );
            }
        }
        drop(shell);
    }
}
