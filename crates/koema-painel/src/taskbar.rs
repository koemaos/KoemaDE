//! The Barra de Tarefas page: the pinned apps of `pinned.toml`, to reorder and take out, and the
//! clock's format of `shell.toml`, under the preview of the bar.

use std::path::Path;

use gettextrs::gettext;
use gtk4::gio;
use koema_config::{
    shell::{Alignment, Clock, Shell, Size},
    toml_edit::{Array, value},
};
use koema_shell::pinned;

use crate::{Control, File, Page, Setting, apps, key_state, list_in_error, pinned_ids, preview};

pub const ID: &str = "taskbar";

pub fn page(dir: &Path) -> Page {
    page_among(dir, &gio::AppInfo::all())
}

/// [`page`], with `installed` the apps installed, listed once for every page.
pub fn page_among(dir: &Path, installed: &[gio::AppInfo]) -> Page {
    let shell = File::<Shell>::read(dir);
    let clock_names = [
        gettext("24 horas, com a data"),
        gettext("24 horas"),
        gettext("12 horas, com a data"),
        gettext("12 horas"),
    ];
    Page {
        id: ID,
        group: gettext("Personalização"),
        icon: "user-desktop-symbolic",
        name: gettext("Barra de Tarefas"),
        about: gettext("A barra no pé da tela: os aplicativos fixados, o relógio e o tamanho dela."),
        settings: vec![
            pinned_apps(dir, installed),
            shell.setting(
                &["clock"],
                "preferences-system-time-symbolic",
                gettext("Relógio"),
                gettext("Em 12 ou 24 horas, com ou sem a data embaixo."),
                Control::Choice(
                    Clock::VALUES
                        .iter()
                        .zip(clock_names)
                        .map(|((clock, _), label)| (clock.name(), label))
                        .collect(),
                ),
            ),
            shell.setting(
                &["taskbar_alignment"],
                "format-justify-center-symbolic",
                gettext("Alinhamento"),
                gettext("O botão do Menu Iniciar, o alternador e os aplicativos, ao centro ou à esquerda."),
                Control::Segmented(
                    Alignment::VALUES
                        .iter()
                        .zip([gettext("Ao centro"), gettext("À esquerda")])
                        .map(|((alignment, _), label)| (alignment.name(), label))
                        .collect(),
                ),
            ),
            shell.setting(
                &["taskbar_size"],
                "view-fullscreen-symbolic",
                gettext("Tamanho"),
                gettext("A altura da barra e o tamanho dos ícones dela."),
                Control::Segmented(
                    Size::VALUES
                        .iter()
                        .zip([gettext("Pequena"), gettext("Média"), gettext("Grande")])
                        .map(|((size, _), label)| (size.name(), label))
                        .collect(),
                ),
            ),
            shell.setting(
                &["workspace_switcher"],
                "view-grid-symbolic",
                gettext("Alternador de Áreas de Trabalho"),
                gettext("Um botão por Área de Trabalho do monitor, depois do botão do Menu Iniciar."),
                Control::Switch,
            ),
        ],
        preview: Some(preview(dir, installed)),
        tiling: None,
    }
    .in_sections(vec![(0, gettext("Aplicativos")), (1, gettext("A barra"))])
}

/// `pinned.toml`'s `apps`, which is no `koema_config` model: its default is the apps installed.
fn pinned_apps(dir: &Path, installed: &[gio::AppInfo]) -> Setting {
    let file = dir.join(pinned::FILE);
    let path: &'static [&'static str] = &["apps"];
    let (written, dimmed) = key_state(&koema_config::document(&file), &file, path);
    // a list of the wrong type: the page shows the defaults, never written over the user's
    let error = pinned::read(dir).err().map(|error| error.reason);
    let dimmed = dimmed.or_else(|| error.as_ref().map(|error| list_in_error(&file, error)));
    let ids = pinned_ids(dir, installed);
    let list = |ids: &[String]| value(ids.iter().collect::<Array>());
    Setting {
        file: pinned::FILE,
        path,
        icon: "view-pin-symbolic",
        name: gettext("Aplicativos fixados"),
        description: gettext("A ordem dos aplicativos presos à barra; tire os que não quer."),
        control: Control::Apps(apps(&ids, installed)),
        value: list(&ids),
        default: list(&pinned::default(installed)),
        written,
        dimmed,
        error,
        section: None,
        hidden: false,
    }
}
