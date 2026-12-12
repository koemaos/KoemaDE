//! A tray item's menu: the layout its app reports over the D-Bus menu protocol
//! (com.canonical.dbusmenu), as plain values, and what the menu shows from it.

/// One entry of a menu's layout, as its app reports it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub id: i32,
    pub separator: bool,
    /// With `_` before the mnemonic letter, as GTK's menus take it.
    pub label: String,
    pub disabled: bool,
    pub hidden: bool,
    pub toggle: Toggle,
    /// A submenu's entries.
    pub children: Vec<Layout>,
}

/// A check box or a radio button before the label, on or off.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Toggle {
    #[default]
    None,
    Check(bool),
    Radio(bool),
}

/// One entry the menu shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// What a choice of it goes back to the app as.
    pub id: i32,
    pub label: String,
    pub enabled: bool,
    pub toggle: Toggle,
    /// Empty for an entry that is chosen; otherwise it opens this submenu.
    pub submenu: Vec<Section>,
}

/// Entries between two separators.
pub type Section = Vec<Entry>;

/// What a menu of `entries` shows: the hidden ones left out, in sections where the separators
/// were, none of them empty.
pub fn sections(entries: &[Layout]) -> Vec<Section> {
    let mut sections = vec![Section::new()];
    for layout in entries.iter().filter(|layout| !layout.hidden) {
        if layout.separator {
            sections.push(Section::new());
            continue;
        }
        let section = sections.last_mut().expect("there is always one");
        section.push(Entry {
            id: layout.id,
            label: layout.label.clone(),
            enabled: !layout.disabled,
            toggle: layout.toggle,
            submenu: self::sections(&layout.children),
        });
    }
    sections.retain(|section| !section.is_empty());
    sections
}
