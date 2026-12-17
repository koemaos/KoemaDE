//! The Flatpak Fonte in the real window: by the keyboard and the accessibility tree, against the
//! fake PackageKit and a helper that is a script of the test (`flatpak_world`). Nothing here reaches
//! this machine's flatpak, Flathub, catalogue, network, PackageKit or configuration: the Loja finds
//! no helper but the script (`KOEMA_LOJA_FLATPAK_AJUDANTE`; a test build without it finds none), its
//! statistics go only to a server of the test (`KOEMA_LOJA_FLATHUB_LOCAL`, else a closed port), its
//! folders are the test's, and the tests that prove "nothing asked" read the script's `calls.log` and
//! the server's own count.

use super::*;
use crate::flatpak_world::{self as world, FlatSetup, Hub, HubApp, Inst, VERIFIED, repo_app};
use crate::server::{Reply, Server};

const ON: &str = "[sources]\nflatpak = true\n";

fn fake(world: &World) -> &private_packagekit::Packagekit {
    world.packagekit.as_ref().unwrap()
}

/// What the made-up machine has: flatpak and Flathub, a card in both places (joined by a rename the
/// repository declares: the card's id, the package and the Flatpak all differ), a Flathub-only card,
/// an app that is installed and one that is not in the catalogue.
pub fn flatpak() -> FlatSetup {
    FlatSetup {
        present: true,
        hub: Hub::Real,
        apps: vec![
            HubApp { id: "org.lagoa.Faisca", name: "Faísca", summary: "Faísca do Flathub", version: "2.0", extra: VERIFIED },
            HubApp::new("org.lagoa.Zimbro", "Zimbro"),
            HubApp::new("org.lagoa.Chama", "Chama"),
        ],
        installed: vec![
            Inst { id: "org.lagoa.Chama", name: "Chama", size: 5_000_000, eol: Some("Trocado por outro aplicativo") },
            Inst { id: "org.lagoa.Orfao", name: "Órfão", size: 1_000_000, eol: None },
        ],
        repo_extra: vec![repo_app(
            "faisca-lagoa.desktop",
            "Faísca",
            "faisca-bin",
            "<provides><id>org.lagoa.Faisca</id></provides><project_license>MIT</project_license><releases><release version=\"1.0\"/></releases>",
        )],
        data: vec!["org.lagoa.Chama"],
        ..FlatSetup::default()
    }
}

pub fn setup() -> Setup {
    let mut packages = default_packages();
    packages.push(private_packagekit::Package::listed("faisca-bin", "1.0-1", 10_000_000, false));
    Setup { files: vec![("store.toml", ON)], flatpak: flatpak(), packages: Some(packages), ..Setup::default() }
}

/// The page of the card the search `query` finds first.
pub fn open_card(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, query: &str, name: &str) -> seen::Screen {
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.type_text(loja, query);
    koema_comp.until(loja, &world.seen, "the result", |s| s.find("list item", name).is_some());
    koema_comp.type_key(loja, DOWN);
    koema_comp.type_key(loja, ENTER);
    koema_comp.until(loja, &world.seen, "the page", |s| s.find("heading", name).is_some() && s.find("button", "Voltar").is_some())
}

/// Tab until the node has the keyboard.
pub fn focus(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, role: &str, name: &str) {
    for _ in 0..80 {
        if koema_comp.read(loja, &world.seen).find(role, name).is_some_and(|node| node.focused) {
            return;
        }
        koema_comp.type_key(loja, TAB);
    }
    panic!("the keyboard never reached {role} {name}: {}", koema_comp.read(loja, &world.seen).dump());
}

pub fn press(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, name: &str) {
    focus(koema_comp, loja, world, "button", name);
    koema_comp.type_key(loja, ENTER);
}

/// The cards under a heading, the empty places of a row not counted.
pub fn shown_under<'a>(screen: &'a seen::Screen, title: &str) -> Vec<&'a str> {
    cards_under(screen, title).into_iter().filter(|name| !name.is_empty()).collect()
}

/// Whether some label of the screen has `part` in it.
pub fn has(screen: &seen::Screen, part: &str) -> bool {
    !labels_with(screen, part).is_empty()
}

pub const FLATPAK_RADIO: &str = "Flatpak";

#[test]
fn with_the_source_off_nothing_asks_flatpak_or_the_network() {
    let server = Server::start();
    let mut setup = setup();
    setup.files.clear();
    setup.flatpak.stats = Some(server.address.clone());
    let (mut koema_comp, mut loja, world) = open("fonte-desligada", &setup);
    let page = koema_comp.until(&mut loja, &world.seen, "the Início", |s| s.find("heading", "Destaques").is_some());
    assert!(page.find("heading", "Mais baixados no Flathub").is_none());
    // a card of the repositories only: one place to install from, no chooser, no Flatpak badge
    let page = open_card(&mut koema_comp, &mut loja, &world, "faisca", "Faísca");
    assert!(page.find("heading", "De onde instalar").is_none() && !page.says("Instalações no Flathub"), "{}", page.dump());
    assert!(page.says("Do Arch") || page.find("button", "Instalar").is_some());
    // the card of an app only Flathub has is not there
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "zimbro");
    koema_comp.until(&mut loja, &world.seen, "no result", |s| s.says("Não achei nenhum aplicativo assim"));
    pictures::section(&mut koema_comp, &mut loja, &world, "Instalados");
    koema_comp.until(&mut loja, &world.seen, "Instalados", |s| s.says("Instalados") || s.find("list item", "Cantiga").is_some());
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let page = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.says("Fontes"));
    assert!(page.find("switch", "Flatpak").is_some_and(|s| !s.chosen), "{}", page.dump());
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    assert!(world::calls(&world.flat).is_empty(), "the helper was started: {:?}", world::calls(&world.flat));
    assert_eq!(server.count(), 0, "{:?}", server.requests());
    assert!(!world.flat.join("calls.log").exists());
}

