//! The Ilha's privacy Widget on screen: what the three sources tell (the sound server's recording
//! streams through [`Volumes`], PipeWire's graph through [`camera`], Koema Comp's word that the
//! screen is captured), put together as [`koema_shell::privacy::Uses`], shown on every Widget and
//! Painel that follows it, and said once to the screen reader when something begins. It also
//! tells the Barra de Tarefas where a Widget is on screen, so that the sign of a captured screen
//! is not shown twice: see [`Privacies::covers`].

use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use gtk4::{self as gtk, gdk, glib, prelude::*};
use koema_shell::{
    accessibility,
    privacy::{
        self, Uses,
        view::{self, show_privacy},
    },
};

use super::volume::Volumes;
use crate::{
    bar::panel::{self, Panels},
    koema_comp::KoemaComp,
};

mod camera;
mod content;

/// What shows `Uses` on a Painel, until the Painel goes.
type Content = Rc<dyn Fn(&Uses)>;

/// A sign of a captured screen on a bar, and what it does when a Widget comes or goes.
type Sign = (glib::WeakRef<gtk::Image>, Rc<dyn Fn()>);

struct Inner {
    koema_comp: Option<Rc<KoemaComp>>,
    /// What the sound server says is recording; `None` while it cannot be read.
    microphone: RefCell<Option<Vec<privacy::Who>>>,
    /// What PipeWire's graph says uses a camera; `None` while it cannot be read.
    camera: RefCell<Option<Vec<privacy::Who>>>,
    /// All of it as of the last change.
    uses: RefCell<Uses>,
    /// The Widgets on the Ilha, each with the monitor of its bar.
    views: RefCell<Vec<(glib::WeakRef<gtk::Button>, gdk::Monitor)>>,
    contents: RefCell<Vec<(glib::WeakRef<gtk::Box>, Content)>>,
    /// What each sign of a captured screen does when a Widget comes or goes.
    signs: RefCell<Vec<Sign>>,
    cameras: camera::Cameras,
    /// What the sound server's watch on the mixer lives as long as.
    _anchor: gtk::Box,
}

/// What the Ilha's privacy Widgets, and the sign of a captured screen on the Barra de Tarefas,
/// show. One for the whole Shell.
#[derive(Clone)]
pub struct Privacies(Rc<Inner>);

/// [`Privacies`] that does not keep it alive, for what the Shell's long-lived lists hold.
#[derive(Clone)]
pub struct WeakPrivacies(Weak<Inner>);

impl WeakPrivacies {
    pub fn upgrade(&self) -> Option<Privacies> {
        self.0.upgrade().map(Privacies)
    }
}

impl Privacies {
    pub fn downgrade(&self) -> WeakPrivacies {
        WeakPrivacies(Rc::downgrade(&self.0))
    }

    /// Follows the sound server's recorders through `volumes` and Koema Comp's word on the screen. The
    /// camera is not read until a Widget is on screen.
    pub fn start(volumes: &Volumes, koema_comp: Option<Rc<KoemaComp>>) -> Self {
        let privacies = Rc::new_cyclic(|weak: &Weak<Inner>| {
            let on_camera = weak.clone();
            Inner {
                koema_comp: koema_comp.clone(),
                microphone: RefCell::default(),
                camera: RefCell::default(),
                uses: RefCell::default(),
                views: RefCell::default(),
                contents: RefCell::default(),
                signs: RefCell::default(),
                cameras: camera::Cameras::new(move |programs| {
                    if let Some(inner) = on_camera.upgrade() {
                        *inner.camera.borrow_mut() = programs;
                        Privacies(inner).refresh();
                    }
                }),
                _anchor: gtk::Box::new(gtk::Orientation::Horizontal, 0),
            }
        });
        let privacies = Privacies(privacies);
        let weak = Rc::downgrade(&privacies.0);
        volumes.follow_mixer(&privacies.0._anchor, move |mixer| {
            if let Some(inner) = weak.upgrade() {
                // a server that does not answer says nothing of who records
                let seen = mixer.server == Some(true);
                *inner.microphone.borrow_mut() = seen.then(|| privacy::microphone(&mixer.recorders));
                Privacies(inner).refresh();
            }
        });
        if let Some(koema_comp) = &koema_comp {
            let weak = Rc::downgrade(&privacies.0);
            koema_comp.on_dispatch(move |changed| {
                if let (true, Some(inner)) = (changed, weak.upgrade()) {
                    Privacies(inner).refresh();
                }
            });
        }
        privacies
    }

    /// Everything the three sources tell, as it is now.
    pub fn uses(&self) -> Uses {
        self.0.uses.borrow().clone()
    }

    /// Lets go of what the Widgets and the Painéis that are gone had: the camera's source is read
    /// only while a Widget or a Painel is alive to show it. Whether a Widget is alive.
    fn reap(&self) -> bool {
        let views = {
            let mut views = self.0.views.borrow_mut();
            views.retain(|(view, _)| view.upgrade().is_some());
            !views.is_empty()
        };
        let contents = {
            let mut contents = self.0.contents.borrow_mut();
            contents.retain(|(root, _)| root.upgrade().is_some());
            !contents.is_empty()
        };
        if !views && !contents {
            self.0.cameras.stop();
        }
        views
    }

