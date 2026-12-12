//! The one view in the library: the zones of a Barra de Tarefas and of a bar of the Ilha around
//! their widgets, with the names a Tema styles them by (documented in `themes/koema-escuro.css`),
//! and the Ilha's Widgets drawn from data already read, whatever its source. The shell's bars and
//! the Painel de Configurações' previews are both laid out here, so the two never differ.

use gtk4::{self as gtk, prelude::*};
use koema_config::island::Width;

/// The zones of a bar, as in Windows 11: in the centre the Menu Iniciar button and the apps, on
/// the right the tray, the button of the Ajustes rápidos, the clock and, at the very edge,
/// `show_desktop`, if there is one. `workspaces`, the alternador de Áreas de Trabalho, comes
/// right after the Menu Iniciar button.
pub fn zones(
    start_button: &impl IsA<gtk::Widget>,
    apps: &impl IsA<gtk::Widget>,
    tray: &impl IsA<gtk::Widget>,
    quick_settings: &impl IsA<gtk::Widget>,
    clock: &impl IsA<gtk::Widget>,
    show_desktop: Option<&gtk::Button>,
    workspaces: Option<&gtk::Box>,
) -> gtk::CenterBox {
    let center = zone("taskbar-center");
    center.append(start_button);
    if let Some(workspaces) = workspaces {
        center.append(workspaces);
    }
    // more apps than the bar holds: the ones that do not fit are cut, and the wheel brings them,
    // rather than the bar growing wider than its monitor and its right end leaving the screen
    let held = gtk::ScrolledWindow::builder()
        .child(apps)
        .hscrollbar_policy(gtk::PolicyType::External)
        .vscrollbar_policy(gtk::PolicyType::Never)
        .propagate_natural_width(true)
        .propagate_natural_height(true)
        .build();
    center.append(&held);
    let right = zone("taskbar-right");
    right.append(tray);
    right.append(quick_settings);
    right.append(clock);
    if let Some(show_desktop) = show_desktop {
        right.append(show_desktop);
    }
    let zones = gtk::CenterBox::new();
    zones.set_hexpand(true);
    zones.set_center_widget(Some(&center));
    zones.set_end_widget(Some(&right));
    zones
}

/// The sign that the screen is being captured, for the right of a Barra de Tarefas: an icon,
/// shown only while `on`. It is not a Widget, so that no configuration leaves it out.
pub fn taskbar_sharing(on: bool) -> gtk::Image {
    let sign = gtk::Image::from_icon_name("media-record-symbolic");
    sign.add_css_class("taskbar-sharing");
    sign.set_tooltip_text(Some(&gettextrs::gettext("A tela está sendo compartilhada")));
    sign.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "A tela está sendo compartilhada",
    ))]);
    sign.set_visible(on);
    sign
}

/// Puts a bar's Menu Iniciar button, alternador and apps, made by [`zones`], at the left end of
/// the bar or back at its centre.
pub fn align(zones: &gtk::CenterBox, alignment: koema_config::shell::Alignment) {
    use koema_config::shell::Alignment;
    let Some(center) = zones.center_widget().or_else(|| zones.start_widget()) else {
        return;
    };
    zones.set_center_widget(gtk::Widget::NONE);
    zones.set_start_widget(gtk::Widget::NONE);
    match alignment {
        Alignment::Center => zones.set_center_widget(Some(&center)),
        Alignment::Left => zones.set_start_widget(Some(&center)),
    }
}

/// Names `bar`, a `.taskbar`, for its size: `.taskbar-small`, `.taskbar-medium` or
/// `.taskbar-large`, for the Tema to give each its height and its icons' size.
pub fn size(bar: &gtk::Box, size: koema_config::shell::Size) {
    for (other, name) in koema_config::shell::Size::VALUES {
        let class = format!("taskbar-{name}");
        match other == size {
            true => bar.add_css_class(&class),
            false => bar.remove_css_class(&class),
        }
    }
}

