//! The Tiling page: the layout an Área de Trabalho starts with, the room between the windows and
//! their borders, the colours of a Pilha's tab bar and the rules by app, from `[tiling]` of
//! `koema-comp.toml`, under windows drawn with them.

use std::path::Path;

use gettextrs::gettext;
use koema_config::{
    FileError,
    koema_comp::{
        KoemaComp, RuleAction, RuleChange, RuleDraft, Tiling, TilingLayout, change_rules,
        read_tiling_layouts, written_rules,
    },
};

use crate::{Control, File, Page, Setting, list_in_error};

pub const ID: &str = "tiling";

pub fn page(dir: &Path) -> Page {
    let file = File::<KoemaComp>::read(dir);
    let tiling = file.loaded.config.tiling.clone();
    let pixels = |path, icon, name, description, max| {
        let (min, step) = (0.0, 1.0);
        file.setting(path, icon, name, description, Control::Slider { min, max, step })
    };
    let colour = |path, name, description| {
        file.setting(path, "color-select-symbolic", name, description, Control::Color)
    };
    let section = |title: String, setting: Setting| Setting {
        section: Some(title),
        ..setting
    };
    Page {
        id: ID,
        group: gettext("Janelas"),
        icon: "view-grid-symbolic",
        name: gettext("Tiling"),
        about: gettext(
            "Arruma as janelas lado a lado, sozinho. Escolha o layout, o espaço entre elas e as regras por aplicativo.",
        ),
        settings: vec![
            default_layout(dir, &file),
            section(
                gettext("Espaço e margem"),
                pixels(
                    &["tiling", "gap"],
                    "view-dual-symbolic",
                    gettext("Espaço entre as janelas"),
                    gettext(
                        "Entre duas janelas do layout, de borda a borda, em pixels. Cada Área de Trabalho começa com este.",
                    ),
                    100.0,
                ),
            ),
            pixels(
                &["tiling", "margin"],
                "view-fullscreen-symbolic",
                gettext("Margem"),
                gettext("Entre as janelas do layout e a beira da tela ou das barras, em pixels."),
                100.0,
            ),
            section(
                gettext("Borda"),
                pixels(
                    &["tiling", "border_width"],
                    "checkbox-symbolic",
                    gettext("Largura da borda"),
                    gettext(
                        "Em volta de cada janela de uma Área de Trabalho em Tiling, em pixels; em zero, sem borda.",
                    ),
                    16.0,
                ),
            ),
            colour(
                &["tiling", "border_active"],
                gettext("Borda da janela em foco"),
                gettext("A cor da borda da janela do layout que está em foco."),
            ),
            colour(
                &["tiling", "border_unfocused"],
                gettext("Borda das janelas sem foco"),
                gettext("A cor da borda das outras janelas."),
            ),
            colour(
                &["tiling", "border_monocle"],
                gettext("Borda da janela em monóculo"),
                gettext("A cor da borda da janela que o monóculo mostra sozinha."),
            ),
            colour(
                &["tiling", "border_floating"],
                gettext("Borda da janela flutuante"),
                gettext("A cor da borda da janela flutuante em foco."),
            ),
            section(
                gettext("Barra de abas"),
                colour(
                    &["tiling", "tab_active"],
                    gettext("Aba da janela mostrada"),
                    gettext("A cor da aba da janela que uma Pilha mostra."),
                ),
            ),
            colour(
                &["tiling", "tab_active_text"],
                gettext("Título da aba mostrada"),
                gettext("A cor do título nessa aba. As outras abas seguem o Tema."),
            ),
            section(
                gettext("Mouse e foco"),
                file.setting(
                    &["tiling", "focus_follows_mouse"],
                    "input-mouse-symbolic",
                    gettext("Foco segue o mouse"),
                    gettext(
                        "Numa Área de Trabalho em Tiling, a janela em que o ponteiro entra ganha o foco sem \
                         clique, sem vir para a frente.",
                    ),
                    Control::Switch,
                ),
            ),
            file.setting(
                &["tiling", "mouse_follows_focus"],
                "input-mouse-symbolic",
                gettext("Mouse segue o foco"),
                gettext(
                    "O ponteiro vai para o meio da janela que um atalho pôs em foco ou mudou de lugar, em \
                     Tiling e em Flutuante. Não vale com o Koema Comp aberto como janela.",
                ),
                Control::Switch,
            ),
            section(
                gettext("Transparência"),
                file.setting(
                    &["tiling", "transparent_unfocused"],
                    "view-reveal-symbolic",
                    gettext("Janelas sem foco transparentes"),
                    gettext(
                        "As janelas do layout que não estão em foco ficam levemente transparentes, com a \
                         barra de título. A borda continua opaca, e as janelas flutuantes também.",
                    ),
                    Control::Switch,
                ),
            ),
            file.setting(
                &["tiling", "unfocused_opacity"],
                "view-reveal-symbolic",
                gettext("Opacidade das janelas sem foco"),
                gettext("Em por cento, com a opção acima ligada; em 100, opacas."),
                Control::Slider {
                    min: 50.0,
                    max: 100.0,
                    step: 5.0,
                },
            ),
            section(gettext("Regras por aplicativo"), rules(&file)),
        ],
        preview: None,
        tiling: Some(tiling),
    }
    .in_sections(vec![(0, gettext("Para as Áreas novas"))])
}

