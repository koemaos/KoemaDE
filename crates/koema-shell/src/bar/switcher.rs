//! The window switcher's picture. Koema Comp runs it: it owns the keyboard while the
//! modifier is held, chooses the window and brings it; it tells the Shell the windows, in its
//! order, and which one is selected (`koema_shell_v1.switcher_*`), and the Shell only draws.
//! One layer surface above everything on the monitor the user is on, that takes no input and
//! goes when Koema Comp says it is over. A window has its picture (the one the prévia de janela
//! has, `capture_toplevel`), its app's icon and its title.
//!
//! It is not drawn at once: a quick tap of the key is over before it is worth a flash, and
//! Koema Comp has already brought the window by then.

use std::{cell::RefCell, rc::Rc, time::Duration};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{Layer, LayerShell};
use wayland_client::protocol::wl_output::WlOutput;

use super::apps::{GENERIC_ICON, Installed};
use crate::koema_comp::{Handle, KoemaComp, PictureRoom};

/// The Tema's name for the box of the entries; each entry is a `flowboxchild` of it, the
/// selected one `:selected`.
const CLASS: &str = "window-switcher";
/// How long after Koema Comp opens it that it is drawn, if the key is not pressed again before.
const DRAWN_AFTER: Duration = Duration::from_millis(150);
/// How often each picture is taken again while it is shown.
const TAKEN_EVERY: Duration = Duration::from_millis(200);
/// The most a picture takes, in pixels.
const ROOM: (i32, i32) = (240, 150);
/// What one entry takes in a row, with its padding and the gap before the next, and what the
/// box adds around the entries: the columns that fit are counted from these.
const CELL_WIDTH: i32 = ROOM.0 + 16 + 8;
const BOX_PADDING: i32 = 28;
/// What is left free on each side of the box, for the bars and a margin.
const MARGIN: (i32, i32) = (32, 64);

thread_local! {
    /// Under every Tema: a Tema written before the switcher existed still leaves it legible.
    static FALLBACK: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(
            ".window-switcher { padding: 14px; border-radius: 14px; background: rgb(26, 31, 39); color: rgb(241, 244, 248); } \
             .window-switcher flowboxchild { padding: 8px; border-radius: 10px; } \
             .window-switcher flowboxchild:selected { background: rgba(106, 174, 240, 0.45); }",
        );
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_FALLBACK);
        }
        provider
    };
}

struct Entry {
    window: Handle,
    room: Option<PictureRoom>,
    /// The app's icon, until the first picture comes, and the picture.
    shown: gtk::Stack,
    picture: gtk::Picture,
    title: gtk::Label,
    child: gtk::FlowBoxChild,
}

/// The switcher Koema Comp opened.
struct Open {
    window: gtk::Window,
    flow: gtk::FlowBox,
    scroller: gtk::ScrolledWindow,
    output: WlOutput,
    entries: Vec<Entry>,
    selected: usize,
    /// The entry the screen reader was last told of: Koema Comp tells the selection again and again.
    said: Option<usize>,
    /// Whether it is on screen yet, and what pulls it there or keeps its pictures fresh.
    drawn: bool,
    waiting: Option<glib::SourceId>,
    taking: Option<glib::SourceId>,
}

impl Open {
    fn close(mut self) {
        for timer in [self.waiting.take(), self.taking.take()].into_iter().flatten() {
            timer.remove();
        }
        self.window.destroy();
    }

    fn select(&mut self, selected: usize) {
        self.selected = selected;
        if let Some(entry) = self.entries.get(selected) {
            // the switcher never has the keyboard, so the screen reader is told by hand
            if self.said != Some(selected) {
                self.said = Some(selected);
                koema_shell::accessibility::say(&entry.title.text());
            }
            self.flow.select_child(&entry.child);
            // too many for the height: the box scrolls, to the selected one
            if let Some(bounds) = entry.child.compute_bounds(&self.flow) {
                let adjustment = self.scroller.vadjustment();
                let (top, bottom) = (
                    bounds.y() as f64 - 14.0,
                    (bounds.y() + bounds.height()) as f64 + 14.0,
                );
                if top < adjustment.value() {
                    adjustment.set_value(top);
                } else if bottom > adjustment.value() + adjustment.page_size() {
                    adjustment.set_value(bottom - adjustment.page_size());
                }
            }
        }
    }
}

type Shown = Rc<RefCell<Option<Open>>>;

/// Draws the switcher Koema Comp tells of, now and from now on.
pub fn follow(koema_comp: &Rc<KoemaComp>) {
    // before the first dispatch: the Tema's fallback must be under the window
    FALLBACK.with(|_| ());
    let shown: Shown = Rc::default();
    let weak = Rc::downgrade(koema_comp);
    koema_comp.on_dispatch(move |_| {
        if let Some(koema_comp) = weak.upgrade() {
            sync(&koema_comp, &shown);
        }
    });
}

