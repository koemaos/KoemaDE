//! The Energia page, in the Sistema group after Som: the battery and the power plan, which are
//! UPower's and power-profiles-daemon's (the view of its own, `src/energia_view.rs`, over
//! [`koema_shell::power`]), and the two times of `[idle]` in `koema-comp.toml`, which are options
//! like any other of the Painel (ADR 0008): the card for a time is a [`Setting`] here, drawn by
//! the one view, and searchable.

use std::path::Path;

use gettextrs::gettext;
use koema_config::koema_comp::KoemaComp;

use crate::{Control, File, Page, Setting};

pub const ID: &str = koema_shell::power::PAGE;
/// The key of the time until the session locks and the screen goes off.
pub const LOCK: &[&str] = &["idle", "lock_after"];
/// The key of the time until the computer suspends, on battery.
pub const SUSPEND: &[&str] = &["idle", "suspend_on_battery_after"];

/// The usual times of each, in seconds; 0 is "Nunca". The defaults of the file are among them.
const LOCK_STEPS: [i64; 8] = [0, 60, 120, 300, 600, 900, 1800, 3600];
const SUSPEND_STEPS: [i64; 6] = [0, 300, 600, 900, 1800, 3600];

pub fn page(dir: &Path) -> Page {
    let file = File::<KoemaComp>::read(dir);
    let idle = file.loaded.config.idle;
    let mut settings = vec![
        file.setting(
            LOCK,
            "system-lock-screen-symbolic",
            gettext("Bloquear e apagar a tela depois de"),
            gettext("Quanto tempo sem ninguém mexer até a sessão bloquear e a tela apagar, juntas."),
            Control::Seconds(choices(&LOCK_STEPS, i64::from(idle.lock_after))),
        ),
        file.setting(
            SUSPEND,
            "weather-clear-night-symbolic",
            gettext("Suspender na bateria depois de"),
            gettext(
                "Quanto tempo sem ninguém mexer até o computador suspender, só enquanto ele está na \
                 bateria: na tomada ele nunca suspende sozinho.",
            ),
            Control::Seconds(choices(&SUSPEND_STEPS, i64::from(idle.suspend_on_battery_after))),
        ),
    ];
    settings[0].section = Some(gettext("Quando ninguém mexe"));
    Page {
        id: ID,
        group: gettext("Sistema"),
        icon: "battery-full-symbolic",
        name: gettext("Energia"),
        about: gettext("A bateria, o plano de energia e quando a tela bloqueia ou o computador suspende."),
        settings,
        preview: None,
        tiling: None,
    }
}

/// The `steps` as choices, and `stored` too when it is none of them: a value of the file is
/// never lost from the list.
fn choices(steps: &[i64], stored: i64) -> Vec<(i64, String)> {
    let mut seconds = steps.to_vec();
    if !seconds.contains(&stored) {
        seconds.push(stored);
        seconds.sort_unstable();
    }
    seconds
        .into_iter()
        .map(|seconds| (seconds, time_text(seconds)))
        .collect()
}

/// `seconds` as "Nunca", "5 min", "1 h" or "1 h 30 min 30 s", exactly.
pub fn time_text(seconds: i64) -> String {
    if seconds <= 0 {
        return gettext("Nunca");
    }
    let (hours, minutes, rest) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    [(hours, "h"), (minutes, "min"), (rest, "s")]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, unit)| format!("{count} {unit}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `setting` is the time of suspending, which only a machine with a battery has.
pub fn is_suspend(setting: &Setting) -> bool {
    setting.path == SUSPEND
}
