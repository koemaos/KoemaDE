//! Pictures of the Animações page, `#[ignore]`d and not compared: the page in each state of the
//! level (and "Menos movimento" locking it, and a file with the old keys), in both Temas, at the
//! text's usual size, at 1.5 and in alto contraste, in the window the Painel opens with on a
//! 1280x800 and on a 1920x1080 monitor; and the preview's frames, in each level and speed. Run with
//! the folder for the PNGs in `KOEMA_PICTURES`.
use super::*;

/// A Painel open on a monitor of `size`, with the keyboard on its window, after `prepare` put what
/// it needs in the runtime folder.
fn open_on(name: &str, size: (i32, i32), prepare: impl FnOnce(&Path)) -> (KoemaComp, Painel, PathBuf, Seen) {
    let seen = Seen::start(name);
    let runtime_dir = runtime_dir(name);
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    prepare(&runtime_dir);
    let log = runtime_dir.join("painel.log");
    let mut koema_comp = KoemaComp::new();
    koema_comp.state.window_mode = true;
    let output = koema_comp.outputs[0].clone();
    koema_comp.state.resize_output(&output, size.into());
    let mut painel = painel(&mut koema_comp, &runtime_dir, &config, &log, true, Some(&seen));
    koema_comp.run_until(&mut painel, &log, "the Painel's window with the keyboard", |k| {
        k.a_window_has_the_keyboard()
    });
    koema_comp.wait(&mut painel, Duration::from_secs(2));
    (koema_comp, painel, config, seen)
}

/// The page in each state, in each Tema, look and size:
/// `painel-animacoes-<monitor>-<look>-<tema>-<estado>.png`, the preview held open.
#[test]
#[ignore]
fn pictures_of_the_animacoes_page_in_each_state() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let states: [(&str, &str, &str); 5] = [
        ("todas", "", ""),
        ("reduzidas", "[motion]\nlevel = \"reduced\"\n", ""),
        ("nenhuma", "[motion]\nlevel = \"none\"\nspeed = 2\n", ""),
        // "Menos movimento" over a level and a speed that are not the default
        ("menos-movimento", "[motion]\nlevel = \"all\"\nspeed = 0.5\n", ""),
        // the two old keys, which the page shows while the file has them
        (
            "chaves-antigas",
            "[motion]\nspeed = 1.5\n",
            "[animations]\nenabled = false\nduration_factor = 2.5\n",
        ),
    ];
    let looks = [
        ("normal", ""),
        ("texto-grande", "[accessibility]\ntext_scale = 1.5\n"),
        ("alto-contraste", "[accessibility]\nhigh_contrast = true\n"),
    ];
    for (monitor, size) in [("1280x800", (1280, 800)), ("1920x1080", (1920, 1080))] {
        for (look, accessibility) in looks {
            // short: the Painel's socket is in this folder, and a socket's path is at most 107 bytes
            let name = format!("fa-{}-{}", &monitor[..4], &look[..2]);
            let (mut koema_comp, mut painel, config, seen) = open_on(&name, size, |runtime_dir| {
                // held in the middle of the hold, for every level
                std::fs::write(runtime_dir.join("motion-preview-at"), "700").unwrap();
            });
            let output = koema_comp.outputs[0].clone();
            let window = koema_comp.state.space.elements().next().unwrap().geometry();
            eprintln!(
                "{monitor}: the window opens at {}x{}",
                window.size.w, window.size.h
            );
            for (tema, shell) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
                std::fs::write(config.join("shell.toml"), shell).unwrap();
                for (state, motion, koema_comp_toml) in states {
                    // "Menos movimento" is a switch of Acessibilidade, over the level
                    let less = match state {
                        "menos-movimento" => "[accessibility]\nreduce_motion = true\n",
                        _ => "",
                    };
                    let accessibility = if less.is_empty() {
                        accessibility.to_owned()
                    } else {
                        // the one table, with the look's keys beside it
                        let look = accessibility.trim_start_matches("[accessibility]\n");
                        format!("[accessibility]\nreduce_motion = true\n{look}")
                    };
                    std::fs::write(config.join("appearance.toml"), format!("{accessibility}{motion}"))
                        .unwrap();
                    std::fs::write(config.join("koema-comp.toml"), koema_comp_toml).unwrap();
                    koema_comp.wait(&mut painel, Duration::from_secs(2));
                    // not `go`: with "Menos movimento" every line is dimmed, and the keyboard
                    // has nowhere to go from the search
                    koema_comp.search(&mut painel, &seen, "nivel das animacoes");
                    // the highlight the search leaves on the line lasts two seconds
                    koema_comp.wait(&mut painel, Duration::from_millis(2800));
                    camera.take(
                        &mut koema_comp.state,
                        &output,
                        &format!("painel-animacoes-{monitor}-{look}-{tema}-{state}"),
                    );
                    // the page's end, where the lines that do not fit the window are: on the
                    // smaller monitor, and for the file that has the two old keys
                    if size.1 < 1000 || state == "chaves-antigas" {
                        koema_comp.scroll_the_page(&mut painel, 10);
                        camera.take(
                            &mut koema_comp.state,
                            &output,
                            &format!("painel-animacoes-{monitor}-{look}-{tema}-{state}-fim"),
                        );
                    }
                }
            }
        }
    }
}

/// The preview held at three instants of its run, in each level and speed:
/// `previa-<nivel>-v<velocidade>-<ms>.png`, in the dark Tema in the window the Painel opens with
/// on a 1920x1080 monitor. The preview is the only thing that changes between the pictures of a
/// level.
#[test]
#[ignore]
fn pictures_of_the_animacoes_preview_at_three_instants_in_each_level_and_speed() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    // (the level, the speed) that differ in what the preview draws; none is the same at any speed
    let runs: [(&str, &str); 7] = [
        ("all", "0.5"),
        ("all", "1"),
        ("all", "2"),
        ("reduced", "0.5"),
        ("reduced", "1"),
        ("reduced", "2"),
        ("none", "1"),
    ];
    for (level, speed) in runs {
        for at in [60, 170, 400] {
            let name = format!("fotos-previa-{level}-{speed}-{at}");
            let (mut koema_comp, mut painel, _config, seen) = open_on(&name, (1920, 1080), |runtime_dir| {
                std::fs::write(runtime_dir.join("motion-preview-at"), at.to_string()).unwrap();
                std::fs::write(
                    runtime_dir.join("config/koema/appearance.toml"),
                    format!("[motion]\nlevel = \"{level}\"\nspeed = {speed}\n"),
                )
                .unwrap();
            });
            let output = koema_comp.outputs[0].clone();
            koema_comp.go(&mut painel, &seen, "nivel das animacoes");
            koema_comp.wait(&mut painel, Duration::from_secs(1));
            camera.take(
                &mut koema_comp.state,
                &output,
                &format!("previa-{level}-v{speed}-{at:03}"),
            );
        }
    }
}