/// Makes what is on screen what Koema Comp last told, and shows the pictures that came.
fn sync(koema_comp: &Rc<KoemaComp>, shown: &Shown) {
    let told = koema_comp.received.borrow().switcher.clone();
    let mut slot = shown.borrow_mut();
    let Some(told) = told else {
        if let Some(open) = slot.take() {
            open.close();
        }
        return;
    };
    let same = slot.as_ref().is_some_and(|open| {
        let listed = open.entries.iter().map(|entry| &entry.window);
        listed.eq(told.entries.iter()) && open.output == told.output
    });
    if !same {
        if let Some(open) = slot.take() {
            open.close();
        }
        *slot = build(koema_comp, &told.entries, told.output.clone());
        if let Some(open) = slot.as_mut() {
            wait(koema_comp, shown, open);
        }
    }
    let Some(open) = slot.as_mut() else {
        return;
    };
    let first = open.selected;
    open.select(told.selected);
    // the key pressed again is a user who wants to see it
    if !open.drawn && (same && open.selected != first) {
        draw(koema_comp, shown, open);
    }
    refresh(koema_comp, open);
}

/// The window of the switcher for `windows`, not shown yet; drawn after a short while.
fn build(koema_comp: &Rc<KoemaComp>, windows: &[Handle], output: WlOutput) -> Option<Open> {
    let monitor = gdk::Display::default()?
        .monitors()
        .iter::<gdk::Monitor>()
        .flatten()
        .find(|monitor| {
            let wayland = monitor.downcast_ref::<gdk4_wayland::WaylandMonitor>();
            wayland.and_then(|monitor| monitor.wl_output()).as_ref() == Some(&output)
        });
    let window = gtk::Window::new();
    window.set_title(Some(&gettext("Alternador de janelas")));
    window.init_layer_shell(); // before the window is realised
    window.set_monitor(monitor.as_ref());
    window.set_layer(Layer::Overlay);
    window.set_namespace(Some("koema-switcher"));
    window.set_default_size(0, 0);
    // the switcher draws everything, as the bar does
    window.remove_css_class("background");
    // nothing under it is covered: a click goes through (at map, after GTK set its own)
    window.connect_map(|window| {
        if let Some(surface) = window.surface() {
            surface.set_input_region(Some(&gtk::cairo::Region::create()));
        }
    });
    // as many columns as the monitor's width holds, and no wider than the entries there are
    let size = monitor.as_ref().map_or((1280, 800), |monitor| {
        let geometry = monitor.geometry();
        (geometry.width(), geometry.height())
    });
    let columns =
        ((size.0 - 2 * MARGIN.0 - BOX_PADDING + 8) / CELL_WIDTH).clamp(1, windows.len().max(1) as i32);
    let flow = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .max_children_per_line(columns as u32)
        .min_children_per_line(1)
        .homogeneous(true)
        .row_spacing(8)
        .column_spacing(8)
        .focusable(false)
        .can_target(false)
        .build();
    flow.add_css_class(CLASS);
    // never taller than the monitor: past that the box scrolls, and is as wide as the entries
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vscrollbar_policy(gtk::PolicyType::External)
        .propagate_natural_width(true)
        .propagate_natural_height(true)
        .max_content_height(size.1 - 2 * MARGIN.1)
        .child(&flow)
        .build();
    window.set_child(Some(&scroller));

    let installed = Installed::read();
    // read before the rooms are made: that takes the same borrow
    let listed: Vec<_> = {
        let received = koema_comp.received.borrow();
        windows.iter().map(|handle| received.window(handle)).collect()
    };
    let entries = windows
        .iter()
        .zip(listed)
        .map(|(handle, listed)| {
            let (title, app_id) = match listed {
                Some(listed) => (listed.title, listed.app_id),
                None => Default::default(),
            };
            entry(
                koema_comp,
                handle,
                &title,
                installed.icon_of_window(&app_id).as_ref(),
            )
        })
        .collect::<Vec<_>>();
    for entry in &entries {
        flow.append(&entry.child);
    }
    let open = Open {
        window,
        flow,
        scroller,
        output,
        entries,
        selected: 0,
        said: None,
        drawn: false,
        waiting: None,
        taking: None,
    };
    Some(open)
}