#[test]
fn one_card_with_a_chooser_and_what_is_installed_is_exactly_the_source_chosen() {
    let (mut koema_comp, mut loja, world) = open("fonte-escolhida", &setup());
    let page = open_card(&mut koema_comp, &mut loja, &world, "faisca", "Faísca");
    // one card, not two
    koema_comp.type_key(&mut loja, ESC);
    let results = koema_comp.until(&mut loja, &world.seen, "the results", |s| s.find("list item", "Faísca").is_some());
    assert_eq!(results.all("list item").iter().filter(|row| row.name == "Faísca").count(), 1, "{}", results.dump());
    drop(page);
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the chooser", |s| s.find("radio", FLATPAK_RADIO).is_some() && s.says("1.0-1") && s.says("Baixa 10,0\u{a0}MB e ocupa 30,0\u{a0}MB"));
    // the repositories come first, and are what is chosen; each source says its own things
    assert!(page.find("radio", "Do Arch").is_some_and(|radio| radio.chosen), "{}", page.dump());
    assert!(page.says("Verificado no Flathub: quem publica é o dono de faisca.invalid"), "{}", page.dump());
    // each source says its own version and size: the package's, as PackageKit says, and the Flatpak's
    assert!(page.says("2.0") && page.says("mostrado antes de baixar"), "{}", page.dump());
    // the Flatpak source: Instalar asks Flatpak, and PackageKit is never asked to install
    // a group of radio buttons is one Tab stop: the arrow chooses the next
    focus(&mut koema_comp, &mut loja, &world, "radio", "Do Arch");
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.until(&mut loja, &world.seen, "the Flatpak chosen", |s| s.find("radio", FLATPAK_RADIO).is_some_and(|radio| radio.chosen) && s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    press(&mut koema_comp, &mut loja, &world, "Instalar");
    let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "Instalar Faísca do Flathub?") && s.find("button", "Cancelar").is_some());
    // what comes along, the sizes and what the app may do, the strongest first
    assert!(page.says("• Vem junto: org.x.Platform (320,0\u{a0}MB)"), "{}", page.dump());
    let said = page.dump();
    let home = said.find("Lê e altera todos os seus arquivos pessoais").expect("the home folder");
    let network = said.find("Usa a internet").or_else(|| said.find("internet")).expect("the network");
    assert!(home < network, "the strongest first: {said}");
    assert!(has(&page, "podem mudar") || has(&page, "pode mudar"), "{}", page.dump());
    assert!(!said.contains("seguro"), "{said}");
    // nothing was changed to ask this
    assert!(world::calls_of(&world.flat, "Run").is_empty());
    press(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.run_until(&mut loja, "the helper runs", |_| world.flat.join("calls.log").exists() && !world::calls_of(&world.flat, "Run").is_empty());
    let page = koema_comp.until(&mut loja, &world.seen, "the progress", |s| has(s, "Instalando") && s.find("button", "Cancelar").is_some());
    assert!(page.find("button", "Instalar").is_none(), "{}", page.dump());
    // the Fila says whose it is
    world::write(&world.flat, "state-after.json", &world::state_json(&world.flat.join("installation"), true, Hub::Real, &[Inst { id: "org.lagoa.Faisca", name: "Faísca", size: 9_000_000, eol: None }]));
    std::fs::create_dir_all(world.flat.join("after-install")).unwrap();
    std::fs::copy(world.flat.join("state-after.json"), world.flat.join("after-install/state.json")).unwrap();
    world::flag(&world.flat, "finish");
    koema_comp.until(&mut loja, &world.seen, "installed", |s| s.find("button", "Remover").is_some());
    assert!(fake(&world).asked_of("InstallPackages").is_empty(), "{:?}", fake(&world).asked());
    assert_eq!(world::calls_of(&world.flat, "Plan").len(), 1);
    assert!(world::calls_of(&world.flat, "Plan")[0].contains("org.lagoa.Faisca"), "{:?}", world::calls(&world.flat));
    assert!(!world::calls(&world.flat).iter().any(|call| call.contains("faisca-bin") || call.contains("faisca-lagoa")));
}

/// The question of the Fila, answered with its yes.
pub fn answer_yes(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, yes: &str) {
    press(koema_comp, loja, world, yes);
}

/// The state Flatpak will have once a transaction of `kind` ends: what `Run` copies over `state.json`.
pub fn after(world: &World, kind: &str, installed: &[Inst]) {
    let dir = world.flat.join(format!("after-{kind}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("state.json"), world::state_json(&world.flat.join("installation"), true, Hub::Real, installed)).unwrap();
}

#[test]
fn the_repository_source_installs_its_package_and_flatpak_is_not_asked() {
    let (mut koema_comp, mut loja, world) = open("fonte-repositorio", &setup());
    open_card(&mut koema_comp, &mut loja, &world, "faisca", "Faísca");
    let page = koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("radio", "Do Arch").is_some() && s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    assert!(page.find("radio", "Do Arch").is_some_and(|radio| radio.chosen));
    press(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.run_until(&mut loja, "the install runs", |_| fake(&world).updating());
    fake(&world).finish();
    koema_comp.until(&mut loja, &world.seen, "installed", |s| s.find("button", "Remover").is_some());
    let installed = fake(&world).asked_of("InstallPackages");
    assert!(installed.iter().all(|call| call.ids == ["faisca-bin;1.0-1;x86_64;extra"]), "{installed:?}");
    assert!(!installed.is_empty());
    assert!(world::calls_of(&world.flat, "Plan").is_empty() && world::calls_of(&world.flat, "Run").is_empty(), "{:?}", world::calls(&world.flat));
}

#[test]
fn a_card_only_flathub_has_no_package_and_installs_only_through_flatpak() {
    let (mut koema_comp, mut loja, world) = open("fonte-so-flathub", &setup());
    let page = open_card(&mut koema_comp, &mut loja, &world, "zimbro", "Zimbro");
    let page = koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive) && !page.says("zz"));
    // no chooser (one source), no package line, and the way it comes is said
    assert!(page.find("radio", "Do Arch").is_none() && !page.says("Pacote"), "{}", page.dump());
    assert!(page.says("Flatpak") && page.says("Flathub"), "{}", page.dump());
    press(&mut koema_comp, &mut loja, &world, "Instalar");
    let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "Instalar Zimbro do Flathub?"));
    assert!(page.find("button", "Cancelar").is_some_and(|b| b.focused), "{}", page.dump());
    assert!(world::calls_of(&world.flat, "Plan")[0].contains("org.lagoa.Zimbro"), "{:?}", world::calls(&world.flat));
    assert!(world::calls_of(&world.flat, "Run").is_empty());
    press(&mut koema_comp, &mut loja, &world, "Cancelar");
    koema_comp.until(&mut loja, &world.seen, "Instalar again", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    only_reads(fake(&world));
    assert!(world::calls_of(&world.flat, "Run").is_empty());
}

#[test]
fn an_app_with_markup_in_its_name_texts_and_permissions_is_shown_as_plain_text() {
    let mut setup = setup();
    setup.flatpak.apps.push(HubApp {
        id: "org.mal.Hostil",
        name: "<b>Negrito</b> & <i>x</i>",
        summary: "<a href=\"http://127.0.0.1:1/x\">clique</a> <img src=\"http://127.0.0.1:1/i.png\"/>",
        version: "<u>9</u>",
        extra: "",
    });
    let (mut koema_comp, mut loja, world) = open("fonte-hostil", &setup);
    let hostile = "[Application]\nname=org.mal.Hostil\n\n[Context]\nfilesystems=host;/home/<b>x</b>;\nsockets=x11;<i>bad</i>;\n\n[Session Bus Policy]\norg.evil.<b>Bus</b>=talk\n";
    world::write(&world.flat, "plan-install.json", &world::plan_json(world::operations("org.mal.Hostil", koema_flatpak::Action::Install, hostile, true)));
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "negrito");
    let page = koema_comp.until(&mut loja, &world.seen, "the result", |s| s.find("list item", "<b>Negrito</b> & <i>x</i>").is_some());
    assert!(page.says("<a href=\"http://127.0.0.1:1/x\">clique</a> <img src=\"http://127.0.0.1:1/i.png\"/>") || page.dump().contains("<a href"), "{}", page.dump());
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "its page", |s| s.find("heading", "<b>Negrito</b> & <i>x</i>").is_some() && s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    assert!(page.says("<u>9</u>"), "{}", page.dump());
    press(&mut koema_comp, &mut loja, &world, "Instalar");
    let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "Instalar <b>Negrito</b> & <i>x</i> do Flathub?"));
    // the permissions say what the file says, as text
    assert!(has(&page, "<b>x</b>") || has(&page, "<b>Bus</b>") || has(&page, "<i>bad</i>"), "{}", page.dump());
    // the question is one dialog for a screen reader: its name is the question, its description the
    // whole list of accesses (each line of it on the page too), and no text is in both
    let dialog = page.all("dialog").into_iter().find(|node| node.name.starts_with("Instalar <b>Negrito</b>")).unwrap_or_else(|| panic!("{}", page.dump()));
    let said = world.seen.description(dialog);
    let lines: Vec<&str> = said.lines().collect();
    assert!(lines.len() >= 3, "{said}");
    for line in &lines {
        assert!(line.starts_with("• ") && has(&page, line.trim_start_matches("• ")), "{line}: {}", page.dump());
        assert!(!dialog.name.contains(line.trim_start_matches("• ")), "said twice: {line}");
    }
    assert!(said.contains("<b>x</b>") && said.contains("<b>Bus</b>"), "{said}");
    assert!(page.find("button", "Cancelar").is_some_and(|b| b.focused), "{}", page.dump());
    assert_eq!(loja.ended, None);
}