/// An app's button in `.taskbar-apps`, flat as the Tema expects it, with its name for the
/// tooltip and the screen reader.
pub fn app_button(child: &impl IsA<gtk::Widget>, name: &str) -> gtk::Button {
    let button = gtk::Button::builder().child(child).tooltip_text(name).build();
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    button.add_css_class("flat");
    button.add_css_class("taskbar-app"); // a Tema's names for it, in koema-escuro.css
    button
}

/// The bar's strip at the screen's edge that shows the desktop; `shown`: a press now brings the
/// windows back, which is what it is then named for the tooltip and the screen reader.
pub fn show_desktop_strip(shown: bool) -> gtk::Button {
    let strip = gtk::Button::new();
    strip.add_css_class("flat");
    strip.add_css_class("taskbar-show-desktop");
    set_desktop_shown(&strip, shown);
    strip
}

/// Names [`show_desktop_strip`] for what a press on it does now.
pub fn set_desktop_shown(strip: &gtk::Button, shown: bool) {
    let name = if shown {
        gettextrs::gettext("Devolver as janelas")
    } else {
        gettextrs::gettext("Mostrar a área de trabalho")
    };
    strip.set_tooltip_text(Some(&name));
    strip.update_property(&[gtk::accessible::Property::Label(&name)]);
}

/// The bar's button that opens the Ajustes rápidos.
pub fn quick_settings_button() -> gtk::Button {
    let name = gettextrs::gettext("Ajustes rápidos");
    let button = gtk::Button::builder()
        .icon_name("preferences-system-symbolic")
        .tooltip_text(&name)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&name)]);
    button.add_css_class("flat");
    button.add_css_class("taskbar-quick-settings");
    button
}

/// A zone named `name` for the Tema.
pub fn zone(name: &str) -> gtk::Box {
    let zone = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    zone.add_css_class(name);
    zone
}

/// The three Zonas of a bar of the Ilha, each with the views of its Widgets in order: side by
/// side on a bar as wide as its Widgets, at the ends and in the middle of one as wide as the
/// monitor.
pub fn island(
    width: Width,
    left: &[gtk::Widget],
    center: &[gtk::Widget],
    right: &[gtk::Widget],
) -> gtk::Widget {
    let with = |name, widgets: &[gtk::Widget]| {
        let zone = zone(name);
        for widget in widgets {
            zone.append(widget);
        }
        // a Zona with no Widget must not leave its margin between the other two
        zone.set_visible(!widgets.is_empty());
        zone
    };
    let [left, center, right] = [
        with("island-left", left),
        with("island-center", center),
        with("island-right", right),
    ];
    match width {
        // not a CenterBox, which would leave the room of the wider side on the other one
        Width::Content => {
            let zones = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            zones.append(&left);
            zones.append(&center);
            zones.append(&right);
            zones.upcast()
        }
        Width::Full => {
            let zones = gtk::CenterBox::new();
            zones.set_hexpand(true);
            zones.set_start_widget(Some(&left));
            zones.set_center_widget(Some(&center));
            zones.set_end_widget(Some(&right));
            zones.upcast()
        }
    }
}

/// The Ilha's clock showing `text`, as [`crate::clock::text`] makes it.
pub fn island_clock(text: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_justify(gtk::Justification::Center);
    label.add_css_class("island-clock");
    label
}

/// The Ilha's keyboard layout showing `shown`, as [`crate::keyboard_layout::shown`] makes it:
/// a button, which a screen reader can click too.
pub fn island_keyboard_layout(shown: Option<&crate::keyboard_layout::Shown>) -> gtk::Button {
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.add_css_class("island-keyboard-layout");
    show_keyboard_layout(&button, shown);
    button
}

/// Shows `shown` on a view made by [`island_keyboard_layout`], hidden for none.
pub fn show_keyboard_layout(button: &gtk::Button, shown: Option<&crate::keyboard_layout::Shown>) {
    button.set_visible(shown.is_some());
    if let Some(shown) = shown {
        button.set_label(&shown.text);
        button.set_tooltip_text(Some(&shown.tooltip));
    }
}

