//! The events of the calendar: the model behind the Painel do calendário, the Widget of the Ilha
//! and the clock of the Barra de Tarefas, with no screen. They live in one iCalendar file
//! (RFC 5545) in the user's data folder, `$XDG_DATA_HOME/koema/calendar.ics`: created and edited
//! in the Painel, read by any calendar program, and replaceable by hand, which the Shell then
//! notices. No account and no network.
//!
//! Like [`crate::timer`], nothing here reads a clock: every question that depends on the time
//! takes it (`now` as a [`glib::DateTime`], which also says what the machine's zone is, or the
//! zone itself), so the tests choose the day, the zone and the daylight saving change. The zones
//! are the system's tzdata, through GLib.
//!
//! How the interface uses it:
//!
//! - [`system::Calendar::open`] once, at the start, with a `changed` callback that redraws; keep
//!   the `Rc`. Its [`system::Calendar::store`] answers the questions below, and
//!   [`system::Calendar::problem`] is a line to show when the file does not read (the events
//!   shown are then the last that did).
//! - The Painel's month: [`store::Store::days_with_events`] for the marks, and
//!   [`store::Store::on_day`] for the list of the day clicked (whole-day events first).
//!   [`store::Store::occurrences`] is the same for any range.
//! - The Ilha's Widget and the clock: [`store::Store::next`] gives the event, the short text
//!   ("Dentista às 15:00", "Reunião em 20 min", "Aniversário da Ana amanhã") and the instant it
//!   may change at; set one [`crate::boottime::Alarm`] for [`next::Next::wait`] and ask again
//!   when it rings and when `changed` runs. The text shows nothing about a month away: whether
//!   to show an event that far is the interface's, from [`store::Occurrence::start_unix`].
//! - A new event: [`event::Event::new`], set the fields, then
//!   `calendar.change(|store| store.add(event))`. Editing: take the event from
//!   [`store::Store::event`] (the whole series) or [`store::Store::occurrence_event`] (one
//!   occurrence of a series; give it the [`store::Occurrence::id`] of the one clicked), change
//!   what the form changed, and give it back to [`store::Store::update_series`] or
//!   [`store::Store::update_occurrence`]. Deleting is [`store::Store::delete_series`] or
//!   [`store::Store::delete_occurrence`]. Each goes through [`system::Calendar::change`], which
//!   writes the file or changes nothing. Always change a copy taken from the store: what the
//!   module keeps of the file and does not show (alarms, attendees) is in it.
//! - Import: [`system::Calendar::import`] with the path of a `.ics`; the
//!   [`store::ImportReport`] has the counts to say.
//! - Texts for the person that come from here (`text()` of the errors, [`next::Next::text`]) are
//!   in the session language already.
//!
//! Repetition is the subset [`rule`] says. A series with a rule outside it shows its first
//! occurrence only, with [`store::Occurrence::repeat_unsupported`] set, so the interface can warn.
//! An event in a zone the system does not know is read as the machine's, with
//! [`store::Occurrence::zone_unknown`] set. A new event should be given the zone
//! [`time::Zones::local_zone`] says (the machine's by name, so it keeps its hour if the machine
//! changes zone), or a floating one.
//!
//! Two things to mind. The `Ref` that [`system::Calendar::store`] gives must not be held when
//! calling [`system::Calendar::change`], `import`, `reload` or `set_aside`, which change the
//! store (they panic if it is). And [`crate::boottime::Alarm`] does not follow a change of the
//! clock or of the machine's zone: ask [`store::Store::next`] again when either changes, and at
//! each turn of the minute of the clock of the Barra de Tarefas.
//!
//! Alarms: [`alarm`] says when each `VALARM` of an event goes off and which the form of the Painel
//! shows; [`store::Store::reminders`] gives the ones that go off between two instants, for the
//! interface to tell the person of them.
//!
//! What is kept and not done: an attendee or any other property or component of an event the file
//! had goes back as it came, and is not shown, and so does an alarm the form does not show (more
//! than one, another action, a repeat). A choice of the reminder in the form replaces only the
//! alarms that go off; one that does not (an e-mail, a program to run) stays whatever is chosen.
//! The zone definitions
//! (`VTIMEZONE`) of an imported file are kept, but none is written for an event made here, which
//! names its zone as the tzdata does; a parameter of a property the model reads (`LANGUAGE` of
//! the title) is not kept; a replacement that says "this and all after it" is kept, not done.
//! The calendar is years 1 to 9999.

pub mod alarm;
pub mod event;
pub mod ics;
pub mod next;
pub mod rule;
pub mod store;
pub mod system;
pub mod time;
