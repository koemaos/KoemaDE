//! The prévia de janela: the pointer resting on an open app's icon shows, above it, a picture of
//! each of its windows with its title, taken again a few times a second while it is shown. A
//! click on one brings its window; its X closes the window. It takes no keyboard and no click
//! outside it: it goes when the pointer leaves it and the icon.
//!
//! The pictures are Koema Comp's (`koema_shell_v1.capture_toplevel`); none is asked for while no
//! preview is shown. A window Koema Comp cannot picture shows the app's icon instead.

use std::{cell::RefCell, rc::Rc, time::Duration};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use wayland_client::Proxy;

use crate::koema_comp::{Handle, KoemaComp, ListedWindow, PictureRoom};

/// How long the pointer rests on an icon before its preview shows.
const OPENS_AFTER: Duration = Duration::from_millis(400);
/// How long the preview stays once the pointer left it and its icon: time to cross the gap.
const CLOSES_AFTER: Duration = Duration::from_millis(300);
/// How often each picture is taken again: 5 a second.
const TAKEN_EVERY: Duration = Duration::from_millis(200);
/// The most a picture takes, in pixels.
const ROOM: (i32, i32) = (240, 150);

pub struct Preview {
    koema_comp: Rc<KoemaComp>,
    state: RefCell<State>,
}

#[derive(Default)]
struct State {
    opening: Option<glib::SourceId>,
    closing: Option<glib::SourceId>,
    open: Option<Open>,
    /// An icon was pressed: no preview until the pointer leaves the icons, though the bar makes
    /// the icon under it anew.
    quiet: bool,
}

struct Open {
    popover: gtk::Popover,
    /// The windows it was opened for, to tell the same icon from another.
    windows: Vec<Handle>,
    entries: Vec<Entry>,
    taking: glib::SourceId,
}

struct Entry {
    window: Handle,
    room: Option<PictureRoom>,
    /// The whole entry, in the preview's row.
    view: gtk::Overlay,
    button: gtk::Button,
    close: gtk::Button,
    /// The app's icon, until the first picture comes, and the picture.
    shown: gtk::Stack,
    picture: gtk::Picture,
    title: gtk::Label,
}

impl Preview {
    pub fn new(koema_comp: Rc<KoemaComp>) -> Rc<Self> {
        Rc::new(Self {
            koema_comp,
            state: RefCell::default(),
        })
    }

    /// Makes the pointer resting on `button`, the icon of `windows` on a bar, show their preview,
    /// with `icon` for a window not pictured. A click on the button takes the preview down.
    pub fn watch(self: &Rc<Self>, button: &gtk::Button, windows: &[Handle], icon: Option<&gio::Icon>) {
        // with a Koema Comp that takes no pictures, the icon keeps its tooltip and that is all
        if windows.is_empty() || !self.koema_comp.takes_pictures() {
            return;
        }
        // the preview says the same, with the windows' titles
        button.set_has_tooltip(false);
        let motion = gtk::EventControllerMotion::new();
        let keys_icon = icon.cloned();
        let (weak, of, icon) = (Rc::downgrade(self), windows.to_vec(), icon.cloned());
        motion.connect_enter(move |motion, _, _| {
            let (Some(preview), Some(button)) = (weak.upgrade(), motion.widget()) else {
                return;
            };
            preview.stays();
            let state = preview.state.borrow();
            if state.quiet || state.open.as_ref().is_some_and(|open| open.windows == of) {
                return;
            }
            drop(state);
            let (weak, of, icon) = (weak.clone(), of.clone(), icon.clone());
            let opening = glib::timeout_add_local_once(OPENS_AFTER, move || {
                if let Some(preview) = weak.upgrade() {
                    preview.state.borrow_mut().opening = None;
                    preview.open(&button, &of, icon.as_ref(), false);
                }
            });
            if let Some(before) = preview.state.borrow_mut().opening.replace(opening) {
                before.remove();
            }
        });
        let weak = Rc::downgrade(self);
        motion.connect_leave(move |motion| {
            if let Some(preview) = weak.upgrade() {
                let mut state = preview.state.borrow_mut();
                if let Some(opening) = state.opening.take() {
                    opening.remove();
                }
                // not the leave of an icon the bar took away to make anew
                if motion.widget().is_some_and(|button| button.is_mapped()) {
                    state.quiet = false;
                }
                drop(state);
                preview.goes_soon();
            }
        });
        button.add_controller(motion);
        // any button of the mouse: the click acts, or the icon's menu opens, without the preview
        let pressed = gtk::GestureClick::builder()
            .button(0)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        let weak = Rc::downgrade(self);
        pressed.connect_pressed(move |_, _, _, _| {
            if let Some(preview) = weak.upgrade() {
                preview.close();
                preview.state.borrow_mut().quiet = true;
            }
        });
        button.add_controller(pressed);
        // and Up, with the bar on the keyboard
        let (weak, of, icon) = (Rc::downgrade(self), windows.to_vec(), keys_icon);
        super::keys::action(button, "preview", move |button| {
            if let Some(preview) = weak.upgrade() {
                preview.open(button, &of, icon.as_ref(), true);
            }
        });
    }

