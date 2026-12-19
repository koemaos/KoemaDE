//! The one view in the library: the zones of a Barra de Tarefas and of a bar of the Ilha around
//! their widgets, with the names a Tema styles them by (documented in `themes/koema-escuro.css`),
//! and the Ilha's Widgets drawn from data already read, whatever its source. The shell's bars and
//! the Painel de Configurações' previews are both laid out here, so the two never differ.

use gtk4::{self as gtk, glib, pango, prelude::*};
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
        .focusable(false)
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

/// The sign of the recording of the screen, for the right of a Barra de Tarefas: a button with a
/// red dot and the time, which stops the recording. Not the sign of the shared screen, and not a
/// Widget either. Hidden until [`set_taskbar_recording`] shows it.
pub fn taskbar_recording() -> gtk::Button {
    let dot = gtk::Image::from_icon_name("media-record-symbolic");
    dot.add_css_class("taskbar-recording-dot");
    let time = gtk::Label::new(None);
    time.add_css_class("taskbar-recording-time");
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    content.append(&dot);
    content.append(&time);
    let sign = gtk::Button::new();
    sign.set_child(Some(&content));
    sign.add_css_class("taskbar-recording");
    sign.set_visible(false);
    sign
}

/// The time of a recording as the sign writes it: minutes and seconds, with hours once it gets there.
pub fn recording_time(seconds: u64) -> String {
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

/// Shows `sign` (made by [`taskbar_recording`]) for a recording that has lasted `seconds`, or while
/// it is being stopped; `None` takes it down.
pub fn set_taskbar_recording(sign: &gtk::Button, state: Option<(u64, bool)>) {
    use gettextrs::gettext;
    let Some((seconds, stopping)) = state else {
        sign.set_visible(false);
        return;
    };
    let time = recording_time(seconds);
    let label = sign
        .child()
        .and_then(|content| content.last_child())
        .and_downcast::<gtk::Label>();
    let (shown, name) = if stopping {
        (
            gettext("Salvando…"),
            format!("{} {time}", gettext("Parando a gravação da tela")),
        )
    } else {
        (
            time.clone(),
            format!("{} {time}", gettext("Parar a gravação da tela")),
        )
    };
    if let Some(label) = label {
        label.set_text(&shown);
    }
    sign.set_tooltip_text(Some(&name));
    sign.update_property(&[gtk::accessible::Property::Label(&name)]);
    if stopping {
        sign.add_css_class("stopping");
    } else {
        sign.remove_css_class("stopping");
    }
    sign.set_sensitive(!stopping);
    sign.set_visible(true);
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
/// `.taskbar-large`, for the Tema to give each its height and its icons' size. A small bar has no
/// room for the clock's date under the hour: it goes beside it.
pub fn size(bar: &gtk::Box, size: koema_config::shell::Size) {
    use koema_config::shell::Size;
    for (other, name) in Size::VALUES {
        let class = format!("taskbar-{name}");
        match other == size {
            true => bar.add_css_class(&class),
            false => bar.remove_css_class(&class),
        }
    }
    let orientation = match size {
        Size::Small => gtk::Orientation::Horizontal,
        Size::Medium | Size::Large => gtk::Orientation::Vertical,
    };
    let content = descendant(bar, "taskbar-clock").and_then(|clock| clock.first_child());
    if let Some(content) = content.and_downcast_ref::<gtk::Box>() {
        content.set_orientation(orientation);
    }
}

/// The first widget under `widget` that has the CSS class `class`.
fn descendant(widget: &impl IsA<gtk::Widget>, class: &str) -> Option<gtk::Widget> {
    let mut child = widget.first_child();
    while let Some(found) = child {
        if found.has_css_class(class) {
            return Some(found);
        }
        if let Some(inside) = descendant(&found, class) {
            return Some(inside);
        }
        child = found.next_sibling();
    }
    None
}

/// An app's button in `.taskbar-apps`, flat as the Tema expects it, with its name for the
/// tooltip and the screen reader. Over its icon goes the Marcador de aplicativo aberto,
/// `.taskbar-app-marker`, which [`show_app`] says what to show.
pub fn app_button(child: &impl IsA<gtk::Widget>, name: &str) -> gtk::Button {
    let marker = gtk::Box::builder()
        .halign(gtk::Align::Center)
        .valign(gtk::Align::End)
        .can_target(false)
        .build();
    marker.add_css_class("taskbar-app-marker");
    marker.add_css_class("closed");
    let content = gtk::Overlay::new();
    content.set_child(Some(child));
    content.add_overlay(&marker);
    let button = gtk::Button::builder().child(&content).tooltip_text(name).build();
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    button.add_css_class("flat");
    button.add_css_class("taskbar-app"); // a Tema's names for it, in koema-escuro.css
    button.add_css_class("closed");
    button
}

/// Sets or takes off the CSS class `class` of `widget`.
fn set_class(widget: &impl IsA<gtk::Widget>, class: &str, on: bool) {
    match on {
        true => widget.add_css_class(class),
        false => widget.remove_css_class(class),
    }
}

/// Shows on `button`, made by [`app_button`], what its app's `marker` says: the Tema's `.closed`
/// for a pinned app with no window and `.active` for the one in front, on the button, and for a
/// screen reader the words for the same. [`show_marker`] does the same for the marker alone.
pub fn show_app(button: &gtk::Button, marker: Option<crate::apps::Marker>) {
    set_class(button, "closed", marker.is_none());
    set_class(button, "active", marker.is_some_and(|marker| marker.focused));
    show_marker(button, marker);
    let state = match marker {
        None => String::new(),
        Some(marker) if marker.focused => gettextrs::gettext("Em foco"),
        Some(_) => gettextrs::gettext("Aberto"),
    };
    button.update_property(&[gtk::accessible::Property::Description(&state)]);
}

/// Shows `marker` on the Marcador of `button`, made by [`app_button`]: the Tema's `.closed` for
/// none, `.active` for the app in front and `.several` for one with several windows, which its
/// widths and colours follow. Apart from the button's own classes so that a change can run as a
/// transition: the bar makes its buttons anew, which show the marker of before first.
pub fn show_marker(button: &gtk::Button, marker: Option<crate::apps::Marker>) {
    let Some(shown) = descendant(button, "taskbar-app-marker") else {
        return;
    };
    set_class(&shown, "closed", marker.is_none());
    set_class(&shown, "active", marker.is_some_and(|marker| marker.focused));
    set_class(&shown, "several", marker.is_some_and(|marker| marker.several));
}

/// Shows on `button`, made by [`app_button`], whether its app asks for the user's attention: the
/// Tema's `.attention` on the button, and for a screen reader, after the name, what [`show_app`]
/// said is replaced by the words for it. `noticed`: the app already asked before this button was
/// made (the bar makes its buttons anew at each change), so the Tema's `.noticed` goes on too, for
/// it not to blink again.
pub fn show_attention(button: &gtk::Button, attention: bool, noticed: bool) {
    set_class(button, "attention", attention);
    set_class(button, "noticed", attention && noticed);
    if attention {
        let state = gettextrs::gettext("Pede atenção");
        button.update_property(&[gtk::accessible::Property::Description(&state)]);
    }
}

thread_local! {
    /// Whether [`clock_base_style`] is in place.
    static CLOCK_BASE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The text scale above which the clock's two lines no longer fit a bar's target at the font's own
/// line height (21 and 18 px at 1,5 times are 47 px, over the 44 of the target; at 1,25 they are
/// 39 px, which fit).
const TIGHT_ABOVE: f64 = 1.3;

/// What [`clock_base_style`] says at a text `scale`.
fn clock_base_css(scale: f64) -> String {
    let mut css = String::from(".taskbar-clock { padding: 0; border: none; min-height: 0; }\n");
    if scale > TIGHT_ABOVE {
        // GTK's `line-height` is a factor of the font's own: 0,9 of it is 42 px at 1,5 times
        css.push_str(".taskbar-clock-time, .taskbar-clock-date { line-height: 0.9; }\n");
    }
    css
}

/// Under every Tema and over the GTK theme: the clock is a button of two lines, and the GTK theme
/// gives a button room inside (a padding and a border), which would make a bar taller than its
/// Tema says when the Tema says nothing of the clock. A Tema that does say sets it over this.
/// With the text scaled up the two lines also keep to a tight line height, for the bar not to grow
/// with the text; it follows the text scale as it changes.
fn clock_base_style() {
    if CLOCK_BASE.get() {
        return;
    }
    let (Some(display), Some(settings)) = (gtk::gdk::Display::default(), gtk::Settings::default()) else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&clock_base_css(crate::accessibility::text_scale()));
    gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_SETTINGS);
    settings.connect_gtk_xft_dpi_notify(move |_| {
        provider.load_from_string(&clock_base_css(crate::accessibility::text_scale()));
    });
    CLOCK_BASE.set(true);
}

/// The bar's clock: a button that opens the calendar, with the hour over the date. [`show_clock`]
/// puts the time in it.
pub fn taskbar_clock() -> gtk::Button {
    clock_base_style();
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build();
    for class in ["taskbar-clock-time", "taskbar-clock-date"] {
        let label = gtk::Label::new(None);
        label.add_css_class(class);
        content.append(&label);
    }
    let clock = gtk::Button::builder().child(&content).build();
    clock.add_css_class("flat");
    clock.add_css_class("taskbar-clock");
    clock
}

/// Shows `text`, as [`crate::clock::text`] makes it (the time, and under it the date when there is
/// one), on a clock made by [`taskbar_clock`]. Its tooltip is `tooltip` (the date in full and the
/// next event), and its name for a screen reader is all of the text and, after it, the next event
/// when there is one to show.
pub fn show_clock(clock: &gtk::Button, text: &str, tooltip: &str, next: Option<&str>) {
    let (time, date) = text.split_once('\n').unwrap_or((text, ""));
    let content = clock.child().expect("a clock has its content");
    let (Some(time_label), Some(date_label)) = (
        content.first_child().and_downcast::<gtk::Label>(),
        content.last_child().and_downcast::<gtk::Label>(),
    ) else {
        return;
    };
    time_label.set_label(time);
    date_label.set_label(date);
    date_label.set_visible(!date.is_empty());
    let name = match next {
        Some(next) => format!("{text}\n{next}"),
        None => text.to_owned(),
    };
    clock.update_property(&[gtk::accessible::Property::Label(&name)]);
    clock.set_tooltip_text(Some(tooltip).filter(|tooltip| !tooltip.is_empty()));
}

/// The bar's strip at the screen's edge that shows the desktop; `shown`: a press now brings the
/// windows back, which is what it is then named for the tooltip and the screen reader.
pub fn show_desktop_strip(shown: bool) -> gtk::Button {
    let strip = gtk::Button::new();
    strip.add_css_class("flat");
    strip.add_css_class("taskbar-show-desktop");
    hint_above(&strip);
    set_desktop_shown(&strip, shown);
    strip
}

/// How long the pointer rests on the strip before its hint shows.
const HINT_AFTER: std::time::Duration = std::time::Duration::from_millis(500);

/// Gives `strip` its hint, `.taskbar-hint`, a popover above the bar. A GTK tooltip is placed beside
/// the pointer, and the strip is at the bar's end, so the tooltip fell on the clock beside it; the
/// popover sits above the strip and covers nothing of the bar. It comes after the pointer rests on
/// the strip, and goes with the pointer or a press.
fn hint_above(strip: &gtk::Button) {
    let label = gtk::Label::new(None);
    label.add_css_class("taskbar-hint-label");
    let hint = gtk::Popover::builder()
        .autohide(false)
        .has_arrow(false)
        .can_target(false)
        .focusable(false)
        .position(gtk::PositionType::Top)
        .child(&label)
        .build();
    hint.add_css_class("taskbar-hint"); // a Tema's name for it, in koema-escuro.css
    hint.set_parent(strip);
    let waiting: std::rc::Rc<std::cell::Cell<Option<glib::SourceId>>> = Default::default();
    let motion = gtk::EventControllerMotion::new();
    motion.connect_enter({
        let (hint, waiting) = (hint.clone(), waiting.clone());
        move |_, _, _| {
            let (hint, shown) = (hint.clone(), waiting.clone());
            let wait = glib::timeout_add_local_once(HINT_AFTER, move || {
                shown.take();
                hint.popup();
            });
            if let Some(earlier) = waiting.replace(Some(wait)) {
                earlier.remove();
            }
        }
    });
    let away = {
        let (hint, waiting) = (hint.clone(), waiting.clone());
        move || {
            if let Some(wait) = waiting.take() {
                wait.remove();
            }
            hint.popdown();
        }
    };
    motion.connect_leave({
        let away = away.clone();
        move |_| away()
    });
    strip.add_controller(motion);
    let press = gtk::GestureClick::new();
    press.connect_pressed(move |_, _, _, _| away());
    strip.add_controller(press);
    // a popover must be unparented before its parent goes
    strip.connect_destroy(move |_| hint.unparent());
}

/// Names [`show_desktop_strip`] for what a press on it does now.
pub fn set_desktop_shown(strip: &gtk::Button, shown: bool) {
    let name = if shown {
        gettextrs::gettext("Devolver as janelas")
    } else {
        gettextrs::gettext("Mostrar a área de trabalho")
    };
    if let Some(label) = descendant(strip, "taskbar-hint-label").and_downcast::<gtk::Label>() {
        label.set_label(&name);
    }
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

/// Whether `zone` has a Widget showing.
fn shows(zone: &gtk::Box) -> bool {
    std::iter::successors(zone.first_child(), |child| child.next_sibling()).any(|child| child.is_visible())
}

/// The empty centre of a bar, kept for its margin, is there while `left` and `right` both show.
fn keep_apart(left: &gtk::Box, center: &gtk::Box, right: &gtk::Box) {
    center.set_visible(shows(left) && shows(right));
}

/// The three Zonas of a bar of the Ilha, each with the views of its Widgets in order: side by
/// side on a bar as wide as its Widgets (with none in the centre, the left and the right keep
/// the centre's margin between them), at the ends and in the middle of one as wide as the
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
    let apart = width == Width::Content && center.is_empty() && !left.is_empty() && !right.is_empty();
    let sides: Vec<gtk::Widget> = left.iter().chain(right).cloned().collect();
    let [left, center, right] = [
        with("island-left", left),
        with("island-center", center),
        with("island-right", right),
    ];
    // nothing in the middle: the centre's margin is still the room between the other two, for as
    // long as both have a Widget showing
    if apart {
        keep_apart(&left, &center, &right);
        for widget in &sides {
            widget.connect_visible_notify(glib::clone!(
                #[weak]
                left,
                #[weak]
                center,
                #[weak]
                right,
                move |_| keep_apart(&left, &center, &right)
            ));
        }
    }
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

/// The Ilha's calendar showing `shown`, as [`crate::calendar::upcoming::shown`] makes it: a button
/// with the date and, when there is one to show, the next event, which opens the Painel do
/// calendário. [`show_calendar`] changes it.
pub fn island_calendar(shown: &crate::calendar::upcoming::Shown) -> gtk::Button {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    let date = gtk::Label::new(None);
    date.add_css_class("island-calendar-date");
    let event = gtk::Label::builder()
        .ellipsize(pango::EllipsizeMode::End)
        .max_width_chars(24)
        .build();
    event.add_css_class("island-calendar-event");
    content.append(&date);
    content.append(&event);
    let button = gtk::Button::builder().child(&content).build();
    // its name for a screen reader, which then reads the tooltip
    button.update_property(&[gtk::accessible::Property::Label(&gettextrs::gettext(
        "Calendário",
    ))]);
    button.add_css_class("flat");
    button.add_css_class("island-calendar");
    show_calendar(&button, shown);
    button
}

/// Shows `shown` on a view made by [`island_calendar`].
pub fn show_calendar(button: &gtk::Button, shown: &crate::calendar::upcoming::Shown) {
    let content = button.child().and_downcast::<gtk::Box>().unwrap();
    let date = content.first_child().and_downcast::<gtk::Label>().unwrap();
    let event = content.last_child().and_downcast::<gtk::Label>().unwrap();
    date.set_label(&shown.date);
    event.set_label(shown.event.as_deref().unwrap_or_default());
    event.set_visible(shown.event.is_some());
    button.set_tooltip_text(Some(&shown.tooltip));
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
/// makes it: a button with an icon and the number, which opens the Painel das notificações, the
/// Histórico. Hidden for none.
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
/// the icon of its state, which opens the Painel do Bluetooth. [`show_bluetooth`] changes it.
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
/// icon of its state, which opens the Painel da rede. [`show_network`] changes it.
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
    // the icon theme draws its arrows dimmed: alto contraste, which has no dimmed item, says so
    if shown.offline() {
        button.add_css_class("offline");
    } else {
        button.remove_css_class("offline");
    }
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
            // a click toggles it, but the mark is Koema Comp's to change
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
/// when [`show_tiling_control`] says Koema Comp did. Hidden for none.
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
            // Koema Comp last told until it tells otherwise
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

/// The Ilha's title of the active window, as [`crate::window_title::shown`] gives it; empty
/// with none, and always shown: a Widget that came and went would push the ones beside it.
/// [`show_window_title`] changes it.
pub fn island_window_title(title: Option<&crate::window_title::Title>) -> gtk::Label {
    let label = gtk::Label::new(None);
    label.add_css_class("island-window-title");
    show_window_title(&label, title);
    label
}

/// The most letters the room of an [`island_window_title`] is made for, whatever its `max_length`
/// says: one of 200 would reserve some 1700 px and push the Widgets after it out of view. A longer
/// title is cut with an ellipsis, and the tooltip has it whole.
pub const TITLE_ROOM: u32 = 60;

/// Makes `label`, an [`island_window_title`], always as wide as the longest title `max_length`
/// letters let it show (the letters and the ellipsis of a cut one), up to [`TITLE_ROOM`] letters,
/// so that the Widgets beside it keep their places whatever the title says. The Ilha and the
/// Painel's preview of it both ask.
pub fn keep_title_width(label: &gtk::Label, max_length: u32) {
    let room = i32::try_from(max_length.min(TITLE_ROOM)).unwrap_or_default() + 1;
    label.set_width_chars(room);
    label.set_max_width_chars(room);
    label.set_ellipsize(pango::EllipsizeMode::End);
}

/// Shows `title` in a [`island_window_title`]: cut, whole in the tooltip.
pub fn show_window_title(label: &gtk::Label, title: Option<&crate::window_title::Title>) {
    label.set_label(title.map_or("", |title| &title.shown));
    label.set_tooltip_text(title.map(|title| title.whole.as_str()));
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
    // dimmed, but a click still opens the Painel do volume, which says there is no output
    for (class, on) in [("muted", shown.muted), ("unavailable", !shown.output)] {
        if on {
            button.add_css_class(class);
        } else {
            button.remove_css_class(class);
        }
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

/// Shows on the buttons of the alternador de Áreas under `view` (made by [`taskbar_workspaces`]),
/// or of the Ilha's Widget of the Áreas (made by [`island_workspaces`]), in their order, which `asking` says have a window that asks for the user's attention: the
/// Tema's `.attention` on the button and, for a screen reader, after the name, what
/// [`show_attention`] says for an app. Idempotent; a button `asking` says nothing of is not lit.
pub fn show_workspaces_asking(view: &impl IsA<gtk::Widget>, asking: &[bool]) {
    fn entries(widget: &gtk::Widget, found: &mut Vec<gtk::ToggleButton>) {
        let mut child = widget.first_child();
        while let Some(widget) = child {
            match widget.downcast_ref::<gtk::ToggleButton>() {
                Some(entry)
                    if ["taskbar-workspace", "island-workspace"]
                        .iter()
                        .any(|class| entry.has_css_class(class)) =>
                {
                    found.push(entry.clone());
                }
                _ => entries(&widget, found),
            }
            child = widget.next_sibling();
        }
    }
    let mut found = Vec::new();
    entries(view.upcast_ref(), &mut found);
    for (place, entry) in found.iter().enumerate() {
        let asks = asking.get(place).copied().unwrap_or_default();
        // a button made anew starts as if nothing asked; one that already says it is left alone
        if entry.has_css_class("attention") != asks {
            set_class(entry, "attention", asks);
            let state = if asks {
                gettextrs::gettext("Pede atenção")
            } else {
                String::new()
            };
            entry.update_property(&[gtk::accessible::Property::Description(&state)]);
        }
    }
}

/// The Ilha's media Widget, as [`crate::media::Media::shown`] gives it: the title and artists, a
/// button that opens the Painel de mídia, then previous, play or pause, and next, buttons a
/// screen reader can click too; hidden with nothing to show. A click calls `press` with its
/// button. [`show_media`] changes it.
pub fn island_media(
    shown: Option<&crate::media::Shown>,
    press: impl Fn(crate::media::Button) + Clone + 'static,
) -> gtk::Box {
    use crate::media::Button;
    let media = zone("island-media");
    let title = gtk::Button::new();
    title.add_css_class("flat");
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
    // the sung line, last: it gives way before anything else does
    let lyric = gtk::Label::new(None);
    lyric.add_css_class("island-media-lyric");
    lyric.set_ellipsize(pango::EllipsizeMode::End);
    lyric.set_width_chars(0);
    lyric.set_visible(false);
    media.append(&lyric);
    show_media(&media, shown);
    media
}

/// How many letters the sung line may take, by the width chosen: a limit, never a reservation,
/// which would push the Widgets beside it out.
pub fn lyric_letters(width: koema_config::media::Width) -> i32 {
    use koema_config::media::Width;
    match width {
        Width::Short => 20,
        Width::Medium => 30,
        Width::Follow | Width::Long => 44,
    }
}

/// The colour of the sung line as Pango attributes, for a colour of the person's own.
fn lyric_color(color: &koema_config::media::Color) -> Option<pango::AttrList> {
    let koema_config::media::Color::Custom(hex) = color else { return None };
    let rgba = gtk::gdk::RGBA::parse(hex.as_str()).ok()?;
    let part = |v: f32| (v.clamp(0.0, 1.0) * 65535.0) as u16;
    let list = pango::AttrList::new();
    list.insert(pango::AttrColor::new_foreground(part(rgba.red()), part(rgba.green()), part(rgba.blue())));
    Some(list)
}

/// The three buttons of a player, in order: whether the player can answer it, its icon and its
/// name. The Ilha's Widget and the Painel de mídia have the same.
pub fn media_buttons(shown: &crate::media::Shown) -> [(bool, &'static str, String); 3] {
    use gettextrs::gettext;
    // TRANSLATORS: the buttons of the Ilha's media Widget, for the player shown
    let play_pause = match shown.playing {
        true => ("media-playback-pause-symbolic", gettext("Pausar")),
        false => ("media-playback-start-symbolic", gettext("Continuar")),
    };
    [
        (
            shown.previous,
            "media-skip-backward-symbolic",
            gettext("Anterior"),
        ),
        (shown.play_pause, play_pause.0, play_pause.1),
        (shown.next, "media-skip-forward-symbolic", gettext("Próxima")),
    ]
}

/// The fewest letters the title of the media Widget is cut down to when the Ilha is wider than its
/// monitor: two fifths of the 40 a title may have ([`crate::media::MAX_LENGTH`]), which keeps the
/// start of a song's name readable (“Águas de Março –…”). After it the last Widgets give way.
pub const MEDIA_TITLE_FLOOR: u32 = crate::media::MAX_LENGTH * 2 / 5;

/// Shows `shown` in a [`island_media`]: the text cut, whole in the tooltip, and a button the
/// player cannot answer dimmed.
pub fn show_media(media: &gtk::Box, shown: Option<&crate::media::Shown>) {
    media.set_visible(shown.is_some());
    let (Some(shown), Some(title)) = (shown, media.first_child().and_downcast::<gtk::Button>()) else {
        return;
    };
    // the sung line: in the place of the song's name, or beside the buttons
    let sung = shown.lyrics.as_ref().and_then(|lyrics| Some((lyrics.sung(shown.playing)?, &lyrics.style)));
    let in_title = sung.is_some_and(|(_, style)| style.in_title);
    title.set_label(match sung {
        Some((line, _)) if in_title => line,
        _ => &shown.text.shown,
    });
    if let Some(lyric) = media.last_child().and_downcast::<gtk::Label>() {
        lyric.set_visible(sung.is_some() && !in_title);
        if let Some((line, style)) = sung.filter(|_| !in_title) {
            use koema_config::media::{Color, Size};
            lyric.set_label(line);
            lyric.set_max_width_chars(lyric_letters(style.width));
            for class in ["small", "large", "accent"] {
                lyric.remove_css_class(class);
            }
            match style.size {
                Size::Small => lyric.add_css_class("small"),
                Size::Large => lyric.add_css_class("large"),
                Size::Medium => {}
            }
            if style.color == Color::Accent {
                lyric.add_css_class("accent");
            }
            lyric.set_attributes(lyric_color(&style.color).as_ref());
            lyric.set_tooltip_text(Some(line));
        }
    }
    // the first to give way when the Ilha is wider than its monitor: the label GTK makes in the
    // button is cut with an ellipsis
    if let Some(label) = title.child().and_downcast::<gtk::Label>() {
        label.set_ellipsize(pango::EllipsizeMode::End);
        label.set_max_width_chars(match sung {
            Some((_, style)) if in_title => lyric_letters(style.width),
            _ => -1,
        });
        // down to its floor, and no further: a shorter title is not made wider
        let letters = shown.text.shown.chars().count().min(MEDIA_TITLE_FLOOR as usize);
        label.set_width_chars(i32::try_from(letters).unwrap_or_default());
    }
    title.set_tooltip_text(Some(&shown.text.whole));
    let mut child = title.next_sibling();
    for (can, icon, name) in media_buttons(shown) {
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

#[cfg(test)]
mod tests {
    use super::recording_time;

    #[test]
    fn the_time_of_a_recording_has_hours_only_when_it_gets_there() {
        assert_eq!(recording_time(0), "00:00");
        assert_eq!(recording_time(75), "01:15");
        assert_eq!(recording_time(3599), "59:59");
        assert_eq!(recording_time(3600), "1:00:00");
        assert_eq!(recording_time(3600 * 10 + 61), "10:01:01");
    }
}
