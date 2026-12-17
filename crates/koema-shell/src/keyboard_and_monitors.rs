//! What Koema Comp tells of the keyboard and of the monitors, through `koema_shell_v1` version 4:
//! the keyboard's layouts, the one in force, and each monitor's serial number, by which the
//! shell tells a monitor apart as `koema-comp.toml` does. Fed by the real source in
//! `src/koema_comp/`; generic over a monitor's handle (a `wl_output` there) so the tests feed it
//! plain values.

use koema_config::koema_comp::MonitorId;

/// One layout of the keyboard's keymap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyboardLayout {
    /// XKB's codes ("br", "abnt2"): `variant` is empty for a layout's own, and both are empty
    /// when Koema Comp does not know them.
    pub layout: String,
    pub variant: String,
    /// The readable name the keymap gives it, in English ("Portuguese (Brazil)").
    pub name: String,
}

/// What Koema Comp told, as of the events received.
#[derive(Debug)]
pub struct Told<O> {
    layouts: Vec<KeyboardLayout>,
    /// The list Koema Comp is telling, until it is whole.
    being_told: Vec<KeyboardLayout>,
    active: Option<usize>,
    serials: Vec<(O, String)>,
    changed: bool,
}

impl<O> Default for Told<O> {
    fn default() -> Self {
        Self {
            layouts: Vec::new(),
            being_told: Vec::new(),
            active: None,
            serials: Vec::new(),
            changed: false,
        }
    }
}

impl<O: PartialEq> Told<O> {
    /// `keyboard_layout`: one more layout of the list being told.
    pub fn keyboard_layout(&mut self, layout: KeyboardLayout) {
        self.being_told.push(layout);
    }

    /// `keyboard_layouts_done`: the list told is whole, in place of the one before.
    pub fn keyboard_layouts_done(&mut self) {
        let layouts = std::mem::take(&mut self.being_told);
        self.changed |= layouts != self.layouts;
        self.layouts = layouts;
    }

    /// `active_keyboard_layout`.
    pub fn active_keyboard_layout(&mut self, index: u32) {
        let index = Some(index as usize);
        self.changed |= index != self.active;
        self.active = index;
    }

    /// `output_serial`.
    // shortcut: the serials of unplugged monitors stay, a few bytes each; forget them if a
    // session ever sees thousands of hotplugs
    pub fn output_serial(&mut self, output: O, serial: String) {
        match self.serials.iter_mut().find(|(o, _)| *o == output) {
            Some((_, told)) if *told == serial => {}
            Some((_, told)) => {
                *told = serial;
                self.changed = true;
            }
            None => {
                self.serials.push((output, serial));
                self.changed = true;
            }
        }
    }

    /// The keyboard's layouts, in order, as of Koema Comp's last whole list: none before it, or
    /// from a Koema Comp that does not tell them.
    pub fn layouts(&self) -> &[KeyboardLayout] {
        &self.layouts
    }

    /// The index in [`layouts`](Self::layouts) of the one in force; `None` before Koema Comp told it.
    pub fn active_layout(&self) -> Option<usize> {
        self.active
    }

    /// The serial number `output`'s monitor gives, empty for none; `None` until Koema Comp told it.
    pub fn serial(&self, output: &O) -> Option<&str> {
        let told = self.serials.iter().find(|(o, _)| o == output);
        told.map(|(_, serial)| serial.as_str())
    }

    /// The monitor on `output`, as `koema-comp.toml` names it ([`MonitorId::new`]), from what its
    /// `wl_output` tells (its name, the connector, its make and its model) and its serial;
    /// `None` until Koema Comp told the serial, as a monitor told apart by its connector in the
    /// meantime could be the wrong one.
    pub fn monitor_id(&self, output: &O, connector: &str, make: &str, model: &str) -> Option<MonitorId> {
        let serial = self.serial(output)?;
        Some(MonitorId::new(connector, make, model, serial))
    }

    /// Whether the layouts, the one in force or a serial changed since this was last asked.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }
}
