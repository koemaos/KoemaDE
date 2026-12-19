//! The real source of the Ilha's media Widget: the players on the session bus, shown on every
//! view of it as [`koema_shell::media`] says, and a click's request to the player shown. Also the
//! Painel de mídia, which the Widget opens: the cover, the title, the artists and the buttons of
//! that same player.

use std::{cell::RefCell, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, pango, prelude::*};
use koema_config::{Model, media::Options};
use koema_shell::{
    error_strip::Source as Reporter,
    media::{Button, Shown, dbus::Source, net::Net},
    volume::FALLBACK_ICON,
    zones,
};

use super::{
    panel::{self, Panels},
    widget_panel,
};

mod lyrics;

/// The side of the cover, and of the place that stands for it.
const COVER: i32 = 96;

/// Between the cover's row and the lyrics under it: the room the Painéis leave round a rule.
const LYRICS_GAP: i32 = 12;

/// The Painéis de mídia on screen, and what shows the player on each.
type Contents = Rc<RefCell<Vec<(glib::WeakRef<gtk::Box>, Rc<dyn Fn(Option<&Shown>)>)>>>;

/// `media.toml` as it is now, `in_force` kept for what has an error, which the faixa de erros shows.
fn read_options(in_force: &Options) -> Options {
    let loaded = koema_config::load(&koema_config::dir(), in_force);
    for error in loaded.warnings.iter().chain(&loaded.errors) {
        eprintln!("{} {error}", gettext("Koema Shell: aviso de configuração:"));
    }
    crate::errors::report(Reporter::Media, loaded.errors);
    loaded.config
}

#[derive(Clone)]
pub struct Media {
    /// The watch on `media.toml`.
    _files: Rc<RefCell<Vec<gio::FileMonitor>>>,
    /// None without a session bus: the Widget never shows.
    source: Option<Source>,
    views: Rc<RefCell<Vec<glib::WeakRef<gtk::Box>>>>,
    contents: Contents,
}

impl Media {
    pub fn start(bus: Option<gio::DBusConnection>) -> Self {
        let views: Rc<RefCell<Vec<glib::WeakRef<gtk::Box>>>> = Rc::default();
        let contents = Contents::default();
        let options = Rc::new(RefCell::new(read_options(&Options::default())));
        let source = bus.map(|bus| {
            let (views, contents) = (views.clone(), contents.clone());
            Source::start_with(&bus, Net::real(), options.borrow().clone(), move |source| {
                let shown = source.shown();
                // the clock of the sung line runs while a view shows it
                source.set_watched(!views.borrow().is_empty());
                views.borrow_mut().retain(|view| {
                    (view.upgrade())
                        .inspect(|view| zones::show_media(view, shown.as_ref()))
                        .is_some()
                });
                // a copy: what each shows may ask the source for something, which tells again
                let showing: Vec<_> = (contents.borrow().iter())
                    .filter(|(root, _)| root.upgrade().is_some())
                    .map(|(_, show)| show.clone())
                    .collect();
                contents.borrow_mut().retain(|(root, _)| root.upgrade().is_some());
                for show in showing {
                    show(shown.as_ref());
                }
            })
        });
        let files = Rc::new(RefCell::new(Vec::new()));
        if let Some(source) = &source {
            // each application seen playing is written down, on, for the Painel de Configurações
            source.on_apps(|apps| {
                let file = koema_config::dir().join(Options::FILE);
                if let Err(error) = koema_config::media::save_apps(&file, apps) {
                    eprintln!("{} {error}", gettext("Koema Shell: aviso de configuração:"));
                }
            });
            *files.borrow_mut() = follow_options(source.clone());
        }
        Self {
            _files: files,
            source,
            views,
            contents,
        }
    }

    /// A media key: asks the player shown, as the Widget's buttons do.
    pub fn press(&self, button: Button) {
        if let Some(source) = &self.source {
            source.press(button);
        }
    }

