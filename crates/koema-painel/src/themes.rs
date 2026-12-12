//! The Temas page: the Tema of `shell.toml`, from a list of the built-ins and the user's own in
//! `themes/`, each with its sample or its error, under the preview of the bar.

use std::path::Path;

use gettextrs::gettext;
use koema_config::{appearance::Appearance, shell::Shell};
use koema_shell::theme::{self, THEMES_DIR};

use crate::{Control, File, Page, ThemeChoice, preview, tema};

pub const ID: &str = "themes";

pub fn page(dir: &Path) -> Page {
    page_among(dir, &gtk4::gio::AppInfo::all())
}

/// [`page`], with `installed` the apps installed, listed once for every page.
pub fn page_among(dir: &Path, installed: &[gtk4::gio::AppInfo]) -> Page {
    let file = File::<Shell>::read(dir);
    let scheme = koema_config::load(dir, &Appearance::default())
        .config
        .color_scheme;
    let mut names = theme::list(dir);
    // one chosen elsewhere (a path, a file gone) is listed too, with its error
    let chosen = &file.loaded.config.theme;
    if !chosen.is_empty() && !names.contains(chosen) {
        names.push(chosen.clone());
    }
    let automatic = ThemeChoice {
        value: None,
        name: gettext("Automático"),
        tema: tema(dir, theme::chosen("", scheme)),
    };
    let choices = std::iter::once(automatic)
        .chain(names.into_iter().map(|name| ThemeChoice {
            tema: tema(dir, &name),
            value: Some(name.clone()),
            name,
        }))
        .collect();
    Page {
        id: ID,
        group: gettext("Koema Shell"),
        icon: "color-select-symbolic",
        name: gettext("Temas"),
        settings: vec![file.setting(
            &["theme"],
            "applications-graphics-symbolic",
            gettext("Tema"),
            gettext("O estilo da Barra de Tarefas, do Menu Iniciar e do calendário."),
            Control::Themes {
                choices,
                folder: dir.join(THEMES_DIR),
            },
        )],
        preview: Some(preview(dir, installed)),
        tiling: None,
    }
}
