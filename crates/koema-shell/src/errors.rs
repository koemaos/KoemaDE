//! The faixa de erros on screen: on each monitor with a bar, a layer surface right above it,
//! while the model ([`koema_shell::error_strip`]) has lines to show, made anew whenever they
//! change. It never takes the keyboard, so a click on it leaves an open Painel open, and it is on
//! the Top layer, behind a fullscreen window as the bar is.

use std::{cell::RefCell, path::Path, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gdk, gio, glib, prelude::*};
use gtk4_layer_shell::{Edge, Layer, LayerShell};
use koema_config::FileError;
use koema_shell::error_strip::{ErrorStrip, Line, Source};

use crate::koema_comp::KoemaComp;

/// The Tema's name for the strip.
const CLASS: &str = "config-errors";

#[derive(Default)]
struct Strip {
    model: ErrorStrip,
    shown: Vec<Line>,
    app: Option<gtk::Application>,
    /// Each monitor with a bar, with its strip while there are lines.
    monitors: Vec<(gdk::Monitor, Option<gtk::ApplicationWindow>)>,
}

thread_local! {
    static STRIP: RefCell<Strip> = RefCell::default();
    /// Under every Tema: a Tema written before the strip existed still leaves it legible.
    static FALLBACK: gtk::CssProvider = {
        let provider = gtk::CssProvider::new();
        provider.load_from_string(
            ".config-errors { padding: 4px 8px; background: rgb(26, 31, 39); color: rgb(241, 244, 248); }",
        );
        if let Some(display) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &provider,
                gtk::STYLE_PROVIDER_PRIORITY_FALLBACK,
            );
        }
        provider
    };
}

/// `source` finds `errors` now, in place of what it reported before.
pub fn report(source: Source, errors: Vec<FileError>) {
    STRIP.with_borrow_mut(|strip| strip.model.report(source, errors));
    show();
}

/// `source` has `text` to say now, or nothing.
pub fn tell(source: Source, text: Option<String>) {
    STRIP.with_borrow_mut(|strip| strip.model.tell(source, text));
    show();
}

/// Reports the errors of Koema Comp's files, as Koema Comp tells them now and from now on.
pub fn follow(koema_comp: &Rc<KoemaComp>) {
    report(
        Source::KoemaComp,
        koema_comp.received.borrow().config_errors.clone(),
    );
    let weak = Rc::downgrade(koema_comp);
    koema_comp.on_dispatch(move |changed| {
        if let Some(koema_comp) = weak.upgrade().filter(|_| changed) {
            report(
                Source::KoemaComp,
                koema_comp.received.borrow().config_errors.clone(),
            );
        }
    });
}

/// The strip on `monitor`, whenever there is one, until the monitor goes.
pub fn build(app: &gtk::Application, monitor: &gdk::Monitor) {
    FALLBACK.with(|_| ());
    STRIP.with_borrow_mut(|strip| {
        strip.app = Some(app.clone());
        strip.monitors.push((monitor.clone(), None));
    });
    show();
}

/// Makes the strips anew if their lines changed, and the missing ones.
fn show() {
    let gone: Vec<_> = STRIP.with_borrow_mut(|strip| {
        // a monitor gone took its strip along
        strip.monitors.retain(|(monitor, _)| monitor.is_valid());
        let lines = strip.model.lines(&koema_config::dir());
        if lines == strip.shown {
            return Vec::new();
        }
        strip.shown = lines;
        strip
            .monitors
            .iter_mut()
            .filter_map(|(_, window)| window.take())
            .collect()
    });
    // before the new ones, which then go right above the bar
    for window in gone {
        window.destroy();
    }
    STRIP.with_borrow_mut(|strip| {
        let Some(app) = strip.app.clone().filter(|_| !strip.shown.is_empty()) else {
            return;
        };
        let lines = strip.shown.clone();
        for (monitor, window) in &mut strip.monitors {
            if window.is_none() {
                *window = Some(window_on(&app, monitor, &lines));
            }
        }
    });
}

fn window_on(app: &gtk::Application, monitor: &gdk::Monitor, lines: &[Line]) -> gtk::ApplicationWindow {
    let window = gtk::ApplicationWindow::new(app);
    window.set_title(Some(&crate::on_monitor(&gettext("Faixa de erros"), monitor)));
    window.init_layer_shell(); // before the window is realised
    window.set_monitor(Some(monitor));
    // as the bar does: never moved to another monitor
    monitor.connect_invalidate(glib::clone!(
        #[weak]
        window,
        move |_| window.destroy()
    ));
    window.set_respect_close(true);
    window.set_layer(Layer::Top);
    window.set_namespace(Some("koema-config-errors"));
    for edge in [Edge::Bottom, Edge::Left, Edge::Right] {
        window.set_anchor(edge, true);
    }
    // shortcut: a Tema saved while it is shown does not change its height, which gtk4-layer-shell
    // 1.3 takes only from a new default size (see the bar in main.rs); it gets it once its lines
    // change. Do as the bar does if a Tema's padding or font ever shows clipped
    window.set_default_size(0, 0);
    // the strip draws everything, as the bar does
    window.remove_css_class("background");

    let strip = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    strip.add_css_class(CLASS);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list.set_hexpand(true);
    for line in lines {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.add_css_class("config-error");
        if let Some(file) = line.file.clone() {
            let open = gtk::Button::with_label(&gettext("Abrir"));
            open.add_css_class("config-error-open");
            open.connect_clicked(move |button| open_in_editor(button, &file));
            row.append(&open);
        }
        let text = gtk::Label::new(Some(&line.text));
        text.set_xalign(0.0);
        text.set_wrap(true);
        text.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        row.append(&text);
        list.append(&row);
    }
    strip.append(&list);
    let dismiss = gtk::Button::with_label(&gettext("Dispensar"));
    dismiss.add_css_class("config-errors-dismiss");
    dismiss.set_valign(gtk::Align::Center);
    dismiss.connect_clicked(|_| {
        STRIP.with_borrow_mut(|strip| strip.model.dismiss());
        // out of the click: it closes the strip the button is on
        glib::idle_add_local_once(show);
    });
    strip.append(&dismiss);
    window.set_child(Some(&strip));
    // windows and Painéis go above it, never under it
    window.auto_exclusive_zone_enable();
    window.connect_map(|window| crate::blur::request(window, CLASS));
    window.present();
    window
}

/// Opens `file` in the default text editor, whatever kind of text it holds: a Tema's CSS too.
fn open_in_editor(button: &gtk::Button, file: &Path) {
    let Some(editor) = gio::AppInfo::default_for_type("text/plain", false) else {
        eprintln!("{}", gettext("Koema Shell: não há editor de texto padrão"));
        return;
    };
    if !koema_shell::accounts::parental::current().allows(&editor) {
        return;
    }
    let context = button.display().app_launch_context();
    if let Err(error) = editor.launch(&[gio::File::for_path(file)], Some(&context)) {
        eprintln!("{} {error}", gettext("Koema Shell: o editor de texto não abriu:"));
    }
}
