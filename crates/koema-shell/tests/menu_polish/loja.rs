//! The group "Na Loja" in the Menu Iniciar's search, against Koema Comp and the real
//! shell. The index is a file of this runtime folder (what the Loja writes), the catalogue a folder
//! of it with one file in it, and `koema-loja` a script of the test's own that notes what it is
//! asked: nothing here starts the real Loja, reads the real catalogue or installs anything.

use glib::prelude::ToVariant;
use koema_shell::loja_index::{self, Header, Record};

use super::*;

const KEY_ESC: u32 = 1;
const KEY_ENTER: u32 = 28;
const KEY_DOWN: u32 = 108;
const KEY_UP: u32 = 103;

pub(crate) fn record(id: &str, name: &str, summary: &str) -> Record {
    Record {
        id: id.into(),
        package: id.to_lowercase(),
        name: name.into(),
        summary: summary.into(),
        words: loja_index::words_of([name, summary, id]),
        icon: String::new(),
        icon_name: "application-x-executable".into(),
        flatpak: false,
        rating: None,
        entry: loja_index::key(id).into(),
    }
}

/// What the Loja has: four terminals (one is the installed `org.koemaos.Terminal`), and a safe.
pub(crate) fn catalogue() -> Vec<Record> {
    vec![
        record("org.koemaos.Terminal.desktop", "Terminal", "Use a linha de comando"),
        record("org.zimba.Terminal", "Terminal Zimba", "Um terminal diferente"),
        record("org.zeta.Terminalzinho", "Terminalzinho Zeta", "Notas rápidas"),
        record("org.quatro.Terminal", "Terminal Quatro", "Mais um terminal"),
        record("org.cinco.Terminal", "Terminal Cinco", "Outro terminal"),
        record("org.cofre.Cofre", "Cofre de Senhas", "Guarde senhas com segurança"),
    ]
}

/// Makes the catalogue's folder, and in it what `koema-loja` writes as the index (`written`, by the
/// script when it is asked to), and the index itself when `present` says so. Returns the folder
/// the script notes in.
pub(crate) fn prepare(runtime_dir: &std::path::Path, records: &[Record], present: bool, written: bool) {
    let catalogo = runtime_dir.join("catalogo");
    std::fs::create_dir_all(catalogo.join("xml")).unwrap();
    std::fs::write(catalogo.join("xml/a.xml.gz"), b"x").unwrap();
    // the session of the tests has no language: the header says so
    let header = Header { languages: String::new(), stamp: loja_index::stamp_of(&catalogo, None) };
    let index = runtime_dir.join("loja-indice.tsv");
    if present {
        loja_index::write(&index, &header, records).unwrap();
    }
    let to_write = runtime_dir.join("index-to-write");
    if written {
        loja_index::write(&to_write, &header, records).unwrap();
    }
    let bin = runtime_dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let script = format!(
        "#!/bin/sh\necho \"$@\" >> \"{asked}\"\nif [ \"$1\" = \"--escrever-indice\" ] && [ -f \"{to_write}\" ]; then\n  cp \"{to_write}\" \"{index}.new\" && mv \"{index}.new\" \"{index}\"\nfi\n",
        asked = runtime_dir.join("loja-asked").display(),
        to_write = to_write.display(),
        index = index.display()
    );
    executable_file::write_executable(bin.join("koema-loja"), script);
}

/// The runtime folder of the test `name`, as it is (`runtime_dir` makes it again).
fn folder(name: &str) -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("runtime-{name}"))
}

fn asked(runtime: &str) -> Vec<String> {
    std::fs::read_to_string(folder(runtime).join("loja-asked")).unwrap_or_default().lines().map(str::to_owned).collect()
}

fn start(name: &str, present: bool, written: bool) -> Session {
    Session::start_with(name, (1280, 720), "Maria", "", "bar = []\n", move |runtime| prepare(runtime, &catalogue(), present, written))
}

/// Waits until `look` finds something on the Menu.
fn until<T>(session: &mut Session, what: &str, look: impl Fn(&seen::Screen) -> Option<T>) -> T {
    let Session { shell, koema_comp, seen, .. } = session;
    koema_comp.run_until(shell, what, |_, _| look(&seen.screen().window(MENU)))
}

/// The apps of the group, by name, in order.
fn names_of(menu: &seen::Screen) -> Vec<String> {
    menu.names("list item").into_iter().filter_map(|name| name.strip_suffix(", na Loja")).map(str::to_owned).collect()
}

/// The `n`th "Instalar" button of the Menu.
fn install_button(menu: &seen::Screen, n: usize) -> &seen::Node {
    menu.all("button").into_iter().filter(|button| button.name == "Instalar").nth(n).expect("the button")
}

