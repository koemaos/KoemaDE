//! The night light (`[night_light]` of koema-comp.toml): the screen as Koema Comp draws it is multiplied
//! by a warm colour (see `TintElement` in [`crate::render`]; screenshots, thumbnails and screen
//! sharing are made from what is drawn before it, so they stay untinted). This module decides
//! how strong the tint is at a time of day, and wakes the compositor when that changes.

use std::time::Duration;

use koema_config::koema_comp::{NightLight, NightLightMode};
use smithay::reexports::calloop::{
    RegistrationToken,
    timer::{TimeoutAction, Timer},
};

use crate::State;

/// How long the tint takes to come in at `from` and to go out at `to`.
pub const FADE: f64 = 30.0;
const DAY: f64 = 86_400.0;
/// The most the timer sleeps in `schedule` mode: a suspend or a clock change moves the switch
/// times under it.
const LONGEST_SLEEP: f64 = 300.0;

/// How much of the tint is on, from 0 to 1, at `now` (seconds since local midnight), and
/// whether that is still changing: a fade is on.
pub fn strength(light: &NightLight, now: f64) -> (f64, bool) {
    match light.mode {
        NightLightMode::Off => (0.0, false),
        NightLightMode::On => (1.0, false),
        NightLightMode::Schedule => {
            let (from, to) = (f64::from(light.from) * 60.0, f64::from(light.to) * 60.0);
            let since = |time: f64| (now - time).rem_euclid(DAY);
            // `from` == `to` is no night at all
            let night = (to - from).rem_euclid(DAY);
            let (coming, going) = (since(from), since(to));
            if night == 0.0 {
                (0.0, false)
            } else if coming < night {
                ((coming / FADE).min(1.0), coming < FADE)
            } else if going < FADE {
                (1.0 - going / FADE, true)
            } else {
                (0.0, false)
            }
        }
    }
}

/// Seconds from `now` to the next `from` or `to`, the next time `strength` starts to change.
pub fn until_switch(light: &NightLight, now: f64) -> f64 {
    // strictly after `now`: at a switch time itself the next one is meant
    let until = |time: u16| match (f64::from(time) * 60.0 - now).rem_euclid(DAY) {
        0.0 => DAY,
        wait => wait,
    };
    until(light.from).min(until(light.to))
}

/// The colour a screen of `temperature` kelvin shows white as, each channel from 0 to 1 (Tanner
/// Helland's fit of the black body, relative to 6500 K, which is no change).
pub fn white_of(temperature: u32) -> [f32; 3] {
    fn raw(kelvin: f64) -> [f64; 3] {
        let t = kelvin / 100.0;
        let red = if t <= 66.0 {
            255.0
        } else {
            329.698_727_446 * (t - 60.0).powf(-0.133_204_759_2)
        };
        let green = if t <= 66.0 {
            99.470_802_586_1 * t.ln() - 161.119_568_166_1
        } else {
            288.122_169_528_3 * (t - 60.0).powf(-0.075_514_849_2)
        };
        let blue = if t >= 66.0 {
            255.0
        } else if t <= 19.0 {
            0.0
        } else {
            138.517_731_223_1 * (t - 10.0).ln() - 305.044_792_730_7
        };
        [red, green, blue].map(|c| c.clamp(0.0, 255.0))
    }
    let (white, warm) = (raw(6500.0), raw(f64::from(temperature)));
    std::array::from_fn(|i| (warm[i] / white[i]).min(1.0) as f32)
}

/// The local time of day, in seconds since midnight.
pub fn local_seconds() -> f64 {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs() as libc::time_t;
    // SAFETY: `tm` is plain data, and localtime_r only writes it
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&secs, &mut tm);
        tm
    };
    f64::from(tm.tm_hour * 3600 + tm.tm_min * 60 + tm.tm_sec) + f64::from(now.subsec_nanos()) / 1e9
}

impl State {
    /// The colour the screen is multiplied by now, and whether it is still changing; `None`
    /// without a tint.
    pub fn tint(&self) -> Option<([f32; 3], bool)> {
        let light = &self.config.night_light;
        let (strength, fading) = strength(light, (self.local_clock)());
        let white = white_of(light.temperature);
        (strength > 0.0).then(|| (white.map(|c| 1.0 - (1.0 - c) * strength as f32), fading))
    }

    /// Wakes the compositor at each switch time of a schedule, to draw the fade: arms the
    /// timer for the `[night_light]` in force, and only then.
    pub(crate) fn arm_night_light(&mut self) {
        let Some(handle) = self.loop_handle.clone() else {
            return;
        };
        if let Some(token) = self.night_light_timer.take() {
            handle.remove(token);
        }
        if self.config.night_light.mode != NightLightMode::Schedule {
            return;
        }
        let wake = |_, _: &mut (), state: &mut State| {
            state.redraw_queued = true;
            let light = &state.config.night_light;
            if light.mode != NightLightMode::Schedule {
                return TimeoutAction::Drop;
            }
            let wait = until_switch(light, (state.local_clock)()).clamp(0.001, LONGEST_SLEEP);
            TimeoutAction::ToDuration(Duration::from_secs_f64(wait))
        };
        let first = until_switch(&self.config.night_light, (self.local_clock)()).clamp(0.001, LONGEST_SLEEP);
        let token: Option<RegistrationToken> = handle
            .insert_source(Timer::from_duration(Duration::from_secs_f64(first)), wake)
            .ok();
        self.night_light_timer = token;
    }
}