    /// The pointer is on the icon or on the preview: it stays.
    fn stays(&self) {
        if let Some(closing) = self.state.borrow_mut().closing.take() {
            closing.remove();
        }
    }

    /// The pointer left the icon or the preview: it goes unless the pointer comes to the other.
    fn goes_soon(self: &Rc<Self>) {
        // the one opened from the keyboard stays until Esc or a click outside
        let from_keys = self
            .state
            .borrow()
            .open
            .as_ref()
            .is_some_and(|open| open.popover.is_autohide());
        if from_keys {
            return;
        }
        let weak = Rc::downgrade(self);
        let closing = glib::timeout_add_local_once(CLOSES_AFTER, move || {
            if let Some(preview) = weak.upgrade() {
                preview.state.borrow_mut().closing = None;
                preview.close();
            }
        });
        if let Some(before) = self.state.borrow_mut().closing.replace(closing) {
            before.remove();
        }
    }

    /// Takes the preview down and lets its pictures go; nothing more is asked of Koema Comp.
    pub fn close(&self) {
        // taken out before GTK reports it closed, to whoever then reads the state
        let open = {
            let mut state = self.state.borrow_mut();
            for timer in [state.opening.take(), state.closing.take()].into_iter().flatten() {
                timer.remove();
            }
            state.open.take()
        };
        if let Some(open) = open {
            open.taking.remove();
            // the keyboard on one of its windows goes back to the bar: GTK would put it back on
            // the icon, which may be gone with the last window
            if let Some(root) = open.popover.root()
                && root.focus().is_some_and(|focus| focus.is_ancestor(&open.popover))
            {
                root.set_focus(gtk::Widget::NONE);
            }
            open.popover.popdown();
            let popover = open.popover;
            glib::idle_add_local_once(move || popover.unparent());
        }
    }