    /// Puts the three sources' words together; shows, says and tells what changed.
    fn refresh(&self) {
        let on_screen = self.reap();
        let now = Uses {
            microphone: self.0.microphone.borrow().clone(),
            camera: self.0.camera.borrow().clone(),
            // Koema Comp says it when it is there to say it
            screen: (self.0.koema_comp.as_ref()).map(|koema_comp| koema_comp.received.borrow().sharing),
        };
        let before = self.0.uses.replace(now.clone());
        if now == before {
            return;
        }
        let views: Vec<gtk::Button> = {
            let views = self.0.views.borrow();
            views.iter().filter_map(|(view, _)| view.upgrade()).collect()
        };
        for view in &views {
            show_privacy(view, &now);
        }
        // a copy: what a Painel shows may ask for something, which shows again
        let contents: Vec<Content> = {
            let mut contents = self.0.contents.borrow_mut();
            contents.retain(|(root, _)| root.upgrade().is_some());
            contents.iter().map(|(_, show)| show.clone()).collect()
        };
        for show in contents {
            show(&now);
        }
        // what begins is said, once, where the Widget is on an Ilha: it comes with no keyboard
        // focus, which the screen reader does not hear of from the toolkit; without the Widget the
        // person asked for no such word. Locked, the one at the lock screen may be anybody, and the
        // room hears the reader: nothing is said.
        let locked = (self.0.koema_comp.as_ref())
            .is_some_and(|koema_comp| koema_comp.received.borrow().session_locked);
        let began = now.started(&before);
        if on_screen && !began.is_empty() && !locked {
            accessibility::say(&began);
        }
        self.notify_signs();
    }

    /// A new Widget for the Ilha's bar on `monitor`: it shows what is in use, and is gone from the
    /// Ilha while nothing is. A click opens the Painel below it.
    pub fn view(&self, monitor: &gdk::Monitor, panels: &Panels) -> gtk::Button {
        let button = view::island_privacy(&self.uses());
        let (privacies, panels) = (self.clone(), panels.clone());
        button.connect_clicked(move |button| {
            let name = view::name();
            panels.toggle(button.upcast_ref(), panel::WIDGET_PANEL, &name, || {
                content::panel(&privacies)
            });
        });
        // where it is on screen is what the sign of a captured screen goes by
        let weak = Rc::downgrade(&self.0);
        let tell = move |_: &gtk::Button| {
            if let Some(inner) = weak.upgrade() {
                Privacies(inner).notify_signs();
            }
        };
        button.connect_map(tell.clone());
        button.connect_unmap(tell);
        // a Widget taken off an Ilha is gone only once it is let go of, later than its destroy: and
        // one that was never on screen (nothing was in use) never unmapped
        let weak = Rc::downgrade(&self.0);
        button.connect_destroy(move |_| {
            if let Some(inner) = weak.upgrade() {
                let privacies = Privacies(inner);
                glib::idle_add_local_once(move || {
                    privacies.reap();
                    privacies.notify_signs();
                });
            }
        });
        self.0
            .views
            .borrow_mut()
            .push((button.downgrade(), monitor.clone()));
        // the camera is read from the first Widget on
        self.0.cameras.start();
        button
    }

    /// Whether a Widget of this one is on screen on `monitor` now: then the Barra de Tarefas of
    /// that monitor leaves the sign of a captured screen to it. Judged by what is mapped, the
    /// view alive in a window that is shown, and never by the configuration: whatever is in
    /// doubt, the sign is shown.
    pub fn covers(&self, monitor: &gdk::Monitor) -> bool {
        (self.0.views.borrow().iter())
            .any(|(view, on)| on == monitor && view.upgrade().is_some_and(|view| view.is_mapped()))
    }

    /// Has `update` called now and each time a Widget comes on screen or goes, until `sign` goes.
    pub fn on_cover_change(&self, sign: &gtk::Image, update: impl Fn() + 'static) {
        let mut signs = self.0.signs.borrow_mut();
        signs.retain(|(sign, _)| sign.upgrade().is_some());
        signs.push((sign.downgrade(), Rc::new(update)));
    }

    fn notify_signs(&self) {
        let signs: Vec<Rc<dyn Fn()>> = {
            let mut signs = self.0.signs.borrow_mut();
            signs.retain(|(sign, _)| sign.upgrade().is_some());
            signs.iter().map(|(_, update)| update.clone()).collect()
        };
        for update in signs {
            update();
        }
    }
}

impl Privacies {
    /// Follows the Painel `root` is in: `show` now and at each change, until the Painel goes.
    fn follow(&self, root: &gtk::Box, show: impl Fn(&Uses) + 'static) {
        show(&self.uses());
        let mut contents = self.0.contents.borrow_mut();
        contents.retain(|(root, _)| root.upgrade().is_some());
        contents.push((root.downgrade(), Rc::new(show)));
        drop(contents);
        // the camera is read while a Painel shows it too
        self.0.cameras.start();
    }
}
