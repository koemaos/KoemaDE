//! `koema-painel --escolher-tela`: the window xdg-desktop-portal-wlr runs as its
//! `chooser_cmd` when a program asks to see the screen. It lists the monitors it reads on stdin
//! and prints the line of the one chosen; cancelled, closed or with no monitor it prints nothing
//! and exits 1, which shares nothing. It asks even with one monitor: that is the consent. Not the
//! Painel's single instance: each request has its own window.

use std::{cell::RefCell, io::Read, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_painel::escolher_tela::{Monitor, parse};

/// Runs the chooser; the exit code says whether something was chosen.
pub fn run() -> glib::ExitCode {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let monitors = Rc::new(parse(&input));
    if monitors.is_empty() {
        return glib::ExitCode::FAILURE;
    }
    let chosen: Rc<RefCell<Option<String>>> = Rc::default();
    let app = gtk::Application::new(None::<&str>, gio::ApplicationFlags::NON_UNIQUE);
    app.connect_activate(glib::clone!(
        #[strong]
        chosen,
        move |app| window(app, &monitors, &chosen)
    ));
    // no arguments: GTK would take the mode's own for its options
    app.run_with_args::<&str>(&[]);
    match chosen.take() {
        Some(line) => {
            println!("{line}");
            glib::ExitCode::SUCCESS
        }
        None => glib::ExitCode::FAILURE,
    }
}

fn window(app: &gtk::Application, monitors: &Rc<Vec<Monitor>>, chosen: &Rc<RefCell<Option<String>>>) {
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    for monitor in monitors.iter() {
        let text = if monitor.description.is_empty() {
            monitor.name.clone()
        } else {
            format!("{}: {}", monitor.name, monitor.description)
        };
        let label = gtk::Label::builder().label(text).xalign(0.0).wrap(true).build();
        label.set_margin_top(8);
        label.set_margin_bottom(8);
        label.set_margin_start(12);
        label.set_margin_end(12);
        list.append(&label);
    }
    list.select_row(list.row_at_index(0).as_ref());
    // a double click or Enter on a row
    list.set_activate_on_single_click(false);

    let ask = gtk::Label::builder()
        .label(gettext(
            "Um aplicativo pede para ver a sua tela. Escolha o monitor:",
        ))
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(40)
        .build();
    let cancel = gtk::Button::with_label(&gettext("Cancelar"));
    let share = gtk::Button::with_label(&gettext("Compartilhar"));
    share.add_css_class("suggested-action");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    buttons.append(&cancel);
    buttons.append(&share);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
    content.set_margin_top(16);
    content.set_margin_bottom(16);
    content.set_margin_start(16);
    content.set_margin_end(16);
    content.append(&ask);
    content.append(&list);
    content.append(&buttons);

    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title(gettext("Compartilhar a tela"))
        .child(&content)
        .default_width(360)
        .build();
    window.set_default_widget(Some(&share));

    let choose = glib::clone!(
        #[strong]
        monitors,
        #[strong]
        chosen,
        #[weak]
        list,
        #[weak]
        window,
        move || {
            if let Some(row) = list.selected_row() {
                *chosen.borrow_mut() = monitors.get(row.index() as usize).map(|m| m.line.clone());
                window.close();
            }
        }
    );
    share.connect_clicked(glib::clone!(
        #[strong]
        choose,
        move |_| choose()
    ));
    list.connect_row_activated(glib::clone!(
        #[strong]
        choose,
        move |_, _| choose()
    ));
    cancel.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| window.close()
    ));
    // Esc: only the window's keys, so that a row's own are not taken
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                window.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));
    window.add_controller(keys);
    window.present();
    list.grab_focus();
}
