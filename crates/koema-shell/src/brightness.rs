//! The brightness of a screen the system itself dims, a notebook's: what the kernel says of
//! it under `/sys/class/backlight`, and what the row of the Ajustes rápidos shows and asks.
//! [`system`] reads the folder and asks logind for a change.
//!
//! None of this was seen on a real notebook: the machine it was written on has no such screen.

pub mod ddc;
pub mod night;
pub mod system;
pub mod view;
pub mod widget;

use gettextrs::gettext;

/// The least the slider asks for, in percent: never so dark that the screen cannot be read to
/// turn it up again.
pub const MIN_PERCENT: u32 = 5;

/// A screen's backlight, in the kernel's own steps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backlight {
    /// The kernel's name for it, which logind is told.
    pub name: String,
    pub value: u32,
    /// Never 0.
    pub max: u32,
}

/// The backlight `name` whose files say `brightness` and `max_brightness`; `None` for what is no
/// number, a maximum of 0, or a value above the maximum.
pub fn backlight(name: &str, brightness: &str, max_brightness: &str) -> Option<Backlight> {
    let value = brightness.trim().parse::<u32>().ok()?;
    let max = max_brightness.trim().parse::<u32>().ok()?;
    (max > 0 && value <= max).then(|| Backlight {
        name: name.to_owned(),
        value,
        max,
    })
}

/// Where a kind of backlight comes when a screen has several, the least first: the kernel's
/// rule is firmware before platform before raw.
pub fn rank(kind: &str) -> u8 {
    match kind.trim() {
        "firmware" => 0,
        "platform" => 1,
        "raw" => 2,
        _ => 3,
    }
}

/// The value, in percent.
pub fn percent(backlight: &Backlight) -> u32 {
    ((u64::from(backlight.value) * 100 + u64::from(backlight.max) / 2) / u64::from(backlight.max)) as u32
}

/// The step that `percent` of `max` is, the nearest.
fn step(max: u32, percent: f64) -> u32 {
    let percent = percent.clamp(0.0, 100.0);
    ((f64::from(max) * percent / 100.0).round() as u64).min(u64::from(max)) as u32
}

/// The least step ever asked for: [`MIN_PERCENT`] of `max`, rounded up, and never 0.
pub fn floor(max: u32) -> u32 {
    ((u64::from(max) * u64::from(MIN_PERCENT)).div_ceil(100) as u32).max(1)
}

/// Whether a slider at `position`, in percent, already stands for the backlight's value: one
/// of few steps is then left where the finger put it.
pub fn stands_for(backlight: &Backlight, position: f64) -> bool {
    step(backlight.max, position) == backlight.value
}

/// The step to ask for when the slider is moved to `position`, in percent: never below the
/// floor, and nothing when the backlight is there already.
pub fn slid(backlight: &Backlight, position: f64) -> Option<u32> {
    let step = step(backlight.max, position).max(floor(backlight.max));
    (step != backlight.value).then_some(step)
}

/// The step a brightness key asks for, from `value`: 5% of `max` (one step at least) more or
/// less, never below the floor. `None` where it already is.
pub fn keyed(backlight: &Backlight, value: u32, up: bool) -> Option<u32> {
    let by = step(backlight.max, f64::from(MIN_PERCENT)).max(1);
    let asked = match up {
        true => value.saturating_add(by).min(backlight.max),
        false => value.saturating_sub(by).max(floor(backlight.max)),
    };
    (asked != value).then_some(asked)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub percent: u32,
    /// "40%".
    pub text: String,
    /// Whether the slider takes the finger; if not, `why`.
    pub enabled: bool,
    pub why: String,
}

/// What the row shows. `service`: whether logind is there; `refused`: whether it refused the
/// last change, which it does for a session that is not the one in front, among other things.
pub fn shown(backlight: &Backlight, service: bool, refused: bool) -> Shown {
    let percent = percent(backlight);
    let why = match (service, refused) {
        (false, _) => gettext("O serviço de sessão (logind) não está rodando"),
        (true, true) => gettext("O sistema não deixou mudar o brilho desta tela"),
        (true, false) => String::new(),
    };
    Shown {
        percent,
        text: format!("{percent}%"),
        enabled: why.is_empty(),
        why,
    }
}
