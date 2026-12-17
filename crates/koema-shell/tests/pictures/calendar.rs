//! The Painel do calendário, which the clock of the Barra de Tarefas and the Widget of the Ilha
//! both open, on a calendar file of its own and a clock moved to a Monday: the month with its
//! marks, a day with several events, one with none, the editor empty and filled, the question
//! "Só este" or "Todos", the confirmation of a delete, an import, the notice of a file that does
//! not read, the Widget of the Ilha with and without a next event and the clock's tooltip. Each in
//! both built-in Temas over the light and the dark Plumagem, and the first scenes also with the
//! text scale at 1,5 and in alto contraste. All on a monitor of 1280 by 720: the Painel must fit.
//!
//! `KOEMA_SCENE` runs one scene alone, as in the Painel do volume's pictures.

use super::*;

/// The clock the calendar reads: a Monday.
pub(crate) const NOW: &str = "2026-12-14T09:30:00";

pub(crate) const KEY_ESC: u32 = 1;
pub(crate) const KEY_TAB: u32 = 15;
pub(crate) const KEY_LEFTCTRL: u32 = 29;
pub(crate) const KEY_A: u32 = 30;
pub(crate) const KEY_LEFTSHIFT: u32 = 42;
const KEY_SPACE: u32 = 57;
const KEY_RIGHT: u32 = 106;
const KEY_DOWN: u32 = 108;
const KEY_PAGEDOWN: u32 = 109;

pub(crate) fn header() -> String {
    "BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Koema//Fotos//PT\n".to_owned()
}

pub(crate) fn event(uid: &str, lines: &str) -> String {
    format!("BEGIN:VEVENT\nUID:{uid}@fotos\nDTSTAMP:20261201T000000Z\n{lines}\nEND:VEVENT\n")
}

pub(crate) fn timed(title: &str, day: u32, from: &str, to: &str, place: &str, more: &str) -> String {
    let at = |time: &str| {
        format!(
            "TZID=America/Sao_Paulo:202612{day:02}T{}00",
            time.replace(':', "")
        )
    };
    event(
        &format!("{title}-{day}").replace(' ', "-"),
        &format!(
            "SUMMARY:{title}\nDTSTART;{}\nDTEND;{}\n{}{more}",
            at(from),
            at(to),
            if place.is_empty() {
                String::new()
            } else {
                format!("LOCATION:{place}\n")
            }
        ),
    )
}

pub(crate) fn whole(title: &str, first: u32, last: u32) -> String {
    // the day after the last, which for the 31st is in January
    let after = if last == 31 {
        "20270101".to_owned()
    } else {
        format!("202612{:02}", last + 1)
    };
    event(
        &format!("{title}-{first}").replace(' ', "-"),
        &format!("SUMMARY:{title}\nDTSTART;VALUE=DATE:202612{first:02}\nDTEND;VALUE=DATE:{after}"),
    )
}

/// An alarm that goes off this long before, as other programs write it.
pub(crate) fn alarm(trigger: &str) -> String {
    format!("BEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Lembrete\nTRIGGER:{trigger}\nEND:VALARM\n")
}

/// The events of the pictures, with made-up names: today, Monday the 14th, has four.
pub(crate) fn calendar() -> String {
    let mut text = header();
    text += &whole("Aniversário da Ana", 14, 14);
    text += &timed(
        "Reunião de equipe",
        7,
        "10:00",
        "11:00",
        "Sala 2",
        &format!("RRULE:FREQ=WEEKLY\n{}", alarm("-PT15M")),
    );
    text += &timed(
        "Almoço com a Bia",
        14,
        "12:30",
        "13:30",
        "Restaurante Sabor",
        &alarm("-PT30M"),
    );
    text += &timed(
        "Dentista",
        14,
        "15:00",
        "16:00",
        "Clínica Sorriso",
        &alarm("-PT15M"),
    );
    // a busy Tuesday, to see the list scroll
    for (n, (from, to, title)) in [
        ("08:00", "08:30", "Caminhada"),
        ("09:00", "10:00", "Planejamento do mês"),
        ("11:00", "11:30", "Ligar para o banco"),
        ("13:00", "14:00", "Almoço de negócios"),
        ("15:30", "16:30", "Aula de violão"),
        ("19:00", "21:00", "Jantar com os vizinhos"),
    ]
    .into_iter()
    .enumerate()
    {
        let _ = n;
        text += &timed(title, 15, from, to, "", "");
    }
    // an alarm the form does not show: ten minutes before is not on its list
    text += &timed("Entrega do relatório", 16, "17:00", "17:30", "", &alarm("-PT10M"));
    text += &timed("Almoço em família", 20, "13:00", "15:00", "Casa da Vovó", "");
    text += &whole("Recesso", 24, 26);
    text += &whole("Ano novo", 31, 31);
    text + "END:VCALENDAR\n"
}