/// The Ilha's count of Notificações showing `shown`, as [`crate::notifications::count_shown`]
/// makes it: a button with an icon and the number, which opens the Histórico. Hidden for none.
pub fn island_notifications(shown: Option<&crate::notifications::CountShown>) -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    // Adwaita has the first name and Breeze the second
    content.append(&gtk::Image::from_gicon(&gio::ThemedIcon::from_names(&[
        "preferences-system-notifications-symbolic",
        "notifications-symbolic",
    ])));
    content.append(&gtk::Label::new(None));
    let count = gtk::Button::builder().child(&content).build();
    // its name for a screen reader, which then reads the tooltip
    count.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Notificações",
    ))]);
    count.add_css_class("flat");
    count.add_css_class("island-notifications");
    show_notifications(&count, shown);
    count
}

/// Shows `shown` on a view made by [`island_notifications`]: hidden for none, dimmed while
/// another program answers.
pub fn show_notifications(count: &gtk::Button, shown: Option<&crate::notifications::CountShown>) {
    count.set_visible(shown.is_some());
    let Some(shown) = shown else { return };
    let label = count.child().and_then(|content| content.last_child());
    let label = label.and_downcast::<gtk::Label>().unwrap();
    label.set_label(&shown.text);
    label.set_visible(!shown.text.is_empty());
    count.set_tooltip_text(Some(&shown.tooltip));
    count.set_sensitive(shown.ours);
}

/// The Ilha's button that opens the Ajustes rápidos.
pub fn island_quick_settings() -> gtk::Button {
    let name = gettextrs::gettext("Ajustes rápidos");
    let button = gtk::Button::builder()
        .icon_name("preferences-system-symbolic")
        .tooltip_text(&name)
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&name)]);
    button.add_css_class("flat");
    button.add_css_class("island-quick-settings");
    button
}

/// The Ilha's Bluetooth showing `shown`, as [`crate::bluetooth::shown`] makes it: a button with
/// the icon of its state, which opens the Ajustes rápidos. [`show_bluetooth`] changes it.
pub fn island_bluetooth(shown: &crate::bluetooth::Shown) -> gtk::Button {
    let button = gtk::Button::builder().child(&gtk::Image::new()).build();
    // its name for a screen reader, which then reads the tooltip
    button.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext("Bluetooth"))]);
    button.add_css_class("flat");
    button.add_css_class("island-bluetooth");
    show_bluetooth(&button, shown);
    button
}

/// Shows `shown` on a view made by [`island_bluetooth`]: marked while a device is connected.
pub fn show_bluetooth(button: &gtk::Button, shown: &crate::bluetooth::Shown) {
    let icon = button.child().and_downcast::<gtk::Image>().unwrap();
    icon.set_from_gicon(&gio::ThemedIcon::from_names(&shown.icons));
    button.set_tooltip_text(Some(&shown.tooltip));
    if shown.connected {
        button.add_css_class("connected");
    } else {
        button.remove_css_class("connected");
    }
}

/// The Ilha's network showing `shown`, as [`crate::network::shown`] makes it: a button with the
/// icon of its state, which opens the Ajustes rápidos. [`show_network`] changes it.
pub fn island_network(shown: &crate::network::Shown) -> gtk::Button {
    let button = gtk::Button::builder().child(&gtk::Image::new()).build();
    // its name for a screen reader, which then reads the tooltip
    button.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext("Rede"))]);
    button.add_css_class("flat");
    button.add_css_class("island-network");
    show_network(&button, shown);
    button
}

/// Shows `shown` on a view made by [`island_network`].
pub fn show_network(button: &gtk::Button, shown: &crate::network::Shown) {
    let icon = button.child().and_downcast::<gtk::Image>().unwrap();
    icon.set_from_gicon(&gio::ThemedIcon::from_names(&shown.icons));
    button.set_tooltip_text(Some(&shown.tooltip));
}

