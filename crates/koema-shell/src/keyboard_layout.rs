//! The Ilha's Widget of the keyboard layout: what it shows of the layouts Koema Comp tells
//! ([`crate::keyboard_and_monitors`]) and which one a click puts in force. Its view is
//! [`crate::zones::island_keyboard_layout`].

use crate::keyboard_and_monitors::Told;

/// What the Widget shows.
#[derive(Debug, PartialEq, Eq)]
pub struct Shown {
    /// The layout's code ("br"), with its variant ("us(intl)") when another layout has the same
    /// code, or its name when Koema Comp does not know the code.
    pub text: String,
    /// The layout's full name, as the keymap gives it.
    pub tooltip: String,
}

/// What the Widget shows of the layout in force; `None`, not shown, with fewer than two layouts
/// (nothing to switch to) or before Koema Comp told which is in force.
pub fn shown<O: PartialEq>(told: &Told<O>) -> Option<Shown> {
    let layouts = told.layouts();
    let layout = layouts.get(told.active_layout()?).filter(|_| layouts.len() > 1)?;
    let shared = layouts
        .iter()
        .filter(|other| other.layout == layout.layout)
        .count()
        > 1;
    let text = if layout.layout.is_empty() {
        layout.name.clone()
    } else if shared && !layout.variant.is_empty() {
        // as XKB writes a layout with its variant
        format!("{}({})", layout.layout, layout.variant)
    } else {
        layout.layout.clone()
    };
    Some(Shown {
        text,
        tooltip: layout.name.clone(),
    })
}

/// The index of the layout a click puts in force: the one after the layout in force, the first
/// after the last.
pub fn after_click<O: PartialEq>(told: &Told<O>) -> Option<usize> {
    (told.active_layout()? + 1).checked_rem(told.layouts().len())
}
