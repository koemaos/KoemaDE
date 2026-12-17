//! Pictures of the pages of options, `#[ignore]`d and not compared: each page in both Temas, with
//! the text at 1.5 and in alto contraste (both schemes), in the window the Painel opens with on a
//! 1280x800 and on a 1920x1080 monitor, each at its top and scrolled to its end, and in a window
//! 700 px wide. Run with the folder for the PNGs in `KOEMA_PICTURES`; `KOEMA_TAG` is the start of
//! each name (`foto` without it), `KOEMA_PAGES` the pages' ids, separated by commas (the pages of
//! options without it), `KOEMA_MONITORS` which of `1280x800` and `1920x1080` (both without it),
//! `KOEMA_LOOKS` which looks (all without it; `estreita` is the window 700 px wide), `KOEMA_MIDDLE`
//! how many pictures more of the middle of a long page, `KOEMA_FIND` a line to go to in place of a
//! page's top.
use super::*;

/// The pages of options, by id: the ones a file's keys make, as `EVERY_PAGE` has them.
const OPTION_PAGES: [&str; 13] = [
    "themes",
    "appearance",
    "effects",
    "windows",
    "shortcuts",
    "luz-noturna",
    "keyboard",
    "mouse",
    "som",
    "acessibilidade",
    "animations",
    "tiling",
    "taskbar",
];

/// A Tema (the shell's file), the text's size and the alto contraste (the appearance's):
/// `(name, shell.toml, appearance.toml)`.
const LOOKS: [(&str, &str, &str); 5] = [
    ("escuro", "", ""),
    ("claro", "theme = \"Koema Claro\"\n", ""),
    ("texto-grande", "", "[accessibility]\ntext_scale = 1.5\n"),
    (
        "alto-contraste-escuro",
        "",
        "[accessibility]\nhigh_contrast = true\n",
    ),
    (
        "alto-contraste-claro",
        "theme = \"Koema Claro\"\n",
        "[accessibility]\nhigh_contrast = true\n",
    ),
];

/// What the pages show with something in them: two layouts and an option of the keyboard, and a
/// shortcut of the user's.
const KOEMA_COMP: &str = "[keyboard]\nlayouts = [{ layout = \"br\" }, { layout = \"us\" }]\noptions = [\"caps:escape\"]\n\n\
[[shortcuts.custom]]\nkeys = \"Mod+Shift+F9\"\ncommand = [\"files\"]\n";

fn wanted(var: &str) -> Option<Vec<String>> {
    std::env::var(var)
        .ok()
        .map(|list| list.split(',').map(str::to_owned).collect())
}

