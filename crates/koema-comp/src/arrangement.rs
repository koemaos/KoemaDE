//! The arrangement of monitors from `koema-comp.toml`: for each set of monitors, where each one is,
//! its mode, its scale and whether it is on. Every decision is made here, from what the mode's
//! glue says is plugged in; the real session's glue (`tty.rs`) only does what
//! [`State::wanted_mode`] says.

use gettextrs::gettext;
use koema_config::{
    FileError, Model as _,
    koema_comp::{self, Arrangement, MonitorId},
};
use smithay::{
    output::{Mode, Output, PhysicalProperties, Scale},
    utils::{Logical, Point, Rectangle, Transform},
};

use crate::{State, scale};

/// A monitor plugged in, on or off, as the real session's glue found it on its connector.
#[derive(Debug, Clone)]
pub struct Connected {
    /// The connector's name (`DP-1`), the name of its monitor once it is on.
    pub name: String,
    pub properties: PhysicalProperties,
    /// Every mode it offers.
    pub modes: Vec<Mode>,
    /// The index in `modes` of the one it is on in when the file says none ([`fastest`]).
    pub preferred: usize,
}

impl Connected {
    pub fn id(&self) -> MonitorId {
        id_of(&self.name, &self.properties)
    }
}

fn id_of(name: &str, properties: &PhysicalProperties) -> MonitorId {
    MonitorId::new(
        name,
        &properties.make,
        &properties.model,
        &properties.serial_number,
    )
}

/// How the user tells `output` apart (see [`MonitorId::new`]).
pub fn monitor_id(output: &Output) -> MonitorId {
    id_of(&output.name(), &output.physical_properties())
}

/// The index in `modes` of the fastest one with the size of the monitor's `own`, the one a monitor is on in when the
/// file says none: many fast monitors say their own mode is the one at 60 Hz, for the old boards. The `own` one when no
/// other is at least 1 Hz faster (59.94 and 60 are the same rate to who looks).
pub fn fastest(modes: &[Mode], own: usize) -> usize {
    let Some(own_mode) = modes.get(own) else {
        return own;
    };
    modes
        .iter()
        .enumerate()
        .filter(|(_, mode)| mode.size == own_mode.size && mode.refresh >= own_mode.refresh + 1000)
        .max_by_key(|(_, mode)| mode.refresh)
        .map_or(own, |(index, _)| index)
}

/// The index in `modes` of the one `wanted` asks for: the same size and the nearest refresh
/// rate, at most half a hertz away, or the first of that size when it names no refresh rate;
/// the `preferred` one when it asks for none. `None` when the monitor offers no such mode.
// shortcut: an interlaced mode is not told from a progressive one of the same size and rate (Smithay's
// Mode has no flags); the first one listed wins, which is the preferred one on the monitors seen so far
pub fn pick_mode(modes: &[Mode], wanted: Option<koema_comp::Mode>, preferred: usize) -> Option<usize> {
    let Some(wanted) = wanted else {
        return Some(preferred);
    };
    let distance = |mode: &Mode| wanted.refresh.map_or(0, |refresh| (mode.refresh - refresh).abs());
    modes
        .iter()
        .enumerate()
        .filter(|(_, mode)| mode.size == (wanted.width, wanted.height).into() && distance(mode) <= 500)
        .min_by_key(|(_, mode)| distance(mode))
        .map(|(index, _)| index)
}

/// What Koema Comp knows of a monitor of the set plugged in now.
pub(crate) struct Present {
    pub(crate) name: String,
    pub(crate) id: MonitorId,
    pub(crate) properties: PhysicalProperties,
    pub(crate) modes: Vec<Mode>,
    pub(crate) preferred: usize,
}

impl State {
    /// The monitors plugged in now: the connected ones the glue lists, on or off, and the
    /// registered ones it does not list (all of them in the window mode and with no screen).
    pub(crate) fn present(&self) -> Vec<Present> {
        let mut present: Vec<Present> = self
            .connected
            .iter()
            .map(|connected| Present {
                name: connected.name.clone(),
                id: connected.id(),
                properties: connected.properties.clone(),
                modes: connected.modes.clone(),
                preferred: connected.preferred,
            })
            .collect();
        for output in self.space.outputs().chain(&self.mirrors) {
            if !present.iter().any(|monitor| monitor.name == output.name()) {
                present.push(Present {
                    name: output.name(),
                    id: monitor_id(output),
                    properties: output.physical_properties(),
                    modes: output.current_mode().into_iter().collect(),
                    preferred: 0,
                });
            }
        }
        present
    }