/// The Ilha's Não perturbe showing `shown`, as [`crate::notifications::quiet_shown`] makes it:
/// a button pressed while it is on, which a screen reader can click too.
pub fn island_do_not_disturb(shown: &crate::notifications::QuietShown) -> gtk::ToggleButton {
    let button = gtk::ToggleButton::builder()
        .child(&gtk::Image::from_icon_name("notifications-disabled-symbolic"))
        .build();
    button.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Não perturbe",
    ))]);
    button.add_css_class("flat");
    button.add_css_class("island-do-not-disturb");
    show_do_not_disturb(&button, shown);
    button
}

/// Shows `shown` on a view made by [`island_do_not_disturb`]: dimmed while another program
/// answers.
pub fn show_do_not_disturb(button: &gtk::ToggleButton, shown: &crate::notifications::QuietShown) {
    if button.is_active() != shown.on {
        button.set_active(shown.on);
    }
    button.set_tooltip_text(Some(&shown.tooltip));
    button.set_sensitive(shown.ours);
}

/// The Ilha's Tiling layout showing `name`, as [`crate::tiling::layout_shown`] makes it: a
/// button, which a screen reader can click too; hidden for none.
pub fn island_tiling_layout(name: Option<&str>) -> gtk::Button {
    let button = gtk::Button::new();
    button.add_css_class("flat");
    button.add_css_class("island-tiling-layout");
    show_tiling_layout(&button, name);
    button
}

/// Shows `name` on a view made by [`island_tiling_layout`], hidden for none.
pub fn show_tiling_layout(button: &gtk::Button, name: Option<&str>) {
    button.set_visible(name.is_some());
    if let Some(name) = name {
        button.set_label(name);
        // TRANSLATORS: the tooltip of the Ilha's Tiling layout
        button.set_tooltip_text(Some(&gettextrs::gettext(
            "Layout do Tiling: clique para o próximo, clique direito para o anterior; a roda do mouse percorre",
        )));
    }
}

/// The Ilha's Pilha, as [`crate::tiling::stack`] gives it: a button for each window, in order,
/// with its app's icon and its title for the tooltip and the screen reader, the one shown
/// marked; a click on one calls `show` with its place. Hidden with no window.
pub fn island_stack(
    windows: Vec<(gtk::Image, String, bool)>,
    show: impl Fn(usize) + Clone + 'static,
) -> gtk::Box {
    let stack = zone("island-stack");
    stack.set_visible(!windows.is_empty());
    for (place, (icon, title, shown)) in windows.into_iter().enumerate() {
        let entry = gtk::ToggleButton::builder()
            .child(&icon)
            .active(shown)
            .tooltip_text(&title)
            .build();
        entry.update_property(&[gtk::accessible::Property::Label(&title)]);
        entry.add_css_class("flat");
        entry.add_css_class("island-stack-window");
        let show = show.clone();
        entry.connect_clicked(move |entry| {
            // a click toggles it, but the mark is koemaWM's to change
            entry.set_active(shown);
            show(place);
        });
        stack.append(&entry);
    }
    stack
}

/// One button of the Ilha's control of the Tiling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlButton {
    Tiling,
    Monocle,
    Floating,
}

