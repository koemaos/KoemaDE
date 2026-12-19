//! `koema-painel --escolher-tela`: the window xdg-desktop-portal-wlr runs as its
//! `chooser_cmd` when a program asks to see the screen. It lists the monitors and the windows it
//! reads on stdin, with the pace of the sharing (30 or 60 frames a second), and prints the line
//! of the one chosen; cancelled, closed or with nothing to offer it prints nothing and exits 1,
//! which shares nothing. It asks even with one monitor: that is the consent. Not the Painel's
//! single instance: each request has its own window. The pace is told to Koema Comp, which only
//! hears the Painel on it, before the line is printed.

use std::{cell::RefCell, io::Read, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_config::appearance::{Appearance, ColorScheme};
use koema_painel::escolher_tela::{Choice, Kind, parse};

/// The window's app id: Koema Comp keeps this window out of the list of windows it offers.
const APP_ID: &str = "org.koema.EscolherTela";

/// What the user chose: the portal's line and the frames a second.
type Chosen = Rc<RefCell<Option<(String, u32)>>>;

/// Runs the chooser; the exit code says whether something was chosen.
pub fn run() -> glib::ExitCode {
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let mut choices = parse(&input);
    if choices.is_empty() {
        return glib::ExitCode::FAILURE;
    }
    // the portal names a window by its title; Koema Comp knows the application
    if let Some(windows) = koema_painel::query::ask("windows") {
        koema_painel::escolher_tela::fill_applications(&mut choices, &windows);
    }
    let choices = Rc::new(choices);
    let chosen: Chosen = Rc::default();
    // GTK tells the compositor its program name as the window's app id
    glib::set_prgname(Some(APP_ID));
    let app = gtk::Application::new(Some(APP_ID), gio::ApplicationFlags::NON_UNIQUE);
    app.connect_activate(glib::clone!(
        #[strong]
        chosen,
        move |app| window(app, &choices, &chosen)
    ));
    // no arguments: GTK would take the mode's own for its options
    app.run_with_args::<&str>(&[]);
    match chosen.take() {
        Some((line, fps)) => {
            // before the portal hears the line: the session it opens takes the pace
            koema_painel::query::tell_share_rate(fps);
            println!("{line}");
            glib::ExitCode::SUCCESS
        }
        None => glib::ExitCode::FAILURE,
    }
}

/// The Painel's look, as the files say it now (claro or escuro, alto contraste, text size and
/// speed of the movement), on the window's display.
fn look(window: &gtk::ApplicationWindow) {
    let dir = koema_config::dir();
    let scheme: ColorScheme = koema_config::shell::chosen_color_scheme(&dir);
    let appearance = koema_config::load(&dir, &Appearance::default()).config;
    let (accessibility, motion) = (appearance.accessibility, appearance.motion);
    let own = koema_shell::accessibility::scale_motion(
        &koema_shell::accessibility::scale_text(include_str!("escolher_tela.css"), accessibility.text_scale),
        motion.speed,
    );
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&(koema_painel::css_in(scheme, &accessibility, &motion) + &own));
    gtk::style_context_add_provider_for_display(
        &gtk::prelude::WidgetExt::display(window),
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
    if let Some(settings) = gtk::Settings::default() {
        settings.set_gtk_interface_color_scheme(match scheme {
            ColorScheme::Light => gtk::InterfaceColorScheme::Light,
            ColorScheme::Dark => gtk::InterfaceColorScheme::Dark,
        });
        koema_shell::accessibility::apply_to_gtk_with(&settings, &accessibility, &motion);
    }
}

/// The row of one choice: a monitor's name and description on a line, a window's title with its
/// application under it.
fn row(choice: &Choice) -> gtk::Box {
    let line = |text: &str| gtk::Label::builder().label(text).xalign(0.0).wrap(true).build();
    let row = gtk::Box::new(gtk::Orientation::Vertical, 2);
    match (choice.kind, choice.detail.is_empty()) {
        (_, true) => row.append(&line(&choice.title)),
        (Kind::Monitor, false) => row.append(&line(&format!("{}: {}", choice.title, choice.detail))),
        (Kind::Window, false) => {
            let title = line(&choice.title);
            title.add_css_class("card-name");
            let detail = line(&choice.detail);
            detail.add_css_class("detail");
            row.append(&title);
            row.append(&detail);
        }
    }
    row
}

fn window(app: &gtk::Application, choices: &Rc<Vec<Choice>>, chosen: &Chosen) {
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::Single);
    for choice in choices.iter() {
        list.append(&row(choice));
    }
    // a heading where the kind changes: "Monitores", then "Janelas"
    list.set_header_func(glib::clone!(
        #[strong]
        choices,
        move |row, before| {
            let kind = |row: &gtk::ListBoxRow| choices.get(row.index() as usize).map(|c| c.kind);
            if before.is_some_and(|before| kind(before) == kind(row)) {
                row.set_header(None::<&gtk::Widget>);
                return;
            }
            let text = match kind(row) {
                Some(Kind::Window) => gettext("Janelas"),
                _ => gettext("Monitores"),
            };
            let heading = gtk::Label::builder().label(text).xalign(0.0).build();
            heading.add_css_class("section-title");
            row.set_header(Some(&heading));
        }
    ));
    list.select_row(list.row_at_index(0).as_ref());
    // a double click or Enter on a row
    list.set_activate_on_single_click(false);
    let scroll = gtk::ScrolledWindow::builder()
        .child(&list)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_height(true)
        .max_content_height(360)
        .build();
    let card = gtk::Box::new(gtk::Orientation::Vertical, 0);
    card.add_css_class("card");
    card.add_css_class("group");
    card.append(&scroll);

    let ask = gtk::Label::builder()
        .label(gettext("Um aplicativo pede para ver a sua tela. Escolha o que compartilhar:"))
        .xalign(0.0)
        .wrap(true)
        .max_width_chars(44)
        .build();
    ask.add_css_class("ask");

    // 30 or 60 frames a second, 30 at the start
    let slow = gtk::ToggleButton::with_label("30");
    let fast = gtk::ToggleButton::with_label("60");
    fast.set_group(Some(&slow));
    slow.set_active(true);
    let pace = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    pace.add_css_class("segmented");
    pace.append(&slow);
    pace.append(&fast);
    pace.set_halign(gtk::Align::End);
    let rate = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let rate_label = gtk::Label::builder()
        .label(gettext("Quadros por segundo"))
        .xalign(0.0)
        .hexpand(true)
        .build();
    rate_label.set_mnemonic_widget(Some(&slow));
    rate.append(&rate_label);
    rate.append(&pace);

    let cancel = gtk::Button::with_label(&gettext("Cancelar"));
    let share = gtk::Button::with_label(&gettext("Compartilhar"));
    share.add_css_class("suggested-action");
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    buttons.append(&cancel);
    buttons.append(&share);
    let content = gtk::Box::new(gtk::Orientation::Vertical, 16);
    content.add_css_class("chooser");
    content.append(&ask);
    content.append(&card);
    content.append(&rate);
    content.append(&buttons);

    let window = gtk::ApplicationWindow::builder()
        .application(app)
        .title(gettext("Compartilhar a tela"))
        .child(&content)
        .default_width(440)
        .build();
    window.add_css_class("koema-painel");
    look(&window);
    window.set_default_widget(Some(&share));

    let choose = glib::clone!(
        #[strong]
        choices,
        #[strong]
        chosen,
        #[weak]
        list,
        #[weak]
        fast,
        #[weak]
        window,
        move || {
            if let Some(row) = list.selected_row() {
                let fps = if fast.is_active() { 60 } else { 30 };
                *chosen.borrow_mut() = choices.get(row.index() as usize).map(|c| (c.line.clone(), fps));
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