fn entry(koema_comp: &KoemaComp, window: &Handle, title: &str, icon: Option<&gio::Icon>) -> Entry {
    let image = match icon {
        Some(icon) => gtk::Image::from_gicon(icon),
        None => gtk::Image::from_icon_name(GENERIC_ICON),
    };
    image.set_pixel_size(48);
    let picture = gtk::Picture::builder()
        .can_shrink(false)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    // The picture lies over a room of a fixed size and is not asked how tall it would be at the
    // entry's width: a narrow window's picture would ask for a taller row (seen with 8 windows).
    let shown = gtk::Stack::new();
    shown.set_halign(gtk::Align::Center);
    shown.set_valign(gtk::Align::Center);
    let room = gtk::Box::new(gtk::Orientation::Vertical, 0);
    room.set_size_request(ROOM.0, ROOM.1);
    let framed = gtk::Overlay::builder()
        .child(&room)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Start)
        .overflow(gtk::Overflow::Hidden)
        .build();
    framed.add_overlay(&shown);
    shown.add_named(&image, Some("icon"));
    shown.add_named(&picture, Some("picture"));
    // the app's icon beside the title, small
    let small = match icon {
        Some(icon) => gtk::Image::from_gicon(icon),
        None => gtk::Image::from_icon_name(GENERIC_ICON),
    };
    small.set_pixel_size(24);
    let label = gtk::Label::builder()
        .label(title)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .max_width_chars(24)
        .build();
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    line.set_halign(gtk::Align::Center);
    line.append(&small);
    line.append(&label);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
    content.append(&framed);
    content.append(&line);
    let child = gtk::FlowBoxChild::new();
    child.set_child(Some(&content));
    child.set_focusable(false);
    child.update_property(&[gtk::accessible::Property::Label(title)]);
    Entry {
        window: window.clone(),
        room: koema_comp.picture_room(ROOM.0, ROOM.1),
        shown,
        picture,
        title: label,
        child,
    }
}

/// Starts the wait for the first drawing, once, if it is not on screen.
fn wait(koema_comp: &Rc<KoemaComp>, shown: &Shown, open: &mut Open) {
    let (weak, state) = (Rc::downgrade(koema_comp), Rc::downgrade(shown));
    open.waiting = Some(glib::timeout_add_local_once(DRAWN_AFTER, move || {
        let (Some(koema_comp), Some(state)) = (weak.upgrade(), state.upgrade()) else {
            return;
        };
        let mut slot = state.borrow_mut();
        if let Some(open) = slot.as_mut() {
            open.waiting = None;
            draw(&koema_comp, &state, open);
        }
    }));
}

/// Puts the switcher on screen, and asks for the pictures now and every [`TAKEN_EVERY`].
fn draw(koema_comp: &Rc<KoemaComp>, shown: &Shown, open: &mut Open) {
    if open.drawn {
        return;
    }
    open.drawn = true;
    if let Some(waiting) = open.waiting.take() {
        waiting.remove();
    }
    open.window.present();
    take(koema_comp, open);
    let (weak, state) = (Rc::downgrade(koema_comp), Rc::downgrade(shown));
    open.taking = Some(glib::timeout_add_local(TAKEN_EVERY, move || {
        let (Some(koema_comp), Some(state)) = (weak.upgrade(), state.upgrade()) else {
            return glib::ControlFlow::Break;
        };
        // borrowed by whoever is drawing it this very turn: the next time
        if let Ok(mut slot) = state.try_borrow_mut()
            && let Some(open) = slot.as_mut()
        {
            take(&koema_comp, open);
        }
        glib::ControlFlow::Continue
    }));
}

/// Asks Koema Comp for each picture again, unless the one before is still to come.
fn take(koema_comp: &KoemaComp, open: &mut Open) {
    for entry in &mut open.entries {
        if let Some(room) = &mut entry.room {
            koema_comp.picture(room, &entry.window);
        }
    }
}

/// The titles as they are now, and the pictures that came.
fn refresh(koema_comp: &Rc<KoemaComp>, open: &mut Open) {
    for entry in &mut open.entries {
        let listed = koema_comp.received.borrow().window(&entry.window);
        if let Some(listed) = listed {
            entry.title.set_label(&listed.title);
            entry
                .child
                .update_property(&[gtk::accessible::Property::Label(&listed.title)]);
        }
        match entry.room.as_mut().and_then(|room| koema_comp.pictured(room)) {
            Some(Some(texture)) => {
                entry.picture.set_paintable(Some(&texture));
                entry.shown.set_visible_child_name("picture");
            }
            // not pictured, as under the lock screen: the icon, and it is asked for no more
            Some(None) => {
                entry.shown.set_visible_child_name("icon");
                entry.picture.set_paintable(gtk::gdk::Paintable::NONE);
                entry.room = None;
            }
            None => {}
        }
    }
}
