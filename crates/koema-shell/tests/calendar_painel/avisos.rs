//! The reminders of the calendar in the real shell on a headless Koema Comp: the Aviso when one is due,
//! its click, the Não perturbe and the lock screen, a shell that starts late or starts again, and
//! what all this costs in alarms. The shell's clock is Monday the 14th at half past nine and a
//! test moves it by moving the boot clock, which moves the calendar's with it, as a machine that
//! slept would find both.

use super::*;
use crate::{
    pictures::calendar::{alarm, header, timed},
    timer_widget::boot_alarms,
};

const NAME: &str = "org.freedesktop.Notifications";

/// A calendar with a dentist on `day` of December, from `from` to `to`, with the alarm `alarm`.
fn dentist(day: u32, from: &str, to: &str, alarm: &str) -> String {
    header() + &timed("Dentista", day, from, to, "", alarm) + "END:VCALENDAR\n"
}

impl Session {
    /// The Notificações answering on the session bus.
    fn with_the_notifications(mut self) -> Session {
        let probe = self._bus.as_ref().expect("a session bus").connect();
        self.koema_comp
            .run_until(&mut self.shell, "the notifications answering", |_, _| {
                owner(&probe, NAME).map(|_| ())
            });
        self.koema_comp.idle(&mut self.shell);
        self
    }

    /// The boot clock `milliseconds` ahead of the real one, and the calendar's with it.
    fn skew(&self, milliseconds: u64) {
        let new = self.runtime_dir.join("boottime-skew.new");
        std::fs::write(&new, milliseconds.to_string()).unwrap();
        std::fs::rename(new, self.runtime_dir.join("boottime-skew")).unwrap();
    }