#[test]
fn the_data_tick_is_never_set_beforehand_and_the_data_goes_only_when_it_is() {
    let mut setup = setup();
    setup.flatpak.installed = vec![
        Inst { id: "org.lagoa.Chama", name: "Chama", size: 5_000_000, eol: None },
        Inst { id: "org.lagoa.Zimbro", name: "Zimbro", size: 6_000_000, eol: None },
    ];
    setup.flatpak.data = vec!["org.lagoa.Chama", "org.lagoa.Zimbro"];
    let (mut koema_comp, mut loja, world) = open("fonte-dados", &setup);
    let tick = |page: &seen::Screen| page.all("checkbox").into_iter().find(|node| node.name.starts_with("Apagar também os dados deste aplicativo")).map(|node| (node.name.clone(), node.chosen));
    for (query, name, ticked) in [("zimbro", "Zimbro", false), ("chama", "Chama", true)] {
        let _ = std::fs::remove_file(world.flat.join("finish"));
        let left: Vec<Inst> = setup.flatpak.installed.iter().filter(|app| app.name != name).cloned().collect();
        after(&world, "remove", &left);
        open_card(&mut koema_comp, &mut loja, &world, query, name);
        koema_comp.until(&mut loja, &world.seen, "Remover", |s| s.find("button", "Remover").is_some());
        press(&mut koema_comp, &mut loja, &world, "Remover");
        let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, &format!("Remover {name}?")) && tick(s).is_some());
        // never ticked beforehand, and the size of the folder is said
        let (said, chosen) = tick(&page).unwrap();
        assert!(!chosen && said.contains("2,0\u{a0}kB"), "{said}: {}", page.dump());
        assert!(page.find("button", "Cancelar").is_some_and(|b| b.focused), "{}", page.dump());
        if ticked {
            focus(&mut koema_comp, &mut loja, &world, "checkbox", &said);
            koema_comp.type_key(&mut loja, SPACE);
            koema_comp.until(&mut loja, &world.seen, "ticked", |s| tick(s).is_some_and(|(_, chosen)| chosen));
        }
        // a question asked again says unticked again: the answer of one is never the next's
        answer_yes(&mut koema_comp, &mut loja, &world, "Remover");
        koema_comp.until(&mut loja, &world.seen, "the removal runs", |s| has(s, "Removendo"));
        world::flag(&world.flat, "finish");
        koema_comp.until(&mut loja, &world.seen, "removed", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
        let folder = world.flat.join("var-app").join(format!("org.lagoa.{name}"));
        assert_eq!(folder.exists(), !ticked, "{name}: ticked {ticked}");
        koema_comp.type_key(&mut loja, ESC);
        koema_comp.type_key(&mut loja, ESC);
    }
    // the data of the one removed without the tick stayed, the other's went
    assert!(world.flat.join("var-app/org.lagoa.Zimbro").exists() && !world.flat.join("var-app/org.lagoa.Chama").exists());
    assert_eq!(world::calls_of(&world.flat, "Run").len(), 2);
}

#[test]
fn a_plan_that_changed_is_shown_again_and_asked_again() {
    let (mut koema_comp, mut loja, world) = open("fonte-plano-mudou", &setup());
    world::flag(&world.flat, "plan-changed");
    let mut bigger = world::operations("org.lagoa.Faisca", koema_flatpak::Action::Install, world::METADATA, true);
    bigger[1].download = 300_000_000;
    world::write(&world.flat, "plan-install-2.json", &world::plan_json(bigger));
    open_card(&mut koema_comp, &mut loja, &world, "zimbro", "Zimbro");
    koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    press(&mut koema_comp, &mut loja, &world, "Instalar");
    let first = koema_comp.until(&mut loja, &world.seen, "the first question", |s| has(s, "Baixa 440,0\u{a0}MB"));
    assert!(first.find("button", "Cancelar").is_some());
    answer_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    // the helper stopped before doing anything; the new plan is shown, and asked
    let second = koema_comp.until(&mut loja, &world.seen, "the second question", |s| has(s, "Baixa 620,0\u{a0}MB"));
    assert!(second.find("button", "Cancelar").is_some_and(|b| b.focused), "{}", second.dump());
    assert_eq!(world::calls_of(&world.flat, "Plan").len(), 2);
    answer_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the progress", |s| has(s, "Instalando"));
    assert_eq!(world::calls_of(&world.flat, "Run").len(), 2, "{:?}", world::calls(&world.flat));
    world::flag(&world.flat, "finish");
    koema_comp.until(&mut loja, &world.seen, "done", |s| s.find("button", "Remover").is_some() || s.find("button", "Instalar").is_some_and(|b| b.sensitive) && !has(s, "Instalando"));
}

#[test]
fn cancelar_stops_a_download_and_the_helper_is_told() {
    let (mut koema_comp, mut loja, world) = open("fonte-cancelar", &setup());
    open_card(&mut koema_comp, &mut loja, &world, "zimbro", "Zimbro");
    koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    press(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "Instalar Zimbro do Flathub?"));
    answer_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    let page = koema_comp.until(&mut loja, &world.seen, "the progress", |s| has(s, "Instalando") && s.find("button", "Cancelar").is_some());
    assert!(has(&page, "%"), "{}", page.dump());
    press(&mut koema_comp, &mut loja, &world, "Cancelar");
    koema_comp.until(&mut loja, &world.seen, "Instalar again", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    // the helper saw its input closed, and nothing was installed
    koema_comp.run_until(&mut loja, "the helper was told", |_| world.flat.join("cancelled").exists());
    assert!(world::calls(&world.flat).iter().all(|call| !call.contains("faisca-bin")));
}

#[test]
fn closing_the_window_in_the_middle_does_not_stop_the_install_and_it_says_how_it_ended() {
    let mut setup = setup();
    setup.session = true;
    let (mut koema_comp, mut loja, world) = open("fonte-fechada", &setup);
    open_card(&mut koema_comp, &mut loja, &world, "zimbro", "Zimbro");
    koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    press(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "Instalar Zimbro do Flathub?"));
    answer_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the progress", |s| has(s, "Instalando"));
    koema_comp.chord(&mut loja, &[ALT, F4]);
    koema_comp.run_until(&mut loja, "the window closes", |k| !k.a_window_has_the_keyboard());
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    assert_eq!(loja.ended, None, "the Loja ended with a download running");
    world::flag(&world.flat, "finish");
    let notifications = world.notifications.as_ref().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while loja.ended.is_none() {
        koema_comp.turn(&mut loja);
        assert!(Instant::now() < deadline, "the Loja did not end: {:?}", notifications.shown());
        thread::sleep(Duration::from_millis(5));
    }
    assert!(notifications.shown().contains(&("Zimbro".to_owned(), "Instalado.".to_owned())), "{:?}", notifications.shown());
}

// turning the Fonte on -----------------------------------------------------------------------

pub fn failure(failure: koema_flatpak::protocol::Failure) -> String {
    serde_json::to_string(&koema_flatpak::protocol::Reply::Failed { failure, detail: String::new() }).unwrap() + "\n"
}

