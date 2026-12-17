//! The list of one day: each event with when it is, in the format of the clock of the Barra de
//! Tarefas, its title, its place, and what the Painel has to say of how it was read.

use gettextrs::{gettext, ngettext};
use koema_config::shell::Clock;

use super::words::clock_time;
use crate::events::{
    event::one_line,
    store::{ImportReport, Occurrence, OccurrenceId},
    time::Date,
};

/// One event of the day as the list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: OccurrenceId,
    pub title: String,
    /// "09:00 – 10:00", "Dia inteiro"...
    pub when: String,
    /// The place; empty for none.
    pub place: String,
    pub all_day: bool,
    /// Part of a series.
    pub repeats: bool,
    /// What a line under the title says of an event that was imported with something this does
    /// not do; empty for none.
    pub warning: String,
    /// What a screen reader says of the whole row.
    pub name: String,
}

/// What an import brought, in a line: "Importado: 2 novos, 1 atualizado, 3 ignorados".
pub fn import_text(report: &ImportReport) -> String {
    let counts = [
        (report.added, "{n} novo", "{n} novos"),
        (report.updated, "{n} atualizado", "{n} atualizados"),
        (report.ignored, "{n} ignorado", "{n} ignorados"),
        (
            report.unsupported_repeat,
            "{n} com repetição não suportada",
            "{n} com repetição não suportada",
        ),
    ];
    let parts: Vec<String> = counts
        .into_iter()
        .filter(|(count, ..)| *count > 0)
        .map(|(count, one, many)| ngettext(one, many, count as u32).replace("{n}", &count.to_string()))
        .collect();
    if parts.is_empty() {
        return if report.unchanged > 0 {
            gettext("Nada de novo: os eventos do arquivo já estavam aqui.")
        } else {
            gettext("O arquivo não tem eventos.")
        };
    }
    gettext("Importado: {counts}").replace("{counts}", &parts.join(", "))
}

/// The rows of `occurrences`, which are those of `day` already in the order the list wants
/// ([`crate::events::store::Store::on_day`]).
pub fn rows(occurrences: &[Occurrence], day: Date, clock: Clock) -> Vec<Row> {
    occurrences
        .iter()
        .map(|occurrence| row(occurrence, day, clock))
        .collect()
}

fn row(occurrence: &Occurrence, day: Date, clock: Clock) -> Row {
    let title = match one_line(&occurrence.title) {
        title if title.is_empty() => gettext("Sem título"),
        title => title,
    };
    let when = when(occurrence, day, clock);
    let place = one_line(&occurrence.location);
    let warning = if occurrence.repeat_unsupported {
        gettext("Repetição não suportada: só a primeira vez aparece.")
    } else if occurrence.zone_unknown {
        gettext("Fuso desconhecido: a hora é a deste computador.")
    } else {
        String::new()
    };
    let mut name = vec![when.clone(), title.clone()];
    if !place.is_empty() {
        name.push(place.clone());
    }
    if occurrence.repeats {
        name.push(gettext("repete"));
    }
    if !warning.is_empty() {
        name.push(warning.clone());
    }
    Row {
        id: occurrence.id.clone(),
        title,
        when,
        place,
        all_day: occurrence.all_day,
        repeats: occurrence.repeats,
        warning,
        name: name.join(", "),
    }
}

/// When the event is, on the day `day`: both times when it starts and ends on it, the one that
/// is on it when it goes over midnight, and the whole day when it goes through it.
fn when(occurrence: &Occurrence, day: Date, clock: Clock) -> String {
    if occurrence.all_day {
        return gettext("Dia inteiro");
    }
    let starts = occurrence.start.date == day;
    let ends = occurrence.last_day() == day
        || (occurrence.end.seconds_of_day() == 0 && occurrence.end.date == day.add_days(1));
    let time = |civil| clock_time(civil, clock);
    match (starts, ends) {
        (true, true) if occurrence.end == occurrence.start => time(occurrence.start),
        (true, true) => format!("{} – {}", time(occurrence.start), time(occurrence.end)),
        (true, false) => gettext("a partir de {time}").replace("{time}", &time(occurrence.start)),
        (false, true) => gettext("até {time}").replace("{time}", &time(occurrence.end)),
        (false, false) => gettext("Dia inteiro"),
    }
}
