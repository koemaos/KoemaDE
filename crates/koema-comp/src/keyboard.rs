//! The keyboard's layouts: the keymap made from `[keyboard]`, and switching between its layouts.

use gettextrs::gettext;
use koema_config::koema_comp::Keyboard;
use smithay::input::keyboard::XkbConfig;

use crate::State;

/// A layout of the keymap: its XKB codes (layout and variant; `None` when Koema Comp does not
/// know them) and the name the keymap gives it.
pub(crate) type Layout = (Option<(String, String)>, String);

impl State {
    /// Compiles `keyboard`'s layouts and options into the keymap every app is sent. Empty ones
    /// are the `XKB_DEFAULT_*` variables'. A layout or variant xkb does not have keeps the keymap
    /// in force, and gives the reason; an option it does not know it leaves out.
    ///
    /// Turns Num Lock on if `[keyboard] numlock` asks for it, telling the app with the keyboard.
    /// Called when the session starts, when a new keymap is made and when the key is turned
    /// on; never otherwise, so that the user's own press of Num Lock stands. Nothing in the
    /// window mode, where the lock is the host session's.
    pub fn lock_numlock_as_configured(&mut self) {
        if !self.config.keyboard.numlock || self.window_mode {
            return;
        }
        let keyboard = self.keyboard();
        let mut modifiers = keyboard.modifier_state();
        if !modifiers.num_lock {
            // Smithay's way back from its modifiers to xkb's loses the layout in force
            let (_, layout) = self.layouts_in_force();
            modifiers.num_lock = true;
            keyboard.set_modifier_state(modifiers);
            keyboard.advertise_modifier_state(self);
            self.set_layout(layout as u32);
        }
    }

    /// A new keymap starts at the first layout, with Caps Lock off and Num Lock as
    /// `[keyboard] numlock` says.
    pub(crate) fn set_layouts(&mut self, keyboard: &Keyboard) -> Result<(), String> {
        let names = |name: fn(&koema_config::koema_comp::Layout) -> &str| {
            keyboard.layouts.iter().map(name).collect::<Vec<_>>().join(",")
        };
        let (layout, variant) = (names(|l| &l.layout), names(|l| &l.variant));
        let xkb = XkbConfig {
            layout: &layout,
            variant: &variant,
            options: (!keyboard.options.is_empty()).then(|| keyboard.options.join(",")),
            ..Default::default()
        };
        let made = self.keyboard().set_xkb_config(self, xkb);
        self.keymap_fell_back &= made.is_err();
        if made.is_ok() {
            self.lock_numlock_as_configured();
        }
        made.map_err(|_| {
            let asked: Vec<String> = keyboard
                .layouts
                .iter()
                .map(|l| match l.variant.as_str() {
                    "" => l.layout.clone(),
                    variant => format!("{}({variant})", l.layout),
                })
                .collect();
            format!(
                "{} {}",
                gettext("o XKB não tem um destes layouts ou variantes:"),
                asked.join(", ")
            )
        })
    }

    /// The keymap's layouts, in order, and the index of the one in force. Reading them tells no
    /// app anything.
    pub(crate) fn layouts_in_force(&mut self) -> (Vec<Layout>, usize) {
        let (names, active) = self.keyboard().with_xkb_state(self, |context| {
            let xkb = context.xkb().lock().unwrap();
            let names: Vec<String> = xkb.layouts().map(|l| xkb.layout_name(l).to_owned()).collect();
            (
                names,
                xkb.layouts().position(|l| l == xkb.active_layout()).unwrap_or(0),
            )
        });
        // the codes: the file's, else those of the `us` fallback, else the XKB variables'
        // xkbcommon compiled the keymap from; unknown when it took its own default
        let file = &self.config.keyboard.layouts;
        let var = |name| std::env::var(name).unwrap_or_default();
        let codes: Vec<(String, String)> = if !file.is_empty() {
            file.iter()
                .map(|l| (l.layout.clone(), l.variant.clone()))
                .collect()
        } else if self.keymap_fell_back {
            vec![("us".into(), String::new())]
        } else if var("XKB_DEFAULT_LAYOUT").is_empty() {
            Vec::new()
        } else {
            let (layouts, variants) = (var("XKB_DEFAULT_LAYOUT"), var("XKB_DEFAULT_VARIANT"));
            let mut variants = variants.split(',');
            layouts
                .split(',')
                .map(|layout| (layout.to_owned(), variants.next().unwrap_or_default().to_owned()))
                .collect()
        };
        let layouts = names
            .into_iter()
            .enumerate()
            .map(|(index, name)| (codes.get(index).cloned(), name))
            .collect();
        (layouts, active)
    }

    /// Puts the keymap's layout at `index` in force, telling the app with the keyboard; an
    /// index past the last layout changes nothing.
    pub(crate) fn set_layout(&mut self, index: u32) {
        self.keyboard().with_xkb_state(self, |mut context| {
            // xkb would wrap an index past the last layout round to another one
            let count = context.xkb().lock().unwrap().layouts().count();
            if (index as usize) < count {
                context.set_layout(smithay::input::keyboard::Layout(index));
            }
        });
    }

    /// The action that switches to the keymap's next layout, back to the first after the last;
    /// the app with the keyboard is told the layout in force.
    pub fn switch_layout(&mut self) {
        self.keyboard()
            .with_xkb_state(self, |mut xkb| xkb.cycle_next_layout());
    }
}
