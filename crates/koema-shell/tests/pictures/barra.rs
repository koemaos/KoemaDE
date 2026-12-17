//! The Barra de Tarefas for a person to look at: the three sizes, the alignments, the states of
//! the icons and of the Marcador de aplicativo aberto, the pointer and the keyboard on each kind of
//! item, in both Temas over both papéis de parede, with the apps a system has (never this
//! machine's) and a tray with three items.

use super::menu::install_apps;
use super::*;
use koema_config::koema_comp::Level;

const SIZE: (i32, i32) = (1920, 1080);
const ALT_B: &[u32] = &[56, 48];
const KEY_RIGHT: u32 = 106;
const KEY_ESC: u32 = 1;

/// The apps pinned to the bar: the file ids of `menu::APPS`.
pub(super) const PINNED: [&str; 5] = [
    "org.koemaos.Navegador.desktop",
    "org.koemaos.Arquivos.desktop",
    "org.koemaos.Terminal.desktop",
    "org.koemaos.Editor.desktop",
    "org.koemaos.Calculadora.desktop",
];

/// An app with a tray icon, on a thread of its own as
/// [`private_tray::on_its_own_thread`] has it, with the icon and the status it says; closed with
/// its connection.
pub(super) fn tray_app(
    address: &str,
    id: &str,
    tooltip: &str,
    icon: &str,
    status: &str,
) -> gio::DBusConnection {
    let (sent, connection) = std::sync::mpsc::channel();
    let [address, id, tooltip, icon, status] = [address, id, tooltip, icon, status].map(str::to_owned);
    std::thread::spawn(move || {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let connection = gio::DBusConnection::for_address_sync(
                    &address,
                    gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                        | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
                    None,
                    None::<&gio::Cancellable>,
                )
                .unwrap();
                let app = private_tray::FakeApp::start(
                    connection.clone(),
                    private_tray::Registration::ByName,
                    "/StatusNotifierItem",
                    None,
                );
                *app.id.borrow_mut() = id;
                *app.tooltip.borrow_mut() = tooltip;
                *app.attention_icon.borrow_mut() = icon.clone();
                *app.icon_name.borrow_mut() = icon;
                *app.status.borrow_mut() = status;
                sent.send(connection.clone()).unwrap();
                while !connection.is_closed() {
                    while context.iteration(false) {}
                    std::thread::sleep(Duration::from_millis(2));
                }
            })
            .unwrap();
    });
    connection.recv().unwrap()
}

/// The colour of the pixel at (`x`, `y`) of `rgba`, a picture of the monitor.
fn pixel(rgba: &[u8], (x, y): (i32, i32)) -> [u8; 3] {
    let at = ((y * SIZE.0 + x) * 4) as usize;
    [rgba[at], rgba[at + 1], rgba[at + 2]]
}

/// How the target of the button called `name` shows against the bar in `rgba`: the contrast of
/// the line on its left edge, and of its plate 4 px in from its corner, against the bar in the gap
/// beside it (WCAG 2's ratio). None when there is no such button.
fn target_contrast(seen: &Seen, rgba: &[u8], bar_height: i32, name: &str) -> Option<(f64, f64)> {
    let screen = seen.screen().window("Barra de Tarefas do monitor headless-1");
    let button = screen
        .all("button")
        .into_iter()
        .find(|button| button.name == name)?;
    let (x, y, _, h) = seen.place(button)?;
    let top = SIZE.1 - bar_height + y;
    let bar = pixel(rgba, (x - 4, top + h / 2));
    let line = pixel(rgba, (x, top + h / 2));
    let plate = pixel(rgba, (x + 4, top + 6));
    Some((
        super::glass::contrast(line, bar),
        super::glass::contrast(plate, bar),
    ))
}

/// Where a button of the bar is on the monitor (its middle), by what `finds` says of its name.
pub(super) fn middle_of(seen: &Seen, bar_height: i32, finds: impl Fn(&str) -> bool) -> Option<(f64, f64)> {
    let screen = seen.screen().window("Barra de Tarefas do monitor headless-1");
    let button = screen
        .all("button")
        .into_iter()
        .find(|button| finds(&button.name))?;
    let (x, y, width, height) = seen.place(button)?;
    Some((
        f64::from(x) + f64::from(width) / 2.0,
        f64::from(SIZE.1 - bar_height + y) + f64::from(height) / 2.0,
    ))
}

