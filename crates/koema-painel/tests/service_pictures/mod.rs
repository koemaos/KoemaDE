//! Not compared: pictures and dumps of the eleven pages of a service (Rede, Bluetooth,
//! Impressoras, Monitores, Usuários, Energia, Data e hora, Idioma, Atualizações, Aplicativos padrão,
//! Sobre), each with its service answering (invented data: networks, devices, printers and users
//! that exist nowhere) and with the service absent, in the dark and the light looks, with the text
//! at 1.5 and in alto contraste, on the window as it opens on a monitor of 1280 x 800 and of
//! 1920 x 1080, and in a narrow window. Run with the folder for the PNGs in `KOEMA_PICTURES` and the
//! pages wanted (ids, comma apart; all when unset) in `KOEMA_PAGES`:
//!
//! `KOEMA_PICTURES=<folder> KOEMA_PAGES=sobre,idioma cargo test -p koema-painel --test with_koema_comp
//! pictures_of_the_service_pages -- --ignored`
//!
//! Next to each picture of the window (cropped later) goes a line in `geometry.tsv`, and the page's
//! accessibility tree in `dumps/`: what the page shows, to compare with what it showed before.
use super::*;

use std::{any::Any, io::Write as _};

/// Whatever stands behind a page, gone with the test; the bus is last.
type Fakes = Vec<Box<dyn Any>>;

/// The 11 pages: the id, what the search finds it by, and what shows its data has come.
struct Scene {
    id: &'static str,
    search: &'static str,
    /// A word of the invented data, which a page that is following its service says.
    ready: &'static [&'static str],
}

const SCENES: [Scene; 11] = [
    Scene {
        id: "sobre",
        search: "sobre",
        ready: &["Exemplo"],
    },
    Scene {
        id: "aplicativos",
        search: "aplicativos padrao",
        ready: &["Navegador Alfa"],
    },
    Scene {
        id: "idioma",
        search: "idioma",
        ready: &["Português"],
    },
    Scene {
        id: "atualizacoes",
        search: "atualizacoes",
        ready: &["koema-a"],
    },
    Scene {
        id: "energia",
        search: "energia",
        ready: &["Equilibrado"],
    },
    Scene {
        id: "datahora",
        search: "data e hora",
        ready: &["Sao Paulo"],
    },
    Scene {
        id: "impressoras",
        search: "impressoras",
        ready: &["Info Sala"],
    },
    Scene {
        id: "bluetooth",
        search: "bluetooth",
        ready: &["Fone do mantenedor"],
    },
    Scene {
        id: "usuarios",
        search: "usuarios",
        ready: &["Maria Souza", "Joao Lima"],
    },
    Scene {
        id: "rede",
        search: "rede",
        ready: &["Mercado", "Casa"],
    },
    Scene {
        id: "monitores",
        search: "monitores",
        ready: &["headless"],
    },
];

/// The file of a fake root the Sobre page reads for `/`: a computer that exists nowhere.
fn write_sobre_root(runtime_dir: &Path) {
    let root = runtime_dir.join("sobre");
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "etc/os-release",
        "PRETTY_NAME=\"KoemaOS Exemplo\"\nVERSION_ID=\"0.9\"\n",
    );
    write("etc/hostname", "computador-exemplo\n");
    write(
        "proc/cpuinfo",
        &"processor\t: 0\nmodel name\t: Processador de Exemplo 3000\n\n".repeat(8),
    );
    write("proc/meminfo", "MemTotal:       16384000 kB\n");
    write("proc/sys/kernel/osrelease", "6.12.1-exemplo\n");
    write("var/lib/pacman/local/koemaos-0.9.0-1/desc", "");
    write("var/lib/pacman/local/koema-comp-0.9.0-1/desc", "");
    write("var/lib/pacman/local/koema-shell-0.9.0-1/desc", "");
}

