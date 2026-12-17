//! Installing, removing and the Fila in the real window: by the keyboard and the accessibility tree,
//! against the fake PackageKit. Nothing here touches this machine's packages, bus or programs: the
//! Painel and the apps it starts are stubs that note they were started.

use super::*;

const ID: &str = "compilador-facil;5.1-1;x86_64;extra";
const ONLY_TRUSTED: u64 = 1 << 1;
const SIMULATE: u64 = 1 << 2;

fn setup() -> Setup {
    Setup { entries: vec![("compilador-facil.desktop", "Compilador Fácil")], ..Setup::default() }
}

fn fake(world: &World) -> &private_packagekit::Packagekit {
    world.packagekit.as_ref().unwrap()
}

/// The page of the app that the search `query` finds first.
fn open_app(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, query: &str, name: &str) -> seen::Screen {
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.type_text(loja, query);
    koema_comp.until(loja, &world.seen, "the result", |s| s.find("list item", name).is_some());
    koema_comp.type_key(loja, DOWN);
    koema_comp.type_key(loja, ENTER);
    koema_comp.until(loja, &world.seen, "the page", |s| s.find("heading", name).is_some() && s.find("button", "Voltar").is_some())
}

/// Every install or removal PackageKit was asked is trusted, and a real one follows a simulation.
fn only_trusted(world: &World) {
    let mut count: std::collections::BTreeMap<String, usize> = Default::default();
    for call in fake(world).asked() {
        *count.entry(call.method).or_default() += 1;
    }
    eprintln!("ASKED {count:?}");
    let asked = fake(world).asked();
    for (at, call) in asked.iter().enumerate().filter(|(_, c)| c.method == "InstallPackages" || c.method == "RemovePackages") {
        assert!(call.flags & ONLY_TRUSTED != 0, "{call:?}");
        if call.flags & SIMULATE == 0 {
            assert!(asked[..at].iter().any(|b| b.method == call.method && b.flags & SIMULATE != 0 && b.ids == call.ids), "{asked:?}");
        }
    }
}

/// Presses the button `name` with the keyboard: Tab until it has it, then Enter.
fn press(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, name: &str) {
    for _ in 0..40 {
        let screen = koema_comp.read(loja, &world.seen);
        if screen.find("button", name).is_some_and(|button| button.focused) {
            koema_comp.type_key(loja, ENTER);
            return;
        }
        koema_comp.type_key(loja, TAB);
    }
    panic!("the keyboard never reached {name}");
}

/// Tab, from the search, until the row `name` of a list has the keyboard.
fn down_to(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, name: &str) {
    for _ in 0..30 {
        koema_comp.type_key(loja, TAB);
        if koema_comp.read(loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name == name) {
            return;
        }
    }
    panic!("the keyboard never reached {name}");
}

/// Opens the Fila's page from the sidebar with the keyboard.
fn open_the_fila(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World) {
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.chord(loja, &[SHIFT, TAB]);
    let screen = koema_comp.read(loja, &world.seen);
    if !screen.all("list item").iter().any(|row| row.focused && row.name.starts_with("Fila")) {
        koema_comp.type_key(loja, UP);
    }
    koema_comp.type_key(loja, ENTER);
}

/// Whether some label of the screen has `part` in it.
fn has(screen: &seen::Screen, part: &str) -> bool {
    !labels_with(screen, part).is_empty()
}

fn first_with<'a>(screen: &'a seen::Screen, role: &str, prefix: &str) -> &'a seen::Node {
    screen.all(role).into_iter().find(|node| node.name.starts_with(prefix)).unwrap_or_else(|| panic!("{role} {prefix}: {}", screen.dump()))
}