fn pause(session: &mut Session, millis: u64) {
    let until = Instant::now() + Duration::from_millis(millis);
    while Instant::now() < until {
        session.koema_comp.idle(&mut session.shell);
    }
}

#[test]
fn the_group_has_at_most_three_apps_that_are_not_installed_each_with_instalar_which_opens_the_loja_and_nothing_else() {
    let mut menu = start("loja-grupo", true, false);
    menu.open();
    menu.koema_comp.type_text("terminal");
    let screen = until(&mut menu, "the group", |m| (names_of(m).len() == 3).then(|| m.clone()));
    // the installed app first, then the title, then the three that the index has by name; the
    // installed app is not offered again
    assert!(screen.find("list item", "Terminal").is_some() && screen.find("heading", "Na Loja").is_some(), "{}", screen.dump());
    assert_eq!(names_of(&screen), ["Terminal Cinco", "Terminal Quatro", "Terminal Zimba"]);
    assert!(screen.find("list item", "Terminal Cinco, na Loja").is_some());
    assert!(screen.find("list item", "Terminal").unwrap().chosen, "the first installed app stays chosen");
    // a click on "Instalar" opens the page in the Loja, closes the Menu, and nothing else happens
    menu.seen.click(install_button(&screen, 0));
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "the Loja asked", |_, _| (!asked("loja-grupo").is_empty()).then_some(()));
    assert_eq!(asked("loja-grupo"), ["--aplicativo org.cinco.Terminal"]);
    koema_comp.run_until(shell, "the Menu closed", |k, s| k.panels(s).is_empty().then_some(()));
    assert!(!folder("loja-grupo").join("opened-Terminal").exists());
}

#[test]
fn the_keyboard_goes_from_the_last_installed_app_into_the_group_and_enter_keeps_what_it_did() {
    let mut menu = start("loja-teclado", true, false);
    menu.open();
    menu.koema_comp.type_text("terminal");
    until(&mut menu, "the group", |m| (names_of(m).len() == 3).then_some(()));
    // one installed match and Enter: the installed app, not the Loja
    menu.koema_comp.type_key(KEY_DOWN);
    let screen = until(&mut menu, "the first of the group chosen", |m| m.find("list item", "Terminal Cinco, na Loja").filter(|n| n.chosen).map(|_| m.clone()));
    assert!(!screen.find("list item", "Terminal").unwrap().chosen);
    menu.koema_comp.type_key(KEY_UP);
    until(&mut menu, "the installed app chosen again", |m| m.find("list item", "Terminal").filter(|n| n.chosen).map(|_| ()));
    menu.koema_comp.type_key(KEY_ENTER);
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "the app opened", |_, _| folder("loja-teclado").join("opened-Terminal").exists().then_some(()));
    assert!(asked("loja-teclado").is_empty(), "{:?}", asked("loja-teclado"));
}

#[test]
fn with_no_installed_match_nothing_of_the_group_is_chosen_by_itself_and_down_then_enter_opens_the_page() {
    let mut menu = start("loja-sem-instalado", true, false);
    menu.open();
    menu.koema_comp.type_text("cofre");
    let screen = until(&mut menu, "the group alone", |m| m.find("list item", "Cofre de Senhas, na Loja").map(|_| m.clone()));
    assert!(screen.says("Nenhum aplicativo instalado encontrado"), "{}", screen.dump());
    assert!(!screen.find("list item", "Cofre de Senhas, na Loja").unwrap().chosen);
    // a hurried Enter opens no store
    menu.koema_comp.type_key(KEY_ENTER);
    pause(&mut menu, 700);
    assert!(asked("loja-sem-instalado").is_empty() && !menu.koema_comp.panels(&menu.shell).is_empty());
    menu.koema_comp.type_key(KEY_DOWN);
    until(&mut menu, "chosen", |m| m.find("list item", "Cofre de Senhas, na Loja").filter(|n| n.chosen).map(|_| ()));
    menu.koema_comp.type_key(KEY_ENTER);
    let Session { shell, koema_comp, .. } = &mut menu;
    koema_comp.run_until(shell, "the Loja asked", |_, _| (!asked("loja-sem-instalado").is_empty()).then_some(()));
    assert_eq!(asked("loja-sem-instalado"), ["--aplicativo org.cofre.Cofre"]);
}

#[test]
fn one_letter_asks_nothing_of_the_index_and_a_text_that_nothing_has_says_so() {
    let mut menu = start("loja-letras", true, false);
    menu.open();
    menu.koema_comp.type_text("c");
    pause(&mut menu, 700);
    assert!(menu.menu().find("heading", "Na Loja").is_none());
    menu.koema_comp.type_text("qzx");
    let screen = until(&mut menu, "nothing found", |m| m.says("Nenhum aplicativo encontrado").then(|| m.clone()));
    assert!(screen.find("heading", "Na Loja").is_none());
}

