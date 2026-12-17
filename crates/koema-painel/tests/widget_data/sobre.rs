//! The Sobre page: the files of a made-up root go in, the lines it shows come out. Never this
//! machine's files.

use std::path::Path;

use koema_painel::{pages, pages_named, search, sobre};

use crate::config_dir;

fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn shown(root: &Path) -> Vec<(String, String)> {
    sobre::facts(root, Some((500_000_000_000, 120_000_000_000)))
}

fn value(facts: &[(String, String)], name: &str) -> String {
    facts.iter().find(|(n, _)| n == name).unwrap().1.clone()
}

#[test]
fn what_the_files_say_is_what_the_page_shows() {
    let root = config_dir("sobre-fixtures");
    write(
        &root,
        "etc/os-release",
        "NAME=\"KoemaOS\"\nPRETTY_NAME=\"KoemaOS (Arch)\"\nVERSION_ID=\"9\"\n",
    );
    write(&root, "etc/hostname", "estudio\n");
    write(
        &root,
        "proc/cpuinfo",
        "processor\t: 0\nmodel name\t: Chip Teste 3000\n\nprocessor\t: 1\nmodel name\t: Chip Teste 3000\n",
    );
    write(
        &root,
        "proc/meminfo",
        "MemTotal:       16384000 kB\nMemFree:  1 kB\n",
    );
    write(&root, "proc/sys/kernel/osrelease", "7.0.1-test\n");
    for (package, version) in [
        ("koemaos-0.1.12-3", ""),
        ("koema-comp-r10.abc1234-2", ""),
        ("koema-shell-r11.def5678-1", ""),
        // another package, whose name starts with the same word
        ("koemaos-aplicativos-9.9-1", ""),
    ] {
        write(&root, &format!("var/lib/pacman/local/{package}/desc"), version);
    }
    write(&root, "sys/class/drm/card0/device/vendor", "0x1002\n");
    write(&root, "sys/class/drm/card0/device/device", "0x73bf\n");
    // an output of the card is no card
    write(&root, "sys/class/drm/card0-HDMI-A-1/status", "connected\n");
    write(
        &root,
        "usr/share/hwdata/pci.ids",
        "# list\n1001  Outra\n\t73bf  Errada\n1002  Fabricante Teste\n\t73be  Outra\n\t73bf  Placa Teste 6000\n\t\t1002 0001  sub\n",
    );

    let facts = shown(&root);
    assert_eq!(
        facts,
        [
            ("Sistema", "KoemaOS (Arch)"),
            ("Versão do sistema", "0.1.12-3"),
            ("Nome do computador", "estudio"),
            ("Processador", "Chip Teste 3000 (2 threads)"),
            ("Memória", "17 GB"),
            ("Placa de vídeo", "Fabricante Teste Placa Teste 6000"),
            ("Disco (/)", "500 GB no total, 120 GB livres"),
            ("Kernel", "7.0.1-test"),
            ("Koema Comp", "r10.abc1234-2"),
            ("Koema Shell", "r11.def5678-1"),
        ]
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
    );
    let text = sobre::as_text(&facts);
    assert!(
        text.starts_with("Sistema: KoemaOS (Arch)\nVersão do sistema: 0.1.12-3\n"),
        "{text}"
    );
    assert_eq!(text.lines().count(), facts.len());
}

#[test]
fn what_cannot_be_read_is_unknown_never_empty() {
    // no folder at all, and no disk
    let root = config_dir("sobre-none").join("never-made");
    let facts = sobre::facts(&root, None);
    for (name, value) in &facts {
        let own = matches!(name.as_str(), "Koema Comp" | "Koema Shell");
        let expected = if own {
            env!("CARGO_PKG_VERSION")
        } else {
            "desconhecido"
        };
        assert_eq!(value, expected, "{name}");
    }

    // files that say nothing useful: an empty hostname, no model name, a card with no list of names
    let root = config_dir("sobre-empty");
    write(&root, "etc/hostname", "\n");
    write(&root, "etc/os-release", "NAME=x\nPRETTY_NAME=\"\"\n");
    write(&root, "proc/cpuinfo", "processor\t: 0\n");
    write(&root, "proc/meminfo", "MemTotal: lots kB\n");
    write(&root, "sys/class/drm/card0/device/vendor", "0x1af4\n");
    write(&root, "sys/class/drm/card0/device/device", "0x1050\n");
    let facts = sobre::facts(&root, None);
    for name in [
        "Sistema",
        "Versão do sistema",
        "Nome do computador",
        "Processador",
        "Memória",
        "Disco (/)",
    ] {
        assert_eq!(value(&facts, name), "desconhecido", "{name}");
    }
    // the ids stand for the name
    assert_eq!(value(&facts, "Placa de vídeo"), "1af4:1050");
}

#[test]
fn the_disk_of_a_folder_is_its_size_and_what_is_free() {
    let (size, free) = sobre::disk_of(Path::new(env!("CARGO_TARGET_TMPDIR"))).unwrap();
    assert!(size > 0 && free <= size);
    assert_eq!(sobre::disk_of(Path::new("/no/such/folder/for/sobre")), None);
}

#[test]
fn the_page_is_in_the_sistema_group_and_the_search_finds_it_and_the_list_of_shortcuts() {
    let dir = config_dir("sobre-search");
    let all = pages(&dir);
    let sobre_page = all.iter().find(|page| page.id == sobre::ID).unwrap();
    assert_eq!(
        (sobre_page.group.as_str(), sobre_page.name.as_str()),
        ("Sistema", "Sobre")
    );
    let named = pages_named(&all, "sobre");
    assert_eq!(named.iter().map(|&i| all[i].id).collect::<Vec<_>>(), [sobre::ID]);

    // the list of shortcuts: its card, which the key opens the Painel on (page `shortcuts`)
    // among what the words find, in the page's order: it comes last on the page, since a button
    // that undoes everything is not what a page of shortcuts opens with
    let found = search(&all, "todos os atalhos");
    let names: Vec<(&str, &str)> = (found.iter())
        .map(|&(page, setting)| (all[page].id, all[page].settings[setting].name.as_str()))
        .collect();
    assert_eq!(
        names.last(),
        Some(&("shortcuts", "Todos os atalhos")),
        "{names:?}"
    );
}