    /// A new view, showing the player shown now and at each change until it goes. A click on its
    /// title opens the Painel de mídia below it, the middle button plays and pauses.
    pub fn view(&self, panels: &Panels) -> gtk::Box {
        let shown = self.source.as_ref().and_then(Source::shown);
        let source = self.source.clone();
        let view = zones::island_media(shown.as_ref(), move |button| {
            if let Some(source) = &source {
                source.press(button);
            }
        });
        if let Some(title) = view.first_child().and_downcast::<gtk::Button>() {
            let middle = gtk::GestureClick::builder().button(gdk::BUTTON_MIDDLE).build();
            let media = self.clone();
            middle.connect_released(move |_, _, _, _| media.press(Button::PlayPause));
            title.add_controller(middle);
            let (media, panels) = (self.clone(), panels.clone());
            title.connect_clicked(move |title| {
                let name = gettext("Mídia");
                panels.toggle(title.upcast_ref(), panel::WIDGET_PANEL, &name, || media.panel());
            });
        }
        self.views.borrow_mut().push(view.downgrade());
        if let Some(source) = &self.source {
            source.set_watched(true);
        }
        view
    }

    /// The Painel de mídia's content, made anew each time it opens, which follows the player
    /// shown until it goes: the cover (the icon of a song, when there is none to show), the title
    /// and the artists, and the three buttons. With no player at all it says so, and the buttons
    /// are dimmed.
    pub fn panel(&self) -> gtk::Widget {
        let root = widget_panel::root("media-panel");
        let cover = Cover::new();
        let title = gtk::Label::builder()
            .xalign(0.0)
            .wrap(true)
            .wrap_mode(pango::WrapMode::WordChar)
            .lines(2)
            .ellipsize(pango::EllipsizeMode::End)
            .max_width_chars(widget_panel::NAME_WIDTH / 3)
            .build();
        title.add_css_class("media-title");
        let artists = widget_panel::line("");
        // what it asks for: the column is as wide as the Painel leaves, whatever the text size
        artists.set_max_width_chars(widget_panel::NAME_WIDTH / 3);
        artists.add_css_class("media-artists");
        let buttons: Vec<gtk::Button> = [Button::Previous, Button::PlayPause, Button::Next]
            .into_iter()
            .map(|which| {
                let button = gtk::Button::new();
                button.add_css_class("flat");
                button.add_css_class("media-button");
                button.set_hexpand(true);
                let source = self.source.clone();
                button.connect_clicked(move |_| {
                    if let Some(source) = &source {
                        source.press(which);
                    }
                });
                button
            })
            .collect();
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        controls.add_css_class("media-controls");
        controls.set_valign(gtk::Align::End);
        // the three share the column, each a target as wide as a third of it
        controls.set_homogeneous(true);
        for button in &buttons {
            controls.append(button);
        }
        let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text.append(&title);
        text.append(&artists);
        let side = gtk::Box::new(gtk::Orientation::Vertical, 8);
        side.set_hexpand(true);
        side.append(&text);
        // the buttons at the foot of the cover's height, whatever the words take
        let spring = gtk::Box::new(gtk::Orientation::Vertical, 0);
        spring.set_vexpand(true);
        side.append(&spring);
        side.append(&controls);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        row.append(&cover.frame);
        row.append(&side);
        root.append(&row);
        let pane = Rc::new(lyrics::Pane::new());
        // as far under the cover as the 12 px the Painel puts round its rules (`.panel-rule`)
        pane.root.set_margin_top(LYRICS_GAP);
        root.append(&pane.root);

        let weak = root.downgrade();
        let show = move |shown: Option<&Shown>| {
            let Some(root) = weak.upgrade() else { return };
            let player = shown.is_some();
            cover.show(shown);
            // a song with no title has its artists in the title's place
            let (words, with) = match shown {
                Some(shown) if shown.title.is_empty() => (shown.artists.as_str(), ""),
                Some(shown) => (shown.title.as_str(), shown.artists.as_str()),
                None => ("", ""),
            };
            let words = match (player, words.is_empty()) {
                (false, _) => gettext("Nenhum tocador"),
                (true, true) => gettext("Sem título"),
                (true, false) => words.to_owned(),
            };
            title.set_label(&words);
            title.set_tooltip_text(Some(&words));
            artists.set_label(with);
            artists.set_visible(!with.is_empty());
            let idle = Shown::nothing();
            for (button, (can, icon, name)) in
                buttons.iter().zip(zones::media_buttons(shown.unwrap_or(&idle)))
            {
                button.set_icon_name(icon);
                button.set_sensitive(can);
                button.set_tooltip_text(Some(&name));
                button.update_property(&[gtk::accessible::Property::Label(&name)]);
            }
            pane.update(shown);
            panel::fit(&root);
        };
        show(self.source.as_ref().and_then(Source::shown).as_ref());
        let mut contents = self.contents.borrow_mut();
        contents.retain(|(root, _)| root.upgrade().is_some());
        contents.push((root.downgrade(), Rc::new(show)));
        drop(contents);
        root.upcast()
    }
}

