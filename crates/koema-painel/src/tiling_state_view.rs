//! The top of the Tiling page: the switch of the Tiling of the Área de Trabalho the user is on,
//! with the keys that also turn it, and under it the layouts, as small cards. What they show is
//! what Koema Comp says, followed live from its channel, so a change by the shortcut, by the Ilha's
//! Widget or by going to another Área is seen as it happens; what is done here is asked of Koema Comp
//! at once. Outside Koema Comp the two lines are dimmed, with why.
use crate::layout;
use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_config::koema_comp::{CustomLayout, KoemaComp, read_tiling_layouts};
use koema_painel::tiling_live::{self, Follow};
use koema_shell::{
    layout_picker::{self, Picker},
    tiling_words,
};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    io::Read,
    os::fd::AsRawFd,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};
/// How many times Koema Comp is asked again, a second apart, once it did not answer.
const RETRIES: u8 = 30;
/// How long what the user asked for is waited for before the lines show what Koema Comp says.
const ASKED: Duration = Duration::from_millis(400);
/// What the two lines need to keep up with Koema Comp.
struct State {
    /// The channel's socket; none outside Koema Comp.
    socket: Option<PathBuf>,
    dir: PathBuf,
    switch: gtk::Switch,
    picker: Picker,
    /// Each line's root, the description to say what it is, and the sentence that says why it is
    /// dimmed.
    lines: [(gtk::Box, gtk::Label, gtk::Label); 2],
    /// What the channel last said; none while it is not there.
    follow: RefCell<Option<Follow>>,
    stream: RefCell<Option<UnixStream>>,
    source: RefCell<Option<glib::SourceId>>,
    /// What was read and is not a whole line yet.
    pending: RefCell<Vec<u8>>,
    /// Set while the lines are moved to what Koema Comp said, which asks for nothing.
    showing: Cell<bool>,
    custom: RefCell<Vec<Arc<CustomLayout>>>,
    default_layout: RefCell<String>,
    keys: RefCell<Option<String>>,
    retries: Cell<u8>,
}
/// Puts the two lines on `column`, right after `after` (the preview), if it has one, else first.
pub fn attach(column: &gtk::Box, after: Option<&gtk::Widget>, dir: &Path) {
    let (section, group) = layout::section(&gettext("Esta Área de Trabalho"));
    let name = gettext("Tiling nesta Área de Trabalho");
    let switch_line = layout::line(Some("view-grid-symbolic"), &name, "");
    let switch = gtk::Switch::builder().valign(gtk::Align::Center).build();
    switch.update_property(&[gtk::accessible::Property::Label(&name)]);
    switch_line.end.append(&switch);
    let layout_line = layout::line(
        Some("view-dual-symbolic"),
        &gettext("Layout"),
        &gettext("Como as janelas se arrumam nesta Área de Trabalho."),
    );
    let state = Rc::new_cyclic(|weak: &std::rc::Weak<State>| {
        let chosen = weak.clone();
        let picker = Picker::new(move |name| {
            if let Some(state) = chosen.upgrade() {
                state.choose(name);
            }
        });
        let why = |line: &layout::Line| {
            let why = gtk::Label::builder()
                .xalign(0.0)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .visible(false)
                .build();
            why.add_css_class("card-why");
            line.text.append(&why);
            why
        };
        State {
            socket: koema_config::compositor_socket().map(PathBuf::from),
            dir: dir.to_owned(),
            switch: switch.clone(),
            picker,
            lines: [
                (
                    switch_line.root.clone(),
                    switch_line.description.clone(),
                    why(&switch_line),
                ),
                (
                    layout_line.root.clone(),
                    layout_line.description.clone(),
                    why(&layout_line),
                ),
            ],
            follow: RefCell::default(),
            stream: RefCell::default(),
            source: RefCell::default(),
            pending: RefCell::default(),
            showing: Cell::new(false),
            custom: RefCell::default(),
            default_layout: RefCell::default(),
            keys: RefCell::default(),
            retries: Cell::new(0),
        }
    });
    layout_line.strip.append(state.picker.widget());
    layout_line.strip.set_visible(true);
    group.append(&switch_line.root);
    group.append(&layout_line.root);
    column.insert_child_after(&section, after);
    // the whole line is the switch's
    let click = gtk::GestureClick::new();
    let weak = switch.downgrade();
    click.connect_released(move |_, _, _, _| {
        if let Some(switch) = weak.upgrade().filter(|switch| switch.is_sensitive()) {
            switch.set_active(!switch.is_active());
        }
    });
    switch_line.root.add_controller(click);
    let weak = Rc::downgrade(&state);
    switch.connect_active_notify(move |switch| {
        if let Some(state) = weak.upgrade() {
            state.turn(switch.is_active());
        }
    });
    state.read_files();
    state.reconnect();
    state.show();
    // the files the lines read, followed: the keys of the shortcut and the folder of layouts
    let monitors: Vec<gio::FileMonitor> = [dir.to_owned(), dir.join(koema_config::koema_comp::LAYOUTS)]
        .iter()
        .filter(|path| path.is_dir())
        .filter_map(|path| {
            gio::File::for_path(path)
                .monitor_directory(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>)
                .ok()
        })
        .collect();
    for monitor in &monitors {
        let weak = Rc::downgrade(&state);
        monitor.connect_changed(move |_, _, _, _| {
            // read once the save settles, as the Painel's other pages are
            let weak = weak.clone();
            glib::timeout_add_local_once(koema_config::SAVE_SETTLE, move || {
                if let Some(state) = weak.upgrade() {
                    state.read_files();
                    state.show();
                }
            });
        });
    }
    // the lines live as long as the window: their handlers hold them weakly
    column.connect_destroy(move |_| {
        let _ = (&state, &monitors);
    });
}
impl State {
    /// What the files say that the lines show: the keys, the layouts of `layouts/` and the layout
    /// of an Área that never had one.
    fn read_files(&self) {
        let modifier = koema_painel::shortcuts::session();
        *self.keys.borrow_mut() = tiling_words::toggle_keys(&self.dir, modifier);
        *self.custom.borrow_mut() = read_tiling_layouts(&self.dir).0;
        let in_force = koema_config::load(&self.dir, &KoemaComp::default());
        *self.default_layout.borrow_mut() = in_force.config.tiling.default_layout.name().to_owned();
    }
    /// Subscribes to Koema Comp's events, or asks again in a second.
    fn reconnect(self: &Rc<Self>) {
        let Some(socket) = &self.socket else {
            return;
        };
        match tiling_live::subscribe(socket) {
            Ok((stream, follow)) => {
                let _ = stream.set_nonblocking(true);
                let weak = Rc::downgrade(self);
                let source = glib_unix::unix_fd_add_local(
                    stream.as_raw_fd(),
                    glib::IOCondition::IN | glib::IOCondition::HUP | glib::IOCondition::ERR,
                    move |_, _| match weak.upgrade() {
                        Some(state) => state.read(),
                        None => glib::ControlFlow::Break,
                    },
                );
                *self.stream.borrow_mut() = Some(stream);
                *self.source.borrow_mut() = Some(source);
                self.pending.borrow_mut().clear();
                *self.follow.borrow_mut() = Some(follow);
                self.retries.set(0);
            }
            Err(_) if self.retries.get() < RETRIES => {
                self.retries.set(self.retries.get() + 1);
                let weak = Rc::downgrade(self);
                glib::timeout_add_seconds_local_once(1, move || {
                    if let Some(state) = weak.upgrade() {
                        state.reconnect();
                        state.show();
                    }
                });
            }
            Err(_) => {}
        }
    }
    /// What came on the socket: whole lines, each an event.
    fn read(self: &Rc<Self>) -> glib::ControlFlow {
        let mut closed = false;
        let mut buffer = [0u8; 4096];
        loop {
            let read = match self.stream.borrow_mut().as_mut() {
                Some(stream) => stream.read(&mut buffer),
                None => return glib::ControlFlow::Break,
            };
            match read {
                Ok(0) => {
                    closed = true;
                    break;
                }
                Ok(n) => self.pending.borrow_mut().extend_from_slice(&buffer[..n]),
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => {
                    closed = true;
                    break;
                }
            }
        }
        let mut changed = false;
        loop {
            let line: Vec<u8> = {
                let mut pending = self.pending.borrow_mut();
                match pending.iter().position(|byte| *byte == b'\n') {
                    Some(end) => pending.drain(..=end).collect(),
                    None => break,
                }
            };
            if let (Ok(event), Some(follow)) = (
                serde_json::from_slice::<Value>(&line),
                self.follow.borrow_mut().as_mut(),
            ) {
                changed |= follow.event(&event);
            }
        }
        if closed {
            // Koema Comp went, or has no room: the lines say so, and ask again
            *self.stream.borrow_mut() = None;
            *self.follow.borrow_mut() = None;
            *self.source.borrow_mut() = None;
            self.retries.set(0);
            self.reconnect();
            self.show();
            return glib::ControlFlow::Break;
        }
        if changed {
            self.show();
        }
        glib::ControlFlow::Continue
    }
    /// Shows what Koema Comp said of the Área in focus, or why there is nothing to show.
    fn show(&self) {
        let live = self.follow.borrow().as_ref().and_then(Follow::live);
        let mut names = layout_picker::names_with(&self.custom.borrow());
        if let Some(layout) = live.as_ref().and_then(|live| live.layout.clone())
            && !names.contains(&layout)
        {
            names.push(layout);
        }
        let chosen = live
            .as_ref()
            .and_then(|live| live.layout.clone())
            .unwrap_or_else(|| self.default_layout.borrow().clone());
        self.showing.set(true);
        self.switch
            .set_active(live.as_ref().is_some_and(|live| live.tiling));
        self.switch.set_sensitive(live.is_some());
        self.picker.show(
            &layout_picker::choices(&names, &self.custom.borrow()),
            Some(&chosen),
            live.is_some(),
        );
        self.showing.set(false);
        let shortcut = tiling_words::shortcut_line(self.keys.borrow().as_deref());
        let description = format!(
            "{} {shortcut}",
            gettext("Arruma as janelas lado a lado, sozinho.")
        );
        let why = match (&self.socket, live.is_some()) {
            (_, true) => None,
            (None, false) => Some(gettext(
                "Fora do Koema Comp o Painel de Configurações não liga o Tiling nem escolhe o layout: \
                 abra-o na sessão do KoemaOS.",
            )),
            (Some(_), false) => Some(gettext(
                "O Koema Comp não respondeu agora. O Painel tenta de novo.",
            )),
        };
        for (place, (root, about, reason)) in self.lines.iter().enumerate() {
            let text = if place == 0 {
                description.clone()
            } else {
                gettext("Como as janelas se arrumam nesta Área de Trabalho.")
            };
            about.set_label(&text);
            // the reason is said once, on the switch's line, which takes the place of what it says;
            // the layouts under it stay as they were, dimmed
            let says_why = place == 0 && why.is_some();
            about.set_visible(!says_why);
            reason.set_label(why.as_deref().unwrap_or_default());
            reason.set_visible(says_why);
            match why {
                Some(_) => root.add_css_class("dimmed"),
                None => root.remove_css_class("dimmed"),
            }
        }
    }
    /// The switch moved: asks Koema Comp, and in a moment shows what it says.
    fn turn(self: &Rc<Self>, on: bool) {
        if self.showing.get() {
            return;
        }
        let area = self
            .follow
            .borrow()
            .as_ref()
            .and_then(Follow::live)
            .map(|live| live.area);
        if let (Some(socket), Some(area)) = (&self.socket, area) {
            let _ = tiling_live::set_tiling(socket, area, on);
        }
        self.show_later();
    }
    /// A card was chosen: asks Koema Comp for the layout.
    fn choose(self: &Rc<Self>, layout: &str) {
        if self.showing.get() {
            return;
        }
        let area = self
            .follow
            .borrow()
            .as_ref()
            .and_then(Follow::live)
            .map(|live| live.area);
        if let (Some(socket), Some(area)) = (&self.socket, area) {
            let _ = tiling_live::set_layout(socket, area, layout);
        }
        self.show_later();
    }
    /// Shows again what Koema Comp said, if it says nothing new: a request it did not follow leaves
    /// the lines as they were.
    fn show_later(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(ASKED, move || {
            if let Some(state) = weak.upgrade() {
                state.show();
            }
        });
    }
}