/// A machine where the Fonte is off and `flatpak` is `present`; PackageKit has the package.
pub fn turning_on(present: bool, hub: Hub) -> Setup {
    let mut setup = setup();
    setup.files.clear();
    setup.flatpak.present = present;
    setup.flatpak.hub = hub;
    setup.flatpak.installed.clear();
    if let Some(packages) = &mut setup.packages {
        packages.push(private_packagekit::Package::listed("flatpak", "1.16.1-1", 3_000_000, false));
    }
    setup
}

/// Settings, and the switch of Flatpak pressed: the page with the question of the Fila.
pub fn switch_on(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World) -> seen::Screen {
    pictures::section(koema_comp, loja, world, "Configurações");
    let page = koema_comp.until(loja, &world.seen, "Configurações", |s| s.find("switch", "Flatpak").is_some());
    assert!(page.find("switch", "Flatpak").is_some_and(|switch| !switch.chosen));
    // by the keyboard, as a person does: the question then takes the keyboard on to Cancelar
    focus(koema_comp, loja, world, "switch", "Flatpak");
    koema_comp.type_key(loja, SPACE);
    koema_comp.until(loja, &world.seen, "the question", |s| has(s, "Ligar o Flatpak") && s.find("button", "Cancelar").is_some())
}

fn store_says(world: &World, part: &str) -> bool {
    std::fs::read_to_string(world.config.join("store.toml")).is_ok_and(|text| text.contains(part))
}

#[test]
fn turning_the_flatpak_on_says_what_it_costs_does_each_step_and_only_then_counts_as_on() {
    let (mut koema_comp, mut loja, world) = open("ligar", &turning_on(false, Hub::Absent));
    let flat = world.flat.join("installation");
    let page = switch_on(&mut koema_comp, &mut loja, &world);
    // what it does and what it costs, before anything is done
    assert!(has(&page, "instala o programa flatpak, que baixa 3,0\u{a0}MB"), "{}", page.dump());
    assert!(has(&page, "para todas as contas deste computador") && has(&page, "traz os seus próprios arquivos"), "{}", page.dump());
    assert!(page.find("button", "Cancelar").is_some_and(|b| b.focused));
    assert!(!store_says(&world, "flatpak"), "the key was written before the work was done");
    assert!(fake(&world).asked_of("InstallPackages").iter().all(|call| call.flags & 4 != 0), "{:?}", fake(&world).asked());
    assert!(world::calls_of(&world.flat, "AddFlathub").is_empty());
    press(&mut koema_comp, &mut loja, &world, "Ligar o Flatpak");
    koema_comp.run_until(&mut loja, "the package is installed", |_| fake(&world).updating());
    // the program is there when the package is
    world::write(&world.flat, "state.json", &world::state_json(&flat, true, Hub::Absent, &[]));
    world::write(&world.flat, "state-after-add.json", &world::state_json(&flat, true, Hub::Real, &[]));
    assert!(!store_says(&world, "flatpak"));
    fake(&world).finish();
    koema_comp.run_until(&mut loja, "the key is written", |_| store_says(&world, "flatpak = true"));
    let page = koema_comp.until(&mut loja, &world.seen, "on", |s| s.find("switch", "Flatpak").is_some_and(|switch| switch.chosen));
    assert!(page.find("switch", "Flatpak").is_some_and(|switch| switch.sensitive), "{}", page.dump());
    // the steps, in order
    let calls = world::calls(&world.flat);
    let at = |name: &str| calls.iter().position(|call| call.contains(name)).unwrap_or_else(|| panic!("{name} in {calls:?}"));
    assert!(at("State") < at("AddFlathub") && at("AddFlathub") < at("Refresh"), "{calls:?}");
    // and the catalogue of Flathub is the window's: a card only Flathub has
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "zimbro");
    koema_comp.until(&mut loja, &world.seen, "Zimbro", |s| s.find("list item", "Zimbro").is_some());
}

/// Turns it on in a world where `step` goes wrong, and says what the Fila tells.
fn turning_on_fails(name: &str, setup: Setup, prepare: impl Fn(&World), step: &str, todo: &str) -> (KoemaComp, Loja, World) {
    let (mut koema_comp, mut loja, world) = open(name, &setup);
    let flat = world.flat.join("installation");
    world::write(&world.flat, "state-after-add.json", &world::state_json(&flat, true, Hub::Real, &[]));
    prepare(&world);
    switch_on(&mut koema_comp, &mut loja, &world);
    press(&mut koema_comp, &mut loja, &world, "Ligar o Flatpak");
    if !setup.flatpak.present {
        koema_comp.run_until(&mut loja, "the package is installed", |_| fake(&world).updating());
        world::write(&world.flat, "state.json", &world::state_json(&flat, true, Hub::Absent, &[]));
        if name.ends_with("pacote") {
            fake(&world).fail(2, "no network");
        } else {
            fake(&world).finish();
        }
    }
    let page = koema_comp.until(&mut loja, &world.seen, "the failure", |s| has(s, step) && s.find("button", "Fechar").is_some());
    assert!(has(&page, todo), "{}", page.dump());
    // it is off: the switch and the file
    assert!(page.find("switch", "Flatpak").is_some_and(|switch| !switch.chosen && switch.sensitive), "{}", page.dump());
    assert!(!store_says(&world, "flatpak"));
    (koema_comp, loja, world)
}

#[test]
fn each_step_of_turning_it_on_that_fails_leaves_it_off_and_says_which_and_what_to_do() {
    // the package cannot be installed
    let (_, _, world) = turning_on_fails(
        "ligar-pacote", turning_on(false, Hub::Absent), |_| {},
        "Não consegui instalar o programa Flatpak.", "Nada mais foi mudado.",
    );
    assert!(world::calls_of(&world.flat, "AddFlathub").is_empty());
    // Flathub cannot be added
    let (_, _, world) = turning_on_fails(
        "ligar-flathub", turning_on(true, Hub::Absent),
        |world| world::write(&world.flat, "fail-AddFlathub", &failure(koema_flatpak::protocol::Failure::Offline)),
        "Não consegui acrescentar o Flathub.", "Tente ligar o Flatpak de novo.",
    );
    assert!(world::calls_of(&world.flat, "Refresh").is_empty());
    // its catalogue cannot be fetched
    let (_, _, world) = turning_on_fails(
        "ligar-lista", turning_on(true, Hub::Absent),
        |world| world::write(&world.flat, "fail-Refresh", &failure(koema_flatpak::protocol::Failure::Offline)),
        "Não consegui baixar a lista de aplicativos do Flathub.", "o que já foi feito não é refeito",
    );
    assert_eq!(world::calls_of(&world.flat, "AddFlathub").len(), 1);
}

#[test]
fn a_flathub_of_the_machine_that_is_not_the_real_one_is_said_and_nothing_goes_on() {
    let (mut koema_comp, mut loja, world) = open("ligar-falso", &turning_on(true, Hub::Wrong));
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let page = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "Flatpak").is_some());
    seen_click(&world, &page, "switch", "Flatpak");
    let page = koema_comp.until(&mut loja, &world.seen, "the failure", |s| has(s, "Já existe um repositório chamado flathub que não é o Flathub de verdade") && s.find("button", "Fechar").is_some());
    assert!(has(&page, "Nada foi mudado."), "{}", page.dump());
    assert!(world::calls_of(&world.flat, "AddFlathub").is_empty() && world::calls_of(&world.flat, "Refresh").is_empty() && !store_says(&world, "flatpak"));
}