/// The apps of the Aplicativos padrão page's data folder, and the user's file.
fn write_apps(runtime_dir: &Path) {
    let applications = runtime_dir.join("share/applications");
    std::fs::create_dir_all(&applications).unwrap();
    let apps = [
        (
            "alfa",
            "Navegador Alfa",
            "x-scheme-handler/https;x-scheme-handler/http;text/html;",
        ),
        (
            "beta",
            "Navegador Beta",
            "x-scheme-handler/https;x-scheme-handler/http;text/html;",
        ),
        ("correio", "Correio de Exemplo", "x-scheme-handler/mailto;"),
        ("pastas", "Pastas de Exemplo", "inode/directory;"),
        ("editor", "Editor de Exemplo", "text/plain;"),
        (
            "figuras",
            "Figuras de Exemplo",
            "image/png;image/jpeg;image/gif;image/webp;",
        ),
        (
            "filmes",
            "Filmes de Exemplo",
            "video/mp4;video/x-matroska;video/webm;",
        ),
        ("sons", "Tocador de Exemplo", "audio/mpeg;audio/flac;audio/ogg;"),
    ];
    for (id, name, types) in apps {
        let entry = format!("[Desktop Entry]\nType=Application\nName={name}\nExec=true\nMimeType={types}\n");
        std::fs::write(applications.join(format!("koema-test-{id}.desktop")), entry).unwrap();
    }
    std::fs::write(
        applications.join("mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/https=koema-test-alfa.desktop;\n\
         x-scheme-handler/mailto=koema-test-correio.desktop;\n",
    )
    .unwrap();
}

/// The fake services of `id`, on the bus of `runtime_dir`; none at all when not `present`.
pub(super) fn backing(id: &str, present: bool, runtime_dir: &Path) -> Fakes {
    let mut fakes: Fakes = Vec::new();
    // the pages that read files and not a service: the files are there or not
    match (id, present) {
        ("sobre", true) => write_sobre_root(runtime_dir),
        ("aplicativos", true) => write_apps(runtime_dir),
        _ => {}
    }
    if !present || matches!(id, "sobre" | "aplicativos" | "monitores") {
        return fakes;
    }
    let bus = seen::private_bus::Bus::system(runtime_dir);
    fakes.extend(start_fakes(id, runtime_dir, &bus.address));
    fakes.push(Box::new(bus));
    fakes
}

/// The fakes of every page of a service at once, on the one bus of `runtime_dir`: a machine
/// whose services all answer.
pub(super) fn backing_all(runtime_dir: &Path) -> Fakes {
    write_sobre_root(runtime_dir);
    write_apps(runtime_dir);
    let bus = seen::private_bus::Bus::system(runtime_dir);
    let mut fakes: Fakes = Vec::new();
    for scene in &SCENES {
        if !matches!(scene.id, "sobre" | "aplicativos" | "monitores") {
            fakes.extend(start_fakes(scene.id, runtime_dir, &bus.address));
        }
    }
    fakes.push(Box::new(bus));
    fakes
}

/// The fakes of the page `id` that has a service, on the bus at `address`.
fn start_fakes(id: &str, runtime_dir: &Path, address: &str) -> Fakes {
    let mut fakes: Fakes = Vec::new();
    match id {
        "idioma" => {
            fakes.push(Box::new(private_locale1::Locale1::start_with(
                address,
                vec!["LANG=pt_BR.UTF-8".to_owned()],
            )));
            fakes.push(Box::new(private_logind::Logind::start(address)));
        }
        "atualizacoes" => fakes.push(Box::new(private_packagekit::Packagekit::start(
            address,
            vec![
                private_packagekit::Package::new("linux", "6.2.1-1", Some(120_000_000)),
                private_packagekit::Package::new("koema-a", "2.0-1", Some(1_500)),
                private_packagekit::Package::new(
                    "um-pacote-de-nome-bem-comprido-mesmo",
                    "10.20.30-1",
                    Some(48_000),
                ),
            ],
        ))),
        "energia" => {
            fakes.push(Box::new(private_power::Upower::start(
                address,
                Some(private_power::Battery {
                    kind: 2,
                    state: 2,
                    percentage: 73.0,
                    time_to_empty: 7_200,
                    time_to_full: 0,
                }),
            )));
            fakes.push(Box::new(private_power::Ppd::start(
                address,
                private_power::Daemon::Upower,
                ALL_PLANS,
                "balanced",
            )));
        }
        "datahora" => fakes.push(Box::new(private_timedate::Timedate::start(
            address,
            "America/Sao_Paulo",
            false,
            true,
        ))),
        "impressoras" => fakes.push(Box::new(private_cups::start(&runtime_dir.join("cups.sock")))),
        "bluetooth" => {
            let devices = vec![
                paired("Fone do mantenedor", "audio-headset", true, 1),
                paired(
                    "Um aparelho com um nome muito, muito, muito longo mesmo",
                    "input-keyboard",
                    false,
                    2,
                ),
                paired("Mouse", "input-mouse", true, 3),
                paired("Celular", "phone", false, 4),
            ];
            fakes.push(Box::new(private_bluez::Bluez::start(
                address,
                Some("on"),
                devices,
            )));
        }
        "usuarios" => {
            let icons = runtime_dir.join("icons");
            std::fs::create_dir_all(&icons).unwrap();
            let accounts =
                private_accounts::Accounts::start(address, own_uid(), "maria", "Maria Souza", true, &icons);
            accounts.add_user(own_uid() + 1, "joao", "Joao Lima", false);
            accounts.add_user(own_uid() + 2, "ana", "Ana Dias", false);
            fake_autologin::write_config(runtime_dir, "");
            fakes.push(Box::new(accounts));
        }
        "rede" => {
            let aps = vec![
                private_nm::ap(b"Casa", 90, true),
                private_nm::ap(b"Uma rede com um nome muito longo", 70, true),
                private_nm::ap(b"Mercado", 40, false),
                private_nm::ap(b"Vizinho", 10, true),
                private_nm::ap_with(b"Matriz", 60, 1, 0, private_nm::ENTERPRISE),
            ];
            let nm = private_nm::Nm::start(address, Some(true), true, aps, &[(b"Casa", true)]);
            nm.give_ipv4(
                private_nm::WIRED,
                "192.168.0.5",
                24,
                "192.168.0.1",
                &["1.1.1.1", "8.8.8.8"],
            );
            fakes.push(Box::new(nm));
        }
        other => panic!("no fake for {other}"),
    }
    fakes
}

/// The page opened on a monitor of `size`, with `backing`.
fn open_at(
    scene: &Scene,
    present: bool,
    size: (i32, i32),
    name: &str,
) -> (KoemaComp, Painel, PathBuf, Seen, Fakes) {
    let mut fakes = None;
    let prepare = |runtime_dir: &Path| fakes = Some(backing(scene.id, present, runtime_dir));
    // the Monitores page outside Koema Comp, which is how it is without the compositor to ask
    if scene.id == "monitores" && !present {
        let seen = Seen::start(name);
        let (koema_comp, painel, config, _) = open_where(name, false, Some(&seen), prepare);
        return (koema_comp, painel, config, seen, fakes.unwrap());
    }
    let (koema_comp, painel, config, seen) = open_sized(name, size, prepare);
    (koema_comp, painel, config, seen, fakes.unwrap())
}

/// Runs Koema Comp until the page shows every word of `ready`, or `secs` have gone: a page that never
/// shows them is photographed all the same, and said so.
fn settle(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    seen: &Seen,
    ready: &[&str],
    secs: u64,
) -> seen::Screen {
    let until = Instant::now() + Duration::from_secs(secs);
    loop {
        koema_comp.wait(painel, Duration::from_millis(300));
        let page = koema_comp.read(painel, seen);
        let shown = |word: &&str| page.nodes().iter().any(|node| node.name.contains(word));
        if ready.iter().all(shown) {
            return page;
        }
        if Instant::now() > until {
            eprintln!("NOT READY: {ready:?}");
            return page;
        }
    }
}

/// A picture of the window, named `name`, and where the window is.
fn picture(
    koema_comp: &mut KoemaComp,
    painel: &mut Painel,
    camera: &mut camera::Camera,
    dir: &Path,
    name: &str,
) {
    koema_comp.wait(painel, Duration::from_millis(800));
    let output = koema_comp.outputs[0].clone();
    camera.take(&mut koema_comp.state, &output, name);
    let window = koema_comp.state.space.elements().next().unwrap();
    let at = koema_comp.state.space.element_location(window).unwrap();
    let size = window.geometry().size;
    let mut index = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("geometry.tsv"))
        .unwrap();
    writeln!(index, "{name}\t{}\t{}\t{}\t{}", at.x, at.y, size.w, size.h).unwrap();
}