/// An event with a repetition and a zone this does not know, for the notes under an event.
fn imported_problems() -> String {
    let mut text = header();
    text += &timed("Ronda", 14, "08:00", "09:00", "", "RRULE:FREQ=HOURLY\n");
    text += &event(
        "chamada@fotos",
        "SUMMARY:Chamada com a filial\nDTSTART;TZID=Nao/Existe:20261214T163000\nDTEND;TZID=Nao/Existe:20261214T173000",
    );
    text + "END:VCALENDAR\n"
}

/// The file the Importar button takes: two new events, one that is there already and one that is
/// not an event.
pub(crate) fn to_import() -> String {
    let mut text = header();
    text += &timed(
        "Matrícula na academia",
        17,
        "18:00",
        "19:00",
        "Academia Centro",
        "",
    );
    text += &timed("Troca de óleo", 19, "09:00", "10:00", "Oficina do Zé", "");
    text += &timed("Dentista", 14, "15:00", "16:00", "Clínica Sorriso", "");
    text += "BEGIN:VTODO\nUID:tarefa@fotos\nSUMMARY:Comprar pão\nEND:VTODO\n";
    text + "END:VCALENDAR\n"
}

#[derive(Clone, Copy, PartialEq)]
enum Opener {
    /// The clock of the Barra de Tarefas.
    Barra,
    /// The Widget of the Ilha.
    Ilha,
}

