//! Every option of every page, listed: a redesign of how the pages are drawn (or regrouped)
//! must leave this list as it was. Nothing may go, change its key, its kind of control or its
//! name; the order inside a page is kept too. The pages are listed by id, since their order in
//! the sidebar is a matter of grouping.

use std::fmt::Write;

use koema_painel::pages_with;

use super::config_dir;

/// What every page shows with no file and no Koema Comp: one line for each option.
fn inventory() -> String {
    let mut pages = pages_with(&config_dir("inventory"), None);
    pages.sort_by_key(|page| page.id);
    let mut out = String::new();
    for page in &pages {
        writeln!(out, "# {}", page.id).unwrap();
        for setting in &page.settings {
            // the control's kind: its name in the code, without what it holds
            let control = format!("{:?}", setting.control);
            let kind = control.split(['(', ' ', '{']).next().unwrap();
            writeln!(
                out,
                "{} {}.{} {kind} {:?}",
                page.id,
                setting.file,
                setting.path.join("."),
                setting.name
            )
            .unwrap();
        }
    }
    out
}

#[test]
fn the_pages_have_the_same_options_as_before_the_new_design() {
    assert_eq!(
        inventory(),
        include_str!("inventory.txt"),
        "an option gone, added or changed on some page; if it is meant, regenerate inventory.txt"
    );
}

/// Writes the list as it is now, for `inventory.txt`: `KOEMA_WRITE_INVENTORY=1 cargo test ...`.
#[test]
fn write_the_inventory_when_asked() {
    if std::env::var_os("KOEMA_WRITE_INVENTORY").is_some() {
        std::fs::write(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/widget_data/inventory.txt"),
            inventory(),
        )
        .unwrap();
    }
}