/// The cover: the picture of a song, or the icon of one in its place.
struct Cover {
    /// As big as [`COVER`] whatever the picture is: the picture is laid over a place that has that
    /// size, and does not give the frame its own.
    frame: gtk::Overlay,
    picture: gtk::Picture,
    none: gtk::Image,
}

impl Cover {
    fn new() -> Self {
        let none = gtk::Image::new();
        // asked of the theme in use, which answers with the first it has: a name it lacks would
        // be the picture of a missing icon. Adwaita's name first, then the one Breeze has
        let theme = gtk::IconTheme::for_display(&none.display());
        let note = [FALLBACK_ICON, "emblem-music-symbolic"]
            .into_iter()
            .find(|name| theme.has_icon(name))
            .unwrap_or(FALLBACK_ICON);
        none.set_icon_name(Some(note));
        none.set_pixel_size(32);
        none.add_css_class("media-cover-none");
        none.set_halign(gtk::Align::Center);
        none.set_valign(gtk::Align::Center);
        none.update_property(&[gtk::accessible::Property::Label(&gettext("Sem capa"))]);
        let picture = gtk::Picture::new();
        picture.set_content_fit(gtk::ContentFit::Cover);
        picture.set_can_shrink(true);
        picture.set_visible(false);
        // named for a screen reader, which reads the song from the words beside it
        picture.update_property(&[gtk::accessible::Property::Label(&gettext("Capa"))]);
        let frame = gtk::Overlay::new();
        frame.add_css_class("media-cover");
        frame.set_size_request(COVER, COVER);
        frame.set_halign(gtk::Align::Start);
        frame.set_valign(gtk::Align::Start);
        frame.set_overflow(gtk::Overflow::Hidden);
        frame.set_child(Some(&none));
        frame.add_overlay(&picture);
        Self { frame, picture, none }
    }

    /// Shows the picture in `file`, or the icon for none, or for one that cannot be shown.
    fn show(&self, shown: Option<&Shown>) {
        let texture = shown.and_then(|shown| {
            match shown.cover.as_deref() {
                Some(file) => crate::avisos::file_texture(file),
                // taken by the source: a picture that went through its checks
                None => shown.fetched.as_ref().and_then(|bytes| gdk::Texture::from_bytes(bytes).ok()),
            }
        });
        self.picture.set_paintable(texture.as_ref());
        self.picture.set_visible(texture.is_some());
        self.none.set_visible(texture.is_none());
    }
}

/// Reads `media.toml` again whenever it is saved, once the save settles, as the other files are.
fn follow_options(source: Source) -> Vec<gio::FileMonitor> {
    let file = koema_config::dir().join(Options::FILE);
    let pending = Rc::new(std::cell::Cell::new(false));
    let monitors: Vec<gio::FileMonitor> = koema_config::watched(file)
        .into_iter()
        .filter_map(|file| {
            gio::File::for_path(file)
                .monitor_file(gio::FileMonitorFlags::NONE, None::<&gio::Cancellable>)
                .ok()
        })
        .collect();
    for monitor in &monitors {
        let (source, pending) = (source.clone(), pending.clone());
        monitor.connect_changed(move |_, _, _, _| {
            if !pending.replace(true) {
                let (source, pending) = (source.clone(), pending.clone());
                glib::timeout_add_local_once(koema_config::SAVE_SETTLE, move || {
                    pending.set(false);
                    source.set_options(read_options(&source.options()));
                });
            }
        });
    }
    monitors
}