#[test]
fn in_the_live_session_the_switch_does_not_install_and_neither_does_instalar() {
    let mut setup = setup();
    setup.files.clear();
    setup.live = true;
    let (mut koema_comp, mut loja, world) = open("sessao-ao-vivo", &setup);
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let page = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "Flatpak").is_some());
    seen_click(&world, &page, "switch", "Flatpak");
    koema_comp.until(&mut loja, &world.seen, "the notice", |s| has(s, "Na sessão ao vivo não dá para ligar o Flatpak"));
    assert!(world::calls(&world.flat).is_empty() && !store_says(&world, "flatpak"));
    // a repository app is shown and not installed
    pictures::section(&mut koema_comp, &mut loja, &world, "Início");
    open_card(&mut koema_comp, &mut loja, &world, "compilador", "Compilador Fácil");
    let page = koema_comp.until(&mut loja, &world.seen, "the page", |s| has(s, "Na sessão ao vivo a Loja só mostra os aplicativos"));
    assert!(page.find("button", "Instalar").is_some_and(|b| !b.sensitive), "{}", page.dump());
}

#[test]
fn turning_it_off_removes_nothing_says_what_stays_and_asks_before_removing() {
    let (mut koema_comp, mut loja, world) = open("desligar", &setup());
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let page = koema_comp.until(&mut loja, &world.seen, "on", |s| s.find("switch", "Flatpak").is_some_and(|switch| switch.chosen));
    // the state is read: the apps that stay are known
    koema_comp.until(&mut loja, &world.seen, "state", |_| !world::calls_of(&world.flat, "State").is_empty());
    koema_comp.wait(&mut loja, Duration::from_millis(500));
    seen_click(&world, &page, "switch", "Flatpak");
    let page = koema_comp.until(&mut loja, &world.seen, "what stays", |s| has(s, "O Flatpak foi desligado. 2 aplicativos continuam instalados") && s.find("button", "Remover esses aplicativos").is_some());
    assert!(has(&page, "Chama, Órfão") || has(&page, "Órfão, Chama"), "{}", page.dump());
    assert!(!store_says(&world, "flatpak = true"));
    // nothing is removed by itself
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    assert!(world::calls_of(&world.flat, "Plan").is_empty() && world::calls_of(&world.flat, "Run").is_empty());
    // the person asks: each app asks before it goes
    press(&mut koema_comp, &mut loja, &world, "Remover esses aplicativos");
    // in the Fila, each with its own question
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.chord(&mut loja, &[SHIFT, TAB]);
    if !koema_comp.read(&mut loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name.starts_with("Fila")) {
        koema_comp.type_key(&mut loja, UP);
    }
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the questions", |s| has(s, "Remover Chama?") || has(s, "Remover Órfão?"));
    // one at a time: the other waits its turn
    assert!(page.find("button", "Cancelar").is_some() && has(&page, "Na fila"), "{}", page.dump());
    assert!(world::calls_of(&world.flat, "Run").is_empty());
}

#[test]
fn store_toml_changing_while_the_window_is_open_is_followed() {
    let mut setup = setup();
    setup.files.clear();
    let (mut koema_comp, mut loja, world) = open("segue-store", &setup);
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "zimbro");
    koema_comp.until(&mut loja, &world.seen, "no result", |s| s.says("Não achei nenhum aplicativo assim"));
    assert!(world::calls(&world.flat).is_empty());
    // somebody else turns it on
    std::fs::write(world.config.join("store.toml"), ON).unwrap();
    koema_comp.until(&mut loja, &world.seen, "the card of Flathub", |s| s.find("list item", "Zimbro").is_some());
    // and off
    std::fs::write(world.config.join("store.toml"), "[sources]\nflatpak = false\n").unwrap();
    koema_comp.until(&mut loja, &world.seen, "gone again", |s| s.says("Não achei nenhum aplicativo assim"));
}

// statistics, the lists, the refresh ---------------------------------------------------------

#[test]
fn the_downloads_are_asked_when_the_page_opens_and_the_most_installed_row_comes_once() {
    let server = Server::start();
    server.set("GET /stats/org.lagoa.Faisca?days=1", Reply::Body(200, br#"{"installs_total":1234,"installs_last_month":56,"installs_last_7_days":7}"#.to_vec()));
    server.set("GET /collection/popular?page=1&per_page=24", Reply::Body(200, br#"{"hits":[{"app_id":"org.lagoa.Zimbro"},{"app_id":"org.lagoa.Faisca"},{"app_id":"org.none.Missing"}]}"#.to_vec()));
    let mut setup = setup();
    setup.flatpak.stats = Some(server.address.clone());
    let (mut koema_comp, mut loja, world) = open("fonte-numeros", &setup);
    let home = koema_comp.until(&mut loja, &world.seen, "the row", |s| s.find("heading", "Mais baixados no Flathub").is_some() && shown_under(s, "Mais baixados no Flathub").len() == 2);
    // the Flathub's own order, only the apps the catalogue has, and the text says whose numbers they are
    assert_eq!(shown_under(&home, "Mais baixados no Flathub"), ["Zimbro", "Faísca"], "{}", home.dump());
    assert!(has(&home, "A ordem é a do Flathub"), "{}", home.dump());
    // nothing was asked of the app's numbers before its page opened
    let paths = |server: &Server| server.requests().into_iter().map(|r| r.path).collect::<Vec<_>>();
    assert_eq!(paths(&server), ["/collection/popular?page=1&per_page=24"]);
    open_card(&mut koema_comp, &mut loja, &world, "faisca", "Faísca");
    let page = koema_comp.until(&mut loja, &world.seen, "the numbers", |s| has(s, "1234 instalações, 56 no último mês"));
    assert!(has(&page, "Os números são do Flathub"), "{}", page.dump());
    let sent = server.requests();
    let asked = sent.iter().find(|r| r.path.starts_with("/stats")).expect("the downloads were asked");
    assert_eq!(asked.path, "/stats/org.lagoa.Faisca?days=1");
    assert!(asked.body.is_empty() && !asked.head.contains("cookie") && asked.head.contains("koema-loja") && !asked.head.contains("koema-loja/"), "{:?}", asked.head);
    // an app whose numbers do not come shows nothing, and the page is whole
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.type_key(&mut loja, ESC);
    open_card(&mut koema_comp, &mut loja, &world, "zimbro", "Zimbro");
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    let page = koema_comp.until(&mut loja, &world.seen, "the page", |s| s.says("Informações"));
    assert!(!page.says("Instalações no Flathub") && !has(&page, "instalações"), "{}", page.dump());
    // the list is asked once however many times the Início is shown
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.type_key(&mut loja, ESC);
    pictures::section(&mut koema_comp, &mut loja, &world, "Início");
    koema_comp.until(&mut loja, &world.seen, "the row again", |s| shown_under(s, "Mais baixados no Flathub").len() == 2);
    assert_eq!(paths(&server).iter().filter(|p| p.starts_with("/collection")).count(), 1);
    // the verified mark comes from the catalogue: nothing was asked of Flathub for it
    assert!(paths(&server).iter().all(|p| p.starts_with("/collection") || p.starts_with("/stats/")), "{:?}", paths(&server));
}

#[test]
fn what_comes_along_says_the_branch_only_when_the_same_id_comes_twice() {
    let mut setup = setup();
    // the runtime's extension comes in two branches; the platform alone
    let mut ops = world::operations("org.lagoa.Faisca", koema_flatpak::types::Action::Install, world::METADATA, true);
    let template = ops[0].clone();
    for (branch, download) in [("24.08", 147_800_000), ("23.08", 147_900_000)] {
        let mut extra = template.clone();
        (extra.id, extra.branch, extra.download) = ("org.x.Platform.GL.default".to_owned(), branch.to_owned(), download);
        ops.insert(0, extra);
    }
    setup.flatpak.files.push(("plan-install.json", world::plan_json(ops)));
    let (mut koema_comp, mut loja, world) = open("fonte-vem-junto", &setup);
    open_card(&mut koema_comp, &mut loja, &world, "faisca", "Faísca");
    koema_comp.until(&mut loja, &world.seen, "the chooser", |s| s.find("radio", FLATPAK_RADIO).is_some());
    focus(&mut koema_comp, &mut loja, &world, "radio", "Do Arch");
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.until(&mut loja, &world.seen, "the Flatpak chosen", |s| s.find("radio", FLATPAK_RADIO).is_some_and(|radio| radio.chosen) && s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    press(&mut koema_comp, &mut loja, &world, "Instalar");
    let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "Instalar Faísca do Flathub?") && s.find("button", "Cancelar").is_some());
    for line in [
        "• Vem junto: org.x.Platform.GL.default 24.08 (147,8\u{a0}MB)",
        "• Vem junto: org.x.Platform.GL.default 23.08 (147,9\u{a0}MB)",
        "• Vem junto: org.x.Platform (320,0\u{a0}MB)",
    ] {
        assert!(page.says(line), "{line}: {}", page.dump());
    }
}

#[test]
fn a_flatpak_installed_from_another_branch_is_installed_and_what_is_removed_is_that_branch() {
    let name = "fonte-outro-ramo";
    let mut setup = setup();
    // Chama is there, but from `master`: the catalogue says `stable`
    let installation = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("runtime-loja-{name}")).join("flat/installation");
    let state = world::state_json(&installation, true, setup.flatpak.hub, &setup.flatpak.installed).replace("\"branch\":\"stable\"", "\"branch\":\"master\"");
    setup.flatpak.files.push(("state.json", state));
    let (mut koema_comp, mut loja, world) = open(name, &setup);
    open_card(&mut koema_comp, &mut loja, &world, "chama", "Chama");
    let page = koema_comp.until(&mut loja, &world.seen, "installed", |s| s.find("button", "Remover").is_some());
    assert!(page.says("Instalado") && page.find("button", "Instalar").is_none(), "{}", page.dump());
    // Remover asks for the branch that is there
    press(&mut koema_comp, &mut loja, &world, "Remover");
    koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "Remover Chama?"));
    let plans = world::calls_of(&world.flat, "Plan");
    assert!(plans.iter().any(|call| call.contains("Remove") && call.contains("\"master\"")), "{plans:?}");
}