#[test]
fn a_missing_index_is_asked_of_the_loja_once_and_the_group_comes_when_it_is_written() {
    let mut menu = start("loja-escreve", false, true);
    menu.open();
    menu.koema_comp.type_text("terminal");
    // the Menu does not wait: the installed app is there at once; the group, later
    until(&mut menu, "the installed app", |m| m.find("list item", "Terminal").map(|_| ()));
    until(&mut menu, "the group, after the Loja wrote the index", |m| (names_of(m).len() == 3).then_some(()));
    assert_eq!(asked("loja-escreve"), ["--escrever-indice"]);
    // the Menu again: the index is current, the Loja is not asked again
    menu.close();
    menu.open();
    pause(&mut menu, 700);
    assert_eq!(asked("loja-escreve"), ["--escrever-indice"]);
}

#[test]
fn a_loja_that_cannot_write_is_not_asked_again_for_the_same_catalogue_and_the_search_goes_on() {
    let mut menu = start("loja-falha", false, false);
    for _ in 0..2 {
        menu.open();
        menu.koema_comp.type_text("terminal");
        until(&mut menu, "the installed app", |m| m.find("list item", "Terminal").map(|_| ()));
        pause(&mut menu, 700);
        assert!(menu.menu().find("heading", "Na Loja").is_none());
        menu.close();
    }
    assert_eq!(asked("loja-falha"), ["--escrever-indice"]);
}

#[test]
fn without_a_catalogue_the_loja_is_not_asked_for_an_index() {
    let mut menu = Session::start_with("loja-sem-catalogo", (1280, 720), "Maria", "", "bar = []\n", |runtime| {
        let bin = runtime.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        executable_file::write_executable(bin.join("koema-loja"), format!("#!/bin/sh\necho \"$@\" >> \"{}\"\n", runtime.join("loja-asked").display()));
    });
    menu.open();
    menu.koema_comp.type_text("terminal");
    until(&mut menu, "the installed app", |m| m.find("list item", "Terminal").map(|_| ()));
    pause(&mut menu, 700);
    assert!(asked("loja-sem-catalogo").is_empty());
}

#[test]
fn an_account_that_may_not_install_has_no_group_and_nothing_is_read_or_asked() {
    let mut menu = start("loja-parental", false, true);
    let uid = rustix::process::getuid().as_raw();
    menu._accounts.enable_parental(uid);
    menu._accounts.set_parental_elsewhere(uid, "AllowUserInstallation", false.to_variant());
    pause(&mut menu, 1000);
    menu.open();
    menu.koema_comp.type_text("terminal");
    until(&mut menu, "the installed app", |m| m.find("list item", "Terminal").map(|_| ()));
    pause(&mut menu, 900);
    assert!(menu.menu().find("heading", "Na Loja").is_none());
    assert!(asked("loja-parental").is_empty());
}

#[test]
fn with_the_group_under_installed_apps_no_row_is_cut_in_half_where_the_list_rests() {
    // texts of the Loja that start with the pairs of letters below: whatever the installed apps
    // that have them, the group comes under them, in the Menu whole or past the foot
    let pairs = ["de", "ar", "re", "or", "es", "te", "po", "ma", "vi", "im"];
    let records: Vec<Record> = pairs.iter().enumerate().map(|(n, pair)| record(&format!("org.p{n}.P"), &format!("{pair}ixe da Loja {n}"), "Um aplicativo")).collect();
    for (name, appearance) in [("loja-linhas-inteiras", ""), ("loja-linhas-inteiras-grande", "[accessibility]\ntext_scale = 1.5\n")] {
        let mut menu = Session::start_with(name, (1280, 720), "Maria", appearance, "bar = []\n", |runtime| prepare(runtime, &records, true, false));
        menu.open();
        let mut with_group = 0;
        for pair in pairs {
            menu.koema_comp.type_text(pair);
            until(&mut menu, "the group", |m| m.find("heading", "Na Loja").map(|_| ()));
            pause(&mut menu, 400);
            let (whole, hidden, cut) = menu.rows();
            let installed = menu.menu().names("list item").iter().filter(|n| !n.ends_with(", na Loja")).count();
            eprintln!("MEDIDA-LINHAS {name} {pair}: {installed} instalados, {whole} inteiras, {hidden} fora, cortadas {cut:?}");
            assert!(cut.is_empty(), "{name} {pair}: rows cut in half: {cut:?}");
            with_group += 1;
            menu.koema_comp.type_key(KEY_ESC);
        }
        assert_eq!(with_group, pairs.len());
    }
}

const BAR: &str = "Barra de Tarefas do monitor headless-1";

