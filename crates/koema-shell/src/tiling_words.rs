//! What is said of the Tiling of an Área de Trabalho in words: for the Ilha's Widget of the
//! Tiling (its tip and its name for a screen reader), the Painel de Configurações' page and the
//! short feedback on the screen when it turns on or off.
use crate::tiling::AreaTiling;
use gettextrs::gettext;
use koema_config::{
    koema_comp::{KoemaComp, TilingLayout},
    shortcuts::{Action, Modifier},
};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::Path,
    time::Duration,
};
/// What the Tiling is now: "Tiling ligado: Colunas" or "Tiling desligado".
pub fn state(on: bool, layout: &str) -> String {
    match (on, layout.is_empty()) {
        (true, false) => gettext("Tiling ligado: {layout}").replace("{layout}", &TilingLayout::label(layout)),
        (true, true) => gettext("Tiling ligado"),
        (false, _) => gettext("Tiling desligado"),
    }
}
/// [`state`] of what Koema Comp told of an Área de Trabalho; off for one it told nothing of.
pub fn state_of(area: Option<&AreaTiling>) -> String {
    match area {
        Some(area) => state(area.tiling, &area.layout),
        None => state(false, ""),
    }
}
/// The tip of the Widget: the state and, if the Tiling has a shortcut, which one.
pub fn tip(state: &str, keys: Option<&str>) -> String {
    match keys {
        Some(keys) => format!("{state}\n{}", gettext("Atalho: {keys}").replace("{keys}", keys)),
        None => state.to_owned(),
    }
}
/// The line of the Painel de Configurações' page and of the Painel do Widget about the shortcut.
pub fn shortcut_line(keys: Option<&str>) -> String {
    match keys {
        Some(keys) => gettext("Também liga e desliga com {keys}.").replace("{keys}", keys),
        None => gettext("O atalho do Tiling não está definido: ele liga e desliga só por aqui."),
    }
}
/// The keys that turn the Tiling on and off in the configuration of `dir`, as they are read in
/// the run mode whose `Mod` is `modifier` (`Super+T`), or as the file keeps them (`Mod+T`) when
/// it is not known; `None` when the action has no keys.
pub fn toggle_keys(dir: &Path, modifier: Option<Modifier>) -> Option<String> {
    let mut in_force = KoemaComp::default();
    in_force.shortcuts.modifier = modifier.unwrap_or(Modifier::Super);
    let loaded = koema_config::load(dir, &in_force);
    let keys = loaded.config.shortcuts.keys(Action::ToggleTiling)?;
    Some(match modifier {
        Some(mode) => keys.resolved(mode).to_string(),
        None => keys.to_string(),
    })
}
/// The key `Mod` is in the session Koema Comp runs, from the `session` query of its canal de
/// consultas at `socket`; `None` when nothing there answers.
pub fn session_modifier(socket: &Path) -> Option<Modifier> {
    let mut stream = UnixStream::connect(socket).ok()?;
    let wait = Some(Duration::from_millis(500));
    stream.set_read_timeout(wait).ok()?;
    stream.set_write_timeout(wait).ok()?;
    stream.write_all(b"{\"query\":\"session\"}\n").ok()?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line).ok()?;
    let answer: serde_json::Value = serde_json::from_str(&line).ok()?;
    Modifier::named(answer["ok"]["modifier"].as_str()?)
}
/// What the screen says when the Tiling of the Área de Trabalho in front changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feedback {
    /// "Tiling ligado: Colunas", "Tiling desligado", "Layout: Grade".
    pub text: String,
    /// The layout whose icon goes with the words; none for the Tiling off.
    pub layout: Option<String>,
}
/// The feedback for an Área de Trabalho that was `before` and is `after`; none when it was not
/// known before (Koema Comp's first telling), or when nothing that shows changed.
pub fn feedback(before: Option<&AreaTiling>, after: &AreaTiling) -> Option<Feedback> {
    let before = before?;
    if before.tiling != after.tiling {
        return Some(Feedback {
            text: state(after.tiling, &after.layout),
            layout: after
                .tiling
                .then(|| after.layout.clone())
                .filter(|name| !name.is_empty()),
        });
    }
    if after.tiling && before.layout != after.layout && !after.layout.is_empty() {
        return Some(Feedback {
            text: gettext("Layout: {layout}").replace("{layout}", &TilingLayout::label(&after.layout)),
            layout: Some(after.layout.clone()),
        });
    }
    None
}