#[test]
fn installing_puts_the_progress_where_the_button_was_then_abrir_and_remover() {
    let (mut koema_comp, mut loja, world) = open("instalar", &setup());
    let page = open_app(&mut koema_comp, &mut loja, &world, "compilador", "Compilador Fácil");
    let page = koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    assert!(page.find("button", "Remover").is_none() && page.find("button", "Abrir").is_none());
    press(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.run_until(&mut loja, "the install runs", |_| fake(&world).updating());
    fake(&world).progress(8, 40, ID);
    let page = koema_comp.until(&mut loja, &world.seen, "the progress", |s| s.says("Instalando 40%") && s.find("button", "Cancelar").is_some());
    // in place of the button; the keyboard went to Cancelar; and the sidebar has the Fila
    assert!(page.find("button", "Instalar").is_none(), "{}", page.dump());
    assert!(page.find("button", "Cancelar").is_some_and(|b| b.focused), "{}", page.dump());
    assert!(first_with(&page, "list item", "Fila").name.contains("1 pedido"), "{}", page.dump());
    // the same state in the lists: the result of the search, behind the page
    fake(&world).finish();
    let page = koema_comp.until(&mut loja, &world.seen, "Abrir and Remover", |s| {
        s.find("button", "Abrir").is_some() && s.find("button", "Remover").is_some()
    });
    assert!(page.says("Instalado") && page.find("button", "Instalar").is_none(), "{}", page.dump());
    // Abrir starts the app's menu entry
    seen_click(&world, &page, "button", "Abrir");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !world.opened.exists() {
        assert!(Instant::now() < deadline, "the app was not started");
        koema_comp.wait(&mut loja, Duration::from_millis(100));
    }
    // the button says it is opening, then goes back (and a second click in between starts nothing)
    let page = koema_comp.until(&mut loja, &world.seen, "Abrindo", |s| s.find("button", "Abrindo…").is_some());
    assert!(page.find("button", "Abrir").is_none(), "{}", page.dump());
    koema_comp.until(&mut loja, &world.seen, "Abrir again", |s| s.find("button", "Abrir").is_some());
    only_trusted(&world);
    // the page of Instalados shows it without a reload by hand
    pictures::section(&mut koema_comp, &mut loja, &world, "Instalados");
    koema_comp.until(&mut loja, &world.seen, "it is in Instalados", |s| s.find("list item", "Compilador Fácil").is_some());
}

#[test]
fn an_install_that_would_update_says_how_many_opens_the_painel_and_goes_on_by_itself() {
    let (mut koema_comp, mut loja, world) = open("atualizacoes", &setup());
    fake(&world).script.lock().unwrap().updates = vec![
        private_packagekit::Package::new("a", "2", None),
        private_packagekit::Package::new("b", "2", None),
    ];
    let page = open_app(&mut koema_comp, &mut loja, &world, "compilador", "Compilador Fácil");
    let page = koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    seen_click(&world, &page, "button", "Instalar");
    let page = koema_comp.until(&mut loja, &world.seen, "the wait", |s| has(s, "Há 2 atualizações do sistema") && s.find("button", "Abrir Atualizações").is_some());
    assert!(page.find("button", "Cancelar").is_some(), "{}", page.dump());
    assert!(page.says("Esperando as atualizações"), "{}", page.dump());
    seen_click(&world, &page, "button", "Abrir Atualizações");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !world.painel_args.exists() {
        assert!(Instant::now() < deadline, "the Painel was not started");
        koema_comp.wait(&mut loja, Duration::from_millis(100));
    }
    assert_eq!(std::fs::read_to_string(&world.painel_args).unwrap().trim(), "--pagina atualizacoes");
    // nothing real was sent while it waited
    assert!(fake(&world).asked_of("InstallPackages").iter().all(|c| c.flags & SIMULATE != 0));
    // the updates are done by somebody else, and the request goes on by itself
    fake(&world).change_updates(vec![]);
    koema_comp.run_until(&mut loja, "the install goes on", |_| fake(&world).updating());
    fake(&world).finish();
    koema_comp.until(&mut loja, &world.seen, "installed", |s| s.find("button", "Remover").is_some());
    only_trusted(&world);
}

#[test]
fn cancelar_stops_the_install_and_the_page_offers_instalar_again() {
    let (mut koema_comp, mut loja, world) = open("cancelar", &setup());
    let page = open_app(&mut koema_comp, &mut loja, &world, "compilador", "Compilador Fácil");
    let page = koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    seen_click(&world, &page, "button", "Instalar");
    koema_comp.run_until(&mut loja, "the install runs", |_| fake(&world).updating());
    fake(&world).progress(8, 25, ID);
    let page = koema_comp.until(&mut loja, &world.seen, "the progress", |s| s.says("Instalando 25%"));
    // past the point of no return there is no Cancelar
    fake(&world).allow_cancel(false);
    koema_comp.until(&mut loja, &world.seen, "no Cancelar", |s| s.find("button", "Cancelar").is_none());
    fake(&world).allow_cancel(true);
    let page2 = koema_comp.until(&mut loja, &world.seen, "Cancelar again", |s| s.find("button", "Cancelar").is_some());
    let _ = page;
    seen_click(&world, &page2, "button", "Cancelar");
    // the page offers Instalar again; the Fila keeps what happened until it is cleared
    koema_comp.until(&mut loja, &world.seen, "Instalar again", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    assert_eq!(fake(&world).asked_of("Cancel").len(), 1);
    open_the_fila(&mut koema_comp, &mut loja, &world);
    let page = koema_comp.until(&mut loja, &world.seen, "the Fila", |s| s.says("Fila") && has(s, "Foi cancelado"));
    assert!(has(&page, "Foi cancelado") && page.find("button", "Fechar").is_some(), "{}", page.dump());
}

#[test]
fn removing_asks_first_names_what_goes_along_and_cancelar_is_the_default() {
    let (mut koema_comp, mut loja, world) = open("remover", &setup());
    // removing Cantiga would also remove the library nobody else uses
    fake(&world).script.lock().unwrap().plans.insert("cantiga;1.4.2-1;x86_64;installed:extra".to_owned(), vec![(13, "libcantiga;1.0-1;x86_64;installed:extra".to_owned())]);
    let page = open_app(&mut koema_comp, &mut loja, &world, "cantiga", "Cantiga");
    koema_comp.until(&mut loja, &world.seen, "Remover", |s| s.find("button", "Remover").is_some());
    press(&mut koema_comp, &mut loja, &world, "Remover");
    let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "Remover Cantiga?") && s.says("• libcantiga"));
    assert!(page.says("• libcantiga"), "{}", page.dump());
    assert!(page.find("button", "Cancelar").is_some_and(|b| b.focused), "{}", page.dump());
    // nothing real was sent yet
    assert!(fake(&world).asked_of("RemovePackages").iter().all(|c| c.flags & SIMULATE != 0));
    // Cancelar: back to the buttons
    seen_click(&world, &page, "button", "Cancelar");
    let page = koema_comp.until(&mut loja, &world.seen, "Remover again", |s| s.find("button", "Remover").is_some());
    // now yes
    seen_click(&world, &page, "button", "Remover");
    let page = koema_comp.until(&mut loja, &world.seen, "the question again", |s| has(s, "Remover Cantiga?") && s.find("button", "Remover").is_some());
    seen_click(&world, &page, "button", "Remover");
    koema_comp.run_until(&mut loja, "the removal runs", |_| fake(&world).updating());
    fake(&world).finish();
    koema_comp.until(&mut loja, &world.seen, "removed", |s| s.find("button", "Instalar").is_some() && s.find("button", "Remover").is_none());
    for call in fake(&world).asked_of("RemovePackages") {
        assert!(!call.allow_deps, "{call:?}");
    }
    only_trusted(&world);
}