/// The Ilha's control of the Tiling: those of its three buttons that `buttons` (Tiling,
/// monóculo, flutuante) keeps, each down while on, as [`crate::tiling::control`] gives it; a
/// click calls `press` with the button and the state asked for, and the button changes only
/// when [`show_tiling_control`] says koemaWM did. Hidden for none.
pub fn island_tiling_control(
    buttons: [bool; 3],
    shown: Option<&crate::tiling::Control>,
    press: impl Fn(ControlButton, bool) + Clone + 'static,
) -> gtk::Box {
    let control = zone("island-tiling-control");
    // shortcut: words on the buttons; a Tema that wants icons draws them by the classes
    let all = [
        (ControlButton::Tiling, gettextrs::gettext("Tiling"), "tiling"),
        (ControlButton::Monocle, gettextrs::gettext("Monóculo"), "monocle"),
        (
            ControlButton::Floating,
            gettextrs::gettext("Flutuante"),
            "floating",
        ),
    ];
    for ((button, label, class), _) in all.into_iter().zip(buttons).filter(|(_, kept)| *kept) {
        let entry = gtk::ToggleButton::with_label(&label);
        entry.add_css_class("flat");
        entry.add_css_class("island-tiling-control-button");
        entry.add_css_class(class);
        let press = press.clone();
        entry.connect_clicked(move |entry| {
            // the click toggled it: what is asked for is that, and the button goes back to what
            // koemaWM last told until it tells otherwise
            let asked = entry.is_active();
            entry.set_active(!asked);
            press(button, asked);
        });
        control.append(&entry);
    }
    show_tiling_control(&control, shown);
    control
}

/// Shows `shown` on a view made by [`island_tiling_control`], hidden for none.
pub fn show_tiling_control(control: &gtk::Box, shown: Option<&crate::tiling::Control>) {
    control.set_visible(shown.is_some() && control.first_child().is_some());
    let Some(shown) = shown else {
        return;
    };
    let mut next = control.first_child();
    while let Some(entry) = next.and_downcast::<gtk::ToggleButton>() {
        let state = if entry.has_css_class("tiling") {
            Some(shown.tiling)
        } else if entry.has_css_class("monocle") {
            shown.monocle
        } else {
            shown.floating
        };
        entry.set_sensitive(state.is_some());
        entry.set_active(state == Some(true));
        next = entry.next_sibling();
    }
}

/// The Ilha's title of the active window, as [`crate::window_title::shown`] gives it; hidden
/// with none. [`show_window_title`] changes it.
pub fn island_window_title(title: Option<&crate::window_title::Title>) -> gtk::Label {
    let label = gtk::Label::new(None);
    label.add_css_class("island-window-title");
    show_window_title(&label, title);
    label
}

/// Shows `title` in a [`island_window_title`]: cut, whole in the tooltip.
pub fn show_window_title(label: &gtk::Label, title: Option<&crate::window_title::Title>) {
    label.set_label(title.map_or("", |title| &title.shown));
    label.set_tooltip_text(title.map(|title| title.whole.as_str()));
    label.set_visible(title.is_some());
}

/// The Ilha's volume showing `shown`, as [`crate::volume::shown`] makes it: a button with the
/// icon and the volume, which a screen reader can click too. [`show_volume`] changes it.
pub fn island_volume(shown: &crate::volume::Shown) -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    content.append(&gtk::Image::new());
    content.append(&gtk::Label::new(None));
    let button = gtk::Button::builder().child(&content).build();
    // its name for a screen reader, which then reads the tooltip
    button.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext("Volume"))]);
    button.add_css_class("flat");
    button.add_css_class("island-volume");
    show_volume(&button, shown);
    button
}

/// Shows `shown` on a view made by [`island_volume`]: muted marked, dimmed without an output.
pub fn show_volume(button: &gtk::Button, shown: &crate::volume::Shown) {
    let content = button.child().unwrap();
    let icon = content.first_child().and_downcast::<gtk::Image>().unwrap();
    let label = icon.next_sibling().and_downcast::<gtk::Label>().unwrap();
    icon.set_icon_name(Some(shown.icon));
    label.set_label(&shown.text);
    label.set_visible(!shown.text.is_empty());
    button.set_tooltip_text(Some(&shown.tooltip));
    button.set_sensitive(shown.output);
    if shown.muted {
        button.add_css_class("muted");
    } else {
        button.remove_css_class("muted");
    }
}

/// The Ilha's Áreas de Trabalho: an entry for each, in order, numbered from 1, the visible ones
/// marked; a click on one calls `activate` with its place.
pub fn island_workspaces(visible: &[bool], activate: impl Fn(usize) + Clone + 'static) -> gtk::Box {
    workspaces("island", visible, activate)
}

