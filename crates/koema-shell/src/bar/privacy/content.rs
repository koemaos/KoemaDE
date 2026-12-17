//! The Painel do Widget of privacy: a part for the microphone, one for the camera and one for the
//! screen, each naming the programs that use it (with their icons, by the rule of the Painel do
//! volume) or saying that nobody does, or that it cannot be seen right now; and, under them, in
//! plain words, what the Widget cannot see. It only tells: nothing here cuts a microphone or a
//! camera. It follows [`Privacies`] until it closes.

use std::cell::RefCell;

use gettextrs::gettext;
use gtk4::{self as gtk, pango, prelude::*};
use koema_shell::privacy::{Kind, Uses, Who};

use super::Privacies;
use crate::bar::panel;

/// How wide the Painel is, with its padding: the Painel do volume's.
const WIDTH: i32 = 360;
/// The most letters of a program's name before it is cut with an ellipsis, so that a long one never
/// widens the Painel.
const NAME_WIDTH: i32 = 34;
/// The most letters in a line of the sentences that wrap.
const SENTENCE_WIDTH: i32 = 38;

/// The Painel's content, made anew each time it opens, which follows what is in use until it goes.
pub fn panel(privacies: &Privacies) -> gtk::Widget {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
    root.add_css_class("privacy-panel");
    root.set_size_request(WIDTH, -1);
    let sections: Vec<Section> = Kind::ALL.into_iter().map(Section::new).collect();
    for section in &sections {
        root.append(&section.root);
        root.append(&rule());
    }
    root.append(&limit());
    let weak = root.downgrade();
    privacies.follow(&root, move |uses| {
        let Some(root) = weak.upgrade() else { return };
        // the Painel's size is its content's: asked again when a row came or went
        let changed: Vec<bool> = sections.iter().map(|section| section.show(uses)).collect();
        if changed.contains(&true) {
            panel::fit(&root);
        }
    });
    root.upcast()
}

/// The thin line between two parts.
fn rule() -> gtk::Separator {
    let rule = gtk::Separator::new(gtk::Orientation::Horizontal);
    rule.add_css_class("privacy-rule");
    rule
}

/// A row of an icon in its column and the text beside it.
fn line() -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, 8)
}

/// The icon in a column of its own, so that the icons stand in one line.
fn icon_column(image: &gtk::Image) {
    image.set_size_request(32, -1);
    image.add_css_class("privacy-icon");
}

/// A line of text that is cut with an ellipsis instead of widening the Painel.
fn name(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .hexpand(true)
        .ellipsize(pango::EllipsizeMode::End)
        .max_width_chars(NAME_WIDTH)
        .build()
}

/// Sentences, which wrap instead of being cut: what they say is the point.
fn sentence(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .hexpand(true)
        .wrap(true)
        .wrap_mode(pango::WrapMode::WordChar)
        .max_width_chars(SENTENCE_WIDTH)
        .build()
}

/// Puts on `icon` the icon `name` of a program, or the fallback of its kind when the theme has none
/// of that name: asked of the theme, as the Painel do volume asks.
fn app_icon(icon: &gtk::Image, name: &str, kind: Kind) {
    let theme = gtk::IconTheme::for_display(&icon.display());
    icon.set_icon_name(Some(match theme.has_icon(name) {
        true => name,
        false => kind.fallback_icon(),
    }));
}

/// What the Painel says of what the Widget cannot see, always, whatever is in use.
fn limit() -> gtk::Label {
    // TRANSLATORS: what the privacy Widget cannot see; /dev/video is the camera's file
    let text = gettext(
        "Só aparece o que passa pelo PipeWire: um aplicativo que abre a câmera direto no aparelho (/dev/video) \
         ou o microfone direto na placa de som não é visto.",
    );
    let label = sentence(&text);
    label.add_css_class("privacy-limit");
    label
}

/// What a part lists, to show it again only when it changes.
#[derive(PartialEq)]
enum Rows {
    Programs(Vec<Who>),
    /// The screen is captured, by a program that is not known.
    Screen,
    /// Nobody uses it, or it cannot be seen: the sentence that says which.
    Nothing(String),
}

/// A part of the Painel: the title of a kind and its rows.
struct Section {
    kind: Kind,
    root: gtk::Box,
    list: gtk::Box,
    shown: RefCell<Option<Rows>>,
}

impl Section {
    fn new(kind: Kind) -> Self {
        let title = gtk::Label::builder().label(kind.title()).xalign(0.0).build();
        title.add_css_class("privacy-title");
        let list = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
        root.add_css_class("privacy-section");
        root.append(&title);
        root.append(&list);
        Self {
            kind,
            root,
            list,
            shown: RefCell::default(),
        }
    }

    /// Shows what `uses` says of this kind; whether the rows changed.
    fn show(&self, uses: &Uses) -> bool {
        let rows = match (self.kind, uses.is_in_use(self.kind)) {
            (Kind::Screen, true) => Rows::Screen,
            (_, true) => Rows::Programs(uses.programs(self.kind).to_vec()),
            (kind, false) => Rows::Nothing(uses.says_nothing(kind)),
        };
        if self.shown.borrow().as_ref() == Some(&rows) {
            return false;
        }
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        match &rows {
            Rows::Programs(programs) => {
                (programs.iter()).for_each(|who| self.list.append(&program(self.kind, who)))
            }
            Rows::Screen => self.list.append(&screen(self.kind)),
            Rows::Nothing(text) => self.list.append(&nothing(self.kind, text, uses)),
        }
        *self.shown.borrow_mut() = Some(rows);
        true
    }
}

/// The row of a program: its icon, large, and its name.
fn program(kind: Kind, who: &Who) -> gtk::Box {
    let icon = gtk::Image::new();
    app_icon(&icon, &who.icon, kind);
    icon.set_pixel_size(24);
    icon_column(&icon);
    let row = line();
    row.add_css_class("privacy-app");
    row.append(&icon);
    let who = name(&who.name);
    who.add_css_class("privacy-app-name");
    row.append(&who);
    row
}

/// The row of a captured screen: the kind's own icon in its own colour, what is known and what is
/// not.
fn screen(kind: Kind) -> gtk::Box {
    let icon = gtk::Image::from_gicon(&gtk::gio::ThemedIcon::from_names(kind.icons()));
    icon.set_pixel_size(24);
    icon_column(&icon);
    icon.add_css_class("privacy-screen");
    let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
    text.set_hexpand(true);
    text.set_valign(gtk::Align::Center);
    text.append(&sentence(&gettext("A tela está sendo compartilhada.")));
    let detail = sentence(&gettext("Não dá para saber qual aplicativo a recebe."));
    detail.add_css_class("privacy-detail");
    text.append(&detail);
    let row = line();
    row.add_css_class("privacy-app");
    row.append(&icon);
    row.append(&text);
    row
}

/// The row of a part with nothing in it: the kind's icon, quiet, for nobody; the sign of
/// unavailable for what cannot be seen.
fn nothing(kind: Kind, text: &str, uses: &Uses) -> gtk::Box {
    let seen = match kind {
        Kind::Microphone => uses.microphone.is_some(),
        Kind::Camera => uses.camera.is_some(),
        Kind::Screen => uses.screen.is_some(),
    };
    let icon = match seen {
        true => gtk::Image::from_gicon(&gtk::gio::ThemedIcon::from_names(kind.icons())),
        false => gtk::Image::from_icon_name("action-unavailable-symbolic"),
    };
    icon_column(&icon);
    let row = line();
    row.add_css_class("privacy-none");
    row.append(&icon);
    row.append(&sentence(text));
    row
}