    /// Runs Koema Comp and the shell for `seconds`.
    fn for_a_while(&mut self, seconds: u64) {
        let until = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < until {
            self.koema_comp.turn(&mut self.shell);
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// The Avisos on the screen now.
    fn avisos(&mut self) -> usize {
        self.koema_comp.turn(&mut self.shell);
        self.koema_comp.avisos().len()
    }

    /// The pointer on the Aviso: it stays on the screen while the pointer is on it, which a test
    /// that reads the screen for a few seconds needs (an Aviso is gone after five).
    fn hold_the_aviso(&mut self, aviso: &Aviso) {
        let at = aviso.geometry;
        let time = self.koema_comp.time();
        self.koema_comp.state.pointer_motion(
            (
                f64::from(at.loc.x + at.size.w / 2),
                f64::from(at.loc.y + at.size.h / 2),
            )
                .into(),
            time,
        );
    }

    /// A click in the middle of the first Aviso.
    fn click_on_the_aviso(&mut self, aviso: &Aviso) {
        let at = aviso.geometry;
        self.koema_comp.press_and_release((
            f64::from(at.loc.x + at.size.w / 2),
            f64::from(at.loc.y + at.size.h / 2),
        ));
    }

    /// The boot-clock alarms of the shell that are set, with the seconds each has left.
    fn armed(&self) -> Vec<u64> {
        let pid = self.shell.pid().expect("a shell");
        boot_alarms(pid)
            .into_iter()
            .filter(|(seconds, nanos)| *seconds != 0 || *nanos != 0)
            .map(|(seconds, _)| seconds)
            .collect()
    }
}

/// A reminder is told by an Aviso when it comes due, with the title and the time of the event, and
/// a click on the Aviso opens the Painel on the day of the event, with the event in its list.
#[test]
fn a_reminder_is_told_by_an_aviso_when_due_and_a_click_on_it_opens_the_painel_on_its_day() {
    // the dentist is on the 15th at 14:00, and the reminder a day before: the 14th at 14:00
    let file = dentist(15, "14:00", "15:00", &alarm("-P1D"));
    let mut session = Session::start("lembrete-aviso", &file, None, None, true).with_the_notifications();
    session.for_a_while(1);
    assert_eq!(session.avisos(), 0, "four hours and a half to go");
    session.skew(4 * 3600 * 1000 + 30 * 60 * 1000);
    let avisos = session
        .koema_comp
        .run_until(&mut session.shell, "the Aviso of the reminder", |k, _| {
            k.avisos_when(1)
        });
    session.hold_the_aviso(&avisos[0]);
    // there is no more than the one, not now and not when the shell looks again
    session.for_a_while(2);
    assert_eq!(session.avisos(), 1);
    // it says the title and the time of the event
    session
        .koema_comp
        .run_until(&mut session.shell, "the Aviso's words", |_, _| {
            let screen = session.seen.screen();
            (screen.says("Dentista") && screen.says("Amanhã às 14:00")).then_some(())
        });
    // and who it is from: the calendar, not the Shell as a whole (the card and the window's
    // title for a screen reader)
    let aviso = session.seen.screen().window("Calendário: Dentista");
    assert!(
        aviso.says("Calendário") && aviso.says("Dentista"),
        "{}",
        aviso.dump()
    );
    // its icon is the thin calendar the Shell draws, not the icon theme's solid block: some ink in
    // the 48 px room it has, and little (the block fills most of it)
    session.for_a_while(1);
    let output = session.koema_comp.outputs[0].clone();
    let rgba = camera::Screen::new(&output).frame(&mut session.koema_comp.state, false);
    let width = output.current_mode().unwrap().size.w;
    let at = avisos[0].geometry;
    let room: Vec<[u8; 3]> = (0..48 * 48)
        .map(|n| {
            let (x, y) = (at.loc.x + 12 + n % 48, at.loc.y + 12 + n / 48);
            let at = ((y * width + x) * 4) as usize;
            [rgba[at], rgba[at + 1], rgba[at + 2]]
        })
        .collect();
    // the card's own colour, the middle one of each channel
    let background: Vec<i32> = (0..3)
        .map(|c| {
            let mut channel: Vec<u8> = room.iter().map(|pixel| pixel[c]).collect();
            channel.sort_unstable();
            i32::from(channel[channel.len() / 2])
        })
        .collect();
    let ink = (room.iter())
        .filter(|pixel| (0..3).any(|c| (i32::from(pixel[c]) - background[c]).abs() > 60))
        .count();
    let share = ink as f64 / room.len() as f64;
    assert!(
        (0.04..0.25).contains(&share),
        "the icon is a thin outline: {share:.2} of its room is ink"
    );

    session.click_on_the_aviso(&avisos[0]);
    session
        .koema_comp
        .run_until(&mut session.shell, "the Painel", |k, s| {
            k.panel_with_the_keyboard(s)
        });
    // the 15th is the day chosen, with its event in the list
    session.until("the day of the event chosen", |painel| {
        painel
            .all("toggle button")
            .into_iter()
            .any(|day| day.name.contains(", 15 de dezembro de 2026") && day.chosen)
            && painel
                .all("button")
                .into_iter()
                .any(|event| event.name.ends_with("Dentista"))
    });
}

/// The Aviso of a reminder stays on the screen until it is dismissed: it is there long after
/// another Aviso would have left by itself, with the pointer away from it.
#[test]
fn the_aviso_of_a_reminder_stays_on_the_screen_until_it_is_dismissed() {
    let file = dentist(15, "14:00", "15:00", &alarm("-P1D"));
    let mut session = Session::start("lembrete-fica", &file, None, None, true).with_the_notifications();
    session.skew(4 * 3600 * 1000 + 30 * 60 * 1000);
    let avisos = session
        .koema_comp
        .run_until(&mut session.shell, "the Aviso of the reminder", |k, _| {
            k.avisos_when(1)
        });
    session.for_a_while(koema_shell::notifications::DEFAULT_LIFE.as_secs() + 2);
    assert_eq!(session.avisos(), 1, "the pointer was never on it");
    session.click_on_the_aviso(&avisos[0]);
    session
        .koema_comp
        .run_until(&mut session.shell, "the Aviso dismissed", |k, _| k.avisos_when(0));
}

/// A reminder comes through the Não perturbe, which keeps any other Aviso off the screen: its
/// Aviso shows, and the Notificação is in the Histórico.
#[test]
fn a_reminder_comes_through_the_nao_perturbe_and_is_in_the_historico() {
    let file = dentist(14, "10:00", "11:00", &alarm("-PT15M"));
    let mut session =
        Session::start("lembrete-nao-perturbe", &file, None, None, true).with_the_notifications();
    session.open_by_the_clock();
    session.click("switch", "Não perturbe");
    session.until("the switch turned on", |painel| {
        painel
            .find("switch", "Não perturbe")
            .is_some_and(|switch| switch.chosen)
    });
    session.koema_comp.type_key(KEY_ESC);
    session
        .koema_comp
        .run_until(&mut session.shell, "the Painel closed", |k, s| {
            k.no_panel(s, None)
        });
    // 09:45: due
    session.skew(15 * 60 * 1000);
    session
        .koema_comp
        .run_until(&mut session.shell, "the Aviso of the reminder", |k, _| {
            k.avisos_when(1)
        });
    session.open_by_the_clock();
    session.until("the reminder in the Histórico", |painel| {
        painel.says("Dentista") && painel.says("Hoje às 10:00")
    });
}

/// A shell that starts a little after the time of a reminder tells of it, once, though it starts
/// again; one that starts long after does not tell.
#[test]
fn a_shell_that_starts_a_little_late_tells_once_even_if_it_starts_again_and_one_long_late_does_not() {
    // 09:30 now: the reminder of a dentist at 09:35 fifteen minutes before was due ten minutes ago
    let file = dentist(14, "09:35", "10:35", &alarm("-PT15M"));
    let mut session = Session::start("lembrete-atrasado", &file, None, None, true).with_the_notifications();
    let avisos = session
        .koema_comp
        .run_until(&mut session.shell, "the Aviso of the reminder", |k, _| {
            k.avisos_when(1)
        });
    session.hold_the_aviso(&avisos[0]);
    session.for_a_while(2);
    assert_eq!(session.avisos(), 1, "once");
    // what it told of is written down: one line
    let told = session
        .runtime_dir
        .join("home/.local/state/koema/lembretes-avisados");
    assert_eq!(std::fs::read_to_string(&told).unwrap().lines().count(), 1);
    // the shell goes and the supervisor starts it again: what it told of is kept
    let first = session.shell.pid().unwrap();
    kill_process(Pid::from_raw(first as i32).unwrap(), Signal::KILL).unwrap();
    session
        .koema_comp
        .run_until(&mut session.shell, "the shell started again", |k, s| {
            (s.pid() != Some(first)).then(|| k.bars_with_blur(s, 3)).flatten()
        });
    let mut session = session.with_the_notifications();
    session.for_a_while(5);
    assert_eq!(session.avisos(), 0, "the same reminder is not told again");
    drop(session);

    // forty minutes late: no
    let file = dentist(14, "09:35", "10:35", &alarm("-PT45M"));
    let mut session =
        Session::start("lembrete-muito-atrasado", &file, None, None, true).with_the_notifications();
    session.for_a_while(5);
    assert_eq!(session.avisos(), 0, "too late to help");
}

/// With nothing to wait for the shell holds no alarm on the boot clock; with a reminder before the
/// text of the next event would change, one, for the reminder; and it does not hold more as the
/// reminder passes.
#[test]
fn the_shell_holds_no_alarm_with_nothing_to_wait_for_and_one_for_the_next_reminder() {
    let mut empty =
        Session::start("lembrete-sem-alarme", &header_only(), None, None, true).with_the_notifications();
    empty.for_a_while(2);
    assert_eq!(empty.armed(), Vec::<u64>::new(), "an empty calendar");
    drop(empty);

    // the dentist is on the 17th at 15:00, far enough not to be the next event yet, and the
    // reminder is 65 hours before: the 14th at 22:00, twelve hours and a half from half past nine,
    // before the turn of the day the next event is looked at again on
    let file = dentist(17, "15:00", "16:00", &alarm("-PT65H"));
    let mut session = Session::start("lembrete-um-alarme", &file, None, None, true).with_the_notifications();
    session.for_a_while(2);
    let armed = session.armed();
    assert_eq!(armed.len(), 1, "{armed:?}");
    let expected = 12 * 3600 + 30 * 60;
    assert!(
        armed[0] <= expected && armed[0] + 120 >= expected,
        "for the reminder, {expected} s ahead, and not for midnight's 14 hours and a half: {armed:?}"
    );
    // it comes and is told; one alarm still, for what is next
    session.skew(expected * 1000 + 60_000);
    session
        .koema_comp
        .run_until(&mut session.shell, "the Aviso of the reminder", |k, _| {
            k.avisos_when(1)
        });
    session.for_a_while(1);
    assert_eq!(session.armed().len(), 1, "{:?}", session.armed());
}

fn header_only() -> String {
    header() + "END:VCALENDAR\n"
}

/// A reminder that comes due with the session locked is an Aviso like any other: it is shown, under
/// the lock, and not said to Orca, which is what the one at the lock screen may be anybody to hear.
#[test]
fn a_reminder_is_said_to_orca_and_not_while_the_session_is_locked() {
    let file = header()
        + &timed("Antes", 14, "10:00", "11:00", "", &alarm("PT0S"))
        + &timed("Depois", 14, "12:00", "13:00", "", &alarm("PT0S"))
        + "END:VCALENDAR\n";
    let mut session = Session::start("lembrete-travado", &file, None, None, true).with_the_notifications();
    let (heard, stop, orca) = fake_orca(session._bus.as_ref().unwrap().address.clone());
    let probe = session._bus.as_ref().unwrap().connect();
    session
        .koema_comp
        .run_until(&mut session.shell, "Orca answering", |_, _| {
            owner(&probe, ORCA_SERVICE).map(|_| ())
        });
    let said = |text: &str| heard.lock().unwrap().iter().any(|line| line.contains(text));
    // 10:00: the first
    session.skew(30 * 60 * 1000);
    session
        .koema_comp
        .run_until(&mut session.shell, "the first Aviso said", |_, _| {
            said("Antes").then_some(())
        });
    session
        .koema_comp
        .run_until(&mut session.shell, "the first Aviso shown", |k, _| {
            k.avisos_when(1)
        });

    let mut screen = TestWindow::open(
        &mut session.koema_comp,
        &mut session.shell,
        "org.koemaos.Tela",
        "Tela",
    );
    screen.lock_session(&mut session.koema_comp, &mut session.shell);
    assert!(session.koema_comp.state.is_locked());
    session.koema_comp.idle(&mut session.shell);
    // 12:00: the second, with the session locked
    session.skew(150 * 60 * 1000);
    session
        .koema_comp
        .run_until(&mut session.shell, "the second Aviso shown", |_, _| {
            session.seen.screen().says("Depois").then_some(())
        });
    session.koema_comp.idle(&mut session.shell);
    let heard_all = heard.lock().unwrap().clone();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    orca.join().unwrap();
    assert_eq!(heard_all.len(), 1, "{heard_all:?}");
    assert!(heard_all[0].contains("Antes"), "{heard_all:?}");
}

const KEY_DOWN: u32 = 108;
const KEY_ENTER: u32 = 28;
const KEY_HOME: u32 = 102;

impl Session {
    /// With the list of "Avisar" open, the entry `index` of it (from 0, at the top), with the
    /// keyboard: Down takes the keyboard into the list, Home goes to the first entry, Down walks.
    fn choose_in_the_list(&mut self, index: usize) {
        self.koema_comp.type_key(KEY_DOWN);
        self.koema_comp.type_key(KEY_HOME);
        for _ in 0..index {
            self.koema_comp.type_key(KEY_DOWN);
        }
        self.koema_comp.type_key(KEY_ENTER);
    }
}

/// The list "Avisar" in the editor: Esc closes it and only it, the keyboard comes back to the
/// Painel, and what is chosen with the arrows and Enter is what the file gets.
#[test]
fn the_avisar_list_closes_with_esc_alone_and_what_is_chosen_with_the_keyboard_is_saved() {
    let mut session = Session::start("lembrete-lista", &header_only(), None, None, false);
    session.open_by_the_clock();
    session.click("button", "Novo evento");
    session.until("the editor", |painel| painel.find("button", "Salvar").is_some());
    // the list opens, and Esc closes it and nothing more
    session.click("toggle button", "15 min antes");
    session.koema_comp.idle(&mut session.shell);
    session.koema_comp.type_key(KEY_ESC);
    session.koema_comp.run_until(
        &mut session.shell,
        "the Painel with the keyboard again",
        |k, s| k.panel_with_the_keyboard(s),
    );
    assert!(
        session.painel().find("button", "Salvar").is_some(),
        "the editor was not left"
    );
    assert!(session.painel().find("toggle button", "15 min antes").is_some());
    // open again: "1 h antes" is the sixth entry
    session.click("toggle button", "15 min antes");
    session.koema_comp.idle(&mut session.shell);
    session.choose_in_the_list(5);
    session.until("the choice", |painel| {
        painel.find("toggle button", "1 h antes").is_some()
    });
    session
        .koema_comp
        .run_until(&mut session.shell, "the keyboard back in the Painel", |k, s| {
            k.panel_with_the_keyboard(s)
        });
    session.click("button", "Salvar");
    session.until("the month again", |painel| {
        painel.find("button", "Novo evento").is_some()
    });
    assert!(session.file().contains("TRIGGER:-PT1H"), "{}", session.file());
}

/// An event whose reminder the list does not show says so, keeps the reminder through a save that
/// does not touch the list, and loses it only when another choice is made.
#[test]
fn a_reminder_the_list_does_not_show_is_said_kept_and_replaced_only_by_a_choice() {
    let mut session = Session::start("lembrete-do-arquivo", &calendar(), None, None, false);
    session.open_by_the_clock();
    let open = |session: &mut Session| {
        session.click_where("toggle button", "the 16th", |name| {
            name.contains(", 16 de dezembro de 2026")
        });
        session.until("the 16th's events", |painel| {
            lists(painel, "Entrega do relatório")
        });
        session.open_event("17:00 – 17:30, Entrega do relatório");
    };
    open(&mut session);
    session.until("the reminder it does not show", |painel| {
        painel.find("toggle button", "Lembrete do arquivo").is_some()
            && painel.says("Este evento tem um lembrete que o formulário não mostra. Ele continua guardado.")
    });
    // saved as it is: the same alarm
    session.click("button", "Salvar");
    session.until("the month again", |painel| {
        painel.find("button", "Novo evento").is_some()
    });
    assert!(session.file().contains("TRIGGER:-PT10M"), "{}", session.file());
    // another choice: the one under the kept one in the list is "Nunca"
    open(&mut session);
    session.click("toggle button", "Lembrete do arquivo");
    session.koema_comp.idle(&mut session.shell);
    session.choose_in_the_list(1);
    session.until("Nunca", |painel| painel.find("toggle button", "Nunca").is_some());
    session.click("button", "Salvar");
    session.until("the month again", |painel| {
        painel.find("button", "Novo evento").is_some()
    });
    assert!(!session.file().contains("TRIGGER:-PT10M"), "{}", session.file());
}

/// With the Não perturbe on a reminder goes to the Histórico, and its button there, "Abrir o
/// calendário", takes the Painel, which is open, to the day of the event, as the click on an Aviso
/// does: a new Painel on that day, with the keyboard.
#[test]
fn the_button_of_a_reminder_in_the_historico_opens_the_painel_on_its_day_though_it_is_open() {
    // the dentist is on the 15th at 14:00, and the reminder a day before: the 14th at 14:00
    let file = dentist(15, "14:00", "15:00", &alarm("-P1D"));
    let mut session = Session::start("lembrete-historico", &file, None, None, true).with_the_notifications();
    session.open_by_the_clock();
    session.click("switch", "Não perturbe");
    session.until("the switch turned on", |painel| {
        painel
            .find("switch", "Não perturbe")
            .is_some_and(|switch| switch.chosen)
    });
    // four hours and a half later, with the Painel still open on the 14th
    session.skew(4 * 3600 * 1000 + 30 * 60 * 1000);
    session.until("the reminder in the Histórico", |painel| {
        painel.says("Dentista") && painel.says("Amanhã às 14:00")
    });
    assert!(
        session
            .painel()
            .all("toggle button")
            .into_iter()
            .any(|day| { day.name.contains(", 14 de dezembro de 2026") && day.chosen }),
        "the Painel is on the 14th"
    );
    session.click("button", "Abrir o calendário");
    session.until("the Painel on the 15th with the event", |painel| {
        painel
            .all("toggle button")
            .into_iter()
            .any(|day| day.name.contains(", 15 de dezembro de 2026") && day.chosen)
            && painel
                .all("button")
                .into_iter()
                .any(|event| event.name.ends_with("Dentista"))
    });
    session
        .koema_comp
        .run_until(&mut session.shell, "the keyboard in the Painel", |k, s| {
            k.panel_with_the_keyboard(s)
        });
}

/// The list "Avisar" opens with the keyboard on the entry that is chosen, not on the first one:
/// whoever opens it to change the choice walks from where it is.
#[test]
fn the_avisar_list_opens_with_the_keyboard_on_the_chosen_entry() {
    let mut session = Session::start("lembrete-lista-aberta", &header_only(), None, None, false);
    session.open_by_the_clock();
    session.click("button", "Novo evento");
    session.until("the editor", |painel| painel.find("button", "Salvar").is_some());
    // a new event has "15 min antes", the fourth of the seven
    session.click("toggle button", "15 min antes");
    // the keyboard goes to the chosen entry a moment after the list shows, from the first: what is
    // waited for is the end of that, so that a slow machine does not read the moment in between
    session
        .koema_comp
        .run_until(&mut session.shell, "the keyboard on the chosen entry", |_, _| {
            let screen = session.seen.screen();
            let items = screen.all("list item");
            (items.len() == 7 && items[3].chosen && items[3].focused).then_some(())
        });
    let screen = session.seen.screen();
    let items = screen.all("list item");
    assert_eq!(items.iter().position(|item| item.chosen), Some(3));
    assert_eq!(items.iter().position(|item| item.focused), Some(3));
}
