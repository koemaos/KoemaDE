//! The parts the Painéis of the Ilha's battery and brightness Widgets are made of, the same as the
//! Painel do volume's: a quiet title, a column of 32 px for the icons, a list of choices with a mark
//! on the one in force, and a sentence that stands where the controls would. The thin rule between
//! parts and the button at the foot that leads to the page of the Painel de Configurações are
//! [`super::widget_panel`]'s, as in the other Painéis. Each part carries the Tema's name of its
//! Painel (`<prefix>-title`, ...), documented in `themes/koema-escuro.css`.

use std::{
    cell::Cell,
    rc::{Rc, Weak},
};

use gtk4::{self as gtk, pango, prelude::*};

/// The most letters of a name before it is cut with an ellipsis, so that a long one never widens
/// the Painel.
const NAME_WIDTH: i32 = 34;

/// The title of a part, small and quiet.
pub fn title(prefix: &str, text: &str) -> gtk::Label {
    let title = gtk::Label::builder().label(text).xalign(0.0).build();
    title.add_css_class(&format!("{prefix}-title"));
    title
}

/// A row of an icon in its column and what goes by it.
pub fn line() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, 8)
}

/// A line of text that is cut with an ellipsis instead of widening the Painel.
pub fn name(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(pango::EllipsizeMode::End)
        .max_width_chars(NAME_WIDTH)
        .build()
}

/// A sentence that wraps where the Painel's width ends: a long one must not widen it.
pub fn sentence(prefix: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::builder()
        .xalign(0.0)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .max_width_chars(1)
        .visible(false)
        .build();
    label.add_css_class(&format!("{prefix}-{class}"));
    label
}

/// The icon in a column of its own, which the other rows' share: the icons stand in one line.
pub fn icon_column(prefix: &str, icon: &impl IsA<gtk::Widget>) {
    icon.set_size_request(32, -1);
    icon.add_css_class(&format!("{prefix}-icon"));
}

/// The words that say a part has nothing to show, in place of its controls, in the same columns.
pub fn nothing(prefix: &str) -> (gtk::Box, gtk::Label) {
    let icon = gtk::Image::from_icon_name("action-unavailable-symbolic");
    icon_column(prefix, &icon);
    let row = line();
    row.add_css_class(&format!("{prefix}-none"));
    let words = name("");
    // the reason may be a sentence: it wraps instead of being cut
    words.set_ellipsize(pango::EllipsizeMode::None);
    words.set_wrap(true);
    words.set_wrap_mode(pango::WrapMode::WordChar);
    words.set_max_width_chars(1);
    // the icon and the first line of the sentence stand in one line of 32 px, whatever follows
    icon.set_valign(gtk::Align::Start);
    icon.set_margin_top(8);
    words.set_valign(gtk::Align::Start);
    words.set_margin_top(6);
    words.set_margin_bottom(6);
    row.append(&icon);
    row.append(&words);
    (row, words)
}

/// A list of choices, one row each, with a mark on the one in force; a pick calls what the list
/// was made with. Rows are toggle buttons of one group, so a screen reader says which one is on.
pub struct Choices<K> {
    root: gtk::Box,
    rows: Vec<(K, gtk::ToggleButton, gtk::Label)>,
    /// Set while the rows are given what is in force, which they must not send.
    showing: Rc<Cell<bool>>,
}

impl<K: Copy + PartialEq + 'static> Choices<K> {
    /// A row for each of `items`, a key and its name. `picked` is told of the list and of the key
    /// that a person chose, never of one that [`show`](Self::show) marked.
    pub fn new(prefix: &str, items: &[(K, String)], picked: impl Fn(&Self, K) + 'static) -> Rc<Self> {
        Rc::new_cyclic(|this: &Weak<Self>| Self::build(prefix, items, this, picked))
    }

    fn build(
        prefix: &str,
        items: &[(K, String)],
        this: &Weak<Self>,
        picked: impl Fn(&Self, K) + 'static,
    ) -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let showing = Rc::new(Cell::new(false));
        let picked = Rc::new(picked);
        let mut rows: Vec<(K, gtk::ToggleButton, gtk::Label)> = Vec::new();
        for (key, text) in items {
            let mark = gtk::Image::from_icon_name("object-select-symbolic");
            icon_column(prefix, &mark);
            mark.add_css_class(&format!("{prefix}-mark"));
            // the mark takes its room whether it shows or not, so that the names stay in line
            mark.set_opacity(0.0);
            let detail = gtk::Label::builder().xalign(1.0).visible(false).build();
            detail.add_css_class(&format!("{prefix}-detail"));
            let row = line();
            row.append(&mark);
            row.append(&name(text));
            row.append(&detail);
            let button = gtk::ToggleButton::builder().child(&row).build();
            button.update_property(&[gtk::accessible::Property::Label(text)]);
            button.add_css_class("flat");
            button.add_css_class(&format!("{prefix}-choice"));
            if let Some((_, first, _)) = rows.first() {
                button.set_group(Some(first));
            }
            let (key, showing, picked, this) = (*key, showing.clone(), picked.clone(), this.clone());
            button.connect_toggled(move |button| {
                // the one that goes off when another is picked says nothing
                if button.is_active()
                    && !showing.get()
                    && let Some(list) = this.upgrade()
                {
                    picked(&list, key);
                }
                if let Some(mark) = button.child().and_then(|row| row.first_child()) {
                    mark.set_opacity(if button.is_active() { 1.0 } else { 0.0 });
                }
            });
            root.append(&button);
            rows.push((key, button, detail));
        }
        Self { root, rows, showing }
    }

    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Keeps the list for as long as `owner` lives: the rows tell it of a pick by a weak
    /// reference, which is nothing once whoever made it lets go.
    pub fn kept_by(self: &Rc<Self>, owner: &impl IsA<gtk::Widget>) {
        let list = self.clone();
        owner.connect_destroy(move |_| {
            let _ = &list;
        });
    }

    /// Marks `active` (none for no one) and takes the finger off every row while `enabled` is
    /// false. `details` is what a row says at its right, quiet.
    pub fn show(&self, active: Option<K>, enabled: bool, details: &[(K, String)]) {
        self.showing.set(true);
        for (key, button, detail) in &self.rows {
            let on = active == Some(*key);
            if button.is_active() != on {
                button.set_active(on);
            }
            button.set_sensitive(enabled);
            let text = details
                .iter()
                .find(|(of, _)| of == key)
                .map(|(_, text)| text.as_str());
            detail.set_label(text.unwrap_or_default());
            detail.set_visible(text.is_some());
        }
        self.showing.set(false);
    }

    /// Shows or hides the row of `key`, for a choice the machine does not have.
    pub fn listed(&self, key: K, listed: bool) {
        if let Some((_, button, _)) = self.rows.iter().find(|(of, ..)| *of == key) {
            button.set_visible(listed);
        }
    }
}