#[test]
fn leaving_the_page_stops_the_request_of_its_downloads() {
    let counter = Counter::start();
    let mut setup = setup();
    setup.flatpak.stats = Some(format!("http://127.0.0.1:{}", counter.port));
    let (mut koema_comp, mut loja, world) = open("fonte-numeros-cancela", &setup);
    // the list of the most installed was asked at the start and is not answered
    koema_comp.run_until(&mut loja, "the list is asked", |_| counter.connections() >= 1);
    open_card(&mut koema_comp, &mut loja, &world, "faisca", "Faísca");
    koema_comp.run_until(&mut loja, "the downloads are asked", |_| counter.connections() >= 2);
    assert_eq!(counter.closed(), 0);
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.run_until(&mut loja, "the request of the page is closed", |_| counter.closed() >= 1);
    assert_eq!(counter.connections(), 2);
}

#[test]
fn instalados_lists_the_flatpaks_with_size_and_source_says_what_is_end_of_life_and_abrir_starts_the_exported_entry() {
    let (mut koema_comp, mut loja, world) = open("fonte-instalados", &setup());
    // the entry Flatpak exports to the menu once the app is there
    let entry = format!("[Desktop Entry]\nType=Application\nName=Chama\nExec={}\n", world.runtime_dir.join("bin/abrir-app").display());
    std::fs::write(world.flat.join("exports/share/applications/org.lagoa.Chama.desktop"), entry).unwrap();
    pictures::section(&mut koema_comp, &mut loja, &world, "Instalados");
    let page = koema_comp.until(&mut loja, &world.seen, "the Flatpaks", |s| s.find("list item", "Chama").is_some() && s.find("list item", "Órfão").is_some());
    assert!(page.find("heading", "Do Flatpak").is_some() || page.says("Do Flatpak"), "{}", page.dump());
    assert!(page.says("5,0\u{a0}MB") && page.says("1,0\u{a0}MB") && page.says("Flatpak"), "{}", page.dump());
    assert!(page.says("Não é mais mantido: Trocado por outro aplicativo"), "{}", page.dump());
    // the card of the catalogue opens, and Abrir starts the exported entry
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_key(&mut loja, TAB);
    let mut tries = 0;
    while !koema_comp.read(&mut loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name == "Chama") {
        koema_comp.type_key(&mut loja, TAB);
        tries += 1;
        assert!(tries < 40, "{}", koema_comp.read(&mut loja, &world.seen).dump());
    }
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "its page", |s| s.find("heading", "Chama").is_some() && s.find("button", "Abrir").is_some());
    seen_click(&world, &page, "button", "Abrir");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !world.opened.exists() {
        assert!(Instant::now() < deadline, "the entry was not started");
        koema_comp.wait(&mut loja, Duration::from_millis(100));
    }
}

/// The page of Chama (installed), opened from the Início by the keyboard.
pub fn open_chama_page(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World) -> seen::Screen {
    pictures::section(koema_comp, loja, world, "Instalados");
    koema_comp.until(loja, &world.seen, "the Flatpaks", |s| s.find("list item", "Chama").is_some());
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.type_key(loja, TAB);
    let mut tries = 0;
    while !koema_comp.read(loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name == "Chama") {
        koema_comp.type_key(loja, TAB);
        tries += 1;
        assert!(tries < 40, "{}", koema_comp.read(loja, &world.seen).dump());
    }
    koema_comp.type_key(loja, ENTER);
    koema_comp.until(loja, &world.seen, "its page", |s| s.find("heading", "Chama").is_some() && s.find("button", "Abrir").is_some())
}

#[test]
fn abrir_of_a_flatpak_that_ends_with_an_error_at_once_says_so_with_what_it_wrote_and_one_that_ends_well_says_nothing() {
    let (mut koema_comp, mut loja, world) = open("fonte-abrir-falha", &setup());
    // `flatpak run` of an app whose runtime is not there: it says so and ends with an error
    let script = world.runtime_dir.join("bin/abrir-falha");
    executable_file::write_executable(&script, "#!/bin/sh\necho 'error: runtime/org.freedesktop.Platform/x86_64/99 not installed' >&2\nexit 1\n".to_owned());
    let entry = |program: &Path| format!("[Desktop Entry]\nType=Application\nName=Chama\nExec={}\n", program.display());
    std::fs::write(world.flat.join("exports/share/applications/org.lagoa.Chama.desktop"), entry(&script)).unwrap();
    let page = open_chama_page(&mut koema_comp, &mut loja, &world);
    seen_click(&world, &page, "button", "Abrir");
    let page = koema_comp.until(&mut loja, &world.seen, "the sentence", |s| s.says("Não deu para abrir Chama."));
    // the program's words are behind a fold
    assert!(!page.says("runtime/org.freedesktop.Platform/x86_64/99 not installed"), "{}", page.dump());
    seen_click(&world, &page, "button", "Ver o que o programa escreveu");
    koema_comp.until(&mut loja, &world.seen, "what it wrote", |s| s.says("error: runtime/org.freedesktop.Platform/x86_64/99 not installed"));
    // a program that runs and ends well at once says nothing
    std::fs::write(world.flat.join("exports/share/applications/org.lagoa.Chama.desktop"), entry(&world.runtime_dir.join("bin/abrir-app"))).unwrap();
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.type_key(&mut loja, ESC);
    let page = open_chama_page(&mut koema_comp, &mut loja, &world);
    seen_click(&world, &page, "button", "Abrir");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !world.opened.exists() {
        assert!(Instant::now() < deadline, "the entry was not started");
        koema_comp.wait(&mut loja, Duration::from_millis(100));
    }
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(!page.says("Não deu para abrir"), "{}", page.dump());
    assert_eq!(loja.ended, None);
}

