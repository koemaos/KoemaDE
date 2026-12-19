//! The indicator of the volume keys while a player holds a device in the exclusive mode, in both
//! built-in Temas, for a device with a volume control and for one without: `aparelho-<case>-<look>.png`.

use super::*;
use crate::fake_onda::{FakeOnda, holding};

const KEY_VOLUME_UP: u32 = 115;

#[test]
#[ignore]
fn pictures_of_the_volume_indicator_for_the_device_a_player_holds_in_both_temas() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-volume-aparelho");
    pin(&runtime_dir, &[]);
    std::fs::write(runtime_dir.join("key-indicator-ms"), "20000").unwrap();
    // the icons of the image's theme, not of this machine's
    std::fs::create_dir_all(runtime_dir.join("config/gtk-4.0")).unwrap();
    std::fs::write(
        runtime_dir.join("config/gtk-4.0/settings.ini"),
        "[Settings]\ngtk-icon-theme-name=Adwaita\n",
    )
    .unwrap();
    let config = runtime_dir.join("config/koema");
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\ncenter = [\"window_title\"]\nright = [\"volume\", \"clock\"]\n",
    );
    let bus = Bus::start("fotos-volume-aparelho");
    let seen = Seen::start("fotos-volume-aparelho");
    let mut koema_comp = KoemaComp::new();
    koema_comp.state.load_config(&config);
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let title = "Planilha de custos";
    let _app = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.TestApp", title);
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    koema_comp.state.space.map_element(window, (440, 240), false);
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let turns = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, millis: u64| {
        let until = Instant::now() + Duration::from_millis(millis);
        while Instant::now() < until {
            koema_comp.turn(shell);
            thread::sleep(Duration::from_millis(5));
        }
    };
    let onda = FakeOnda::start(&bus.address, holding("DAC USB de mentira", Some(0.4)));
    let mut number = 0;
    for (look, scheme, image) in [
        ("escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ] {
        choose_scheme(&config, scheme);
        let appearance = format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display());
        std::fs::write(config.join("appearance.toml"), appearance).unwrap();
        koema_comp.state.load_config(&config);
        turns(&mut koema_comp, &mut shell, 3000);
        for (case, device, text) in [
            ("com-volume", holding("DAC USB de mentira", Some(0.4)), "Volume do aparelho (DAC USB de mentira): 45%"),
            ("sem-controle", holding("DAC USB de mentira", None), "O volume é o do aparelho (DAC USB de mentira)"),
        ] {
            onda.set(|state| *state = device);
            turns(&mut koema_comp, &mut shell, 700);
            koema_comp.type_key(KEY_VOLUME_UP);
            koema_comp.run_until(&mut shell, text, |_, _| {
                seen.screen().window("Indicador de teclas").says(text).then_some(())
            });
            turns(&mut koema_comp, &mut shell, 1200);
            number += 1;
            camera.take(&mut koema_comp.state, &output, &format!("shell-392-{number:02}-aparelho-{case}-{look}"));
            // the next one starts from a window that went
            turns(&mut koema_comp, &mut shell, 300);
        }
    }
}