/// The layouts to choose from: the seven, then those of `layouts/`. A name in the file that is
/// none of them is listed as it is, with Koema Comp's reason on the card.
fn default_layout(dir: &Path, file: &File<KoemaComp>) -> Setting {
    let chosen = file.loaded.config.tiling.default_layout.name();
    let (folder, _) = read_tiling_layouts(dir);
    let mut names: Vec<&str> = TilingLayout::VALUES.iter().map(|(_, name)| *name).collect();
    for layout in &folder {
        if !names.contains(&layout.name.as_str()) {
            names.push(&layout.name);
        }
    }
    let missing = !names.contains(&chosen);
    if missing {
        names.push(chosen);
    }
    let choices = names
        .iter()
        .map(|name| (name.to_string(), TilingLayout::label(name)));
    let mut setting = file.setting(
        &["tiling", "default_layout"],
        "view-grid-symbolic",
        gettext("Layout padrão"),
        gettext(
            "Vale para as Áreas novas: o layout que elas têm na primeira vez que o Tiling é ligado nelas. Uma \
             Área que já tem layout fica com ele.",
        ),
        Control::Names(choices.collect()),
    );
    if missing && setting.error.is_none() {
        setting.error = Some(Tiling::no_such_layout());
    }
    setting
}

/// A rule of the file, as the list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct RuleRow {
    pub draft: RuleDraft,
    /// What it matches and what it does, in words.
    pub shown: String,
    /// Why Koema Comp leaves it out, as the Faixa de erros says.
    pub error: Option<String>,
}

/// Each comparison of a rule as the file writes it ([`koema_config::koema_comp::COMPARISONS`], in
/// their order) and as the user reads it.
pub fn comparisons() -> [(&'static str, String); 5] {
    [
        ("equals", gettext("igual a")),
        ("starts_with", gettext("começa com")),
        ("ends_with", gettext("termina com")),
        ("contains", gettext("contém")),
        ("regex", gettext("casa com a regex")),
    ]
}

/// What `action` does, in a word.
pub fn action_name(action: RuleAction) -> String {
    match action {
        RuleAction::Float => gettext("Flutuar"),
        RuleAction::Ignore => gettext("Ignorar"),
    }
}

/// The rule in words: what it matches, then what it does.
pub fn describe(draft: &RuleDraft) -> String {
    let compared = |what: String, pattern: &Option<(String, String)>| {
        let (comparison, text) = pattern.as_ref()?;
        let words = (comparisons().into_iter())
            .find(|(name, _)| name == comparison)?
            .1;
        Some(format!("{what} {words} \"{text}\""))
    };
    let matched: Vec<String> = [
        compared(gettext("Aplicativo"), &draft.app_id),
        compared(gettext("Título"), &draft.title),
    ]
    .into_iter()
    .flatten()
    .collect();
    let done: Vec<String> = [
        draft.action.map(action_name),
        (draft.workspace).map(|area| format!("{} {area}", gettext("Abrir na Área"))),
    ]
    .into_iter()
    .flatten()
    .collect();
    let or = |parts: Vec<String>, joined: &str, none: String| match parts.is_empty() {
        true => none,
        false => parts.join(joined),
    };
    format!(
        "{} → {}",
        or(
            matched,
            &format!(" {} ", gettext("e")),
            gettext("Sem aplicativo nem título")
        ),
        or(done, " · ", gettext("nada"))
    )
}

/// The rules of the file, each with its error on its own row: one Koema Comp leaves out is still
/// the user's to put right or take out.
fn rules(file: &File<KoemaComp>) -> Setting {
    let written = (file.document.as_ref().ok()).map(written_rules);
    let rows = written
        .clone()
        .flatten()
        .unwrap_or_default()
        .into_iter()
        .map(|rule| RuleRow {
            shown: describe(&rule.draft),
            draft: rule.draft,
            error: rule.error,
        });
    let mut setting = file.setting(
        &["tiling", "rules"],
        "view-list-symbolic",
        gettext("Regras por aplicativo"),
        gettext(
            "O que fazer com as janelas de um aplicativo: flutuar, ficar sempre fora do layout ou abrir em outra \
             Área de Trabalho. A primeira regra que casa com a janela decide, e vale para as janelas abertas depois.",
        ),
        Control::Rules(rows.collect()),
    );
    // written another way, the list is not changed here: the key's error says how it must be
    if written == Some(None) {
        let why = setting.error.clone().unwrap_or_default();
        setting.dimmed = Some(list_in_error(&file.path, &why));
    }
    // each rule's error is on its row
    setting.error = None;
    setting
}

/// Makes `change` in the rules of `koema-comp.toml` in `dir`; see [`change_rules`].
pub fn change(dir: &Path, change: RuleChange) -> Result<(), FileError> {
    change_rules(&koema_config::file_in(dir, "koema-comp.toml"), change)
}