#[test]
fn the_catalogue_is_refreshed_in_the_background_when_it_is_a_day_old_and_offline_the_old_one_stays() {
    // a day old: asked, the window is usable meanwhile, and the day is written down
    let mut old = setup();
    old.flatpak.stale = true;
    old.flatpak.files = vec![("delay-Refresh", "3".to_owned())];
    let (mut koema_comp, mut loja, world) = open("fonte-lista-velha", &old);
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "zimbro");
    koema_comp.until(&mut loja, &world.seen, "the card while it is asked", |s| s.find("list item", "Zimbro").is_some());
    assert_eq!(world::calls_of(&world.flat, "Refresh").len(), 1, "{:?}", world::calls(&world.flat));
    let stamp = world.runtime_dir.join("cache/koema-loja/flathub-refreshed");
    koema_comp.run_until(&mut loja, "the day is written down", |_| std::fs::metadata(&stamp).and_then(|m| m.modified()).is_ok_and(|when| when.elapsed().is_ok_and(|age| age.as_secs() < 3600)));
    drop((koema_comp, loja, world));
    // fresh: not asked
    let (mut koema_comp, mut loja, world) = open("fonte-lista-nova", &setup());
    koema_comp.wait(&mut loja, Duration::from_secs(3));
    assert!(world::calls_of(&world.flat, "Refresh").is_empty(), "{:?}", world::calls(&world.flat));
    drop((koema_comp, loja, world));
    // offline: what is there is used, and the day is not written
    let mut offline = setup();
    offline.flatpak.stale = true;
    offline.flatpak.files = vec![("fail-Refresh", failure(koema_flatpak::protocol::Failure::Offline))];
    let (mut koema_comp, mut loja, world) = open("fonte-lista-sem-rede", &offline);
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "zimbro");
    koema_comp.until(&mut loja, &world.seen, "the old catalogue", |s| s.find("list item", "Zimbro").is_some());
    koema_comp.run_until(&mut loja, "it was asked", |_| !world::calls_of(&world.flat, "Refresh").is_empty());
    let stamp = world.runtime_dir.join("cache/koema-loja/flathub-refreshed");
    assert!(std::fs::metadata(&stamp).and_then(|m| m.modified()).unwrap().elapsed().unwrap().as_secs() > 24 * 3600);
}

#[test]
fn the_rest_of_the_catalogue_arrives_without_moving_what_the_person_is_looking_at() {
    let mut slow = setup();
    slow.flatpak.files = vec![("delay-State", "4".to_owned())];
    let (mut koema_comp, mut loja, world) = open("fonte-sem-pulo", &slow);
    // a card of the repositories, with the keyboard on its button, while Flatpak has not answered
    open_card(&mut koema_comp, &mut loja, &world, "cantiga", "Cantiga");
    focus(&mut koema_comp, &mut loja, &world, "button", "Remover");
    koema_comp.wait(&mut loja, Duration::from_secs(6));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(page.find("button", "Remover").is_some_and(|b| b.focused) && page.find("heading", "Cantiga").is_some(), "{}", page.dump());
    // and it has arrived by now
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "zimbro");
    koema_comp.until(&mut loja, &world.seen, "Flathub's card", |s| s.find("list item", "Zimbro").is_some());
}

#[test]
fn a_still_inicio_sleeps_with_the_source_on() {
    let (mut koema_comp, mut loja, world) = open("parada-flatpak", &setup());
    koema_comp.until(&mut loja, &world.seen, "the Início", |s| s.find("heading", "Destaques").is_some());
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.chord(&mut loja, &[SHIFT, TAB]);
    koema_comp.wait(&mut loja, Duration::from_secs(3));
    let before = wakes(&loja);
    koema_comp.wait(&mut loja, Duration::from_secs(4));
    let woken = wakes(&loja) - before;
    assert!(woken < 40, "woke up {woken} times in 4 s");
}

/// By hand, against the catalogues of this machine, read and never written: how long the window
/// takes to fill and how much memory it holds, with the Fonte off and on. `KOEMA_LOJA_REAL` is the
/// folder of the repositories' catalogue, `KOEMA_LOJA_REAL_FLATHUB` Flatpak's folder of Flathub's
/// (`.../appstream/flathub/x86_64/active`). Run it optimised (`CARGO_PROFILE_TEST_OPT_LEVEL=3`: the
/// feature the tests need cannot be in a release build).
#[test]
#[ignore = "a measurement by hand"]
fn measure_the_window_with_the_real_catalogues() {
    let (Some(repos), Some(hub)) = (std::env::var_os("KOEMA_LOJA_REAL"), std::env::var_os("KOEMA_LOJA_REAL_FLATHUB")) else { return };
    for (name, on) in [("sem", false), ("com", true)] {
        let mut setup = Setup { catalogue_dir: Some(repos.clone().into()), settle: Duration::ZERO, ..Setup::default() };
        setup.flatpak = FlatSetup { present: true, hub: Hub::Real, real_catalogue: Some(hub.clone().into()), ..FlatSetup::default() };
        if on {
            setup.files = vec![("store.toml", ON)];
        }
        let start = Instant::now();
        let (mut koema_comp, mut loja, world) = open(&format!("medida-flatpak-{name}"), &setup);
        let shown = start.elapsed();
        // the window shows the repositories' apps, then (with the Fonte on) Flathub's
        let mut screen = koema_comp.read(&mut loja, &world.seen);
        while screen.all("list item").len() < 8 {
            koema_comp.wait(&mut loja, Duration::from_millis(50));
            screen = koema_comp.read(&mut loja, &world.seen);
            assert!(start.elapsed() < Duration::from_secs(120), "{}", screen.dump());
        }
        let repositories = start.elapsed();
        let mut joined = None;
        if on {
            koema_comp.chord(&mut loja, &[CTRL, F]);
            koema_comp.type_text(&mut loja, "gimp");
            let looking = Instant::now();
            // a result that says it can come from Flatpak: Flathub's catalogue is joined
            koema_comp.until(&mut loja, &world.seen, "a Flathub card", |s| s.says("Flatpak"));
            joined = Some((start.elapsed(), looking.elapsed()));
        }
        let status = std::fs::read_to_string(format!("/proc/{}/status", loja.child.id())).unwrap();
        let kib = |key: &str| status.lines().find_map(|l| l.strip_prefix(key)).map(|v| v.trim().trim_end_matches(" kB").to_owned()).unwrap_or_default();
        eprintln!(
            "MEASURE flatpak {name}: window with the keyboard {shown:?}, repositories filled {repositories:?}, flathub found at {joined:?}, VmRSS {} kB, VmHWM {} kB",
            kib("VmRSS:"),
            kib("VmHWM:")
        );
    }
}

