//! The Aplicativos padrão page: one line for each kind of thing, with the apps that serve it to
//! choose from, in sections by what the kinds are for. A choice is made at once
//! ([`aplicativos::choose`]); the lines are read again when the page is shown, since the Atalhos
//! page can change the terminal, and are the same lines each time, so that what the search holds of
//! them stays good.

use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
};

use gettextrs::gettext;
use gtk4::{self as gtk, prelude::*};
use koema_painel::aplicativos::{self, Env, Row};

use crate::{
    layout,
    network_view::{note, wrapped},
    service::ServiceLine,
};

/// The sections and the kinds in each, in the order the page shows them.
fn sections() -> [(String, &'static [&'static str]); 4] {
    [
        (gettext("Internet"), &["navegador", "email"]),
        (gettext("Documentos"), &["texto", "pdf"]),
        (
            gettext("Imagens, vídeo e música"),
            &["imagens", "video", "musica"],
        ),
        (gettext("Ferramentas"), &["arquivos", "terminal"]),
    ]
}

/// What opening a kind of thing means, under its name.
fn about(kind: &str) -> String {
    match kind {
        "navegador" => gettext("Abre os links e as páginas da internet."),
        "email" => gettext("Abre os endereços de e-mail em que você clica."),
        "texto" => gettext("Abre os arquivos de texto simples."),
        "pdf" => gettext("Abre os documentos em PDF."),
        "imagens" => gettext("Abre fotos e figuras: PNG, JPEG, GIF e WebP."),
        "video" => gettext("Abre vídeos: MP4, MKV e WebM."),
        "musica" => gettext("Toca músicas e áudio: MP3, FLAC e Ogg."),
        "arquivos" => gettext("Abre as pastas."),
        _ => gettext("O terminal que o atalho do teclado e os programas abrem."),
    }
}

/// What a line has to know of the rows it shows now: the apps in the list, in order, and the
/// first that is no app (the line "Nenhum escolhido") if there is one.
#[derive(Default)]
struct Shown {
    ids: Vec<String>,
    skip: usize,
    done: Option<usize>,
}

/// One kind's line.
struct Entry {
    kind: &'static str,
    line: ServiceLine,
    list: gtk::DropDown,
    /// The error of a choice, and the app the file names that is no longer there.
    why: gtk::Label,
    shown: Rc<RefCell<Shown>>,
    /// Set while the list is given what the file says, which its handler must not write.
    updating: Rc<Cell<bool>>,
}

/// Puts the sections on `column`.
pub fn attach(column: &gtk::Box, dir: &Path) {
    let (dir, env) = (dir.to_path_buf(), Env::from_env());
    let mut entries: Vec<Rc<Entry>> = Vec::new();
    for (title, kinds) in sections() {
        let (section, group) = layout::section(&title);
        for kind in kinds {
            let (_, icon, _) = aplicativos::KINDS
                .iter()
                .find(|(id, _, _)| id == kind)
                .expect("a kind of the model");
            let entry = Rc::new(Entry::new(kind, icon, &dir, &env));
            group.append(entry.line.root());
            entries.push(entry);
        }
        column.append(&section);
    }
    let fill = move || {
        for row in aplicativos::rows(&dir, &env) {
            if let Some(entry) = entries.iter().find(|entry| entry.kind == row.kind) {
                entry.show(&row);
            }
        }
    };
    fill();
    column.connect_map(move |_| fill());
}

impl Entry {
    fn new(kind: &'static str, icon: &str, dir: &Path, env: &Env) -> Self {
        let line = ServiceLine::new(icon, "", &about(kind));
        let list = gtk::DropDown::from_strings(&[]);
        list.set_valign(gtk::Align::Center);
        line.line.end.append(&list);
        let why = wrapped();
        line.line.text.append(&why);
        let entry = Self {
            kind,
            line,
            list,
            why,
            shown: Rc::default(),
            updating: Rc::default(),
        };
        let (dir, env): (PathBuf, Env) = (dir.to_path_buf(), env.clone());
        let (shown, updating, why) = (entry.shown.clone(), entry.updating.clone(), entry.why.clone());
        entry.list.connect_selected_notify(move |list| {
            // before the borrow: the list is given its apps while `shown` is being set
            if updating.get() {
                return;
            }
            let mut shown = shown.borrow_mut();
            let Some(i) = (list.selected() as usize).checked_sub(shown.skip) else {
                return;
            };
            if shown.done == Some(i) || i >= shown.ids.len() {
                return;
            }
            match aplicativos::choose(&dir, &env, kind, &shown.ids[i]) {
                Ok(()) => {
                    shown.done = Some(i);
                    note(&why, None);
                }
                Err(error) => note(&why, Some(&error)),
            }
        });
        entry
    }

    /// What `row` says of the kind: its name, its apps, the one chosen.
    fn show(&self, row: &Row) {
        self.line.line.name.set_label(&row.name);
        self.list
            .update_property(&[gtk::accessible::Property::Label(&row.name)]);
        if row.apps.is_empty() {
            self.list.set_visible(false);
            self.line
                .unavailable(Some(&gettext("Nenhum aplicativo instalado serve para isso")));
        } else {
            self.line.unavailable(None);
            self.list.set_visible(true);
            // With no choice the list starts on an item of its own: GTK keeps showing the single app
            // as selected after INVALID_LIST_POSITION, and picking it would send no change.
            let chosen = (row.chosen.as_ref()).and_then(|id| row.apps.iter().position(|app| &app.id == id));
            let none = gettext("Nenhum escolhido");
            let mut names: Vec<&str> = row.apps.iter().map(|app| app.name.as_str()).collect();
            let skip = usize::from(chosen.is_none());
            if chosen.is_none() {
                names.insert(0, &none);
            }
            *self.shown.borrow_mut() = Shown {
                ids: row.apps.iter().map(|app| app.id.clone()).collect(),
                skip,
                done: chosen,
            };
            self.updating.set(true);
            self.list.set_model(Some(&gtk::StringList::new(&names)));
            self.list.set_selected(chosen.unwrap_or(0) as u32);
            self.updating.set(false);
        }
        match &row.missing {
            Some(id) => {
                let text = gettext("O aplicativo escolhido, %s, não está mais instalado.").replace("%s", id);
                note(&self.why, Some(&text));
            }
            None => note(&self.why, None),
        }
    }
}