/// A Painel open on a monitor of `size`, with the keyboard on its window.
fn open_on(name: &str, size: (i32, i32)) -> (KoemaComp, Painel, PathBuf, Seen) {
    let seen = Seen::start(name);
    let runtime_dir = runtime_dir(name);
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    pin_example_apps(&runtime_dir);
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

/// Three example apps, pinned to the bar: the bar's preview shows these and none of this
/// machine's.
fn pin_example_apps(runtime_dir: &Path) {
    let applications = runtime_dir.join("data/applications");
    std::fs::create_dir_all(&applications).unwrap();
    let apps = [
        ("koema-test-arquivos", "Arquivos"),
        ("koema-test-navegador", "Navegador"),
        ("koema-test-terminal", "Terminal"),
    ];
    for (id, name) in apps {
        let entry = format!("[Desktop Entry]\nType=Application\nName={name}\nExec=true\n");
        std::fs::write(applications.join(format!("{id}.desktop")), entry).unwrap();
    }
    let ids: Vec<String> = apps.iter().map(|(id, _)| format!("{id}.desktop")).collect();
    koema_shell::pinned::write(&runtime_dir.join("config/koema"), &ids).unwrap();
}

/// The first page of the Painel found by `search`, at its top and then at its end.
fn shoot_page(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    seen: &Seen,
    camera: &mut camera::Camera,
    page: &str,
    name: &str,
) {
    let search = EVERY_PAGE.iter().find(|(id, _)| *id == page).unwrap().1;
    // `KOEMA_FIND`: what the search is given instead, to land on a line of a long page
    let found = std::env::var("KOEMA_FIND").ok();
    koema_comp.search(painel, seen, found.as_deref().unwrap_or(search));
    // the highlight a search leaves on a line is gone in a second
    koema_comp.wait(painel, Duration::from_millis(1800));
    let output = koema_comp.outputs[0].clone();
    camera.take(&mut koema_comp.state, &output, name);
    // `KOEMA_MIDDLE`: that many more pictures of a long page, a screenful further down each
    let middle: u32 = std::env::var("KOEMA_MIDDLE")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    for at in 1..=middle {
        koema_comp.scroll_the_page(painel, 1);
        camera.take(&mut koema_comp.state, &output, &format!("{name}-meio{at}"));
    }
    koema_comp.scroll_the_page(painel, 10);
    camera.take(&mut koema_comp.state, &output, &format!("{name}-fim"));
}

#[test]
#[ignore]
fn pictures_of_the_pages_of_options() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let tag = std::env::var("KOEMA_TAG").unwrap_or_else(|_| "foto".to_owned());
    let pages =
        wanted("KOEMA_PAGES").unwrap_or_else(|| OPTION_PAGES.iter().map(|id| (*id).to_owned()).collect());
    let looks = wanted("KOEMA_LOOKS");
    let want = |look: &str| looks.as_ref().is_none_or(|looks| looks.iter().any(|l| l == look));
    let monitors = wanted("KOEMA_MONITORS").unwrap_or_else(|| vec!["1280x800".into(), "1920x1080".into()]);
    // the Som page asks a sound server, which has its own start
    let (sound, pages): (Vec<_>, Vec<_>) = pages.into_iter().partition(|id| id == "som");
    for monitor in monitors {
        let size = match monitor.as_str() {
            "1280x800" => (1280, 800),
            _ => (1920, 1080),
        };
        // short: the Painel's socket is in this folder, and a socket's path is at most 107 bytes
        let name = format!("po-{}", &monitor[..4]);
        let (mut koema_comp, mut painel, config, seen) = open_on(&name, size);
        std::fs::write(config.join("koema-comp.toml"), KOEMA_COMP).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        for (look, shell, appearance) in LOOKS.into_iter().filter(|(look, ..)| want(look)) {
            std::fs::write(config.join("shell.toml"), shell).unwrap();
            std::fs::write(config.join("appearance.toml"), appearance).unwrap();
            koema_comp.wait(&mut painel, Duration::from_secs(2));
            for page in &pages {
                let name = format!("{tag}-{page}-{monitor}-{look}");
                shoot_page(&mut koema_comp, &mut painel, &seen, &mut camera, page, &name);
            }
        }
        // a window 700 px wide: the sidebar of icons only
        std::fs::write(config.join("appearance.toml"), "").unwrap();
        koema_comp.narrow(&mut painel);
        if monitor == "1920x1080" && want("estreita") {
            for (look, shell, _) in &LOOKS[..2] {
                std::fs::write(config.join("shell.toml"), shell).unwrap();
                koema_comp.wait(&mut painel, Duration::from_secs(2));
                for page in &pages {
                    let name = format!("{tag}-{page}-estreita-{look}");
                    shoot_page(&mut koema_comp, &mut painel, &seen, &mut camera, page, &name);
                }
            }
        }
        drop(painel);
        drop(koema_comp);
        if !sound.is_empty() {
            som_pictures(&tag, &monitor, size, &mut camera, &want);
        }
    }
}

/// The Som page with two outputs, two microphones and two programs playing, on a private sound
/// server.
fn som_pictures(
    tag: &str,
    monitor: &str,
    size: (i32, i32),
    camera: &mut camera::Camera,
    want: &dyn Fn(&str) -> bool,
) {
    let name = format!("so-{}", &monitor[..4]);
    let seen = Seen::start(&name);
    let runtime_dir = runtime_dir(&name);
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    pin_example_apps(&runtime_dir);
    let Some(mut sound) = private_sound::Sound::start_with_microphones(
        &format!("runtime-{name}"),
        &[
            "a|Alto-falantes internos do computador (analógico estéreo, saída principal)",
            "b|Monitor externo (HDMI)",
        ],
        &[
            "mic|Microfone interno",
            "mic2|Microfone do fone de ouvido (USB, mono, com cancelamento de ruído)",
        ],
    ) else {
        return;
    };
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
    sound.pactl(&["set-sink-volume", "a", "70%"]);
    sound.pactl(&["set-source-volume", "mic", "35%"]);
    sound.set_default_source("mic");
    sound.play("Firefox", &["application.icon_name=firefox"]);
    sound.play("Terminal", &[]);
    koema_comp.som(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the programs", |page| {
        page.find("slider", "Volume de Firefox").is_some()
            && page.find("slider", "Volume de Terminal").is_some()
    });
    for (look, shell, appearance) in LOOKS.into_iter().filter(|(look, ..)| want(look)) {
        std::fs::write(config.join("shell.toml"), shell).unwrap();
        std::fs::write(config.join("appearance.toml"), appearance).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        shoot_page(
            &mut koema_comp,
            &mut painel,
            &seen,
            camera,
            "som",
            &format!("{tag}-som-{monitor}-{look}"),
        );
    }
    if monitor == "1920x1080" && want("estreita") {
        std::fs::write(config.join("appearance.toml"), "").unwrap();
        koema_comp.narrow(&mut painel);
        for (look, shell, _) in &LOOKS[..2] {
            std::fs::write(config.join("shell.toml"), shell).unwrap();
            koema_comp.wait(&mut painel, Duration::from_secs(2));
            shoot_page(
                &mut koema_comp,
                &mut painel,
                &seen,
                camera,
                "som",
                &format!("{tag}-som-estreita-{look}"),
            );
        }
    }
}
