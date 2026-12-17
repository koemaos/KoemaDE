//! The next event: near enough to show, and when to ask again.

use koema_config::shell::Clock;
use koema_shell::{
    calendar::{
        source::day_of,
        upcoming::{HORIZON, line, shown, upcoming, wake_at},
    },
    events::next::Next,
};

use crate::{at, date, sao_paulo, store};

const TOMORROW: &str = "SUMMARY:Dentista\nDTSTART;TZID=America/Sao_Paulo:20261214T150000\nDTEND;TZID=America/Sao_Paulo:20261214T160000";

fn next_of(events: &[&str], now: &glib::DateTime) -> Option<Next> {
    store(events).next(now, Clock::Hours24)
}

#[test]
fn an_event_shows_from_a_day_before_it_starts() {
    let zone = sao_paulo();
    // the dentist is tomorrow at 15:00
    let before = at(&zone, 2026, 12, 13, 14, 59);
    let next = next_of(&[TOMORROW], &before);
    assert!(
        upcoming(next.as_ref(), before.to_unix(), day_of(&before)).is_none(),
        "24 h and a minute away"
    );
    let on_the_dot = at(&zone, 2026, 12, 13, 15, 0);
    let next = next_of(&[TOMORROW], &on_the_dot);
    assert!(
        upcoming(next.as_ref(), on_the_dot.to_unix(), day_of(&on_the_dot)).is_none(),
        "exactly the horizon away is not shown yet"
    );
    let after = at(&zone, 2026, 12, 13, 15, 1);
    let next = next_of(&[TOMORROW], &after);
    let shown = upcoming(next.as_ref(), after.to_unix(), day_of(&after)).expect("23 h 59 min away");
    assert_eq!(shown.text, "Dentista amanhã às 15:00");
    assert_eq!(shown.day, date(2026, 12, 14));
}

#[test]
fn an_event_shows_while_it_goes_on_and_leads_to_today_when_it_started_before() {
    let zone = sao_paulo();
    let trip = "SUMMARY:Viagem\nDTSTART;VALUE=DATE:20261211\nDTEND;VALUE=DATE:20261216";
    let now = at(&zone, 2026, 12, 13, 10, 0);
    let next = next_of(&[trip], &now);
    let shown = upcoming(next.as_ref(), now.to_unix(), day_of(&now)).expect("it is going on");
    assert_eq!(shown.text, "Viagem hoje");
    assert_eq!(shown.day, date(2026, 12, 13), "today, not the day it started");
}

#[test]
fn an_event_days_away_does_not_show_and_none_shows_nothing() {
    let zone = sao_paulo();
    let now = at(&zone, 2026, 12, 13, 10, 0);
    let far = "SUMMARY:Casamento\nDTSTART;TZID=America/Sao_Paulo:20261220T150000\nDTEND;TZID=America/Sao_Paulo:20261220T230000";
    let next = next_of(&[far], &now);
    assert!(next.is_some(), "the model finds it");
    assert!(upcoming(next.as_ref(), now.to_unix(), day_of(&now)).is_none());
    assert!(upcoming(None, now.to_unix(), day_of(&now)).is_none());
    assert_eq!(wake_at(None, now.to_unix()), None);
}

#[test]
fn it_is_asked_again_when_the_event_comes_inside_the_horizon() {
    let zone = sao_paulo();
    let now = at(&zone, 2026, 12, 13, 10, 0);
    let next = next_of(&[TOMORROW], &now).unwrap();
    let start = next.occurrence.start_unix;
    // tomorrow's 15:00 minus a day: today at 15:00, long before the model's own answer changes
    let wake = wake_at(Some(&next), now.to_unix()).unwrap();
    assert_eq!(wake, start - HORIZON);
    assert_eq!(wake, at(&zone, 2026, 12, 13, 15, 0).to_unix());
    assert!(wake < next.changes_at);
}

#[test]
fn inside_the_horizon_it_is_asked_again_when_the_model_says() {
    let zone = sao_paulo();
    let now = at(&zone, 2026, 12, 13, 16, 0);
    let next = next_of(&[TOMORROW], &now).unwrap();
    assert_eq!(wake_at(Some(&next), now.to_unix()), Some(next.changes_at));
}

#[test]
fn what_the_widget_the_clock_and_the_painel_say() {
    let zone = sao_paulo();
    let now = at(&zone, 2026, 12, 13, 16, 0);
    let next = next_of(&[TOMORROW], &now);
    let upcoming = upcoming(next.as_ref(), now.to_unix(), day_of(&now));
    let widget = shown(date(2026, 12, 13), upcoming.as_ref());
    assert_eq!(widget.date, "Sun, 13 Dec");
    assert_eq!(widget.event.as_deref(), Some("Dentista amanhã às 15:00"));
    assert_eq!(
        widget.tooltip,
        "Sunday, 13 de December de 2026\nA seguir: Dentista amanhã às 15:00"
    );
    let quiet = shown(date(2026, 12, 13), None);
    assert_eq!(quiet.event, None);
    assert_eq!(quiet.tooltip, "Sunday, 13 de December de 2026");
    assert_eq!(line(&upcoming.unwrap()), "A seguir: Dentista amanhã às 15:00");
}