/// What `OarsFilter` says for the age `age` (`None`: no limit).
fn oars(age: Option<u32>) -> glib::Variant {
    let mut limits = koema_shell::accounts::parental::Limits::default();
    limits.set_age(age);
    ("oars-1.1", limits.oars.into_iter().collect::<std::collections::HashMap<_, _>>()).to_variant()
}

/// The catalogue says the installed Calculadora is for adults (nudity "mild" needs 12 or more).
fn adult_calculator() -> Vec<Record> {
    let mut calculator = record("org.koemaos.Calculadora", "Calculadora", "Faz contas");
    calculator.rating = Some(vec![("sex-nudity".into(), "mild".into())]);
    vec![calculator]
}

fn start_rated(name: &str, present: bool, written: bool) -> Session {
    Session::start_with(name, (1280, 720), "Maria", "", "bar = []\n", move |runtime| {
        prepare(runtime, &adult_calculator(), present, written);
        pin(runtime, &["org.koemaos.Calculadora.desktop"]);
    })
}

fn on_bar(menu: &Session, name: &str) -> bool {
    menu.seen.screen().window(BAR).nodes().iter().any(|node| node.name == name)
}

fn until_bar(menu: &mut Session, what: &str, calculator: bool) {
    let Session { shell, koema_comp, seen, .. } = menu;
    koema_comp.run_until(shell, what, |_, _| {
        let found = seen.screen().window(BAR).nodes().iter().any(|node| node.name == "Calculadora");
        (found == calculator).then_some(())
    });
}

#[test]
fn an_installed_app_above_the_age_leaves_the_menu_and_the_bar_and_comes_back_with_the_age_changed_in_the_service() {
    let mut menu = start_rated("loja-idade", true, false);
    let uid = rustix::process::getuid().as_raw();
    menu._accounts.enable_parental(uid);
    // no age: nothing hidden, and the index is not the Menu's business
    until_bar(&mut menu, "Calculadora pinned", true);
    menu._accounts.set_parental_elsewhere(uid, "OarsFilter", oars(Some(10)));
    until_bar(&mut menu, "Calculadora gone from the bar", false);
    menu.open();
    menu.koema_comp.type_text("calc");
    until(&mut menu, "no app", |m| m.nodes().iter().any(|node| node.name == "Nenhum aplicativo encontrado").then_some(()));
    menu.close();
    // 12 years: the "mild" of the Calculadora is allowed again
    menu._accounts.set_parental_elsewhere(uid, "OarsFilter", oars(Some(12)));
    until_bar(&mut menu, "Calculadora back on the bar", true);
    menu.open();
    menu.koema_comp.type_text("calc");
    until(&mut menu, "the app", |m| m.find("list item", "Calculadora").map(|_| ()));
    // the age goes down with the Menu open: Enter opens nothing
    menu._accounts.set_parental_elsewhere(uid, "OarsFilter", oars(Some(10)));
    until_bar(&mut menu, "Calculadora gone again", false);
    menu.koema_comp.type_key(KEY_ENTER);
    pause(&mut menu, 800);
    assert!(!folder("loja-idade").join("opened-Calculadora").exists(), "an app above the age was opened");
    assert!(asked("loja-idade").is_empty(), "the Loja was asked to write an index that is there");
}

#[test]
fn an_account_with_no_age_hides_nothing_by_the_index() {
    let mut menu = start_rated("loja-sem-idade", true, false);
    let uid = rustix::process::getuid().as_raw();
    menu._accounts.enable_parental(uid);
    menu._accounts.set_parental_elsewhere(uid, "AppFilter", (false, Vec::<String>::new()).to_variant());
    pause(&mut menu, 1000);
    assert!(on_bar(&menu, "Calculadora"));
    assert!(asked("loja-sem-idade").is_empty());
}

#[test]
fn an_account_that_may_not_install_has_the_index_written_once_for_the_ages() {
    // no index yet and none read by the group, which this account has not
    let mut menu = start_rated("loja-idade-sem-instalar", false, true);
    let uid = rustix::process::getuid().as_raw();
    menu._accounts.enable_parental(uid);
    until_bar(&mut menu, "Calculadora pinned", true);
    menu._accounts.set_parental_elsewhere(uid, "AllowUserInstallation", false.to_variant());
    menu._accounts.set_parental_elsewhere(uid, "OarsFilter", oars(Some(10)));
    until_bar(&mut menu, "Calculadora gone once the index is written", false);
    pause(&mut menu, 500);
    assert_eq!(asked("loja-idade-sem-instalar"), ["--escrever-indice"]);
    menu.open();
    menu.koema_comp.type_text("calc");
    until(&mut menu, "no app", |m| m.nodes().iter().any(|node| node.name == "Nenhum aplicativo encontrado").then_some(()));
    assert!(menu.menu().find("heading", "Na Loja").is_none());
}
