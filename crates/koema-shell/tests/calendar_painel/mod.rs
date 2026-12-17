//! The Painel do calendário of the real shell on a headless Koema Comp, used as a person uses it:
//! the buttons of the month, the same Painel from the clock and from the Widget, an event made,
//! changed and deleted, a file imported, the notice of a file that does not read, and the turn of
//! the day. The calendar file is a folder's of its own, and the clock a Monday at half past nine.

use super::*;

mod avisos;

use crate::pictures::calendar::{
    KEY_A, KEY_ESC, KEY_LEFTCTRL, KEY_LEFTSHIFT, NOW, calendar, key_of, to_import,
};

const SIZE: (i32, i32) = (1280, 720);
const PAINEL: &str = "Calendário do monitor headless-1";
/// The space around the Painel's content, which the places of the accessibility tree leave out.
const PADDING: i32 = 16;
/// The clock of the Barra de Tarefas, on the first monitor.
const CLOCK: (f64, f64) = (SIZE.0 as f64 - 30.0, SIZE.1 as f64 - 24.0);

/// The shell, Koema Comp and the eyes on both, with a calendar file of the test's own.
struct Session {
    // the shell goes first, then what it talks to
    shell: ShellSupervisor,
    koema_comp: KoemaComp,
    seen: Seen,
    _bus: Option<Bus>,
    /// The folder the calendar file is in, under `koema/`.
    data: std::path::PathBuf,
    /// The shell's runtime folder, where a test moves the boot clock.
    runtime_dir: std::path::PathBuf,
}

impl Session {
    /// A shell with `file` as its calendar. `import`: the file the Importar button takes.
    /// `island_toml`: the Ilha's file, none for no Ilha. `bus`: with a session bus, for the Histórico.
    fn start(name: &str, file: &str, import: Option<&str>, island_toml: Option<&str>, bus: bool) -> Session {
        Self::start_with(name, file, import, island_toml, bus, "")
    }

    /// [`start`](Self::start), with `appearance` as the whole `appearance.toml`.
    fn start_with(
        name: &str,
        file: &str,
        import: Option<&str>,
        island_toml: Option<&str>,
        bus: bool,
        appearance: &str,
    ) -> Session {
        let runtime_dir = runtime_dir(name);
        pin(&runtime_dir, &[]);
        std::fs::write(runtime_dir.join("config/koema/appearance.toml"), appearance).unwrap();
        if let Some(toml) = island_toml {
            island(&runtime_dir, toml);
        }
        let data = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(data.join("koema")).unwrap();
        std::fs::write(data.join("koema/calendar.ics"), file).unwrap();
        let mut environment = vec![
            format!("KOEMA_CALENDAR_NOW={NOW}"),
            "LC_ALL=pt_BR.UTF-8".to_owned(),
            "TZ=America/Sao_Paulo".to_owned(),
            format!("XDG_DATA_HOME={}", data.display()),
        ];
        if let Some(import) = import {
            std::fs::write(data.join("para-importar.ics"), import).unwrap();
            environment.push(format!(
                "KOEMA_CALENDAR_IMPORT={}",
                data.join("para-importar.ics").display()
            ));
        }
        let command: Vec<&str> = environment
            .iter()
            .map(String::as_str)
            .chain([env!("CARGO_BIN_EXE_koema-shell")])
            .collect();
        let bus = bus.then(|| Bus::start(&format!("with-koema-comp-{name}")));
        let seen = Seen::start(name);
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", SIZE);
        let shell = started_as_the_shell(&runtime_dir, None, bus.as_ref(), Some(&seen), &command);
        let mut session = Session {
            shell,
            koema_comp,
            seen,
            _bus: bus,
            data,
            runtime_dir,
        };
        session
            .koema_comp
            .run_until(&mut session.shell, "the bar and the wallpaper", |k, s| {
                k.bars_with_blur(s, 3)
                    .filter(|_| k.wallpapers_over(s, &[SIZE]).is_some())
            });
        session
    }

