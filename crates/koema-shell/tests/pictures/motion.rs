//! The Ajustes rápidos opening from the Ilha and closing back into it under each level of the
//! animations (`[motion]` in `appearance.toml`): with all of them the Painel passes its size a
//! little before it settles; with reduced it does not; with none it is there, and gone, in the
//! first frame. Not compared: run with the folder for the PNGs in `KOEMA_PICTURES`.

use super::*;

/// `ilha-nivel-<level>-abre-<ms>.png` and `ilha-nivel-<level>-fecha-<ms>.png`: the part of the
/// screen the Painel grows in, in the dark Tema over the light Plumagem, each frame what the
/// compositor draws at that instant of a clock that is stopped.
#[test]
#[ignore]
fn pictures_of_the_ajustes_rapidos_opening_and_closing_at_each_level() {
    const KEY_ESC: u32 = 1;
    let Some(folder) = std::env::var_os("KOEMA_PICTURES").map(std::path::PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&folder).unwrap();
    let runtime_dir = runtime_dir("fotos-ilha-niveis");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"clock\", \"volume\", \"quick_settings\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let sound =
        private_sound::Sound::start("runtime-fotos-ilha-niveis", &["saida"]).expect("a private sound server");
    sound.pactl(&["set-sink-volume", "saida", "35%"]);
    let seen = Seen::start("fotos-ilha-niveis");
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.add_monitor("1", SIZE);
    choose_scheme(&config, "dark");
    let image = wallpapers.join("koema-plumagem-claro-3840x2160.png");
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    let save_appearance = |level: &str| {
        std::fs::write(
            config.join("appearance.toml"),
            format!(
                "[wallpaper]\nimage = \"{}\"\n[motion]\nlevel = \"{level}\"\n",
                image.display()
            ),
        )
        .unwrap();
    };
    save_appearance("all");
    koema_comp.state.load_config(&config);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    koema_comp.idle(&mut shell);
    let mut screen = camera::Screen::new(&output);
    // the part of the screen the Painel grows in
    let part = Rectangle::<i32, Logical>::new((440, 0).into(), (600, 300).into());
    let save = |name: String, frame: &[u8]| {
        let image = crop(frame, SIZE.0, part);
        camera::save(
            &folder.join(format!("{name}.png")),
            (part.size.w, part.size.h),
            &image,
        );
    };
    for level in ["all", "reduced", "none"] {
        save_appearance(level);
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        let button = koema_comp.run_until(&mut shell, "the Ilha's button", |_, _| {
            let bar = island_window(&seen.screen(), "main", "headless-1");
            bar.find("button", "Ajustes rápidos").cloned()
        });
        let shown_at = Duration::from_secs(1000);
        koema_comp.state.clock = animation::Clock::Fixed(shown_at);
        screen.frame(&mut koema_comp.state, true);
        seen.click(&button);
        koema_comp.run_until(&mut shell, "the Painel's first buffer", |k, s| {
            k.origin_when_shown(s)?;
            k.panels(s).pop()
        });
        for t in [0, 17, 33, 50, 67, 83, 100, 133, 167, 200, 250, 300, 333] {
            koema_comp.state.clock = animation::Clock::Fixed(shown_at + ms(t));
            let frame = screen.frame(&mut koema_comp.state, false);
            save(format!("ilha-nivel-{level}-abre-{t:03}"), &frame);
        }
        koema_comp.state.clock = animation::Clock::Fixed(shown_at + ms(1000));
        koema_comp.idle(&mut shell);
        screen.frame(&mut koema_comp.state, false);
        let hidden_at = shown_at + ms(2000);
        koema_comp.state.clock = animation::Clock::Fixed(hidden_at);
        koema_comp.type_key(KEY_ESC);
        koema_comp.run_until(&mut shell, "Esc closes it", |k, s| k.no_panel(s, None));
        let mut last = Vec::new();
        for t in [0, 17, 33, 50, 83, 117, 150, 167] {
            koema_comp.state.clock = animation::Clock::Fixed(hidden_at + ms(t));
            last = screen.frame(&mut koema_comp.state, false);
            save(format!("ilha-nivel-{level}-fecha-{t:03}"), &last);
        }
        koema_comp.state.clock = animation::Clock::Fixed(hidden_at + ms(400));
        let settled = screen.frame(&mut koema_comp.state, false);
        // the closing is recorded to its end: the last frame is the one where nothing of the
        // Painel is left, the same as long after it
        assert!(
            crop(&last, SIZE.0, part) == crop(&settled, SIZE.0, part),
            "ilha-nivel-{level}-fecha: the last frame still has something of the Painel"
        );
        koema_comp.turn(&mut shell);
    }
}
