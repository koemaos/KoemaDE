//! The lyrics in the Painel de mídia: the whole text following the song, the line sung now in
//! the middle and stronger, or the reason there is no text, and the credit of the service.

use std::{cell::RefCell, sync::Arc};

use gettextrs::gettext;
use gtk4::{self as gtk, glib, pango, prelude::*};
use koema_shell::media::{
    LyricsShown, LyricsState, Shown,
    lyrics::Lyrics,
};

pub struct Pane {
    pub root: gtk::Box,
    scroll: gtk::ScrolledWindow,
    state: gtk::Label,
    credit: gtk::Label,
    list: gtk::Box,
    lines: RefCell<Vec<gtk::Label>>,
    /// The lyrics the labels are made for.
    shown: RefCell<Option<Arc<Lyrics>>>,
}

impl Pane {
    pub fn new() -> Self {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.add_css_class("media-lyrics");
        let state = gtk::Label::builder().xalign(0.0).wrap(true).wrap_mode(pango::WrapMode::WordChar).build();
        state.add_css_class("media-lyrics-state");
        // as wide as the Painel leaves, whatever the words
        state.set_max_width_chars(44);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 10);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .min_content_height(220)
            .max_content_height(330)
            .propagate_natural_height(true)
            .child(&list)
            // the keyboard scrolls it with the arrows
            .focusable(true)
            // a scrolled window is no node of the accessibility tree, and the list is to be named
            .accessible_role(gtk::AccessibleRole::Group)
            .build();
        scroll.update_property(&[gtk::accessible::Property::Label(&gettext("Letra da música"))]);
        let credit = gtk::Label::builder().xalign(0.0).build();
        credit.add_css_class("media-lyrics-credit");
        root.append(&state);
        root.append(&scroll);
        root.append(&credit);
        root.set_visible(false);
        Self {
            root,
            scroll,
            state,
            credit,
            list,
            lines: RefCell::default(),
            shown: RefCell::default(),
        }
    }

    pub fn update(&self, shown: Option<&Shown>) {
        let Some(lyrics) = shown.and_then(|shown| shown.lyrics.as_ref()) else {
            self.root.set_visible(false);
            return;
        };
        self.root.set_visible(true);
        let text = match lyrics.state {
            LyricsState::Found => None,
            LyricsState::Searching => Some(gettext("Procurando a letra…")),
            LyricsState::Unannounced => {
                Some(gettext("Este programa não anuncia a letra, e a busca na internet está desligada."))
            }
            LyricsState::AppOff => {
                Some(gettext("As letras estão desligadas para este aplicativo (nas Configurações, na página Ilha)."))
            }
            LyricsState::NotMusic => {
                Some(gettext("As letras só são buscadas para músicas (com artista, de 45 s a 20 min)."))
            }
            LyricsState::NoAccess => Some(gettext("Não deu para acessar o lrclib.net.")),
            LyricsState::Instrumental => Some(gettext("Instrumental")),
            LyricsState::NotFound => Some(gettext("Nenhuma letra encontrada para esta música.")),
        };
        self.state.set_visible(text.is_some());
        self.state.set_label(text.as_deref().unwrap_or_default());
        self.scroll.set_visible(text.is_none());
        let from_service = lyrics.from_service && lyrics.state != LyricsState::NotMusic && lyrics.state != LyricsState::AppOff;
        self.credit.set_visible(from_service);
        self.credit.set_label(&gettext("Letra do lrclib.net"));
        if text.is_none() {
            self.fill(lyrics);
        }
    }

    fn fill(&self, lyrics: &LyricsShown) {
        let Some(text) = lyrics.lyrics.as_ref() else { return };
        let same = self.shown.borrow().as_ref().is_some_and(|known| Arc::ptr_eq(known, text));
        if !same {
            while let Some(child) = self.list.first_child() {
                self.list.remove(&child);
            }
            let labels: Vec<gtk::Label> = text
                .lines
                .iter()
                .map(|line| {
                    let label = gtk::Label::builder()
                        .label(if line.text.is_empty() { "♪" } else { line.text.as_str() })
                        .xalign(0.0)
                        .wrap(true)
                        .wrap_mode(pango::WrapMode::WordChar)
                        .build();
                    label.add_css_class("media-lyrics-line");
                    if !text.synced {
                        label.add_css_class("plain");
                    }
                    self.list.append(&label);
                    label
                })
                .collect();
            *self.lines.borrow_mut() = labels;
            *self.shown.borrow_mut() = Some(text.clone());
        }
        for (index, label) in self.lines.borrow().iter().enumerate() {
            for class in ["past", "future", "current"] {
                label.remove_css_class(class);
            }
            if let Some(current) = lyrics.current {
                label.add_css_class(match index.cmp(&current) {
                    std::cmp::Ordering::Less => "past",
                    std::cmp::Ordering::Equal => "current",
                    std::cmp::Ordering::Greater => "future",
                });
            }
        }
        if let Some(current) = lyrics.current {
            self.center(current);
        }
    }

    /// The line sung now in the middle of what shows, once the list has its size.
    fn center(&self, index: usize) {
        let (scroll, line) = (self.scroll.clone(), self.lines.borrow().get(index).cloned());
        let Some(line) = line else { return };
        glib::idle_add_local_once(move || {
            let (Some(list), adjustment) = (scroll.child(), scroll.vadjustment()) else { return };
            // no animation: a jump moves nothing, for whoever asked for less motion too
            if let Some(bounds) = line.compute_bounds(&list) {
                let middle = f64::from(bounds.y()) + f64::from(bounds.height()) / 2.0;
                let top = (middle - adjustment.page_size() / 2.0).clamp(0.0, (adjustment.upper() - adjustment.page_size()).max(0.0));
                adjustment.set_value(top);
            }
        });
    }
}