/// The page's tree, as the Painel shows it, in `dumps/<name>.txt`.
fn dump(dir: &Path, name: &str, page: &seen::Screen) {
    std::fs::create_dir_all(dir.join("dumps")).unwrap();
    std::fs::write(dir.join("dumps").join(format!("{name}.txt")), page.dump()).unwrap();
}

#[test]
#[ignore]
fn pictures_of_the_service_pages() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let dir = PathBuf::from(std::env::var_os("KOEMA_PICTURES").unwrap());
    let wanted = std::env::var("KOEMA_PAGES").unwrap_or_default();
    for scene in SCENES
        .iter()
        .filter(|scene| wanted.is_empty() || wanted.split(',').any(|id| id == scene.id))
    {
        for present in [true, false] {
            let service = if present { "com-servico" } else { "sem-servico" };
            // 854 x 534 is a 1280 x 800 monitor at scale 1.5: the smallest that has one
            for (monitor, size) in [
                ("1920x1080", (1920, 1080)),
                ("1280x800", (1280, 800)),
                ("854x534", (854, 534)),
            ] {
                // without the service one size is enough: what is said is the same at any size
                if !present && monitor != "1920x1080" {
                    continue;
                }
                // short: a socket's path is at most 107 bytes, and this one is made of the folder's
                let name = format!("f192-{}-{}-{}", scene.id, &service[..1], &monitor[..4]);
                let (mut koema_comp, mut painel, config, seen, _fakes) = open_at(scene, present, size, &name);
                koema_comp.search(&mut painel, &seen, scene.search);
                let ready: &[&str] = if present { scene.ready } else { &[] };
                let page = settle(&mut koema_comp, &mut painel, &seen, ready, 20);
                if monitor == "1920x1080" {
                    dump(&dir, &format!("{}-{service}", scene.id), &page);
                }
                for (look, accessibility, shell) in LOOKS {
                    // on the smallest monitor the dark look and the text at 1.5 are what is looked at
                    if monitor == "854x534" && !["escuro", "texto-grande"].contains(&look) {
                        continue;
                    }
                    std::fs::write(config.join("appearance.toml"), accessibility).unwrap();
                    std::fs::write(config.join("shell.toml"), shell).unwrap();
                    koema_comp.wait(&mut painel, Duration::from_secs(2));
                    let picture_name = format!("{}-{service}-{monitor}-{look}", scene.id);
                    picture(&mut koema_comp, &mut painel, &mut camera, &dir, &picture_name);
                    // the end of a long page, in the look that is the page's usual
                    if look == "escuro" || look == "texto-grande" {
                        koema_comp.scroll_the_page(&mut painel, 10);
                        let end = format!("{picture_name}-fim");
                        picture(&mut koema_comp, &mut painel, &mut camera, &dir, &end);
                        koema_comp.scroll_the_page(&mut painel, -10);
                    }
                }
                // narrow: in the dark look, and the text at 1.5
                if monitor == "1920x1080" {
                    std::fs::write(config.join("shell.toml"), "").unwrap();
                    std::fs::write(config.join("appearance.toml"), "").unwrap();
                    koema_comp.narrow(&mut painel);
                    for (look, accessibility) in [
                        ("escuro", ""),
                        ("texto-grande", "[accessibility]\ntext_scale = 1.5\n"),
                    ] {
                        std::fs::write(config.join("appearance.toml"), accessibility).unwrap();
                        koema_comp.wait(&mut painel, Duration::from_secs(2));
                        let picture_name = format!("{}-{service}-estreita-{look}", scene.id);
                        picture(&mut koema_comp, &mut painel, &mut camera, &dir, &picture_name);
                    }
                    dump(
                        &dir,
                        &format!("{}-{service}-estreita", scene.id),
                        &koema_comp.read(&mut painel, &seen),
                    );
                }
                assert_eq!(painel.ended, None, "{name}");
            }
        }
    }
}

