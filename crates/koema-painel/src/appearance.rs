//! The Aparência page: claro ou escuro and the papel de parede, from `appearance.toml`.

use std::path::Path;

use gettextrs::gettext;
use koema_config::{appearance::Appearance, toml_edit::Item};

use crate::{Control, Dimmed, File, Lead, Page};

pub const ID: &str = "appearance";
const IMAGE: &[&str] = &["wallpaper", "image"];

pub fn page(dir: &Path) -> Page {
    let file = File::<Appearance>::read(dir);
    let mut mode = file.setting(
        &["wallpaper", "mode"],
        "zoom-fit-best-symbolic",
        gettext("Como a imagem ocupa a tela"),
        gettext("Preencher, ajustar ou centralizar a imagem em cada monitor."),
        Control::Choice(vec![
            ("fill", gettext("Preencher")),
            ("fit", gettext("Ajustar")),
            ("center", gettext("Centralizar")),
        ]),
    );
    if file.loaded.config.wallpaper.image.as_deref() == Some("") {
        mode.dimmed.get_or_insert(Dimmed {
            why: gettext("Vale só com uma imagem."),
            leads_to: Some(Lead::Setting {
                page: ID,
                path: IMAGE,
            }),
        });
    }
    Page {
        id: ID,
        group: gettext("Aparência do compositor"),
        icon: "preferences-desktop-appearance-symbolic",
        name: gettext("Aparência"),
        settings: vec![
            file.setting(
                &["color_scheme"],
                "weather-clear-night-symbolic",
                gettext("Claro ou escuro"),
                gettext("A Barra de Tarefas, os Painéis, a Moldura das janelas e o Painel de Configurações."),
                Control::Segmented(vec![("light", gettext("Claro")), ("dark", gettext("Escuro"))]),
            ),
            file.setting(
                IMAGE,
                "image-x-generic-symbolic",
                gettext("Imagem do papel de parede"),
                gettext("O fundo da tela: a Plumagem do Koema, clara ou escura, uma imagem sua ou só a cor."),
                Control::Image,
            ),
            mode,
            file.setting(
                &["wallpaper", "color"],
                "applications-graphics-symbolic",
                gettext("Cor do fundo"),
                gettext("O fundo sem imagem e em volta dela."),
                Control::Color,
            ),
        ],
        preview: None,
        tiling: None,
    }
}

/// What the image card's button says for the key's `value`: the Plumagem when the file leaves
/// the key out, the colour alone for `""`, otherwise the image's file name.
pub fn image_label(value: &Item) -> String {
    match value.as_str() {
        None => gettext("Plumagem do Koema"),
        Some("") => gettext("Só a cor"),
        Some(path) => Path::new(path)
            .file_name()
            .map_or_else(|| path.to_owned(), |name| name.to_string_lossy().into_owned()),
    }
}