    /// The file's arrangement of the monitors plugged in now, if it has one; or, when they
    /// cannot show it, the line of its entry and why: a mode a monitor does not offer, or
    /// monitors that overlap. In the window mode only its scales apply, so it is never wrong.
    pub(crate) fn arrangement_in_force(&self) -> Result<Option<&Arrangement>, (Option<usize>, String)> {
        let present = self.present();
        let ids: Vec<MonitorId> = present.iter().map(|monitor| monitor.id.clone()).collect();
        let Some(arrangement) = self.config.arrangement_of(&ids) else {
            return Ok(None);
        };
        if self.window_mode {
            return Ok(Some(arrangement));
        }
        let mut areas: Vec<(&str, Rectangle<i32, Logical>)> = Vec::new();
        for monitor in &present {
            let configured = arrangement
                .monitor(&monitor.id)
                .expect("the arrangement of this set");
            if !configured.enabled {
                continue;
            }
            let Some(index) = pick_mode(&monitor.modes, configured.mode, monitor.preferred) else {
                let mode = configured.mode.expect("only a mode asked for can be missing");
                let size = format!("{}x{}", mode.width, mode.height);
                let wanted = match mode.refresh {
                    Some(refresh) => format!("{size} a {:.3} Hz", f64::from(refresh) / 1000.0),
                    None => size,
                };
                let reason = gettext("o monitor {monitor} não oferece o modo {mode}")
                    .replace("{monitor}", &monitor.name)
                    .replace("{mode}", &wanted);
                return Err((arrangement.line, reason));
            };
            // a mirror has no place: it is lit, but not in the layout
            if configured.mirror.is_some() {
                continue;
            }
            let mode = monitor.modes[index].size;
            let size = koema_comp::turned((mode.w, mode.h), configured.rotation);
            let scale = self
                .chosen_scales
                .get(&monitor.name)
                .copied()
                .or(configured.scale)
                .unwrap_or_else(|| scale::automatic(monitor.properties.size, mode));
            let (width, height) = koema_comp::logical_size(size.0, size.1, scale);
            let area = Rectangle::new((configured.x, configured.y).into(), (width, height).into());
            if let Some((other, _)) = areas.iter().find(|(_, other)| other.overlaps(area)) {
                let reason = gettext("os monitores {monitor} e {other} se sobrepõem")
                    .replace("{monitor}", &monitor.name)
                    .replace("{other}", other);
                return Err((arrangement.line, reason));
            }
            areas.push((&monitor.name, area));
        }
        Ok(Some(arrangement))
    }

    /// The file's arrangement in force, for `output`'s monitor.
    fn arranged(&self, output: &Output) -> Option<&koema_comp::Monitor> {
        self.arrangement_in_force().ok()??.monitor(&monitor_id(output))
    }

    /// The monitor `output` shows the picture of, if the file's arrangement for the set plugged
    /// in now says it mirrors one. Never in the window mode, whose monitors are slices of a
    /// window. The source may not be lit yet; see [`mirror_source`](Self::mirror_source).
    pub(crate) fn mirrored_id(&self, output: &Output) -> Option<MonitorId> {
        if self.window_mode {
            return None;
        }
        self.arranged(output)?.mirror.clone()
    }

    /// Whether the file's arrangement for the set plugged in now makes the connected monitor
    /// `name` mirror another.
    pub(crate) fn mirrors_another(&self, name: &str) -> bool {
        let id = self
            .connected
            .iter()
            .find(|connected| connected.name == name)
            .map(Connected::id);
        let arrangement = self.arrangement_in_force().ok().flatten();
        let monitor = arrangement
            .zip(id)
            .and_then(|(arrangement, id)| arrangement.monitor(&id));
        monitor.is_some_and(|monitor| monitor.enabled && monitor.mirror.is_some())
    }

    /// The monitor in the layout whose picture the mirror `output` shows; `None` for a monitor
    /// that is not a mirror, or while its source is not lit.
    pub(crate) fn mirror_source(&self, output: &Output) -> Option<Output> {
        let id = self.mirrored_id(output)?;
        self.space
            .outputs()
            .find(|source| monitor_id(source) == id)
            .cloned()
    }

    /// The scale `output` must have: the one `--scale` chose for its name, else the file's for
    /// the set plugged in now, else the one its size and mode call for. A mirror's is 1: its
    /// frame is the source's picture, sized in pixels.
    pub(crate) fn scale_for(&self, output: &Output) -> f64 {
        if self.mirrors.contains(output) {
            return 1.0;
        }
        self.chosen_scales
            .get(&output.name())
            .copied()
            .or_else(|| self.arranged(output)?.scale)
            .unwrap_or_else(|| {
                let mode = output.current_mode().map(|mode| mode.size).unwrap_or_default();
                scale::automatic(output.physical_properties().size, mode)
            })
    }

    /// The transform `output` must have: the file's `rotation` for the set plugged in now; with
    /// none, normal if the file turned it before and else the one it has (a mode's glue may
    /// give a monitor its own). In the window mode, whose monitors are slices of a window, the
    /// one it has.
    // wl_output transforms turn the surface counter-clockwise and `rotation` is what the user
    // sees turn, clockwise, so a quarter turn is the other quarter
    pub(crate) fn transform_for(&self, output: &Output) -> Transform {
        if self.window_mode {
            return output.current_transform();
        }
        match self.arranged(output).map(|monitor| monitor.rotation) {
            Some(90) => Transform::_270,
            Some(180) => Transform::_180,
            Some(270) => Transform::_90,
            Some(_) => Transform::Normal,
            None if self.file_rotated.contains(&output.name()) => Transform::Normal,
            None => output.current_transform(),
        }
    }