/// The same on the Barra de Tarefas, its alternador de Áreas de Trabalho, named
/// `.taskbar-workspaces` and `.taskbar-workspace` for the Tema.
pub fn taskbar_workspaces(visible: &[bool], activate: impl Fn(usize) + Clone + 'static) -> gtk::Box {
    workspaces("taskbar", visible, activate)
}

fn workspaces(of: &str, visible: &[bool], activate: impl Fn(usize) + Clone + 'static) -> gtk::Box {
    let areas = zone(&format!("{of}-workspaces"));
    for (place, &shown) in visible.iter().enumerate() {
        let number = (place + 1).to_string();
        // TRANSLATORS: an Área de Trabalho in the Ilha or on the bar, by its number
        let name = gettextrs::gettext("Área de Trabalho {n}").replace("{n}", &number);
        // a child of its own: a button's label would name it, over the name below
        let entry = gtk::ToggleButton::builder()
            .child(&gtk::Label::new(Some(&number)))
            .active(shown)
            .tooltip_text(&name)
            .build();
        entry.update_property(&[gtk::accessible::Property::Label(&name)]);
        entry.add_css_class("flat");
        entry.add_css_class(&format!("{of}-workspace"));
        let activate = activate.clone();
        entry.connect_clicked(move |entry| {
            // a click toggles it, but the mark is the Área list's to change
            entry.set_active(shown);
            activate(place);
        });
        areas.append(&entry);
    }
    areas
}

/// The Ilha's media Widget, as [`crate::media::Media::shown`] gives it: the title and artists,
/// then previous, play or pause, and next, buttons a screen reader can click too; hidden with
/// nothing to show. A click calls `press` with its button. [`show_media`] changes it.
pub fn island_media(
    shown: Option<&crate::media::Shown>,
    press: impl Fn(crate::media::Button) + Clone + 'static,
) -> gtk::Box {
    use crate::media::Button;
    let media = zone("island-media");
    let title = gtk::Label::new(None);
    title.add_css_class("island-media-title");
    media.append(&title);
    for button in [Button::Previous, Button::PlayPause, Button::Next] {
        let view = gtk::Button::new();
        view.add_css_class("flat");
        view.add_css_class("island-media-button");
        let press = press.clone();
        view.connect_clicked(move |_| press(button));
        media.append(&view);
    }
    show_media(&media, shown);
    media
}

/// Shows `shown` in a [`island_media`]: the text cut, whole in the tooltip, and a button the
/// player cannot answer dimmed.
pub fn show_media(media: &gtk::Box, shown: Option<&crate::media::Shown>) {
    use gettextrs::gettext;
    media.set_visible(shown.is_some());
    let (Some(shown), Some(title)) = (shown, media.first_child().and_downcast::<gtk::Label>()) else {
        return;
    };
    title.set_label(&shown.text.shown);
    title.set_tooltip_text(Some(&shown.text.whole));
    // TRANSLATORS: the buttons of the Ilha's media Widget, for the player shown
    let play_pause = match shown.playing {
        true => ("media-playback-pause-symbolic", gettext("Pausar")),
        false => ("media-playback-start-symbolic", gettext("Continuar")),
    };
    let buttons = [
        (
            shown.previous,
            ("media-skip-backward-symbolic", gettext("Anterior")),
        ),
        (shown.play_pause, play_pause),
        (shown.next, ("media-skip-forward-symbolic", gettext("Próxima"))),
    ];
    let mut child = title.next_sibling();
    for (can, (icon, name)) in buttons {
        let Some(button) = child.and_downcast::<gtk::Button>() else {
            return;
        };
        button.set_icon_name(icon);
        button.set_sensitive(can);
        button.set_tooltip_text(Some(&name));
        button.update_property(&[gtk::accessible::Property::Label(&name)]);
        child = button.next_sibling();
    }
}