#[test]
fn a_refused_password_is_said_with_what_to_do_and_the_page_offers_instalar_again() {
    let (mut koema_comp, mut loja, world) = open("fonte-senha", &setup());
    open_card(&mut koema_comp, &mut loja, &world, "zimbro", "Zimbro");
    koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    world::write(&world.flat, "fail-Run", &failure(koema_flatpak::protocol::Failure::NotAuthorized));
    press(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "Instalar Zimbro do Flathub?"));
    answer_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    let page = koema_comp.until(&mut loja, &world.seen, "the failure", |s| has(s, "A senha foi recusada, ou esta conta não pode instalar ou remover aplicativos."));
    assert!(has(&page, "digite a de quem cuida do computador"), "{}", page.dump());
    press(&mut koema_comp, &mut loja, &world, "Fechar");
    koema_comp.until(&mut loja, &world.seen, "Instalar again", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
}

#[test]
fn the_categories_take_the_joined_catalogue() {
    let (mut koema_comp, mut loja, world) = open("fonte-categorias", &setup());
    pictures::section(&mut koema_comp, &mut loja, &world, "Utilitários");
    let page = koema_comp.until(&mut loja, &world.seen, "the category", |s| s.find("grid cell", "Zimbro").is_some());
    // a card only Flathub has, in the category its catalogue says, and where it comes from
    assert!(page.find("grid cell", "Faísca").is_some() && has(&page, "Flatpak"), "{}", page.dump());
    // the card of both places is one
    assert_eq!(page.all("grid cell").iter().filter(|cell| cell.name == "Faísca").count(), 1, "{}", page.dump());
}

/// The Fila's page, reached from the search by the keyboard.
fn open_the_fila(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World) {
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.chord(loja, &[SHIFT, TAB]);
    if !koema_comp.read(loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name.starts_with("Fila")) {
        koema_comp.type_key(loja, UP);
    }
    koema_comp.type_key(loja, ENTER);
}

#[test]
fn a_question_built_again_is_unticked_and_so_is_what_the_task_remembers() {
    let (mut koema_comp, mut loja, world) = open("fonte-dados-refeita", &setup());
    after(&world, "remove", &[Inst { id: "org.lagoa.Orfao", name: "Órfão", size: 1_000_000, eol: None }]);
    open_card(&mut koema_comp, &mut loja, &world, "chama", "Chama");
    koema_comp.until(&mut loja, &world.seen, "Remover", |s| s.find("button", "Remover").is_some());
    press(&mut koema_comp, &mut loja, &world, "Remover");
    let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "Remover Chama?"));
    let name = page.all("checkbox").iter().find(|n| n.name.starts_with("Apagar também")).map(|n| n.name.clone()).unwrap();
    focus(&mut koema_comp, &mut loja, &world, "checkbox", &name);
    koema_comp.type_key(&mut loja, SPACE);
    koema_comp.until(&mut loja, &world.seen, "ticked", |s| s.all("checkbox").iter().any(|n| n.chosen));
    // the line is built again on the Fila's page: the box shows unticked, and so it is
    open_the_fila(&mut koema_comp, &mut loja, &world);
    let page = koema_comp.until(&mut loja, &world.seen, "the question on the Fila", |s| has(s, "Remover Chama?") && s.all("checkbox").iter().any(|n| n.name.starts_with("Apagar também")));
    assert!(page.all("checkbox").iter().all(|n| !n.chosen), "{}", page.dump());
    answer_yes(&mut koema_comp, &mut loja, &world, "Remover");
    koema_comp.until(&mut loja, &world.seen, "the removal runs", |s| has(s, "Removendo"));
    world::flag(&world.flat, "finish");
    koema_comp.until(&mut loja, &world.seen, "done", |s| has(s, "Removido"));
    assert!(world.flat.join("var-app/org.lagoa.Chama").exists(), "the data went with an unticked box");
}

#[test]
fn a_removal_whose_plan_changed_is_shown_and_asked_again() {
    let (mut koema_comp, mut loja, world) = open("fonte-remover-plano", &setup());
    world::flag(&world.flat, "plan-changed");
    open_card(&mut koema_comp, &mut loja, &world, "chama", "Chama");
    koema_comp.until(&mut loja, &world.seen, "Remover", |s| s.find("button", "Remover").is_some());
    press(&mut koema_comp, &mut loja, &world, "Remover");
    koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "Remover Chama?"));
    answer_yes(&mut koema_comp, &mut loja, &world, "Remover");
    let page = koema_comp.until(&mut loja, &world.seen, "the question again", |s| has(s, "Remover Chama?") && s.find("button", "Cancelar").is_some_and(|b| b.focused) && world::calls_of(&world.flat, "Plan").len() == 2);
    assert!(page.all("checkbox").iter().all(|n| !n.chosen), "{}", page.dump());
    assert_eq!(world::calls_of(&world.flat, "Run").len(), 1);
}

#[test]
fn when_the_catalogue_changes_the_page_the_card_with_the_keyboard_keeps_it() {
    let mut slow = setup();
    slow.flatpak.files = vec![("delay-State", "4".to_owned())];
    let (mut koema_comp, mut loja, world) = open("fonte-foco", &slow);
    pictures::section(&mut koema_comp, &mut loja, &world, "Utilitários");
    koema_comp.until(&mut loja, &world.seen, "the category", |s| s.all("grid cell").iter().any(|cell| !cell.name.is_empty()));
    assert!(koema_comp.read(&mut loja, &world.seen).find("grid cell", "Zimbro").is_none());
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_key(&mut loja, TAB);
    let before = koema_comp.until(&mut loja, &world.seen, "a card with the keyboard", |s| s.all("grid cell").iter().any(|cell| cell.focused));
    let card = before.all("grid cell").iter().find(|cell| cell.focused).unwrap().name.clone();
    // Flathub's cards come, the page is built again with them, and the keyboard is on the same card
    let after = koema_comp.until(&mut loja, &world.seen, "the catalogue joined", |s| s.find("grid cell", "Zimbro").is_some());
    assert!(after.all("grid cell").iter().any(|cell| cell.focused && cell.name == card), "{card}: {}", after.dump());
}

#[test]
fn a_flatpak_that_is_on_and_does_not_answer_is_said_in_configuracoes_and_the_repositories_still_work() {
    let mut broken = setup();
    broken.flatpak.files = vec![("fail-State", failure(koema_flatpak::protocol::Failure::Other))];
    let (mut koema_comp, mut loja, world) = open("fonte-sem-resposta", &broken);
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let page = koema_comp.until(&mut loja, &world.seen, "the notice", |s| has(s, "Não consegui ver como o Flatpak está neste computador"));
    assert!(page.find("switch", "Flatpak").is_some_and(|switch| switch.chosen), "{}", page.dump());
    // the repositories' apps are there, and Flathub's are not
    open_card(&mut koema_comp, &mut loja, &world, "cantiga", "Cantiga");
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "zimbro");
    koema_comp.until(&mut loja, &world.seen, "no card of Flathub", |s| s.says("Não achei nenhum aplicativo assim"));
}

#[test]
fn a_flatpakref_opens_the_page_of_its_app_with_flatpak_chosen_and_installs_nothing() {
    let file = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("faisca-lagoa.flatpakref");
    std::fs::write(&file, "[Flatpak Ref]\nName=org.lagoa.Faisca\nBranch=stable\nUrl=https://dl.flathub.org/repo/\nIsRuntime=false\n").unwrap();
    let (mut koema_comp, mut loja, world) = open("flatpakref-pagina", &Setup { args: vec![file.display().to_string()], ..setup() });
    let page = koema_comp.until(&mut loja, &world.seen, "the page", |s| s.find("heading", "Faísca").is_some() && s.find("radio", FLATPAK_RADIO).is_some());
    assert!(page.find("radio", FLATPAK_RADIO).is_some_and(|radio| radio.chosen), "{}", page.dump());
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    assert!(world::calls_of(&world.flat, "Plan").is_empty(), "{:?}", world::calls(&world.flat));
}