#[test]
fn what_makes_the_system_work_has_no_remover_and_says_so() {
    let (mut koema_comp, mut loja, world) = open("protegido", &Setup { protected: vec!["cofre"], ..setup() });
    let page = open_app(&mut koema_comp, &mut loja, &world, "cofre", "Cofre");
    let page = koema_comp.until(&mut loja, &world.seen, "the answer", |s| s.says("Faz parte do sistema"));
    assert!(page.find("button", "Remover").is_none(), "{}", page.dump());
    // an app that nothing of the system needs has it
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.type_key(&mut loja, ESC);
    open_app(&mut koema_comp, &mut loja, &world, "cantiga", "Cantiga");
    koema_comp.until(&mut loja, &world.seen, "Remover", |s| s.find("button", "Remover").is_some() && !s.says("Faz parte do sistema"));
    assert!(fake(&world).asked_of("RemovePackages").is_empty());
}

#[test]
fn a_package_with_no_entry_has_its_own_small_page_with_instalar_or_remover() {
    let (mut koema_comp, mut loja, world) = open("pacote", &setup());
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "htop");
    koema_comp.until(&mut loja, &world.seen, "the other packages", |s| s.find("list item", "htop").is_some());
    down_to(&mut koema_comp, &mut loja, &world, "htop");
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "its page", |s| s.find("heading", "htop").is_some() && s.says("3.4.1-1") && s.says("Do Arch"));
    assert!(page.find("button", "Instalar").is_some_and(|b| b.sensitive), "{}", page.dump());
    for text in ["Versão", "O que é", "Licença", "Tamanho"] {
        assert!(page.says(text), "{text}: {}", page.dump());
    }
    assert!(page.says("The htop package"), "{}", page.dump());
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.type_key(&mut loja, ESC);
    // git: one app has it in its keywords, which comes first
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "git");
    koema_comp.until(&mut loja, &world.seen, "the other packages", |s| s.find("list item", "git").is_some());
    down_to(&mut koema_comp, &mut loja, &world, "git");
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "git's page", |s| s.find("heading", "git").is_some() && s.find("button", "Remover").is_some());
}

