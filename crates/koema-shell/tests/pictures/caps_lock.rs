//! The card that says Caps Lock turned on, under the Ilha, in both built-in Temas and in alto
//! contraste (each over the Plumagem of its own): `caps-a-<look>.png`.

use super::*;

const KEY_CAPSLOCK: u32 = 58;
const HIGH_CONTRAST: &str = "\n[accessibility]\nhigh_contrast = true\n";

#[test]
#[ignore]
fn pictures_of_the_caps_lock_aviso_in_both_temas_and_alto_contraste() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-caps");
    pin(&runtime_dir, &[]);
    std::fs::write(runtime_dir.join("tiling-card-ms"), "8000").unwrap();
    // the icons of the image's theme, not of this machine's
    std::fs::create_dir_all(runtime_dir.join("config/gtk-4.0")).unwrap();
    std::fs::write(
        runtime_dir.join("config/gtk-4.0/settings.ini"),
        "[Settings]\ngtk-icon-theme-name=Adwaita\n",
    )
    .unwrap();
    let config = runtime_dir.join("config/koema");
    std::fs::write(
        config.join("koema-comp.toml"),
        "[keyboard]\nlayouts = [{ layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }]\n",
    )
    .unwrap();
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\ncenter = [\"window_title\"]\nright = [\"keyboard_layout\", \"clock\"]\n",
    );
    let seen = Seen::start("fotos-caps");
    let mut koema_comp = KoemaComp::new();
    koema_comp.state.load_config(&config);
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let title = "Planilha de custos";
    let _app = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.TestApp", title);
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    koema_comp.state.space.map_element(window, (440, 240), false);
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let shown = |k: &KoemaComp| k.layers().iter().flatten().any(|name| name == "koema-osd");
    let turns = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, millis: u64| {
        let until = Instant::now() + Duration::from_millis(millis);
        while Instant::now() < until {
            koema_comp.turn(shell);
            thread::sleep(Duration::from_millis(5));
        }
    };
    for (look, scheme, image, accessibility) in [
        ("escuro", "dark", "koema-plumagem-escuro-3840x2160.png", ""),
        ("claro", "light", "koema-plumagem-claro-3840x2160.png", ""),
        (
            "alto-contraste-escuro",
            "dark",
            "koema-plumagem-escuro-3840x2160.png",
            HIGH_CONTRAST,
        ),
        (
            "alto-contraste-claro",
            "light",
            "koema-plumagem-claro-3840x2160.png",
            HIGH_CONTRAST,
        ),
    ] {
        choose_scheme(&config, scheme);
        let appearance = format!(
            "[wallpaper]\nimage = \"{}\"\n{accessibility}",
            wallpapers.join(image).display()
        );
        std::fs::write(config.join("appearance.toml"), appearance).unwrap();
        koema_comp.state.load_config(&config);
        turns(&mut koema_comp, &mut shell, 3000);
        let says = |text: &str| island_window(&seen.screen(), "main", "headless-1").says(text);
        koema_comp.run_until(&mut shell, "the Ilha", |_, _| says("br").then_some(()));
        koema_comp.type_key(KEY_CAPSLOCK);
        koema_comp.run_until(&mut shell, "the card", |_, _| {
            seen.screen()
                .window("Indicador do Caps Lock")
                .says("Caps Lock ligado")
                .then_some(())
        });
        turns(&mut koema_comp, &mut shell, 1200);
        camera.take(&mut koema_comp.state, &output, &format!("caps-a-{look}"));
        koema_comp.type_key(KEY_CAPSLOCK);
        while shown(&koema_comp) {
            turns(&mut koema_comp, &mut shell, 200);
        }
        turns(&mut koema_comp, &mut shell, 300);
    }
}
