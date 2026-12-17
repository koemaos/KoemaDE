//! The Teclado page: the layouts and the options of XKB, from the system's registry, and the key
//! repetition, from `koema-comp.toml`.

use std::path::Path;

use gettextrs::gettext;
use koema_config::koema_comp::KoemaComp;

use crate::{
    Control, Dimmed, File, Page, Setting,
    query::Running,
    xkb::{Registry, XkbChoice, XkbList, XkbValue},
};

pub const ID: &str = "keyboard";
/// The keymap holds 4 layouts; `koema_config` refuses more.
const MAX_LAYOUTS: usize = 4;

/// The page, with the registry `registry` (the system's is [`crate::xkb::registry`]).
pub fn page(dir: &Path, running: Option<&Running>, registry: &'static Result<Registry, String>) -> Page {
    let file = File::<KoemaComp>::read(dir);
    let keyboard = &file.loaded.config.keyboard;
    let (layouts, options): (&'static [XkbChoice], &'static [XkbChoice]) = match registry {
        Ok(registry) => (&registry.layouts, &registry.options),
        Err(_) => (&[], &[]),
    };
    let in_force = running
        .map(|running| running.layouts.join(", "))
        .filter(|names| !names.is_empty());
    let layouts = XkbList {
        max: MAX_LAYOUTS,
        none: match in_force {
            Some(names) => format!(
                "{} {names}.",
                gettext("Nenhum escolhido: vale o do sistema, agora")
            ),
            None => gettext("Nenhum escolhido: vale o do sistema."),
        },
        unknown: gettext(
            "O XKB deste sistema não tem este layout: o Koema Comp recusa a lista e fica com a anterior.",
        ),
        test_field: true,
        ..XkbList::new(
            keyboard.layouts.iter().cloned().map(XkbValue::Layout).collect(),
            layouts,
        )
    };
    let options = XkbList {
        none: gettext("Nenhuma escolhida: valem as do sistema."),
        unknown: gettext("O XKB deste sistema não tem esta opção: o Koema Comp a ignora."),
        ..XkbList::new(
            keyboard.options.iter().cloned().map(XkbValue::Option).collect(),
            options,
        )
    };
    let mut lists = [
        file.setting(
            &["keyboard", "layouts"],
            "input-keyboard-symbolic",
            gettext("Layouts do teclado"),
            gettext("Até quatro, em ordem: o primeiro é o que vale ao entrar."),
            Control::Xkb(layouts),
        ),
        file.setting(
            &["keyboard", "options"],
            "preferences-other-symbolic",
            gettext("Opções do teclado"),
            gettext("Ajustes do XKB, como o Caps Lock virar Esc."),
            Control::Xkb(options),
        ),
    ];
    if let Err(error) = registry {
        for setting in &mut lists {
            setting.dimmed.get_or_insert(Dimmed {
                why: format!(
                    "{} {error}",
                    gettext("A lista do XKB deste sistema não pôde ser lida:")
                ),
                leads_to: Some(crate::Lead::File(crate::xkb::RULES.into())),
            });
        }
    }
    let [layouts, options] = lists;
    let settings: Vec<Setting> = vec![
        layouts,
        options,
        file.setting(
            &["keyboard", "repeat_delay"],
            "preferences-desktop-keyboard-shortcuts-symbolic",
            gettext("Atraso da repetição"),
            gettext("Quanto a tecla fica apertada antes de repetir, em milissegundos."),
            Control::Slider {
                min: 100.0,
                max: 2000.0,
                step: 50.0,
            },
        ),
        file.setting(
            &["keyboard", "repeat_rate"],
            "media-playlist-repeat-symbolic",
            gettext("Velocidade da repetição"),
            gettext("Quantas vezes por segundo uma tecla apertada se repete."),
            Control::Slider {
                min: 1.0,
                max: 100.0,
                step: 1.0,
            },
        ),
    ];
    Page {
        id: ID,
        group: gettext("Dispositivos"),
        icon: "input-keyboard-symbolic",
        name: gettext("Teclado"),
        about: gettext("Os layouts do teclado, as opções dele e a velocidade com que as teclas repetem."),
        settings,
        preview: None,
        tiling: None,
    }
    .in_sections(vec![
        (0, gettext("Layouts")),
        (1, gettext("Opções")),
        (2, gettext("Repetição das teclas")),
    ])
}