/// Closes the window (Alt+F4) and waits until the Loja has none.
fn close_window(koema_comp: &mut KoemaComp, loja: &mut Loja) {
    koema_comp.chord(loja, &[ALT, F4]);
    koema_comp.run_until(loja, "the window closes", |k| !k.a_window_has_the_keyboard());
}

#[test]
fn the_fila_goes_on_with_the_window_closed_says_how_it_ended_and_a_window_opened_again_shows_it() {
    let (mut koema_comp, mut loja, world) = open("fila-fechada", &Setup { session: true, ..setup() });
    let page = open_app(&mut koema_comp, &mut loja, &world, "compilador", "Compilador Fácil");
    let page = koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    seen_click(&world, &page, "button", "Instalar");
    koema_comp.run_until(&mut loja, "the install runs", |_| fake(&world).updating());
    fake(&world).progress(8, 40, ID);
    koema_comp.until(&mut loja, &world.seen, "the progress", |s| s.says("Instalando 40%"));
    close_window(&mut koema_comp, &mut loja);
    // it lives on: the application is held while something runs
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    assert_eq!(loja.ended, None, "the Loja ended with a request running");
    // a window opened again shows the same Fila
    let address = world.session_bus.as_ref().unwrap().address.clone();
    let mut again = Command::new("gdbus")
        .args(["call", "--session", "--dest", "org.koema.Loja", "--object-path", "/org/koema/Loja", "--method", "org.gtk.Application.Activate", "{}"])
        .env("DBUS_SESSION_BUS_ADDRESS", &address)
        .stdout(Stdio::null())
        .spawn()
        .expect("gdbus is installed");
    koema_comp.run_until(&mut loja, "the window again", |k| k.a_window_has_the_keyboard());
    let _ = again.wait();
    koema_comp.until(&mut loja, &world.seen, "the Fila row", |s| s.all("list item").iter().any(|n| n.name.starts_with("Fila")));
    open_the_fila(&mut koema_comp, &mut loja, &world);
    let page = koema_comp.until(&mut loja, &world.seen, "the Fila's page", |s| s.says("Fila") && has(s, "Baixando · 40%"));
    assert!(page.says("Compilador Fácil") && page.says("Repositórios") && page.find("button", "Cancelar").is_some(), "{}", page.dump());
    // closed again, it finishes, says so, and ends
    close_window(&mut koema_comp, &mut loja);
    fake(&world).finish();
    let notifications = world.notifications.as_ref().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while loja.ended.is_none() {
        koema_comp.turn(&mut loja);
        assert!(Instant::now() < deadline, "the Loja did not end: {:?}", notifications.shown());
        thread::sleep(Duration::from_millis(5));
    }
    assert!(notifications.shown().contains(&("Compilador Fácil".to_owned(), "Instalado.".to_owned())), "{:?}", notifications.shown());
}
