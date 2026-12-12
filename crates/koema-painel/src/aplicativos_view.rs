//! The Aplicativos padrão page's cards: one for each kind, with the list of the apps that serve
//! it. A choice is made at once ([`aplicativos::choose`]); the rows are read again when the page
//! is shown, since the Atalhos page can change the terminal.

use std::{cell::Cell, path::Path, rc::Rc};

use gettextrs::gettext;
use gtk4::{self as gtk, prelude::*};
use koema_painel::aplicativos::{self, Env, Row};

use crate::network_view::{card, head, note, status_label, wrapped};

/// Puts the cards on `column`.
pub fn attach(column: &gtk::Box, dir: &Path) {
    let cards = gtk::Box::new(gtk::Orientation::Vertical, 12);
    column.append(&cards);
    let (dir, env) = (dir.to_path_buf(), Env::from_env());
    let fill = {
        let cards = cards.clone();
        move || {
            while let Some(child) = cards.first_child() {
                cards.remove(&child);
            }
            for row in aplicativos::rows(&dir, &env) {
                cards.append(&row_card(&dir, &env, &row));
            }
        }
    };
    fill();
    column.connect_map(move |_| fill());
}

fn row_card(dir: &Path, env: &Env, row: &Row) -> gtk::Box {
    let status = status_label();
    let card = card();
    let head = head(row.icon, &row.name, &status, None);
    let why = wrapped();
    if row.apps.is_empty() {
        status.set_label(&gettext("Nenhum aplicativo instalado serve para isso"));
    } else {
        // With no choice the list starts on an item of its own: GTK keeps showing the single app as
        // selected after INVALID_LIST_POSITION, and picking it would send no change.
        let chosen = row
            .chosen
            .as_ref()
            .and_then(|id| row.apps.iter().position(|app| &app.id == id));
        let none = gettext("Nenhum escolhido");
        let mut names: Vec<&str> = row.apps.iter().map(|app| app.name.as_str()).collect();
        let skip = usize::from(chosen.is_none());
        if chosen.is_none() {
            names.insert(0, &none);
            status.set_label(&none);
        }
        let list = gtk::DropDown::from_strings(&names);
        list.set_selected(chosen.unwrap_or(0) as u32);
        let (dir, env, kind) = (dir.to_path_buf(), env.clone(), row.kind);
        let ids: Vec<String> = row.apps.iter().map(|app| app.id.clone()).collect();
        let (status, why) = (status.clone(), why.clone());
        let done = Rc::new(Cell::new(chosen));
        list.connect_selected_notify(move |list| {
            let Some(i) = (list.selected() as usize).checked_sub(skip) else {
                return;
            };
            if done.get() == Some(i) || i >= ids.len() {
                return;
            }
            match aplicativos::choose(&dir, &env, kind, &ids[i]) {
                Ok(()) => {
                    done.set(Some(i));
                    status.set_label("");
                    note(&why, None);
                }
                Err(error) => note(&why, Some(&error)),
            }
        });
        head.append(&list);
    }
    if let Some(id) = &row.missing {
        let text = gettext("O aplicativo escolhido, %s, não está mais instalado.").replace("%s", id);
        note(&why, Some(&text));
    }
    card.append(&head);
    card.append(&why);
    card
}