    /// Gives each monitor whose scale or rotation must change the one it must have: after the
    /// file or the set of monitors changed.
    pub(crate) fn refresh_scales(&mut self) {
        let outputs: Vec<Output> = self.space.outputs().chain(&self.mirrors).cloned().collect();
        for output in outputs {
            let scale = self.scale_for(&output);
            let transform = self.transform_for(&output);
            if transform == Transform::Normal {
                self.file_rotated.remove(&output.name());
            } else if self.arranged(&output).is_some() {
                self.file_rotated.insert(output.name());
            }
            if output.current_scale().fractional_scale() == scale && output.current_transform() == transform {
                continue;
            }
            if self.mirrors.contains(&output) {
                // in no layout: nothing moves with it
                output.change_current_state(None, Some(transform), Some(Scale::Fractional(scale)), None);
                self.redraw_queued = true;
            } else {
                self.set_output_scale_and_transform(&output, scale, transform);
            }
        }
    }

    /// Where the file puts `output` in the space, if it has an arrangement in force for the
    /// monitors plugged in now: the whole arrangement moved so that its leftmost and topmost
    /// monitors on are at 0. Never in the window mode, whose monitors are slices of a window.
    pub(crate) fn configured_location(&self, output: &Output) -> Option<Point<i32, Logical>> {
        if self.window_mode {
            return None;
        }
        let arrangement = self.arrangement_in_force().ok()??;
        let on = (arrangement.monitors.iter()).filter(|monitor| monitor.enabled && monitor.mirror.is_none());
        let left = on.clone().map(|monitor| monitor.x).min()?;
        let top = on.map(|monitor| monitor.y).min()?;
        let monitor = arrangement.monitor(&monitor_id(output))?;
        // one that mirrors a monitor not lit is a monitor of its own with no place in the file
        if monitor.mirror.is_some() {
            return None;
        }
        Some((monitor.x - left, monitor.y - top).into())
    }

    /// The mode the connected monitor `name` must be in, as an index in its modes; `None` when
    /// it must be off, or offers no mode to be on in. The real session's glue turns monitors on and off and changes their modes
    /// to match, after every scan and every change of the file.
    pub fn wanted_mode(&self, name: &str) -> Option<usize> {
        let connected = self.connected.iter().find(|connected| connected.name == name)?;
        let index = match self
            .arrangement_in_force()
            .ok()
            .flatten()
            .and_then(|arrangement| arrangement.monitor(&connected.id()))
        {
            Some(monitor) if !monitor.enabled => None,
            Some(monitor) => pick_mode(&connected.modes, monitor.mode, connected.preferred),
            None => Some(connected.preferred),
        };
        // a monitor that offers no mode stays off
        index.filter(|&index| index < connected.modes.len())
    }

    /// The glue found the monitors `connected` plugged in, on or off: the set may be another,
    /// with an arrangement of its own. The glue then calls [`wanted_mode`](Self::wanted_mode).
    pub fn set_connected(&mut self, connected: Vec<Connected>) {
        // how to name each monitor plugged in since in the file
        for monitor in &connected {
            if !self.connected.iter().any(|known| known.id() == monitor.id()) {
                let id = match monitor.id() {
                    MonitorId::Edid { make, model, serial } => {
                        format!("make = {make:?}, model = {model:?}, serial = {serial:?}")
                    }
                    MonitorId::Connector(connector) => format!("connector = {connector:?}"),
                };
                eprintln!(
                    "{}",
                    gettext("Koema Comp: monitor {monitor}, no koema-comp.toml: {id}")
                        .replace("{monitor}", &monitor.name)
                        .replace("{id}", &id)
                );
            }
        }
        self.connected = connected;
        self.apply_arrangement();
    }

    /// Lays the monitors out and scales them as the file and the set plugged in now say.
    pub(crate) fn apply_arrangement(&mut self) {
        let focused = self.active_window();
        let mirrors_changed = self.sync_mirrors();
        let owners = self.window_owners();
        self.arrange_outputs(owners);
        self.refresh_scales();
        self.check_arrangement();
        // the layouts' rectangles are in the space, where the monitors moved
        self.arrange_tiled();
        if mirrors_changed {
            self.settle_focus_and_pointer(focused);
        }
        self.arrangement_changed = true;
    }

    /// Keeps in [`State::config_errors`], and prints once, why the file's arrangement for the
    /// monitors plugged in now cannot be shown, while it cannot: the monitors are then side by
    /// side. Called whenever the file or the set of monitors changes.
    pub(crate) fn check_arrangement(&mut self) {
        let error = self.arrangement_in_force().err().map(|(line, reason)| FileError {
            file: koema_config::file_in(&self.config_dir, koema_comp::KoemaComp::FILE),
            line,
            reason: format!("arrangement: {reason}"),
        });
        if error == self.arrangement_error {
            return;
        }
        if let Some(old) = self.arrangement_error.take() {
            self.config_errors.retain(|error| *error != old);
        }
        if let Some(error) = &error {
            eprintln!("{} {error}", gettext("Koema Comp: erro de configuração:"));
            self.config_errors.push(error.clone());
        }
        self.arrangement_error = error;
    }
}