/// What a person does in the Painel before the picture is taken.
#[derive(Clone, Copy)]
enum Step {
    /// A click on the day of December with this number.
    Day(u32),
    /// A click on the button with this name.
    Button(&'static str),
    /// A click on the event whose name starts so.
    Event(&'static str),
    /// Keys, in order.
    Keys(&'static [u32]),
    /// Control and a key.
    Select,
    /// Digits typed.
    Digits(&'static str),
    /// Letters typed, with the capitals of a name.
    Letters(&'static str),
    /// The text of the Painel, to wait for.
    Says(&'static str),
    /// A text of the Painel that starts so, to wait for.
    SaysStarting(&'static str),
    /// Tab until the field with this name has the keyboard.
    Focus(&'static str),
    /// A click on the list that shows this, which opens it.
    Open(&'static str),
    /// A click on the switch with this name.
    Switch(&'static str),
}

impl KoemaComp {
    /// Once exactly `count` Avisos are on the screen, with a Desfoque or not: in alto contraste
    /// there is none.
    fn avisos_on_screen(&self, count: usize) -> Option<Vec<Aviso>> {
        let avisos = self.avisos();
        (avisos.len() == count).then_some(avisos)
    }

    /// A Painel with a list open over it: one popup on its surface.
    fn painel_with_a_list_open(&self, shell: &ShellSupervisor) -> bool {
        let Some(client) = shell.client() else {
            return false;
        };
        self.outputs.iter().any(|output| {
            let map = layer_map_for_output(output);
            map.layers().any(|layer| {
                layer.namespace() == "koema-panel"
                    && layer.wl_surface().client().as_ref() == Some(client)
                    && PopupManager::popups_for_surface(layer.wl_surface()).count() == 1
            })
        })
    }
}

struct Scene {
    name: &'static str,
    opener: Opener,
    steps: &'static [Step],
    /// The calendar file, as the text of one.
    file: fn() -> String,
    /// A file that is not a calendar in its place.
    broken: bool,
    /// The file the Importar button takes.
    import: bool,
    /// The scales and variants: text 1,5 and alto contraste, besides the usual.
    variants: bool,
}

pub(crate) fn nothing() -> String {
    header() + "END:VCALENDAR\n"
}

const SCENES: &[Scene] = &[
    Scene {
        name: "mes",
        opener: Opener::Barra,
        steps: &[],
        file: calendar,
        broken: false,
        import: false,
        variants: true,
    },
    Scene {
        name: "ilha-mes",
        opener: Opener::Ilha,
        steps: &[],
        file: calendar,
        broken: false,
        import: false,
        variants: true,
    },
    Scene {
        name: "dia-vazio",
        opener: Opener::Barra,
        steps: &[Step::Day(17)],
        file: calendar,
        broken: false,
        import: false,
        variants: false,
    },
    Scene {
        name: "dia-cheio",
        opener: Opener::Barra,
        steps: &[Step::Day(15)],
        file: calendar,
        broken: false,
        import: false,
        variants: false,
    },
    Scene {
        name: "sem-eventos",
        opener: Opener::Barra,
        steps: &[],
        file: nothing,
        broken: false,
        import: false,
        variants: false,
    },
    Scene {
        name: "foco-no-teclado",
        opener: Opener::Barra,
        steps: &[Step::Keys(&[KEY_RIGHT, KEY_DOWN, KEY_RIGHT])],
        file: calendar,
        broken: false,
        import: false,
        variants: false,
    },
    Scene {
        name: "outro-mes",
        opener: Opener::Barra,
        steps: &[Step::Keys(&[KEY_PAGEDOWN])],
        file: calendar,
        broken: false,
        import: false,
        variants: false,
    },
    Scene {
        name: "editor-novo",
        opener: Opener::Barra,
        steps: &[Step::Button("Novo evento")],
        file: calendar,
        broken: false,
        import: false,
        variants: true,
    },
    Scene {
        name: "editor-avisar-aberto",
        opener: Opener::Barra,
        steps: &[Step::Button("Novo evento"), Step::Open("15 min antes")],
        file: calendar,
        broken: false,
        import: false,
        variants: true,
    },
    Scene {
        name: "editor-avisar-aberto-teclado",
        opener: Opener::Barra,
        steps: &[
            Step::Button("Novo evento"),
            Step::Open("15 min antes"),
            Step::Keys(&[KEY_DOWN, KEY_DOWN]),
        ],
        file: calendar,
        broken: false,
        import: false,
        variants: false,
    },
    Scene {
        name: "editor-avisar-foco",
        opener: Opener::Barra,
        steps: &[Step::Button("Novo evento"), Step::Focus("15 min antes")],
        file: calendar,
        broken: false,
        import: false,
        variants: true,
    },
    Scene {
        name: "editor-avisar-dia-inteiro",
        opener: Opener::Barra,
        steps: &[Step::Button("Novo evento"), Step::Switch("Dia inteiro")],
        file: calendar,
        broken: false,
        import: false,
        variants: false,
    },
    Scene {
        name: "editor-lembrete-do-arquivo",
        opener: Opener::Barra,
        steps: &[Step::Day(16), Step::Event("17:00 – 17:30, Entrega do relatório")],
        file: calendar,
        broken: false,
        import: false,
        variants: true,
    },
    Scene {
        name: "editor-novo-digitado",
        opener: Opener::Barra,
        steps: &[
            Step::Button("Novo evento"),
            Step::Letters("Consulta com a Dra Marta"),
        ],
        file: calendar,
        broken: false,
        import: false,
        variants: false,
    },
    Scene {
        name: "editor-fim-antes",
        opener: Opener::Barra,
        steps: &[
            Step::Button("Novo evento"),
            Step::Letters("Consulta"),
            Step::Focus("Fim (hora)"),
            Step::Select,
            Step::Digits("0800"),
            Step::Says("O fim do evento não pode ser antes do início."),
        ],
        file: calendar,
        broken: false,
        import: false,
        variants: false,
    },
    Scene {
        name: "editor-evento",
        opener: Opener::Barra,
        steps: &[Step::Event("12:30 – 13:30, Almoço com a Bia")],
        file: calendar,
        broken: false,
        import: false,
        variants: false,
    },
    Scene {
        name: "editor-serie",
        opener: Opener::Barra,
        steps: &[Step::Event("10:00 – 11:00, Reunião de equipe")],
        file: calendar,
        broken: false,
        import: false,
        variants: false,
    },
    Scene {
        name: "so-este-ou-todos",
        opener: Opener::Barra,
        steps: &[
            Step::Event("10:00 – 11:00, Reunião de equipe"),
            Step::Button("Salvar"),
        ],
        file: calendar,
        broken: false,
        import: false,
        variants: false,
    },
    Scene {
        name: "apagar",
        opener: Opener::Barra,
        steps: &[
            Step::Event("12:30 – 13:30, Almoço com a Bia"),
            Step::Button("Apagar"),
        ],
        file: calendar,
        broken: false,
        import: false,
        variants: false,
    },
    Scene {
        name: "apagar-serie",
        opener: Opener::Barra,
        steps: &[
            Step::Event("10:00 – 11:00, Reunião de equipe"),
            Step::Button("Apagar"),
        ],
        file: calendar,
        broken: false,
        import: false,
        variants: false,
    },
    Scene {
        name: "importado",
        opener: Opener::Barra,
        steps: &[
            Step::Button("Importar arquivo .ics…"),
            Step::SaysStarting("Importado: "),
        ],
        file: calendar,
        broken: false,
        import: true,
        variants: true,
    },
    Scene {
        name: "arquivo-com-problema",
        opener: Opener::Barra,
        steps: &[],
        file: nothing,
        broken: true,
        import: false,
        variants: false,
    },
    Scene {
        name: "avisos-do-arquivo",
        opener: Opener::Barra,
        steps: &[],
        file: imported_problems,
        broken: false,
        import: false,
        variants: false,
    },
];

/// The Tema, the Plumagem and the wallpaper of one picture.
const TEMAS: [(&str, &str, &str, &str); 4] = [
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

/// The evdev key of a character of the text typed in the pictures, and whether it is a capital.
pub(crate) fn key_of(letter: char) -> (u32, bool) {
    let lower = letter.to_ascii_lowercase();
    let code = [("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)]
        .into_iter()
        .find_map(|(row, first)| row.find(lower).map(|at| first + at as u32))
        .or((lower == ' ').then_some(KEY_SPACE))
        .unwrap_or_else(|| panic!("no key for {letter:?}"));
    (code, letter.is_ascii_uppercase())
}

pub(crate) fn digit(digit: char) -> u32 {
    match digit {
        '0' => 11,
        '1'..='9' => 2 + (digit as u32 - '1' as u32),
        _ => panic!("no key for {digit:?}"),
    }
}

#[test]
#[ignore]
fn pictures_of_the_painel_do_calendario() {
    let Some(mut camera) = Camera::new() else { return };
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let only = std::env::var("KOEMA_SCENE").ok();
    // `escuro-plumagem-clara` and the like: one Tema over one Plumagem alone
    let only_tema = std::env::var("KOEMA_TEMA").ok();
    // a folder of its own for the files of the pictures, with no home in the paths the pictures show
    let files = std::env::temp_dir().join(format!("koema-fotos-calendario-{}", std::process::id()));
    for scene in SCENES.iter().filter(|scene| {
        only.as_deref()
            .is_none_or(|only| only.split(',').any(|name| name == scene.name))
    }) {
        let runtime_dir = runtime_dir(&format!("fotos-calendario-{}", scene.name));
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"calendar\", \"clock\"]\n",
        );
        let _ = std::fs::remove_dir_all(&files);
        let data = files.join(format!("data-{}", scene.name));
        std::fs::create_dir_all(data.join("koema")).unwrap();
        let file = data.join("koema/calendar.ics");
        if scene.broken {
            std::fs::write(
                &file,
                "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:cortado@fotos\n",
            )
            .unwrap();
        } else {
            std::fs::write(&file, (scene.file)()).unwrap();
        }
        let import = files.join("para-importar.ics");
        std::fs::write(&import, to_import()).unwrap();
        let config = runtime_dir.join("config/koema");
        let environment = [
            format!("KOEMA_CALENDAR_NOW={NOW}"),
            "LC_ALL=pt_BR.UTF-8".to_owned(),
            "TZ=America/Sao_Paulo".to_owned(),
            format!("XDG_DATA_HOME={}", data.display()),
            format!("KOEMA_CALENDAR_IMPORT={}", import.display()),
        ];
        let command: Vec<&str> = environment
            .iter()
            .map(String::as_str)
            .filter(|var| scene.import || !var.starts_with("KOEMA_CALENDAR_IMPORT"))
            .chain([env!("CARGO_BIN_EXE_koema-shell")])
            .collect();
        let seen = Seen::start(&format!("fotos-calendario-{}", scene.name));
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", SIZE);
        let mut shell = started_as_the_shell(&runtime_dir, None, None, Some(&seen), &command);
        koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
        let painel = || seen.screen().window("Calendário do monitor headless-1");
        let widget = || {
            island_window(&seen.screen(), "main", "headless-1")
                .find("button", "Calendário")
                .cloned()
        };
        let variants: &[(&str, &str, &str)] = if scene.variants {
            &[
                ("", "", ""),
                ("-texto-grande", "text_scale = 1.5\n", ""),
                ("-alto-contraste", "high_contrast = true\n", ""),
                // the text 1,25 times larger, where the month names its columns by their initial
                ("-texto-medio", "text_scale = 1.25\n", ""),
            ]
        } else {
            &[("", "", "")]
        };
        for (variant, accessibility, _) in variants {
            if *variant == "-texto-medio" && scene.name != "mes" {
                continue;
            }
            for (tema, scheme, background, image) in TEMAS {
                if only_tema
                    .as_deref()
                    .is_some_and(|only| only != format!("{tema}-{background}"))
                {
                    continue;
                }
                // the variants only on the Plumagem the Tema is made for
                if !variant.is_empty()
                    && background
                        != if tema == "escuro" {
                            "plumagem-escura"
                        } else {
                            "plumagem-clara"
                        }
                {
                    continue;
                }
                choose_scheme(&config, scheme);
                std::fs::write(
                    config.join("appearance.toml"),
                    format!(
                        "[wallpaper]\nimage = \"{}\"\n{}",
                        wallpapers.join(image).display(),
                        if accessibility.is_empty() {
                            String::new()
                        } else {
                            format!("\n[accessibility]\n{accessibility}")
                        }
                    ),
                )
                .unwrap();
                koema_comp.state.load_config(&config);
                koema_comp.idle(&mut shell);
                if scene.import {
                    // what an import brings is said once: the file is as it was for each picture
                    std::fs::write(&file, (scene.file)()).unwrap();
                    koema_comp.idle(&mut shell);
                }
                let name = format!("calendario-{tema}-{background}-{}{variant}", scene.name);
                match scene.opener {
                    Opener::Barra => {
                        koema_comp.press_and_release((f64::from(SIZE.0) - 30.0, f64::from(SIZE.1) - 24.0));
                    }
                    Opener::Ilha => {
                        let button = koema_comp.run_until(&mut shell, "the Widget", |_, _| widget());
                        let bars = koema_comp.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1));
                        let bar = bars[0][0].geometry;
                        let (x, y, width, height) = seen.extents(&button);
                        koema_comp.press_and_release((
                            f64::from(bar.loc.x + x + width / 2),
                            f64::from(bar.loc.y + y + height / 2),
                        ));
                    }
                }
                koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
                koema_comp.run_until(&mut shell, "its month", |_, _| {
                    painel().find("button", "Novo evento").map(|_| ())
                });
                for step in scene.steps {
                    match *step {
                        Step::Day(day) => {
                            let wanted = format!(", {day} de dezembro de 2026");
                            let button = koema_comp.run_until(&mut shell, "the day", |_, _| {
                                painel()
                                    .all("toggle button")
                                    .into_iter()
                                    .find(|button| button.name.contains(&wanted))
                                    .cloned()
                            });
                            seen.click(&button);
                        }
                        Step::Button(name) => {
                            let button = koema_comp.run_until(&mut shell, name, |_, _| {
                                painel()
                                    .all("button")
                                    .into_iter()
                                    .find(|b| b.name == name)
                                    .cloned()
                            });
                            seen.click(&button);
                        }
                        Step::Event(start) => {
                            let button = koema_comp.run_until(&mut shell, start, |_, _| {
                                painel()
                                    .all("button")
                                    .into_iter()
                                    .find(|b| b.name.starts_with(start))
                                    .cloned()
                            });
                            seen.click(&button);
                        }
                        Step::Keys(keys) => {
                            for key in keys {
                                koema_comp.type_key(*key);
                                koema_comp.idle(&mut shell);
                            }
                        }
                        Step::Select => koema_comp.chord(&[KEY_LEFTCTRL, KEY_A]),
                        Step::Digits(digits) => {
                            for each in digits.chars() {
                                koema_comp.type_key(digit(each));
                            }
                        }
                        Step::Letters(text) => {
                            for each in text.chars() {
                                match key_of(each) {
                                    (code, true) => koema_comp.chord(&[KEY_LEFTSHIFT, code]),
                                    (code, false) => koema_comp.type_key(code),
                                }
                            }
                        }
                        Step::Says(text) => {
                            koema_comp.run_until(&mut shell, text, |_, _| painel().says(text).then_some(()));
                        }
                        Step::SaysStarting(start) => {
                            koema_comp.run_until(&mut shell, start, |_, _| {
                                (painel().names("label").iter().any(|name| name.starts_with(start)))
                                    .then_some(())
                            });
                        }
                        Step::Switch(name) => {
                            let node = koema_comp
                                .run_until(&mut shell, name, |_, _| painel().find("switch", name).cloned());
                            seen.click(&node);
                        }
                        Step::Open(name) => {
                            let node = koema_comp.run_until(&mut shell, name, |_, _| {
                                painel()
                                    .nodes()
                                    .iter()
                                    .find(|node| node.name == name && node.role == "toggle button")
                                    .cloned()
                            });
                            seen.click(&node);
                        }
                        Step::Focus(name) => {
                            for _ in 0..12 {
                                let focused = painel()
                                    .nodes()
                                    .iter()
                                    .any(|node| node.focused && node.name == name);
                                if focused {
                                    break;
                                }
                                koema_comp.type_key(KEY_TAB);
                                koema_comp.idle(&mut shell);
                            }
                        }
                    }
                    koema_comp.idle(&mut shell);
                }
                // a list that is open has the keyboard, not the Painel
                let list_open = scene.steps.iter().any(|step| matches!(step, Step::Open(_)));
                koema_comp.picture(&mut shell, &mut camera, &name, |k, s| {
                    if list_open {
                        k.painel_with_a_list_open(s)
                    } else {
                        k.panel_with_the_keyboard(s).is_some()
                    }
                });
                // Esc goes back out of the editor and out of a question, and then closes the Painel
                for _ in 0..3 {
                    koema_comp.type_key(KEY_ESC);
                    koema_comp.idle(&mut shell);
                    if koema_comp.no_panel(&shell, None).is_some() {
                        break;
                    }
                }
                koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
            }
        }
        drop(shell);
    }
}

/// The Widget of the Ilha with and without a next event, with its tooltip, and the tooltip of the
/// clock of the Barra de Tarefas, which has the next event too. `KOEMA_PICTURES`, as above.
#[test]
#[ignore]
fn pictures_of_the_calendar_widget_and_the_clock_tooltip() {
    let Some(mut camera) = Camera::new() else { return };
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let files = std::env::temp_dir().join(format!("koema-fotos-calendario-dica-{}", std::process::id()));
    for (case, file) in [
        ("com-evento", calendar as fn() -> String),
        ("sem-evento", nothing),
    ] {
        let runtime_dir = runtime_dir(&format!("fotos-calendario-dica-{case}"));
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"calendar\", \"clock\"]\n",
        );
        let _ = std::fs::remove_dir_all(&files);
        let data = files.join(case);
        std::fs::create_dir_all(data.join("koema")).unwrap();
        std::fs::write(data.join("koema/calendar.ics"), file()).unwrap();
        let config = runtime_dir.join("config/koema");
        let environment = [
            format!("KOEMA_CALENDAR_NOW={NOW}"),
            "LC_ALL=pt_BR.UTF-8".to_owned(),
            "TZ=America/Sao_Paulo".to_owned(),
            format!("XDG_DATA_HOME={}", data.display()),
        ];
        let command: Vec<&str> = environment
            .iter()
            .map(String::as_str)
            .chain([env!("CARGO_BIN_EXE_koema-shell")])
            .collect();
        let seen = Seen::start(&format!("fotos-calendario-dica-{case}"));
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", SIZE);
        let mut shell = started_as_the_shell(&runtime_dir, None, None, Some(&seen), &command);
        koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
        for (tema, scheme, background, image) in TEMAS {
            choose_scheme(&config, scheme);
            std::fs::write(
                config.join("appearance.toml"),
                format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
            )
            .unwrap();
            koema_comp.state.load_config(&config);
            koema_comp.idle(&mut shell);
            let widget = koema_comp.run_until(&mut shell, "the Widget", |_, _| {
                island_window(&seen.screen(), "main", "headless-1")
                    .find("button", "Calendário")
                    .cloned()
            });
            let bars = koema_comp.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1));
            let bar = bars[0][0].geometry;
            let (x, y, width, height) = seen.extents(&widget);
            let on_widget = (
                f64::from(bar.loc.x + x + width / 2),
                f64::from(bar.loc.y + y + height / 2),
            );
            let on_clock = (f64::from(SIZE.0) - 30.0, f64::from(SIZE.1) - 24.0);
            let away = (400.0, 300.0);
            let surfaces = |koema_comp: &KoemaComp, shell: &ShellSupervisor| {
                let island = koema_comp
                    .islands(shell, 1)
                    .map(|bars| bars[0][0].surface.clone());
                let output = koema_comp.outputs[0].clone();
                let taskbar = layer_map_for_output(&output)
                    .layers()
                    .find(|layer| layer.namespace() == "koema-taskbar")
                    .map(|layer| layer.wl_surface().clone());
                (island, taskbar)
            };
            let tooltips = |on_island: bool, count: usize| {
                move |koema_comp: &KoemaComp, shell: &ShellSupervisor| {
                    let (island, taskbar) = surfaces(koema_comp, shell);
                    let surface = if on_island { island } else { taskbar };
                    surface.is_some_and(|surface| PopupManager::popups_for_surface(&surface).count() == count)
                }
            };
            for (what, point, on_island) in [("ilha", on_widget, true), ("dica-do-relogio", on_clock, false)]
            {
                if what == "dica-do-relogio" && case == "sem-evento" {
                    // without an event its tooltip is the date alone: pictured once, with the event
                    continue;
                }
                for at in [away, point] {
                    let time = koema_comp.time();
                    koema_comp.state.pointer_motion(at.into(), time);
                    koema_comp.idle(&mut shell);
                }
                koema_comp.picture(
                    &mut shell,
                    &mut camera,
                    &format!("calendario-{tema}-{background}-{what}-{case}"),
                    tooltips(on_island, 1),
                );
                let time = koema_comp.time();
                koema_comp.state.pointer_motion(away.into(), time);
                koema_comp.run_until(&mut shell, "the tooltip gone", |k, s| {
                    tooltips(on_island, 0)(k, s).then_some(())
                });
            }
        }
        drop(shell);
    }
}

/// The Aviso of a reminder left alone: with no pointer on it it is still on the screen seven
/// seconds after it came, when an Aviso of an app that came with it is long gone, and it goes only
/// when it is dismissed. The Tema escuro over the Plumagem escura and the Tema claro over the
/// clara; the pictures are `lembrete-fica-<tema>-<what>`: just come, seven seconds later, and
/// seven seconds later with the Aviso of an app that came and went.
#[test]
#[ignore]
fn pictures_of_the_reminder_that_stays_until_it_is_dismissed() {
    let Some(mut camera) = Camera::new() else { return };
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let files = std::env::temp_dir().join(format!("koema-fotos-lembrete-fica-{}", std::process::id()));
    let runtime_dir = runtime_dir("fotos-calendario-lembrete-fica");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"calendar\", \"clock\"]\n",
    );
    let _ = std::fs::remove_dir_all(&files);
    let data = files.join("data");
    std::fs::create_dir_all(data.join("koema")).unwrap();
    let file = data.join("koema/calendar.ics");
    // the dentist is at 09:00 plus `hours` hours: a reminder due at 08:45 plus as many
    let write = |hours: u32| {
        let at = |hour: u32| format!("{:02}:00", 9 + hour);
        let mut text = header();
        text += &timed("Dentista", 14, &at(hours), &at(hours + 1), "", &alarm("-PT15M"));
        std::fs::write(&file, text + "END:VCALENDAR\n").unwrap();
    };
    write(0);
    let bus = Bus::start("fotos-calendario-lembrete-fica-sessao");
    let probe = bus.connect();
    let config = runtime_dir.join("config/koema");
    let environment = [
        "KOEMA_CALENDAR_NOW=2026-12-14T08:00:00".to_owned(),
        "LC_ALL=pt_BR.UTF-8".to_owned(),
        "TZ=America/Sao_Paulo".to_owned(),
        format!("XDG_DATA_HOME={}", data.display()),
    ];
    let command: Vec<&str> = environment
        .iter()
        .map(String::as_str)
        .chain([env!("CARGO_BIN_EXE_koema-shell")])
        .collect();
    let seen = Seen::start("fotos-calendario-lembrete-fica");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = started_as_the_shell(&runtime_dir, None, Some(&bus), Some(&seen), &command);
    koema_comp.run_until(&mut shell, "the Shell answering", |k, s| {
        k.wallpapers_over(s, &[SIZE])
            .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });
    let wait = |koema_comp: &mut KoemaComp, shell: &mut ShellSupervisor, seconds: u64| {
        let until = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < until {
            koema_comp.turn(shell);
            thread::sleep(Duration::from_millis(5));
        }
    };
    for (tema, scheme, image) in [
        ("escuro", "dark", "koema-plumagem-escuro-3840x2160.png"),
        ("claro", "light", "koema-plumagem-claro-3840x2160.png"),
    ] {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        koema_comp.idle(&mut shell);
        // a dentist an hour later than the last, and the clock with it: the reminder is due
        let hours = u32::from(tema == "claro");
        write(hours);
        koema_comp.idle(&mut shell);
        let skew = |milliseconds: u64| {
            let new = runtime_dir.join("boottime-skew.new");
            std::fs::write(&new, milliseconds.to_string()).unwrap();
            std::fs::rename(new, runtime_dir.join("boottime-skew")).unwrap();
        };
        skew(2_700_000 + u64::from(hours) * 3_600_000);
        koema_comp.run_until(&mut shell, "the Aviso of the reminder", |k, _| {
            k.avisos_on_screen(1)
        });
        koema_comp.picture(
            &mut shell,
            &mut camera,
            &format!("lembrete-fica-{tema}-chegou"),
            |k, _| k.avisos_on_screen(1).is_some(),
        );
        wait(&mut koema_comp, &mut shell, 7);
        koema_comp.picture(
            &mut shell,
            &mut camera,
            &format!("lembrete-fica-{tema}-7-s-depois"),
            |k, _| k.avisos_on_screen(1).is_some(),
        );
        // an Aviso of an app comes and, as every Aviso, goes by itself (a timeout of 0 would be
        // "never"): the reminder is still there
        notify(&bus, "Mensagem nova", 3000, 1);
        koema_comp.run_until(&mut shell, "the second Aviso", |k, _| k.avisos_on_screen(2));
        wait(&mut koema_comp, &mut shell, 7);
        koema_comp.picture(
            &mut shell,
            &mut camera,
            &format!("lembrete-fica-{tema}-7-s-depois-do-outro"),
            |k, _| k.avisos_on_screen(1).is_some(),
        );
        // dismissed by its button
        let avisos = koema_comp.run_until(&mut shell, "an Aviso", |k, _| k.avisos_on_screen(1));
        let first = avisos[0].geometry;
        let button = (
            f64::from(first.loc.x + first.size.w - 22),
            f64::from(first.loc.y + 22),
        );
        koema_comp.click_until(&mut shell, button, "the Aviso dismissed", |k| {
            k.avisos().is_empty()
        });
    }
    drop(shell);
}

/// The Aviso of a reminder, alone and with another Aviso on the screen, in both Temas over both
/// Plumagens, and at text 1,5 and in alto contraste. The clock is a Monday at 08:00 and a file
/// of the calendar has a dentist at 09:00 with a reminder 15 minutes before; the boot clock is
/// moved 45 minutes, which moves the calendar's too, and the reminder is due. `KOEMA_PICTURES`,
/// as above.
#[test]
#[ignore]
fn pictures_of_the_reminder_aviso() {
    let Some(mut camera) = Camera::new() else { return };
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let files = std::env::temp_dir().join(format!("koema-fotos-lembrete-{}", std::process::id()));
    let runtime_dir = runtime_dir("fotos-calendario-lembrete");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"calendar\", \"clock\"]\n",
    );
    let _ = std::fs::remove_dir_all(&files);
    let data = files.join("data");
    std::fs::create_dir_all(data.join("koema")).unwrap();
    let file = data.join("koema/calendar.ics");
    // the dentist is at 09:00 plus `hours` hours: a reminder due at 08:45 plus as many
    let write = |hours: u32| {
        let at = |hour: u32| format!("{:02}:00", 9 + hour);
        let mut text = header();
        text += &timed("Dentista", 14, &at(hours), &at(hours + 1), "", &alarm("-PT15M"));
        std::fs::write(&file, text + "END:VCALENDAR\n").unwrap();
    };
    write(0);
    let bus = Bus::start("fotos-calendario-lembrete-sessao");
    let probe = bus.connect();
    let config = runtime_dir.join("config/koema");
    let environment = [
        "KOEMA_CALENDAR_NOW=2026-12-14T08:00:00".to_owned(),
        "LC_ALL=pt_BR.UTF-8".to_owned(),
        "TZ=America/Sao_Paulo".to_owned(),
        format!("XDG_DATA_HOME={}", data.display()),
    ];
    let command: Vec<&str> = environment
        .iter()
        .map(String::as_str)
        .chain([env!("CARGO_BIN_EXE_koema-shell")])
        .collect();
    let seen = Seen::start("fotos-calendario-lembrete");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = started_as_the_shell(&runtime_dir, None, Some(&bus), Some(&seen), &command);
    koema_comp.run_until(&mut shell, "the Shell answering", |k, s| {
        k.wallpapers_over(s, &[SIZE])
            .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
    });
    let skew = |milliseconds: u64| {
        let new = runtime_dir.join("boottime-skew.new");
        std::fs::write(&new, milliseconds.to_string()).unwrap();
        std::fs::rename(new, runtime_dir.join("boottime-skew")).unwrap();
    };
    let mut round = 0u32;
    for (variant, accessibility) in [
        ("", ""),
        ("-texto-grande", "text_scale = 1.5\n"),
        ("-alto-contraste", "high_contrast = true\n"),
    ] {
        for (tema, scheme, background, image) in TEMAS {
            // the variants only on the Plumagem the Tema is made for
            if !variant.is_empty()
                && background
                    != if tema == "escuro" {
                        "plumagem-escura"
                    } else {
                        "plumagem-clara"
                    }
            {
                continue;
            }
            choose_scheme(&config, scheme);
            std::fs::write(
                config.join("appearance.toml"),
                format!(
                    "[wallpaper]\nimage = \"{}\"\n{}",
                    wallpapers.join(image).display(),
                    if accessibility.is_empty() {
                        String::new()
                    } else {
                        format!("\n[accessibility]\n{accessibility}")
                    }
                ),
            )
            .unwrap();
            koema_comp.state.load_config(&config);
            koema_comp.idle(&mut shell);
            // a dentist an hour later than the last, and the clock with it
            round += 1;
            write(round);
            koema_comp.idle(&mut shell);
            skew(2_700_000 + u64::from(round) * 3_600_000);
            let avisos = koema_comp.run_until(&mut shell, "the Aviso of the reminder", |k, _| {
                k.avisos_on_screen(1)
            });
            let hold = |koema_comp: &mut KoemaComp, avisos: &[Aviso]| {
                // the pointer on an Aviso keeps it on the screen while the picture is taken
                let at = avisos[0].geometry;
                let time = koema_comp.time();
                koema_comp.state.pointer_motion(
                    (
                        f64::from(at.loc.x + at.size.w / 2),
                        f64::from(at.loc.y + at.size.h / 2),
                    )
                        .into(),
                    time,
                );
            };
            hold(&mut koema_comp, &avisos);
            koema_comp.picture(
                &mut shell,
                &mut camera,
                &format!("calendario-{tema}-{background}-aviso-do-lembrete{variant}"),
                |k, _| k.avisos_on_screen(1).is_some(),
            );
            // another Aviso from an app, with it
            notify(&bus, "Mensagem nova", 0, 1);
            let avisos = koema_comp.run_until(&mut shell, "the second Aviso", |k, _| k.avisos_on_screen(2));
            hold(&mut koema_comp, &avisos);
            koema_comp.picture(
                &mut shell,
                &mut camera,
                &format!("calendario-{tema}-{background}-aviso-do-lembrete-com-outro{variant}"),
                |k, _| k.avisos_on_screen(2).is_some(),
            );
            // both go, by their buttons
            for left in [1, 0] {
                let avisos =
                    koema_comp.run_until(&mut shell, "an Aviso", |k, _| k.avisos_on_screen(left + 1));
                let first = avisos[0].geometry;
                let button = (
                    f64::from(first.loc.x + first.size.w - 22),
                    f64::from(first.loc.y + 22),
                );
                koema_comp.click_until(&mut shell, button, "the Aviso dismissed", |k| {
                    k.avisos().len() == left
                });
            }
        }
    }
    drop(shell);
}
