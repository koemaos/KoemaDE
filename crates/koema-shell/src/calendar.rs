//! What the Painel do calendário shows and does, with no window: the month, the list of a day,
//! the form of an event, the next event, and the one source every place that shows the calendar
//! shares. The events themselves are [`crate::events`]'s. Every question that depends on the
//! time takes it, so the tests choose the day, the zone and the first day of the week.
//!
//! The Painel is one component, opened by the clock of the Barra de Tarefas and by the Widget of
//! the Ilha; the GTK view of it, in the Koema Shell, draws what these modules decide.

pub mod agenda;
pub mod fields;
pub mod form;
pub mod month;
pub mod reminders;
pub mod source;
pub mod upcoming;
pub mod words;