#[test]
#[ignore]
fn pictures_of_the_barra_de_tarefas_in_both_temas_over_both_papeis_de_parede() {
    let Some(mut camera) = Camera::new() else { return };
    // with `KOEMA_BARRA_ANTES` set, for the shell of before the new bar: its heights and its names
    let (prefix, heights) = match std::env::var_os("KOEMA_BARRA_ANTES") {
        Some(_) => ("antes-", [40, 48, 60]),
        None => ("", [44, 52, 64]),
    };
    let runtime_dir = runtime_dir("fotos-barra-nova");
    pin(&runtime_dir, &PINNED);
    install_apps(&runtime_dir);
    let bus = Bus::start("fotos-barra-sessao");
    let _tray: Vec<_> = [
        (
            "nm-applet",
            "Rede: conectada",
            "network-wireless-symbolic",
            "Active",
        ),
        ("telegram", "Mensagens", "mail-unread-symbolic", "Active"),
        (
            "update-notifier",
            "Atualizações",
            "dialog-warning-symbolic",
            "NeedsAttention",
        ),
    ]
    .map(|(id, tooltip, icon, status)| tray_app(&bus.address, id, tooltip, icon, status))
    .into();
    let seen = Seen::start("fotos-barra");
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let data_dirs = format!(
        "XDG_DATA_DIRS={}",
        system_data_without_apps(&runtime_dir).display()
    );
    let command = [data_dirs.as_str(), env!("CARGO_BIN_EXE_koema-shell")];
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = started_as_the_shell(&runtime_dir, Some("cairo"), Some(&bus), Some(&seen), &command);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    // the Areas' alternador: three Áreas, the first one shown
    for _ in 0..2 {
        koema_comp.chord(&[56, 29, 32]); // Alt + Ctrl + D
    }
    koema_comp.chord(&[56, 29, 105]); // Alt + Ctrl + Left
    koema_comp.chord(&[56, 29, 105]);
    // behind: Arquivos, Imagens, and the Editor's two windows; in front, last, the Navegador
    let windows: Vec<_> = [
        ("org.koemaos.Arquivos", "Documentos"),
        ("org.koemaos.Editor", "notas.txt"),
        ("org.koemaos.Editor", "lista.txt"),
        ("org.koemaos.Imagens", "foto.png"),
        ("org.koemaos.Navegador", "Página inicial"),
    ]
    .map(|(app, title)| TestWindow::open(&mut koema_comp, &mut shell, app, title))
    .into();
    let mut windows = windows;
    let away = (960.0, 300.0);
    let press = |koema_comp: &mut KoemaComp, at: (f64, f64)| {
        let time = koema_comp.time();
        koema_comp.state.pointer_motion(at.into(), time);
    };
    let temas = [
        ("escuro", "dark", "escuro", "koema-plumagem-escuro-3840x2160.png"),
        ("escuro", "dark", "claro", "koema-plumagem-claro-3840x2160.png"),
        ("claro", "light", "claro", "koema-plumagem-claro-3840x2160.png"),
        ("claro", "light", "escuro", "koema-plumagem-escuro-3840x2160.png"),
    ];
    for (tema, scheme, papel, image) in temas {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        let name = |scene: &str| format!("{prefix}barra-{tema}-papel-{papel}-{scene}");
        let at_size = |koema_comp: &mut KoemaComp,
                       shell: &mut ShellSupervisor,
                       size: &str,
                       alignment: &str,
                       height: i32| {
            std::fs::write(
                config.join("shell.toml"),
                with_scheme(
                    scheme,
                    &format!("taskbar_size = \"{size}\"\ntaskbar_alignment = \"{alignment}\"\n"),
                ),
            )
            .unwrap();
            press(koema_comp, away);
            // the bar of this height, with the Menu Iniciar's button where the alignment puts it
            koema_comp.run_until(shell, "the bar of this size and alignment", |k, s| {
                let bar = k.bars(s).pop().flatten()?;
                let screen = seen.screen().window("Barra de Tarefas do monitor headless-1");
                let (x, ..) = seen.place(screen.find("button", "Menu Iniciar")?)?;
                let placed = match alignment {
                    "left" => x < 16,
                    _ => x > SIZE.0 / 4,
                };
                (bar.geometry.size.h == height && placed).then_some(())
            });
            // the buttons are made anew: a moment for the first frames
            koema_comp.idle(shell);
        };
        let wait = |k: &KoemaComp, s: &ShellSupervisor| k.bars(s).pop().flatten().is_some();
        let [small, medium, large] = heights;
        for (size, height) in [("small", small), ("large", large), ("medium", medium)] {
            at_size(&mut koema_comp, &mut shell, size, "center", height);
            koema_comp.picture(&mut shell, &mut camera, &name(&format!("tamanho-{size}")), wait);
        }
        at_size(&mut koema_comp, &mut shell, "medium", "left", medium);
        koema_comp.picture(&mut shell, &mut camera, &name("alinhada-a-esquerda"), wait);
        at_size(&mut koema_comp, &mut shell, "medium", "center", medium);

        // the pointer on an open app, on a pinned one with no window, on the clock, on the strip
        let on = |seen: &Seen, finds: &dyn Fn(&str) -> bool| middle_of(seen, medium, finds);
        let looks = [
            ("mouse-no-fixado", on(&seen, &|name| name == "Calculadora")),
            (
                "mouse-no-relogio",
                on(&seen, &|name| name.contains(':') && name.contains('\n')),
            ),
            (
                "mouse-no-canto",
                Some((f64::from(SIZE.0 - 2), f64::from(SIZE.1 - 26))),
            ),
            ("mouse-no-menu", on(&seen, &|name| name == "Menu Iniciar")),
            ("mouse-no-aberto", on(&seen, &|name| name == "Arquivos")),
        ];
        for (scene, at) in looks {
            press(
                &mut koema_comp,
                at.unwrap_or_else(|| panic!("{scene}: where it is")),
            );
            // the highlight fades in: the picture is taken once it is whole; the strip's hint
            // shows half a second after the pointer rests on it
            let settle = if scene == "mouse-no-canto" { 1100 } else { 500 };
            let until = Instant::now() + Duration::from_millis(settle);
            while Instant::now() < until {
                koema_comp.turn(&mut shell);
                thread::sleep(Duration::from_millis(10));
            }
            koema_comp.picture(&mut shell, &mut camera, &name(scene), wait);
        }
        press(&mut koema_comp, away);

        // the keyboard on the bar: the outline on the second icon, and on the clock
        koema_comp.chord(ALT_B);
        koema_comp.run_until(&mut shell, "the bar has the keyboard", |k, s| {
            k.taskbar_with_the_keyboard(s)
        });
        for _ in 0..4 {
            koema_comp.type_key(KEY_RIGHT);
        }
        koema_comp.picture(&mut shell, &mut camera, &name("teclado"), wait);
        koema_comp.type_key(KEY_ESC);
        koema_comp.run_until(&mut shell, "the keyboard goes back", |k, s| {
            k.taskbar_with_the_keyboard(s).is_none().then_some(())
        });
        // an app that asks for attention: at rest once it has blinked, and in the middle of a
        // blink, which a Tema of the same CSS with the animation held there shows
        let arquivos = on(&seen, &|name| name == "Arquivos").expect("the Arquivos icon");
        let navegador = on(&seen, &|name| name == "Navegador Web").expect("the Navegador icon");
        let token = windows[0].own_token(&mut koema_comp, &mut shell);
        windows[0].activate(&mut koema_comp, &mut shell, &token);
        press(&mut koema_comp, away);
        let until = Instant::now() + Duration::from_millis(3000);
        while Instant::now() < until {
            koema_comp.turn(&mut shell);
            thread::sleep(Duration::from_millis(10));
        }
        koema_comp.picture(&mut shell, &mut camera, &name("atencao-repouso"), wait);
        // the line of the asking app's target against the bar, at rest and, below, at the peak of
        // the pulse
        let asking_at = |koema_comp: &mut KoemaComp, camera: &mut Camera, seen: &Seen, label: &str| {
            let output = koema_comp.outputs[0].clone();
            let rgba = camera.take(&mut koema_comp.state, &output, &name(label));
            let (line, plate) =
                target_contrast(seen, &rgba, medium, "Arquivos").expect("the Arquivos target");
            format!("line {line:.2}, plate {plate:.2}")
        };
        let at_rest = asking_at(&mut koema_comp, &mut camera, &seen, "atencao-repouso-medida");
        let builtin = if scheme == "light" {
            "koema-claro.css"
        } else {
            "koema-escuro.css"
        };
        let peak = if scheme == "light" {
            "143, 95, 7"
        } else {
            "232, 181, 90"
        };
        let css = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("themes")
                .join(builtin),
        )
        .unwrap();
        std::fs::create_dir_all(config.join("themes")).unwrap();
        std::fs::write(
            config.join("themes/pisca.css"),
            // the peak of the pulse held still: the picture of an instant of an animation, the
            // line thick and full and the mark long; the plate is the one at rest
            format!(
                "{css}\n.taskbar-app.attention {{ animation-name: none; box-shadow: inset 0 0 0 2px rgb({peak}); }}\n\
                 .taskbar-app.attention .taskbar-app-marker {{ animation-name: none; min-width: 24px; }}\n"
            ),
        )
        .unwrap();
        std::fs::write(
            config.join("shell.toml"),
            "theme = \"pisca.css\"\ntaskbar_size = \"medium\"\ntaskbar_alignment = \"center\"\n",
        )
        .unwrap();
        let until = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < until {
            koema_comp.turn(&mut shell);
            thread::sleep(Duration::from_millis(10));
        }
        koema_comp.picture(&mut shell, &mut camera, &name("atencao-piscando"), wait);
        let at_peak = asking_at(&mut koema_comp, &mut camera, &seen, "atencao-pico-medida");
        let pulse = format!(
            "{prefix}{tema}/{papel} asking app: at rest: {at_rest}; at the peak of the pulse: {at_peak}\n"
        );
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("shell.toml"),
            with_scheme(
                scheme,
                "taskbar_size = \"medium\"\ntaskbar_alignment = \"center\"\n",
            ),
        )
        .unwrap();
        // the request ends with a click on the icon, and the Navegador goes back in front
        let until = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < until {
            koema_comp.turn(&mut shell);
            thread::sleep(Duration::from_millis(10));
        }
        koema_comp.press_and_release(arquivos);
        koema_comp.idle(&mut shell);
        koema_comp.press_and_release(navegador);
        press(&mut koema_comp, away);
        koema_comp.idle(&mut shell);
        // the contrast of the targets of the app in front and of the tray item that asks, as they
        // are drawn and as they were with the plate alone (6% and 14 or 16%) and no line
        let (veil, warning, plate) = match scheme {
            "light" => ("27, 31, 36", "143, 95, 7", "0.14"),
            _ => ("241, 244, 248", "232, 181, 90", "0.16"),
        };
        let measure =
            |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, camera: &mut Camera, label: &str| {
                koema_comp.idle(shell);
                let output = koema_comp.outputs[0].clone();
                let rgba = camera.take(
                    &mut koema_comp.state,
                    &output,
                    &format!("{prefix}contraste-{tema}-papel-{papel}-{label}"),
                );
                let focused = target_contrast(&seen, &rgba, medium, "Navegador Web");
                let asking = target_contrast(&seen, &rgba, medium, "Atualizações");
                let text = |pair: Option<(f64, f64)>| {
                    pair.map_or("none".to_owned(), |(line, plate)| {
                        format!("line {line:.2}, plate {plate:.2}")
                    })
                };
                format!(
                    "{prefix}{tema}/{papel} {label}: app in front: {}; tray item asking: {}\n",
                    text(focused),
                    text(asking)
                )
            };
        let mut numbers = pulse;
        numbers += &measure(&mut koema_comp, &mut shell, &mut camera, "depois");
        let builtin = if scheme == "light" {
            "koema-claro.css"
        } else {
            "koema-escuro.css"
        };
        let css = std::fs::read_to_string(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("themes")
                .join(builtin),
        )
        .unwrap();
        std::fs::write(
            config.join("themes/antes.css"),
            format!(
                "{css}\n.taskbar-app.active {{ background: rgba({veil}, 0.06); box-shadow: none; }}\n\
                 .taskbar-app.attention, .taskbar-tray-item.attention {{ background: rgba({warning}, {plate}); box-shadow: none; animation-name: none; }}\n"
            ),
        )
        .unwrap();
        std::fs::write(
            config.join("shell.toml"),
            "theme = \"antes.css\"\ntaskbar_size = \"medium\"\ntaskbar_alignment = \"center\"\n",
        )
        .unwrap();
        let until = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < until {
            koema_comp.turn(&mut shell);
            thread::sleep(Duration::from_millis(10));
        }
        numbers += &measure(&mut koema_comp, &mut shell, &mut camera, "antes");
        std::fs::write(
            config.join("shell.toml"),
            with_scheme(
                scheme,
                "taskbar_size = \"medium\"\ntaskbar_alignment = \"center\"\n",
            ),
        )
        .unwrap();
        if let Some(folder) = std::env::var_os("KOEMA_PICTURES") {
            use std::io::Write;
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(std::path::Path::new(&folder).join("contraste-alvos.txt"))
                .unwrap();
            file.write_all(numbers.as_bytes()).unwrap();
        }
    }

    // the lower level of quality, as in a machine with no video acceleration, in the dark Tema the
    // picture's name says (the last pass of the loop above left the light one chosen)
    std::fs::write(
        config.join("shell.toml"),
        with_scheme(
            "dark",
            "taskbar_size = \"medium\"\ntaskbar_alignment = \"center\"\n",
        ),
    )
    .unwrap();
    let until = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < until {
        koema_comp.turn(&mut shell);
        thread::sleep(Duration::from_millis(10));
    }
    std::fs::write(
        config.join("appearance.toml"),
        format!(
            "[wallpaper]\nimage = \"{}\"\n",
            wallpapers.join("koema-plumagem-claro-3840x2160.png").display()
        ),
    )
    .unwrap();
    koema_comp.state.load_config(&config);
    press(&mut koema_comp, away);
    koema_comp.state.quality = Level::Low;
    koema_comp.picture(
        &mut shell,
        &mut camera,
        &format!("{prefix}barra-escuro-papel-claro-nivel-baixo"),
        |_, _| true,
    );
    koema_comp.state.quality = Level::High;

    // the Acessibilidade page's largest text, at each size and in both Temas over both papéis de
    // parede, and the alto contraste (of the built-in Temas) with an app asking for attention
    let wait = |k: &KoemaComp, s: &ShellSupervisor| k.bars(s).pop().flatten().is_some();
    for (tema, scheme, papel, image) in temas {
        for size in ["small", "medium", "large"] {
            choose_scheme(&config, scheme);
            std::fs::write(
                config.join("shell.toml"),
                with_scheme(scheme, &format!("taskbar_size = \"{size}\"\n")),
            )
            .unwrap();
            std::fs::write(
                config.join("appearance.toml"),
                format!(
                    "[wallpaper]\nimage = \"{}\"\n\n[accessibility]\ntext_scale = 1.5\n",
                    wallpapers.join(image).display()
                ),
            )
            .unwrap();
            koema_comp.state.load_config(&config);
            press(&mut koema_comp, away);
            let height = heights[["small", "medium", "large"]
                .iter()
                .position(|n| *n == size)
                .unwrap()];
            koema_comp.run_until(&mut shell, "the bar at the large text", |k, s| {
                let bar = k.bars(s).pop().flatten()?;
                (bar.geometry.size.h == height).then_some(())
            });
            koema_comp.idle(&mut shell);
            // it stays as high as its size says: the text is large, the bar is not
            assert_eq!(
                koema_comp.bars(&shell).pop().flatten().unwrap().geometry.size.h,
                height
            );
            koema_comp.picture(
                &mut shell,
                &mut camera,
                &format!("{prefix}barra-{tema}-papel-{papel}-texto-grande-{size}"),
                wait,
            );
        }
    }
    for (tema, scheme, papel, image) in [temas[0], temas[2]] {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("shell.toml"),
            with_scheme(scheme, "taskbar_size = \"medium\"\n"),
        )
        .unwrap();
        std::fs::write(
            config.join("appearance.toml"),
            format!(
                "[wallpaper]\nimage = \"{}\"\n\n[accessibility]\nhigh_contrast = true\n",
                wallpapers.join(image).display()
            ),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        press(&mut koema_comp, away);
        koema_comp.idle(&mut shell);
        let token = windows[0].own_token(&mut koema_comp, &mut shell);
        windows[0].activate(&mut koema_comp, &mut shell, &token);
        let until = Instant::now() + Duration::from_millis(3000);
        while Instant::now() < until {
            koema_comp.turn(&mut shell);
            thread::sleep(Duration::from_millis(10));
        }
        koema_comp.picture(
            &mut shell,
            &mut camera,
            &format!("{prefix}barra-{tema}-papel-{papel}-alto-contraste"),
            wait,
        );
    }
    // a Tema of someone else that only gives the bar a height: the bar is as high as it says
    for (papel, image) in [
        ("escuro", "koema-plumagem-escuro-3840x2160.png"),
        ("claro", "koema-plumagem-claro-3840x2160.png"),
    ] {
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        std::fs::create_dir_all(config.join("themes")).unwrap();
        std::fs::write(
            config.join("themes/minimo.css"),
            ".taskbar { min-height: 40px; }\n",
        )
        .unwrap();
        std::fs::write(config.join("shell.toml"), "theme = \"minimo.css\"\n").unwrap();
        koema_comp.state.load_config(&config);
        press(&mut koema_comp, away);
        koema_comp.run_until(&mut shell, "the bar of the Tema of someone else", |k, s| {
            let bar = k.bars(s).pop().flatten()?;
            (bar.geometry.size.h == 40).then_some(())
        });
        koema_comp.idle(&mut shell);
        koema_comp.picture(
            &mut shell,
            &mut camera,
            &format!("{prefix}barra-tema-de-terceiro-papel-{papel}"),
            wait,
        );
    }
    let _ = output;
}