    fn painel(&self) -> seen::Screen {
        self.seen.screen().window(PAINEL)
    }

    /// What the calendar file says now.
    fn file(&self) -> String {
        std::fs::read_to_string(self.data.join("koema/calendar.ics")).unwrap()
    }

    /// Opens the Painel with a click on the clock, once the shell has laid it out.
    fn open_by_the_clock(&mut self) {
        self.koema_comp.idle(&mut self.shell);
        self.koema_comp.press_and_release(CLOCK);
        self.koema_comp
            .run_until(&mut self.shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        self.until("its month", |painel| {
            painel.find("button", "Novo evento").is_some()
        });
        // the keyboard and the day chosen come a moment after it shows
        self.koema_comp.idle(&mut self.shell);
    }

    /// Runs Koema Comp until the Painel `is`.
    fn until(&mut self, what: &str, is: impl Fn(&seen::Screen) -> bool) {
        let Session {
            koema_comp,
            shell,
            seen,
            ..
        } = self;
        koema_comp.run_until(shell, what, |_, _| {
            is(&seen.screen().window(PAINEL)).then_some(())
        });
    }

    /// Clicks the first node of `role` whose name `matches`.
    fn click_where(&mut self, role: &str, what: &str, matches: impl Fn(&str) -> bool) {
        let Session {
            koema_comp,
            shell,
            seen,
            ..
        } = self;
        let node = koema_comp.run_until(shell, what, |_, _| {
            let painel = seen.screen().window(PAINEL);
            painel
                .all(role)
                .into_iter()
                .find(|node| matches(&node.name))
                .cloned()
        });
        seen.click(&node);
        koema_comp.idle(shell);
    }

    fn click(&mut self, role: &str, name: &str) {
        self.click_where(role, name, |found| found == name);
    }

    /// Clicks the node of `role` named `name` with the pointer, at the middle of where the shell
    /// has it now. The places the accessibility tree gives leave out the Painel's own padding.
    fn point_at(&mut self, role: &str, name: &str) {
        let Session {
            koema_comp,
            shell,
            seen,
            ..
        } = self;
        let at = koema_comp.run_until(shell, name, |k, s| {
            let panel = k.panel_with_the_keyboard(s)?;
            let (x, y, width, height) = seen.place(seen.screen().window(PAINEL).find(role, name)?)?;
            Some((
                f64::from(panel.geometry.loc.x + PADDING + x + width / 2),
                f64::from(panel.geometry.loc.y + PADDING + y + height / 2),
            ))
        });
        koema_comp.press_and_release(at);
        koema_comp.idle(shell);
    }

    /// An event of the list, which a click opens: its name starts with what the list says of it.
    fn open_event(&mut self, starts: &str) {
        self.click_where("button", starts, |found| found.starts_with(starts));
        self.until("its editor", |painel| painel.find("button", "Salvar").is_some());
    }

    fn type_text(&mut self, text: &str) {
        for each in text.chars() {
            match key_of(each) {
                (code, true) => self.koema_comp.chord(&[KEY_LEFTSHIFT, code]),
                (code, false) => self.koema_comp.type_key(code),
            }
        }
        self.koema_comp.idle(&mut self.shell);
    }
}

fn lists(painel: &seen::Screen, title: &str) -> bool {
    painel
        .all("button")
        .iter()
        .any(|button| button.name.contains(title))
}

/// The names of the columns of the month as the month draws them, and the size of the arrow
/// that goes back a month, at the text the `appearance` asks for.
fn the_head_of_the_month(name: &str, appearance: &str) -> (Vec<String>, (i32, i32)) {
    let mut session = Session::start_with(name, &calendar(), None, None, false, appearance);
    session.open_by_the_clock();
    let painel = session.painel();
    let heads = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"]
        .map(|day| session.seen.text(painel.find("label", day).expect(day)))
        .to_vec();
    let (_, _, width, height) = session
        .seen
        .extents(painel.find("button", "Mês anterior").expect("the arrow"));
    (heads, (width, height))
}

/// At a text 1,5 times larger the columns of the month are named by their initial (three letters
/// made them touch) and the arrows of the month grow with the text; at the normal size nothing
/// changes. The accessible name of a column stays the whole one.
#[test]
fn at_a_larger_text_the_columns_of_the_month_have_room_and_the_arrows_grow() {
    let (normal, small) = the_head_of_the_month("calendario-cabeca-normal", "");
    assert_eq!(normal, ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"]);
    assert_eq!(small, (32, 32));
    // at 1,25 the three letters still have room: only the arrow grows
    let (medium, middle) =
        the_head_of_the_month("calendario-cabeca-media", "[accessibility]\ntext_scale = 1.25\n");
    assert_eq!(medium, normal);
    assert_eq!(middle, (40, 40));
    let (large, big) =
        the_head_of_the_month("calendario-cabeca-grande", "[accessibility]\ntext_scale = 1.5\n");
    assert_eq!(large, ["D", "S", "T", "Q", "Q", "S", "S"]);
    assert_eq!(
        big,
        (48, 48),
        "the arrow's target grows with the text, 32 px at 1"
    );
}

/// The buttons of the month, clicked as a screen reader clicks them: a day (which draws the grid
/// again from inside its own click), the arrows, "Hoje" and the line "A seguir". The Painel
/// answers each and the shell goes on.
#[test]
fn the_painel_do_calendario_answers_to_clicks_on_its_month() {
    let mut session = Session::start("calendario-clique", &calendar(), None, None, false);
    session.open_by_the_clock();
    // today is chosen: its events, and no button back to it
    session.until("today's events", |painel| {
        lists(painel, "Almoço com a Bia") && painel.find("button", "Hoje").is_none()
    });

    // a day: its events, and not today's
    session.click_where("toggle button", "the 15th", |name| {
        name.contains(", 15 de dezembro de 2026")
    });
    session.until("the 15th's events", |painel| lists(painel, "Caminhada"));
    assert!(
        !lists(&session.painel(), "Almoço com a Bia"),
        "the day chosen is the 15th"
    );
    // the month after, which gives the way back to today; and the way back
    session.point_at("button", "Mês seguinte");
    session.until("the button back to today", |painel| {
        painel.find("button", "Hoje").is_some()
    });
    session.point_at("button", "Hoje");
    session.until("today again", |painel| lists(painel, "Almoço com a Bia"));
    assert!(session.painel().find("button", "Hoje").is_none());
    // the month before, and a day of it
    session.click("button", "Mês anterior");
    session.until("the button back to today", |painel| {
        painel.find("button", "Hoje").is_some()
    });
    session.click_where("toggle button", "the 15th of November", |name| {
        name.contains(", 15 de novembro de 2026")
    });
    // the line "A seguir" leads to the day of the event
    session.click_where("button", "A seguir", |name| name.starts_with("A seguir"));
    session.until("the day of the event", |painel| {
        lists(painel, "Almoço com a Bia") && painel.find("button", "Hoje").is_none()
    });

    // the keyboard is on the day chosen: an arrow walks, Home comes back to today and Enter goes
    // on to the first event of the day
    const KEY_ENTER: u32 = 28;
    const KEY_HOME: u32 = 102;
    const KEY_RIGHT: u32 = 106;
    session.koema_comp.type_key(KEY_RIGHT);
    session.until("the 15th, by the arrow", |painel| lists(painel, "Caminhada"));
    session.koema_comp.type_key(KEY_HOME);
    session.until("today, by Home", |painel| lists(painel, "Almoço com a Bia"));
    session.koema_comp.type_key(KEY_ENTER);
    session.until("the first event with the keyboard", |painel| {
        painel
            .nodes()
            .iter()
            .any(|node| node.focused && node.name.contains("Aniversário da Ana"))
    });
}

/// An event made, changed and deleted through the Painel, as the file keeps it: new, then deleted
/// with the confirmation in place; one of a series changed for "Só este" and then all of it
/// deleted; and a file imported, and one that is not a calendar, which changes nothing.
#[test]
fn events_are_made_changed_and_deleted_and_a_file_is_imported_through_the_painel() {
    let mut session = Session::start("calendario-eventos", &calendar(), Some(&to_import()), None, false);
    session.open_by_the_clock();

    // a new event on today, with its title typed: in the list and in the file
    session.click("button", "Novo evento");
    session.until("the editor", |painel| painel.find("button", "Salvar").is_some());
    session.type_text("Consulta");
    session.click("button", "Salvar");
    session.until("the event in the list", |painel| lists(painel, "Consulta"));
    assert!(session.file().contains("SUMMARY:Consulta"));

    // the same event, deleted after the question in its place
    session.open_event("10:00 – 11:00, Consulta");
    session.click("button", "Apagar");
    session.until("the question", |painel| painel.says("Apagar este evento?"));
    session.click("button", "Cancelar");
    session.until("the buttons again", |painel| !painel.says("Apagar este evento?"));
    assert!(
        session.file().contains("SUMMARY:Consulta"),
        "thinking better of it changes nothing"
    );
    session.click("button", "Apagar");
    session.until("the question", |painel| painel.says("Apagar este evento?"));
    session.click("button", "Apagar");
    session.until("the event gone", |painel| {
        painel.find("button", "Novo evento").is_some() && !lists(painel, "Consulta")
    });
    assert!(!session.file().contains("Consulta"));

    // a series: this one only, which the file keeps as an event of its own
    session.open_event("10:00 – 11:00, Reunião de equipe");
    session.koema_comp.chord(&[KEY_LEFTCTRL, KEY_A]);
    session.type_text("Standup");
    session.click("button", "Salvar");
    session.until("the question", |painel| painel.says("Salvar em:"));
    session.click("button", "Só este");
    session.until("the new title in the list", |painel| lists(painel, "Standup"));
    let file = session.file();
    assert!(
        file.contains("RECURRENCE-ID")
            && file.contains("SUMMARY:Standup")
            && file.contains("SUMMARY:Reunião de equipe"),
        "{file}"
    );
    // the next Monday is the series still
    session.click_where("toggle button", "the 21st", |name| {
        name.contains(", 21 de dezembro de 2026")
    });
    session.until("the series on the 21st", |painel| {
        lists(painel, "Reunião de equipe")
    });
    // and all of it, deleted
    session.open_event("10:00 – 11:00, Reunião de equipe");
    session.click("button", "Apagar");
    session.until("the question", |painel| painel.says("Apagar:"));
    session.click("button", "Todos");
    session.until("the series gone", |painel| {
        painel.find("button", "Novo evento").is_some() && !lists(painel, "Reunião de equipe")
    });
    let file = session.file();
    assert!(!file.contains("Reunião de equipe"), "{file}");
    assert!(file.contains("Almoço com a Bia"), "the other events stay");

    // a file imported: what is new is in the file, and the Painel says what came of it
    session.click("button", "Importar arquivo .ics…");
    session.until("the report", |painel| {
        painel
            .names("label")
            .iter()
            .any(|name| name.starts_with("Importado: "))
    });
    assert!(session.file().contains("SUMMARY:Matrícula na academia"));
    // one that is not a calendar: the error, and the events as they were
    std::fs::write(
        session.data.join("para-importar.ics"),
        "isto não é um calendário\n",
    )
    .unwrap();
    let before = session.file();
    session.click("button", "Importar arquivo .ics…");
    session.until("the error", |painel| {
        !painel
            .names("label")
            .iter()
            .any(|name| name.starts_with("Importado: "))
    });
    assert_eq!(session.file(), before, "nothing changed");
}

/// What came of an import comes with no keyboard focus, so a screen reader is told of it, the
/// good news and the bad: through Orca's service, which the test has a fake of on its bus.
#[test]
fn what_came_of_an_import_is_said_to_the_screen_reader() {
    let mut session = Session::start(
        "calendario-importar-dito",
        &calendar(),
        Some(&to_import()),
        None,
        true,
    );
    let bus = session._bus.as_ref().unwrap().address.clone();
    let (heard, stop, orca) = fake_orca(bus);
    let probe = session._bus.as_ref().unwrap().connect();
    session
        .koema_comp
        .run_until(&mut session.shell, "Orca answering", |_, _| {
            owner(&probe, ORCA_SERVICE).map(|_| ())
        });
    session.open_by_the_clock();
    let said = |text: &str| heard.lock().unwrap().iter().any(|line| line.starts_with(text));
    session.click("button", "Importar arquivo .ics…");
    session
        .koema_comp
        .run_until(&mut session.shell, "the good news said", |_, _| {
            said("Importado: ").then_some(())
        });
    // and shown as a card, not a line: the icon and the words in one box under the button
    assert!(session.painel().says(heard.lock().unwrap()[0].as_str()));
    // a file that is not a calendar: the bad news, said too
    std::fs::write(
        session.data.join("para-importar.ics"),
        "isto não é um calendário\n",
    )
    .unwrap();
    session.click("button", "Importar arquivo .ics…");
    session
        .koema_comp
        .run_until(&mut session.shell, "the bad news said", |_, _| {
            (heard.lock().unwrap().len() == 2).then_some(())
        });
    let heard_all = heard.lock().unwrap().clone();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    orca.join().unwrap();
    assert!(!heard_all[1].starts_with("Importado: "), "{heard_all:?}");
}

/// A calendar file that does not read: the notice with its way out, the changes off meanwhile, and
/// "Começar de novo", which sets the file aside and never deletes it.
#[test]
fn a_file_that_does_not_read_shows_the_notice_and_starting_again_sets_it_aside() {
    let broken = "BEGIN:VCALENDAR\nVERSION:2.0\nBEGIN:VEVENT\nUID:cortado@fotos\n";
    let mut session = Session::start("calendario-arquivo-ruim", broken, None, None, false);
    session.open_by_the_clock();
    session.until("the notice", |painel| {
        painel.says("O arquivo de eventos não pôde ser lido")
    });
    // the path of the file, long as it is, does not make the Painel wider than it is without it
    let width_with_the_notice = session
        .koema_comp
        .panel_with_the_keyboard(&session.shell)
        .expect("the Painel")
        .geometry
        .size
        .w;
    let painel = session.painel();
    assert!(
        !painel
            .find("button", "Novo evento")
            .expect("the button")
            .sensitive,
        "a new event is off meanwhile"
    );
    assert!(
        painel
            .all("button")
            .iter()
            .any(|b| b.name.starts_with("Importar") && !b.sensitive)
    );

    session.click("button", "Começar de novo");
    session.until("the notice gone", |painel| {
        !painel.says("O arquivo de eventos não pôde ser lido")
            && painel
                .find("button", "Novo evento")
                .is_some_and(|button| button.sensitive)
    });
    session.koema_comp.idle(&mut session.shell);
    let width = session
        .koema_comp
        .panel_with_the_keyboard(&session.shell)
        .expect("the Painel")
        .geometry
        .size
        .w;
    assert_eq!(
        width_with_the_notice, width,
        "the same width with the notice and without it"
    );
    session.until("what became of the file", |painel| {
        painel
            .names("label")
            .iter()
            .any(|name| name.starts_with("O arquivo antigo foi guardado como "))
    });
    let kept: Vec<_> = std::fs::read_dir(session.data.join("koema"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("calendar.ics."))
        .collect();
    assert_eq!(kept.len(), 1, "the file, set aside: {kept:?}");
    assert_eq!(
        std::fs::read_to_string(session.data.join("koema").join(&kept[0])).unwrap(),
        broken,
        "as it was, not deleted"
    );
}

/// The turn of the minute, on which every clock is shown again, and of the day, which the Widget
/// of the Ilha follows: the calendar asks for the clocks to be shown again from inside their own
/// turn of the minute, and the shell goes on.
#[test]
fn the_widget_and_the_clock_follow_the_turn_of_the_day() {
    let runtime_dir = runtime_dir("calendario-virada");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"calendar\", \"clock\"]\n",
    );
    let environment = [
        "KOEMA_CALENDAR_NOW=2026-12-14T23:59:40".to_owned(),
        "LC_ALL=pt_BR.UTF-8".to_owned(),
        "TZ=America/Sao_Paulo".to_owned(),
    ];
    let command: Vec<&str> = environment
        .iter()
        .map(String::as_str)
        .chain([env!("CARGO_BIN_EXE_koema-shell")])
        .collect();
    let seen = Seen::start("calendario-virada");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let mut shell = started_as_the_shell(&runtime_dir, None, None, Some(&seen), &command);
    let ilha = || island_window(&seen.screen(), "main", "headless-1");
    // a shell that stopped at midnight starts again at twenty to: Tuesday is the proof
    koema_comp.run_until(&mut shell, "Tuesday on the Widget, at midnight", |_, _| {
        ilha().says("ter, 15 dez").then_some(())
    });
    drop(shell);
}

/// The owner's condition for the Widget of the Ilha: the Painel the clock opens and the one the
/// Widget opens are the same, with the same content (the Histórico de notificações too) and the
/// same size; only the place and the glass around it change.
#[test]
fn the_painel_do_calendario_is_the_same_from_the_clock_and_from_the_widget() {
    let island = "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"calendar\", \"clock\"]\n";
    let mut session = Session::start("calendario-mesmo", &calendar(), None, Some(island), true);
    let content = |session: &Session| {
        session
            .painel()
            .nodes()
            .iter()
            .map(|node| (node.role.clone(), node.name.clone(), node.sensitive, node.chosen))
            .collect::<Vec<_>>()
    };
    let size = |session: &mut Session| {
        session.until("its month and its Histórico", |painel| {
            painel.find("button", "Novo evento").is_some() && painel.says("Nenhuma notificação")
        });
        // the keyboard and the day chosen come a moment after it shows
        session.koema_comp.idle(&mut session.shell);
        let panel = session
            .koema_comp
            .panel_with_the_keyboard(&session.shell)
            .expect("the Painel");
        (panel.geometry.size, content(session))
    };

    session.koema_comp.idle(&mut session.shell);
    session.koema_comp.press_and_release(CLOCK);
    session
        .koema_comp
        .run_until(&mut session.shell, "the Painel", |k, s| {
            k.panel_with_the_keyboard(s)
        });
    let (by_the_clock_size, by_the_clock) = size(&mut session);
    session.koema_comp.type_key(KEY_ESC);
    session
        .koema_comp
        .run_until(&mut session.shell, "the Painel closed", |k, s| {
            k.no_panel(s, None)
        });

    let widget = session
        .koema_comp
        .run_until(&mut session.shell, "the Widget", |_, _| {
            island_window(&session.seen.screen(), "main", "headless-1")
                .find("button", "Calendário")
                .cloned()
        });
    let bars = session
        .koema_comp
        .run_until(&mut session.shell, "the Ilha", |k, s| k.islands(s, 1));
    let bar = bars[0][0].geometry;
    let (x, y, width, height) = session.seen.extents(&widget);
    session.koema_comp.press_and_release((
        f64::from(bar.loc.x + x + width / 2),
        f64::from(bar.loc.y + y + height / 2),
    ));
    session
        .koema_comp
        .run_until(&mut session.shell, "the Painel", |k, s| {
            k.panel_with_the_keyboard(s)
        });
    let (by_the_widget_size, by_the_widget) = size(&mut session);

    assert!(
        by_the_clock.len() > 60,
        "the Painel is read whole: {by_the_clock:?}"
    );
    assert_eq!(by_the_clock_size, by_the_widget_size, "the same size");
    assert_eq!(by_the_clock, by_the_widget, "the same content");
}