/// Not compared: the Monitores page with two monitors, the second mirroring the first, in both looks
/// and at the size it opens at: the rectangle of the mirror under the text of its source. Run with
/// `KOEMA_PICTURES`; the pictures are `monitores-espelho-<look>`.
#[test]
#[ignore]
fn pictures_of_the_mirror_drawing() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let dir = PathBuf::from(std::env::var_os("KOEMA_PICTURES").unwrap());
    let (mut koema_comp, mut painel, config, seen) = open_seen("f192-espelho", write_confirmation);
    koema_comp.state.window_mode = false;
    let properties = PhysicalProperties {
        size: (0, 0).into(),
        subpixel: Subpixel::Unknown,
        make: "Koema".into(),
        model: "Headless".into(),
        serial_number: "2".into(),
    };
    let mode = Mode {
        size: (1280, 720).into(),
        refresh: 60_000,
    };
    let second = koema_comp
        .state
        .add_output("headless-2".into(), properties, mode, Transform::Normal);
    koema_comp.outputs.push(second);
    koema_comp.go(&mut painel, &seen, "monitores");
    koema_comp.until(&mut painel, &seen, "two monitors", |page| {
        page.all("combo box").len() == 10
    });
    // every control of the first monitor, then those of the second up to its Espelhar list
    for _ in 0..12 {
        koema_comp.type_key(&mut painel, TAB);
    }
    for key in [SPACE, DOWN, ENTER] {
        koema_comp.wait(&mut painel, Duration::from_millis(400));
        koema_comp.type_key(&mut painel, key);
    }
    koema_comp.until(&mut painel, &seen, "the mirror asked about", |page| {
        page.find("button", "Manter").is_some()
    });
    // the page back at its top, where the drawing is
    koema_comp.scroll_the_page(&mut painel, -10);
    for (look, accessibility, shell) in LOOKS {
        if !["escuro", "claro"].contains(&look) {
            continue;
        }
        std::fs::write(config.join("appearance.toml"), accessibility).unwrap();
        std::fs::write(config.join("shell.toml"), shell).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        picture(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &dir,
            &format!("monitores-espelho-{look}"),
        );
    }
}