    /// Opens the preview of `windows` above `button`: for the pointer, which it follows, or with
    /// `keys`, from the bar's keyboard, taking it until Esc or a click outside.
    fn open(self: &Rc<Self>, button: &gtk::Widget, windows: &[Handle], icon: Option<&gio::Icon>, keys: bool) {
        self.close();
        // from the zone: the bar may be shown again, this button made anew, while it is open
        let Some(zone) = button.parent() else {
            return;
        };
        let Some(bounds) = button.compute_bounds(&zone) else {
            return;
        };
        // not over the icon's menu
        let mut others = std::iter::successors(zone.first_child(), |w| w.next_sibling());
        if others.any(|w| w.is::<gtk::PopoverMenu>() && w.is_visible()) {
            return;
        }
        // an app of many windows: the row scrolls within its monitor
        let width = zone.root().map_or(0, |bar| bar.width());
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let scrolled = gtk::ScrolledWindow::builder()
            .child(&row)
            .hscrollbar_policy(gtk::PolicyType::Automatic)
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_width(true)
            .propagate_natural_height(true)
            .max_content_width((width - 48).max(ROOM.0))
            .build();
        let entries: Vec<_> = (windows.iter().filter(|window| window.is_alive()))
            .map(|window| self.entry(window, icon))
            .collect();
        if entries.is_empty() {
            return;
        }
        for entry in &entries {
            row.append(&entry.view);
        }
        let popover = gtk::Popover::builder()
            .child(&scrolled)
            .autohide(keys)
            .has_arrow(false)
            .position(gtk::PositionType::Top)
            .build();
        popover.add_css_class("taskbar-preview"); // a Tema's name for it, in koema-escuro.css
        popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(
            bounds.x() as i32,
            bounds.y() as i32,
            bounds.width() as i32,
            bounds.height() as i32,
        )));
        popover.set_parent(&zone);
        match keys {
            false => self.follow_the_pointer(&popover),
            true => self.follow_the_keys(&popover),
        }

        let weak = Rc::downgrade(self);
        let taking = glib::timeout_add_local(TAKEN_EVERY, move || match weak.upgrade() {
            Some(preview) => {
                preview.take();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        self.state.borrow_mut().open = Some(Open {
            popover: popover.clone(),
            windows: windows.to_vec(),
            entries,
            taking,
        });
        // the titles before it shows, for it to show at its size; read before the refresh, which
        // reads the pictures that came from the same place
        let listed = self.koema_comp.received.borrow().windows();
        self.refresh(&listed);
        if self.state.borrow().open.is_some() {
            popover.popup();
            self.take();
        }
    }

    /// The preview opened for the pointer stays while it is on it or on its icon.
    fn follow_the_pointer(self: &Rc<Self>, popover: &gtk::Popover) {
        let motion = gtk::EventControllerMotion::new();
        let weak = Rc::downgrade(self);
        motion.connect_enter(move |_, _, _| {
            if let Some(preview) = weak.upgrade() {
                preview.stays();
            }
        });
        let weak = Rc::downgrade(self);
        motion.connect_leave(move |_| {
            if let Some(preview) = weak.upgrade() {
                preview.goes_soon();
            }
        });
        popover.add_controller(motion);
    }

    /// The preview opened from the keyboard: the arrows go along the windows, Enter brings one,
    /// Delete closes it, and Esc or a click outside closes the preview.
    fn follow_the_keys(self: &Rc<Self>, popover: &gtk::Popover) {
        // the keyboard on the first window, once there is a screen to put it on
        let weak = Rc::downgrade(self);
        popover.connect_map(move |_| {
            if let Some(preview) = weak.upgrade() {
                preview.step(0);
            }
        });
        let weak = Rc::downgrade(self);
        popover.connect_closed(move |popover| {
            let Some(preview) = weak.upgrade() else {
                return;
            };
            let mine = preview
                .state
                .borrow()
                .open
                .as_ref()
                .is_some_and(|open| &open.popover == popover);
            if mine {
                preview.close();
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(preview) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            match key {
                gtk::gdk::Key::Left | gtk::gdk::Key::KP_Left => preview.step(-1),
                gtk::gdk::Key::Right | gtk::gdk::Key::KP_Right => preview.step(1),
                gtk::gdk::Key::Delete | gtk::gdk::Key::KP_Delete => preview.close_focused(),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        popover.add_controller(keys);
    }

    /// The windows still in the preview, and which of them has the keyboard.
    fn shown(&self) -> (Vec<(gtk::Button, gtk::Button)>, Option<usize>) {
        let state = self.state.borrow();
        let shown: Vec<_> = state
            .open
            .iter()
            .flat_map(|open| &open.entries)
            .filter(|entry| entry.button.is_focusable())
            .map(|entry| (entry.button.clone(), entry.close.clone()))
            .collect();
        let at = shown
            .iter()
            .position(|(button, close)| button.has_focus() || close.has_focus());
        (shown, at)
    }

    /// The keyboard to the window `by` places on from the one that has it, or to the first.
    fn step(&self, by: isize) {
        let (shown, at) = self.shown();
        let to = match at {
            Some(at) => at.saturating_add_signed(by).min(shown.len().saturating_sub(1)),
            None => 0,
        };
        if let Some((button, _)) = shown.get(to) {
            button.grab_focus();
        }
    }

    /// Closes the window that has the keyboard, which goes to the next one left.
    fn close_focused(&self) {
        let (shown, at) = self.shown();
        let Some(at) = at else {
            return;
        };
        shown[at].1.emit_clicked();
        let next = shown
            .get(at + 1)
            .or(at.checked_sub(1).and_then(|before| shown.get(before)));
        if let Some((button, _)) = next {
            button.grab_focus();
        }
    }

    /// One window's entry: its picture over its title, a button that brings it, and its X.
    fn entry(self: &Rc<Self>, window: &Handle, icon: Option<&gio::Icon>) -> Entry {
        let image = match icon {
            Some(icon) => gtk::Image::from_gicon(icon),
            None => gtk::Image::from_icon_name(super::apps::GENERIC_ICON),
        };
        image.set_pixel_size(48);
        let picture = gtk::Picture::builder()
            .can_shrink(false)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .build();
        let shown = gtk::Stack::new();
        shown.set_size_request(ROOM.0, ROOM.1);
        shown.add_named(&image, Some("icon"));
        shown.add_named(&picture, Some("picture"));
        let title = gtk::Label::builder()
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .max_width_chars(24)
            .build();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 4);
        content.append(&shown);
        content.append(&title);
        let button = gtk::Button::builder().child(&content).build();
        button.add_css_class("flat");
        button.add_css_class("taskbar-preview-window");
        let (weak, to) = (Rc::downgrade(self), window.clone());
        button.connect_clicked(move |_| {
            if let Some(preview) = weak.upgrade() {
                // closed first: opened from the keyboard, it holds it, and Koema Comp would give it
                // back to the bar, not to the window, once it closed
                preview.close();
                to.activate(&preview.koema_comp.seat);
                preview.koema_comp.flush();
            }
        });
        let close = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            .halign(gtk::Align::End)
            .valign(gtk::Align::Start)
            .build();
        close.add_css_class("taskbar-preview-close");
        let (weak, to) = (Rc::downgrade(self), window.clone());
        close.connect_clicked(move |_| {
            if let Some(preview) = weak.upgrade() {
                to.close();
                preview.koema_comp.flush();
            }
        });
        let view = gtk::Overlay::builder().child(&button).build();
        view.add_overlay(&close);
        Entry {
            window: window.clone(),
            room: self.koema_comp.picture_room(ROOM.0, ROOM.1),
            view,
            button,
            close,
            shown,
            picture,
            title,
        }
    }

    /// Asks Koema Comp for each window's picture again, unless the one before is still to come.
    fn take(&self) {
        if let Some(open) = &mut self.state.borrow_mut().open {
            for entry in &mut open.entries {
                if let Some(room) = &mut entry.room {
                    self.koema_comp.picture(room, &entry.window);
                }
            }
        }
    }

    /// After a dispatch: shows the pictures that came, the titles and which window is active,
    /// from `windows`, the list as it is now; a window closed leaves the preview, which goes
    /// with its last one.
    pub fn refresh(&self, windows: &[ListedWindow]) {
        let mut state = self.state.borrow_mut();
        let Some(open) = &mut state.open else {
            return;
        };
        open.entries.retain(|entry| {
            let listed = windows.iter().find(|window| window.handle == entry.window);
            if listed.is_none() {
                // its place stays, empty and deaf, and the widget stays: when the widget under
                // the pointer is taken off or hidden, GTK tells the preview no leave any more
                // and it would never go
                entry.view.set_opacity(0.0);
                entry.view.set_can_target(false);
                for gone in [&entry.button, &entry.close] {
                    gone.set_focusable(false);
                    gone.update_state(&[gtk::accessible::State::Hidden(true)]);
                }
            }
            listed.is_some()
        });
        // the icon made anew for the windows left is still this preview's
        open.windows
            .retain(|window| windows.iter().any(|listed| listed.handle == *window));
        for entry in &mut open.entries {
            let Some(listed) = windows.iter().find(|window| window.handle == entry.window) else {
                continue;
            };
            entry.title.set_label(&listed.title);
            entry
                .button
                .update_property(&[gtk::accessible::Property::Label(&listed.title)]);
            // TRANSLATORS: the X of a window in the prévia de janela; {title} is the window's
            let name = gettext("Fechar {title}").replace("{title}", &listed.title);
            entry.close.set_tooltip_text(Some(&name));
            entry
                .close
                .update_property(&[gtk::accessible::Property::Label(&name)]);
            match listed.active {
                true => entry.button.add_css_class("active"),
                false => entry.button.remove_css_class("active"),
            }
            match entry
                .room
                .as_mut()
                .and_then(|room| self.koema_comp.pictured(room))
            {
                Some(Some(texture)) => {
                    entry.picture.set_paintable(Some(&texture));
                    entry.shown.set_visible_child_name("picture");
                }
                // not pictured, as under the lock screen: the icon, the last picture is let go,
                // and it is asked for no more
                Some(None) => {
                    entry.shown.set_visible_child_name("icon");
                    entry.picture.set_paintable(gtk::gdk::Paintable::NONE);
                    entry.room = None;
                }
                None => {}
            }
        }
        let empty = open.entries.is_empty();
        drop(state);
        if empty {
            self.close();
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.close();
    }
}
