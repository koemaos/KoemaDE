//! The AppImages in the real window, through the real command line of the program (T4, T14): an
//! address or a file handed over only makes a card appear, nothing is downloaded or installed
//! before the answers, and what is hostile is refused with one sentence.
//!
//! What keeps these tests off this machine: the AppImages' network is the test's own server and
//! nothing else (the program, built for tests, refuses every address but `http://` + the one
//! `host:port` in `KOEMA_LOJA_REDE_LOCAL`, and the hostile ones are refused before any request);
//! the data, configuration, state, cache and downloads folders, and the browsers' menu entries
//! (`KOEMA_LOJA_APLICATIVOS`), are the test's own; the menu entries and the browsers it opens are
//! stubs that note they were started; no AppImage is ever run (the made-up ones are only read, in
//! the sandbox, by the library); and the Loja has no session bus but the test's own.

use std::{path::Path, process::Command};

use super::*;

mod abrir;
mod photos;

#[allow(dead_code)]
#[path = "../../../koema-appimage/tests/common/mod.rs"]
mod made_up;

use made_up::server::{Resp, Server};

const ON: [(&str, &str); 1] = [("store.toml", "[sources]\nappimage = true\n")];

/// An address that looks like one site and goes to another (a name before the at sign).
fn disguised() -> String {
    format!("https://github.com{}evil.example/a.AppImage", '@')
}

fn app_bytes(upd_info: Option<&str>) -> Vec<u8> {
    let squashfs = made_up::plain_squashfs(backhand::compression::Compressor::Gzip);
    let mut bytes = made_up::elf_with(b"\x41\x49\x02", &[], upd_info, &squashfs);
    // the made-up header leaves the machine at 0: an AppImage for this computer says x86-64
    bytes[18..20].copy_from_slice(&0x3eu16.to_le_bytes());
    bytes
}

/// The address the extension builds: everything but the letters, digits and `-_.~` encoded.
fn address(url: &str) -> String {
    let mut out = String::from("koema-loja:appimage?url=");
    for byte in url.bytes() {
        match byte {
            b if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) => out.push(b as char),
            b => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn setup(server: &Server, args: Vec<String>, files: &[(&'static str, &'static str)]) -> Setup {
    Setup {
        door: Some(server.host(1)),
        args,
        files: files.to_vec(),
        session: true,
        packages: None,
        ..Setup::default()
    }
}

/// The folder of the AppImages kept, as the Loja sees it.
fn kept(world: &World) -> koema_appimage::Store {
    koema_appimage::Store::new(world.runtime_dir.join("data"), vec![])
}

/// The ids of the apps kept (none when the folder is not even made).
fn kept_ids(world: &World) -> Vec<String> {
    kept(world).list().map(|all| all.into_iter().map(|l| l.id).collect()).unwrap_or_default()
}

/// What is in the private folder of the downloads, which nobody kept.
fn incoming(world: &World) -> Vec<String> {
    std::fs::read_dir(kept(world).incoming())
        .map(|dir| dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default()
}

fn downloads(world: &World) -> Vec<String> {
    std::fs::read_dir(world.runtime_dir.join("home/Downloads"))
        .map(|dir| dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default()
}

/// What the stubs noted.
fn noted(world: &World) -> String {
    std::fs::read_to_string(&world.opened).unwrap_or_default()
}

/// A second start of the program, as a browser or a file manager makes it: it hands its arguments
/// to the Loja that is open and ends.
pub(crate) fn second_start(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, args: &[String]) {
    second_start_in(koema_comp, loja, world, args, None);
}

/// A second start called from the folder `cwd` (the folder of whoever called `xdg-open`).
pub(crate) fn second_start_in(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, args: &[String], cwd: Option<&Path>) {
    let address = world.session_bus.as_ref().unwrap().address.clone();
    let mut child = Command::new(env!("CARGO_BIN_EXE_koema-loja"));
    child.args(args);
    if let Some(cwd) = cwd {
        child.current_dir(cwd);
    }
    let mut child = child
        .env_clear()
        .env("DBUS_SESSION_BUS_ADDRESS", address)
        .env("XDG_RUNTIME_DIR", &world.runtime_dir)
        .env("HOME", world.runtime_dir.join("home"))
        .env("LC_ALL", "pt_BR.UTF-8")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("the program starts");
    // the window of the Loja that is open is drawn by this test's Koema Comp: it keeps running meanwhile
    let mut status = None;
    koema_comp.run_until(loja, "the second start ends", |_| {
        status = child.try_wait().unwrap();
        status.is_some()
    });
    assert!(status.unwrap().success(), "the second start ended with {status:?}");
}

fn card_with(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, title: &str) -> seen::Screen {
    koema_comp.until(loja, &world.seen, title, |s| s.find("heading", title).is_some())
}

/// Whether some label of the screen has `part` in it.
fn has(screen: &seen::Screen, part: &str) -> bool {
    !labels_with(screen, part).is_empty()
}

/// Presses the button `name`; of the card when one is up (the page behind it has buttons of its
/// own, which the tree still lists first).
fn click(world: &World, screen: &seen::Screen, name: &str) {
    let nodes = screen.nodes();
    let from = nodes.iter().position(|n| n.role == "dialog").unwrap_or(0);
    let button = nodes[from..].iter().find(|n| n.role == "button" && n.name == name);
    world.seen.click(button.unwrap_or_else(|| panic!("button {name}: {}", screen.dump())));
}

fn no_card(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, title: &str) -> seen::Screen {
    koema_comp.until(loja, &world.seen, "no card", |s| s.find("heading", title).is_none())
}

fn only_wakes_for_a_reason(koema_comp: &mut KoemaComp, loja: &mut Loja) {
    koema_comp.wait(loja, Duration::from_secs(2));
    let before = wakes(loja);
    koema_comp.wait(loja, Duration::from_secs(4));
    let woken = wakes(loja) - before;
    assert!(woken < 40, "woke up {woken} times in 4 s");
}

#[test]
fn an_address_makes_a_card_and_nothing_is_downloaded_or_kept_until_the_person_says_yes() {
    let server = Server::start();
    server.set("/App-1.0-x86_64.AppImage", Resp::ok(app_bytes(None)));
    let url = server.url(1, "/App-1.0-x86_64.AppImage");
    let (mut koema_comp, mut loja, world) = open("endereco", &setup(&server, vec![address(&url)], &ON));
    // the card: the site large, then what the site said of the file
    let card = card_with(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
    let host = server.host(1);
    assert!(card.says(&host), "the site is not shown: {}", card.dump());
    let card = koema_comp.until(&mut loja, &world.seen, "the file", |s| s.says("Não vai se atualizar sozinho: o site não diz de onde saem as versões novas."));
    assert!(card.says("App-1.0-x86_64.AppImage"), "{}", card.dump());
    assert!(card.find("button", "Cancelar").is_some_and(|b| b.focused), "the keyboard is not on Cancelar: {}", card.dump());
    // the site was asked what the file is (the first bytes), and nothing was kept
    assert_eq!(server.count("/App-1.0-x86_64.AppImage"), 1, "{:?}", server.hits());
    assert!(kept_ids(&world).is_empty() && incoming(&world).is_empty());
    // Instalar, and the Fila asks again after reading the file in the closed sandbox
    let card = koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    click(&world, &card, "Instalar");
    let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| s.find("button", "Guardar").is_some());
    assert!(page.says("• Nome: Harmless App") && page.says("• Versão: 1.2.3") && page.says("• Feito para: x86-64"), "{}", page.dump());
    assert!(kept_ids(&world).is_empty(), "kept before the second yes");
    assert_eq!(server.count("/App-1.0-x86_64.AppImage"), 2, "{:?}", server.hits());
    click(&world, &page, "Guardar");
    let page = koema_comp.until(&mut loja, &world.seen, "Abrir", |s| s.find("button", "Abrir").is_some());
    assert!(page.says("Instalado. Está no menu de aplicativos."), "{}", page.dump());
    let store = kept(&world);
    let listed = store.list().unwrap();
    assert_eq!(listed.len(), 1);
    let record = listed[0].record.as_ref().unwrap();
    assert_eq!((record.name.as_str(), record.version.as_deref(), record.origin.is_none()), ("Harmless App", Some("1.2.3"), true));
    assert_eq!(record.came_from, url);
    assert!(store.check(&record.id).is_ok());
    assert!(store.entry_path(&record.id).is_file());
    // Abrir starts the entry's program (a stub), and the private folder is empty again
    click(&world, &page, "Abrir");
    koema_comp.run_until(&mut loja, "the stub is started", |_| noted(&world).contains(&format!("abrir {}", record.id)));
    assert!(incoming(&world).is_empty(), "{:?}", incoming(&world));
}

#[test]
fn only_baixar_saves_to_the_downloads_folder_without_making_it_executable_or_installing_it() {
    let server = Server::start();
    server.set("/dir/Tool.AppImage", Resp::ok(app_bytes(None)));
    let url = server.url(1, "/dir/Tool.AppImage");
    let (mut koema_comp, mut loja, world) = open("so-baixar", &setup(&server, vec![address(&url)], &ON));
    card_with(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
    let card = koema_comp.until(&mut loja, &world.seen, "Só baixar", |s| s.find("button", "Só baixar").is_some_and(|b| b.sensitive));
    click(&world, &card, "Só baixar");
    let page = koema_comp.until(&mut loja, &world.seen, "saved", |s| s.find("button", "Fechar").is_some());
    assert!(has(&page, "Não foi aberto nem instalado") && has(&page, &format!("Veio de {}.", server.host(1))), "{}", page.dump());
    assert_eq!(downloads(&world), ["Tool.AppImage"]);
    let mode = std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(world.runtime_dir.join("home/Downloads/Tool.AppImage")).unwrap().permissions());
    assert_eq!(mode & 0o111, 0, "made executable: {mode:o}");
    assert!(kept_ids(&world).is_empty() && incoming(&world).is_empty());
}

#[test]
fn a_site_that_sends_the_download_elsewhere_after_the_card_is_named_in_the_last_question() {
    let server = Server::start();
    server.set("/real/Tool.AppImage", Resp::ok(app_bytes(None)));
    server.set("/Tool.AppImage", Resp::redirect(&server.url(2, "/real/Tool.AppImage")));
    let url = server.url(1, "/Tool.AppImage");
    let (mut koema_comp, mut loja, world) = open("desvio", &setup(&server, vec![address(&url)], &ON));
    card_with(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
    let card = koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    assert!(has(&card, "O endereço leva a outro site: o arquivo vem de 127.0.0.2.") && has(&card, "Só instale se confiar em 127.0.0.2."), "{}", card.dump());
    // between the card and the yes the site changes its mind
    server.set("/Tool.AppImage", Resp::redirect(&server.url(3, "/real/Tool.AppImage")));
    click(&world, &card, "Instalar");
    let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| s.find("button", "Guardar").is_some());
    assert!(has(&page, "que mandou buscar o arquivo em 127.0.0.3"), "{}", page.dump());
    assert!(kept_ids(&world).is_empty(), "kept before the second yes");
}

#[test]
fn hostile_addresses_are_refused_with_one_sentence_and_nothing_goes_to_the_network_or_the_disk() {
    let server = Server::start();
    // the first on the first start, the rest handed to the open Loja one by one
    let hostile = [
        "koema-loja:appimage?url=javascript%3Aalert(1)".to_owned(),
        address("file:///etc/passwd"),
        address("http://example.org/a.AppImage"),
        "koema-loja:appimage?url=https%3A%2F%2Fexample.org%2Fa.AppImage&answer=yes".to_owned(),
        "koema-loja:install?pkg=a&noconfirm=1".to_owned(),
        address(&disguised()),
        address("https://localhost/a.AppImage"),
        address("https://10.1.2.3/a.AppImage"),
        address("https://192.168.0.9/a.AppImage"),
        address("https://[::1]/a.AppImage"),
        "koema-loja:appimage?url=https%3A%2F%2Fexample.org%2F%00a.AppImage".to_owned(),
        format!("koema-loja:appimage?url=https%3A%2F%2Fexample.org%2F{}", "a".repeat(20_000)),
        "--option".to_owned(),
        "/etc/passwd".to_owned(),
    ];
    let (mut koema_comp, mut loja, world) = open("hostis", &setup(&server, vec![hostile[0].clone()], &ON));
    for (n, bad) in hostile.iter().enumerate() {
        if n > 0 {
            // past the pause that follows an answer
            koema_comp.wait(&mut loja, Duration::from_millis(3300));
            second_start(&mut koema_comp, &mut loja, &world, std::slice::from_ref(bad));
        }
        let card = card_with(&mut koema_comp, &mut loja, &world, "Não deu para abrir");
        // one sentence, and what was done: nothing
        let said: Vec<&str> = card.names("label").into_iter().filter(|name| name.ends_with("Nada foi feito.")).collect();
        assert_eq!(said.len(), 1, "{bad}: {}", card.dump());
        assert!(card.find("button", "Instalar").is_none() && card.find("button", "Só baixar").is_none(), "{}", card.dump());
        click(&world, &card, "Fechar");
        no_card(&mut koema_comp, &mut loja, &world, "Não deu para abrir");
        assert_eq!(loja.ended, None, "{bad}: the Loja ended");
    }
    // several at once (a flood of files, or one that tries to slip a second request in): none is done
    koema_comp.wait(&mut loja, Duration::from_millis(3300));
    let many: Vec<String> = (0..6).map(|n| format!("/tmp/{n}.AppImage")).collect();
    second_start(&mut koema_comp, &mut loja, &world, &many);
    let card = card_with(&mut koema_comp, &mut loja, &world, "Não deu para abrir");
    assert!(has(&card, "Muitos pedidos de uma vez"), "{}", card.dump());
    assert_eq!(server.hits().len(), 0, "{:?}", server.hits());
    assert!(kept_ids(&world).is_empty() && incoming(&world).is_empty() && downloads(&world).is_empty());
    assert!(!noted(&world).contains("abrir") && !world.config.join("store.toml").metadata().is_ok_and(|m| m.len() == 0));
}

#[test]
fn many_addresses_in_a_row_make_one_card_and_a_second_never_takes_the_place_of_the_first() {
    let server = Server::start();
    server.set("/First.AppImage", Resp::ok(app_bytes(None)));
    server.set("/Second.AppImage", Resp::ok(app_bytes(None)));
    let first = address(&server.url(1, "/First.AppImage"));
    let second = address(&server.url(1, "/Second.AppImage"));
    let (mut koema_comp, mut loja, world) = open("varios", &setup(&server, vec![first], &ON));
    let card = card_with(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
    koema_comp.until(&mut loja, &world.seen, "the first file", |s| s.says("First.AppImage"));
    // twenty more while it waits: none is looked at, none replaces it, none moves the keyboard
    for _ in 0..20 {
        second_start(&mut koema_comp, &mut loja, &world, std::slice::from_ref(&second));
    }
    koema_comp.wait(&mut loja, Duration::from_millis(800));
    let card = koema_comp.read(&mut loja, &world.seen);
    assert!(card.says("First.AppImage") && !card.says("Second.AppImage"), "{}", card.dump());
    assert!(card.find("button", "Cancelar").is_some_and(|b| b.focused), "{}", card.dump());
    assert_eq!(server.count("/Second.AppImage"), 0, "{:?}", server.hits());
    assert_eq!(card.all("heading").iter().filter(|h| h.name == "Instalar um AppImage?").count(), 1);
    assert_eq!(koema_comp.state.space.elements().count(), 1, "more than one window");
    // Esc is Cancelar: the card goes; within the pause nothing new comes, after it the next does
    koema_comp.type_key(&mut loja, ESC);
    no_card(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
    second_start(&mut koema_comp, &mut loja, &world, std::slice::from_ref(&second));
    koema_comp.wait(&mut loja, Duration::from_millis(800));
    assert!(koema_comp.read(&mut loja, &world.seen).find("heading", "Instalar um AppImage?").is_none());
    koema_comp.wait(&mut loja, Duration::from_millis(2800));
    second_start(&mut koema_comp, &mut loja, &world, std::slice::from_ref(&second));
    card_with(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
    koema_comp.until(&mut loja, &world.seen, "the second file", |s| s.says("Second.AppImage"));
    assert!(kept_ids(&world).is_empty());
    let _ = card;
}

#[test]
fn a_key_on_its_way_when_the_card_comes_cannot_answer_it_and_a_site_that_does_not_answer_leaves_no_yes() {
    // a site that takes its time: the card is up and what it asks about is not known
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let slow = std::thread::spawn(move || {
        let held: Vec<_> = listener.incoming().take(1).flatten().collect();
        std::thread::sleep(Duration::from_secs(8));
        drop(held);
    });
    let url = format!("http://127.0.0.1:{port}/Slow.AppImage");
    let door = format!("127.0.0.1:{port}");
    let (mut koema_comp, mut loja, world) = open("tecla", &Setup { door: Some(door), args: vec![address(&url)], files: ON.to_vec(), session: true, packages: None, ..Setup::default() });
    let card = card_with(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
    // the yes buttons are out of reach, and the click that was on its way finds nothing
    for name in ["Instalar", "Só baixar"] {
        assert!(card.find("button", name).is_some_and(|b| !b.sensitive), "{name}: {}", card.dump());
    }
    world.seen.click(card.find("button", "Instalar").unwrap());
    // an Enter on its way lands on Cancelar, which only closes the card
    koema_comp.type_key(&mut loja, ENTER);
    no_card(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
    assert!(kept_ids(&world).is_empty() && incoming(&world).is_empty() && downloads(&world).is_empty());
    assert!(!world.queue_has_tasks(&mut koema_comp, &mut loja), "a request is in the Fila");
    drop(slow);
}

/// A site that promises a million bytes and gives them slowly: the download is on for a while.
fn slow_site() -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::{io::{Read, Write}, sync::{Arc, atomic::{AtomicUsize, Ordering}}};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let connections = Arc::new(AtomicUsize::new(0));
    let counted = connections.clone();
    let head = app_bytes(None)[..64].to_vec();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            counted.fetch_add(1, Ordering::SeqCst);
            let head = head.clone();
            std::thread::spawn(move || {
                let mut request = [0u8; 2048];
                let _ = stream.read(&mut request);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 1000000\r\n\r\n");
                let _ = stream.write_all(&head);
                // 2 kB every 50 ms until the other end goes away
                while stream.write_all(&[0u8; 2048]).is_ok() {
                    std::thread::sleep(Duration::from_millis(50));
                }
            });
        }
    });
    (port, connections)
}

#[test]
fn a_download_shows_its_progress_and_cancelar_stops_it_and_leaves_nothing() {
    let (port, _connections) = slow_site();
    let url = format!("http://127.0.0.1:{port}/Big.AppImage");
    let setup = Setup { door: Some(format!("127.0.0.1:{port}")), args: vec![address(&url)], files: ON.to_vec(), session: true, packages: None, ..Setup::default() };
    let (mut koema_comp, mut loja, world) = open("cancelar", &setup);
    card_with(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
    let card = koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    click(&world, &card, "Instalar");
    // the progress in the Fila's line on the page, with its Cancelar
    let page = koema_comp.until(&mut loja, &world.seen, "the progress", |s| has(s, "Baixando…") && has(s, "%") && s.find("button", "Cancelar").is_some());
    assert!(page.find("progress bar", "Andamento").is_some(), "{}", page.dump());
    assert!(kept_ids(&world).is_empty());
    click(&world, &page, "Cancelar");
    let page = koema_comp.until(&mut loja, &world.seen, "cancelled", |s| s.says("Foi cancelado. Nada ficou pela metade."));
    assert!(page.find("button", "Guardar").is_none());
    koema_comp.wait(&mut loja, Duration::from_millis(500));
    assert!(kept_ids(&world).is_empty() && incoming(&world).is_empty() && downloads(&world).is_empty(), "{:?}", incoming(&world));
}

#[test]
fn with_the_source_off_an_address_or_a_file_says_so_and_nothing_goes_on_by_itself() {
    let server = Server::start();
    server.set("/App.AppImage", Resp::ok(app_bytes(None)));
    let url = server.url(1, "/App.AppImage");
    let (mut koema_comp, mut loja, world) = open("desligado", &setup(&server, vec![address(&url)], &[]));
    let card = card_with(&mut koema_comp, &mut loja, &world, "Os AppImages estão desligados");
    assert!(card.find("button", "Instalar").is_none() && card.find("button", "Ver as configurações").is_some(), "{}", card.dump());
    assert_eq!(server.hits().len(), 0);
    click(&world, &card, "Ver as configurações");
    let page = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "AppImage").is_some());
    assert!(page.find("switch", "AppImage").is_some_and(|s| !s.chosen), "{}", page.dump());
    assert!(!world.config.join("store.toml").exists(), "the switch was turned on");
    // a file does the same
    let file = world.runtime_dir.join("Local.AppImage");
    std::fs::write(&file, app_bytes(None)).unwrap();
    koema_comp.wait(&mut loja, Duration::from_millis(3300));
    second_start(&mut koema_comp, &mut loja, &world, &[file.display().to_string()]);
    card_with(&mut koema_comp, &mut loja, &world, "Os AppImages estão desligados");
    assert!(kept_ids(&world).is_empty() && server.hits().is_empty());
}

#[test]
fn a_relative_path_is_the_folder_of_who_called_also_for_the_loja_already_open() {
    let server = Server::start();
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("loja-appimages-relativo");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Perto-1.0.AppImage"), app_bytes(None)).unwrap();
    // the Loja is open, with its own folder somewhere else; the second start is called from `dir`
    let (mut koema_comp, mut loja, world) = open("relativo", &setup(&server, vec![], &ON));
    second_start_in(&mut koema_comp, &mut loja, &world, &["Perto-1.0.AppImage".to_owned()], Some(&dir));
    let card = card_with(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
    assert!(card.says("Do seu computador") && card.says("Perto-1.0"), "{}", card.dump());
    // what is refused with an absolute path is refused with a relative one
    click(&world, &card, "Cancelar");
    koema_comp.wait(&mut loja, Duration::from_millis(3300));
    std::fs::write(dir.join("nota.txt"), b"x").unwrap();
    second_start_in(&mut koema_comp, &mut loja, &world, &["nota.txt".to_owned()], Some(&dir));
    let card = card_with(&mut koema_comp, &mut loja, &world, "Não deu para abrir");
    assert!(card.says("A Loja não entendeu este pedido. Nada foi feito."), "{}", card.dump());
}

#[test]
fn a_file_of_the_disk_is_read_closed_and_its_own_proposal_of_an_origem_is_taken_only_when_accepted() {
    let server = Server::start();
    let file = {
        let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("loja-appimages-arquivo");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Local-1.0.AppImage");
        std::fs::write(&file, app_bytes(Some("gh-releases-zsync|owner|project|latest|Harmless-*-x86_64.AppImage.zsync"))).unwrap();
        file
    };
    let (mut koema_comp, mut loja, world) = open("arquivo", &setup(&server, vec![format!("file://{}", file.display())], &ON));
    let card = card_with(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
    assert!(card.says("Do seu computador") && card.says("Local-1.0"), "{}", card.dump());
    assert!(card.find("button", "Só baixar").is_none(), "{}", card.dump());
    let card = koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    click(&world, &card, "Instalar");
    let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| s.find("button", "Guardar").is_some());
    assert!(page.says("• O arquivo diz que as versões novas saem de GitHub owner/project. Isso só vale se você aceitar, na página AppImages, depois de guardar."), "{}", page.dump());
    click(&world, &page, "Guardar");
    let page = koema_comp.until(&mut loja, &world.seen, "kept", |s| s.find("button", "Atualizar por GitHub owner/project").is_some());
    let id = kept_ids(&world).remove(0);
    let record = kept(&world).record(&id).unwrap();
    assert!(record.origin.is_none(), "the proposal was taken by itself");
    assert_eq!(record.came_from, file.display().to_string());
    assert!(file.is_file(), "the file of the person was moved");
    // accepted on its own
    click(&world, &page, "Atualizar por GitHub owner/project");
    let card = card_with(&mut koema_comp, &mut loja, &world, "Atualizar Harmless App por esse projeto?");
    assert!(card.find("button", "Agora não").is_some_and(|b| b.focused), "{}", card.dump());
    let card = koema_comp.until(&mut loja, &world.seen, "Aceitar", |s| s.find("button", "Aceitar").is_some_and(|b| b.sensitive));
    click(&world, &card, "Aceitar");
    koema_comp.run_until(&mut loja, "the Origem", |_| kept(&world).record(&id).unwrap().origin.is_some());
    let origin = kept(&world).record(&id).unwrap().origin.unwrap();
    assert_eq!((origin.forge, origin.project.as_str()), (koema_appimage::Forge::Github, "owner/project"));
}

#[test]
fn an_appimage_for_another_processor_is_refused_in_words_and_nothing_is_kept() {
    let server = Server::start();
    let mut bytes = app_bytes(None);
    // e_machine: ARM 64 bits
    bytes[18..20].copy_from_slice(&0xb7u16.to_le_bytes());
    let file = world_file("arm", "Arm.AppImage", &bytes);
    let (mut koema_comp, mut loja, world) = open("outro-processador", &setup(&server, vec![file.display().to_string()], &ON));
    card_with(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
    let card = koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    click(&world, &card, "Instalar");
    let page = koema_comp.until(&mut loja, &world.seen, "the refusal", |s| has(s, "outro tipo de processador"));
    assert!(page.find("button", "Guardar").is_none() && kept_ids(&world).is_empty(), "{}", page.dump());
}

fn world_file(dir: &str, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("loja-appimages-arquivos").join(dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(name);
    std::fs::write(&file, bytes).unwrap();
    file
}

#[test]
fn a_flatpakref_opens_the_page_says_to_turn_flatpak_on_or_is_refused_with_its_reason() {
    let server = Server::start();
    let real = "[Flatpak Ref]\nName=org.example.App\nBranch=stable\nTitle=Example\nUrl=https://dl.flathub.org/repo/\nIsRuntime=false\n";
    let other = "[Flatpak Ref]\nName=org.example.App\nBranch=stable\nUrl=https://evil.example/repo/\nIsRuntime=false\n";
    let real = world_file("flatpakref", "App.flatpakref", real.as_bytes());
    let other = world_file("flatpakref", "Other.flatpakref", other.as_bytes());
    let (mut koema_comp, mut loja, world) = open("flatpakref", &setup(&server, vec![real.display().to_string()], &[]));
    // Flatpak off: it says to turn it on, and does not
    let card = card_with(&mut koema_comp, &mut loja, &world, "Aplicativo do Flathub");
    assert!(card.find("button", "Ver as configurações").is_some(), "{}", card.dump());
    click(&world, &card, "Fechar");
    no_card(&mut koema_comp, &mut loja, &world, "Aplicativo do Flathub");
    // anything that is not Flathub's is refused with the reason
    koema_comp.wait(&mut loja, Duration::from_millis(3300));
    second_start(&mut koema_comp, &mut loja, &world, &[other.display().to_string()]);
    let card = card_with(&mut koema_comp, &mut loja, &world, "Não deu para abrir o arquivo");
    assert!(has(&card, "evil.example") && has(&card, "não do Flathub"), "{}", card.dump());
    assert!(!world.config.join("store.toml").exists());
}

#[test]
fn abrir_of_an_appimage_that_the_opener_refuses_says_so_with_what_it_wrote() {
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = open("pagina-abrir-falha", &setup(&server, vec![], &ON));
    let store = kept(&world);
    let file = world_file("pagina-abrir-falha", "Bom.AppImage", &app_bytes(None));
    let info = koema_appimage::Info {
        name: "Bom".to_owned(),
        comment: None,
        categories: vec![],
        terminal: false,
        version: Some("2.0".into()),
        wm_class: None,
        icon: None,
        update_info: None,
        unread: None,
        icon_note: None,
    };
    let record = store.keep(&file, &info, "a link", None).unwrap();
    store.confirm_executable(&record.id).unwrap();
    // the opener refuses: it says why on its error output and ends with an error
    executable_file::write_executable(
        world.runtime_dir.join("bin/koema-appimage-abrir"),
        "#!/bin/sh\necho 'o arquivo não é executável' >&2\nexit 1\n".to_owned(),
    );
    go_to_the_page(&mut koema_comp, &mut loja);
    let page = koema_comp.until(&mut loja, &world.seen, "the page", |s| s.says("Bom") && s.find("button", "Abrir").is_some());
    click(&world, &page, "Abrir");
    let page = koema_comp.until(&mut loja, &world.seen, "the sentence", |s| s.says("Não deu para abrir Bom."));
    assert!(!page.says("o arquivo não é executável"), "{}", page.dump());
    click(&world, &page, "Ver o que o programa escreveu");
    koema_comp.until(&mut loja, &world.seen, "what it wrote", |s| s.says("o arquivo não é executável"));
}

#[test]
fn the_page_lists_what_is_installed_and_says_what_is_gone_changed_or_can_go_back() {
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = open("pagina", &setup(&server, vec![], &ON));
    // two apps kept by the library, as the Loja does it
    let store = kept(&world);
    let made = |name: &str| {
        let squashfs = made_up::plain_squashfs(backhand::compression::Compressor::Gzip);
        let _ = squashfs;
        let file = world_file("pagina", name, &app_bytes(None));
        let info = koema_appimage::Info {
            name: name.trim_end_matches(".AppImage").to_owned(),
            comment: None,
            categories: vec![],
            terminal: false,
            version: Some("2.0".into()),
            wm_class: None,
            icon: None,
            update_info: None,
            unread: None,
            icon_note: None,
        };
        let record = store.keep(&file, &info, "a link", None).unwrap();
        store.confirm_executable(&record.id).unwrap();
        record
    };
    let good = made("Bom.AppImage");
    let changed = made("Mudado.AppImage");
    // a changed file, and a previous version written as the library writes it
    std::fs::write(store.folder(&changed.id).join("app.AppImage"), b"changed").unwrap();
    let folder = store.folder(&good.id);
    std::fs::copy(folder.join("app.AppImage"), folder.join("app.AppImage.previous")).unwrap();
    let mut json: serde_json::Value = serde_json::from_slice(&std::fs::read(folder.join("registro.json")).unwrap()).unwrap();
    json["previous"] = serde_json::json!({
        "file": "app.AppImage.previous", "sha256": good.sha256, "size": good.size, "version": "1.0",
        "tag": null, "published": null, "asset": null
    });
    std::fs::write(folder.join("registro.json"), serde_json::to_vec(&json).unwrap()).unwrap();
    // to the page by the keyboard: the sidebar's third row
    go_to_the_page(&mut koema_comp, &mut loja);
    let page = koema_comp.until(&mut loja, &world.seen, "the page", |s| s.says("Bom") && s.says("Mudado"));
    for text in ["Colar um link", "Escolher um arquivo", "As atualizações são no Painel", "Instalados"] {
        assert!(page.says(text), "{text}: {}", page.dump());
    }
    assert!(page.find("button", "Abrir Atualizações").is_some() && page.find("text box", "Link do AppImage").is_some(), "{}", page.dump());
    assert!(has(&page, "versão 2.0 · não se atualiza: o arquivo não tem uma Origem aceita") || has(&page, "não se atualiza"), "{}", page.dump());
    assert!(has(&page, "O arquivo mudou desde que foi guardado"), "{}", page.dump());
    assert!(page.find("button", "Voltar à versão anterior").is_some(), "{}", page.dump());
    assert_eq!(page.all("button").iter().filter(|b| b.name == "Abrir").count(), 1, "a changed file must not offer Abrir: {}", page.dump());
    // Voltar à versão anterior
    click(&world, &page, "Voltar à versão anterior");
    card_with(&mut koema_comp, &mut loja, &world, "Voltar Bom à versão anterior?");
    let card = koema_comp.until(&mut loja, &world.seen, "Voltar", |s| s.named("dialog", "Voltar Bom à versão anterior?").find("button", "Voltar").is_some_and(|b| b.sensitive));
    click(&world, &card.named("dialog", "Voltar Bom à versão anterior?"), "Voltar");
    koema_comp.run_until(&mut loja, "reverted", |_| kept(&world).record(&good.id).is_ok_and(|r| r.previous.is_none() && r.version.as_deref() == Some("1.0")));
    // Remover: asks first, and the app goes with its file
    // the first "Remover" is Bom's: the list is by name
    let page = koema_comp.until(&mut loja, &world.seen, "the page again", |s| s.find("button", "Remover").is_some() && s.says("1.0") || has(s, "versão 1.0"));
    click(&world, &page, "Remover");
    card_with(&mut koema_comp, &mut loja, &world, "Remover Bom?");
    // the button of the card, not the ones of the page behind it
    let card = koema_comp.until(&mut loja, &world.seen, "Remover", |s| s.named("dialog", "Remover Bom?").find("button", "Remover").is_some_and(|b| b.sensitive));
    let card = card.named("dialog", "Remover Bom?");
    assert!(card.find("button", "Cancelar").is_some_and(|b| b.focused));
    click(&world, &card, "Remover");
    koema_comp.run_until(&mut loja, "removed", |_| !kept(&world).folder(&good.id).exists());
    assert!(kept(&world).folder(&changed.id).exists());
    only_wakes_for_a_reason(&mut koema_comp, &mut loja);
}

/// The sidebar by the keyboard: back from the search to the list, down to AppImages (third row).
fn go_to_the_page(koema_comp: &mut KoemaComp, loja: &mut Loja) {
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.chord(loja, &[SHIFT, TAB]);
    koema_comp.chord(loja, &[SHIFT, TAB]);
    koema_comp.type_key(loja, HOME);
    koema_comp.type_key(loja, DOWN);
    koema_comp.type_key(loja, DOWN);
    koema_comp.wait(loja, Duration::from_millis(500));
}

#[test]
fn turning_the_appimages_on_says_what_they_are_and_offers_the_extension_once_and_off_asks_what_stays() {
    let server = Server::start();
    let setup = Setup { browsers: vec!["firefox.desktop", "brave-browser.desktop"], ..setup(&server, vec![], &[]) };
    let (mut koema_comp, mut loja, world) = open("ligar", &setup);
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let page = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "AppImage").is_some());
    assert!(page.find("heading", "Extensão da Loja").is_none() && !page.says("Extensão da Loja"), "the extension's lines without the source: {}", page.dump());
    seen_click(&world, &page, "switch", "AppImage");
    // what an AppImage is, in plain words, and the offer
    let card = card_with(&mut koema_comp, &mut loja, &world, "AppImages ligados");
    assert!(has(&card, "Ninguém do KoemaOS o conferiu") && has(&card, "roda com o seu acesso"), "{}", card.dump());
    assert!(card.find("button", "Ver a extensão").is_some() && card.find("button", "Agora não").is_some_and(|b| b.focused), "{}", card.dump());
    click(&world, &card, "Agora não");
    let page = koema_comp.until(&mut loja, &world.seen, "the extension's lines", |s| s.says("Extensão da Loja") && s.says("Firefox") && s.says("Brave"));
    // a line per browser that has a menu entry, and nothing that does not work: not published yet
    let said = labels_with(&page, "ainda não foi publicada");
    assert_eq!(said.len(), 2, "{}", page.dump());
    assert!(said.iter().any(|s| s.contains("Firefox")) && said.iter().any(|s| s.contains("Brave")));
    assert!(!page.says("Chromium") && !page.says("Vivaldi") && !page.says("Opera"), "{}", page.dump());
    assert!(page.find("button", "Instalar a extensão no Firefox").is_none() && page.find("button", "Remover a extensão do Firefox").is_none(), "{}", page.dump());
    assert!(!noted(&world).contains("navegador"), "a browser was started");
    // never again after "Agora não": off and on again says only what they are
    seen_click(&world, &page, "switch", "AppImage");
    koema_comp.run_until(&mut loja, "off", |_| !world.config.join("store.toml").exists() || !std::fs::read_to_string(world.config.join("store.toml")).unwrap().contains("appimage = true"));
    let page = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &page, "switch", "AppImage");
    let card = card_with(&mut koema_comp, &mut loja, &world, "AppImages ligados");
    assert!(card.find("button", "Entendi").is_some() && card.find("button", "Ver a extensão").is_none(), "{}", card.dump());
    assert!(world.runtime_dir.join("home/.local/state/koema/loja-extensao-recusada").exists());
}

#[test]
fn turning_the_appimages_off_hides_the_page_and_removes_nothing_and_asks() {
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = open("desligar", &setup(&server, vec![], &ON));
    let store = kept(&world);
    let file = world_file("desligar", "Fica.AppImage", &app_bytes(None));
    let info = koema_appimage::read(&file);
    let record = store.keep(&file, &info, "a link", None).unwrap();
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let page = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "AppImage").is_some_and(|s| s.chosen));
    seen_click(&world, &page, "switch", "AppImage");
    let card = card_with(&mut koema_comp, &mut loja, &world, "AppImages desligados");
    assert!(has(&card, "continua no computador e continua abrindo pelo menu") && card.find("button", "Manter").is_some_and(|b| b.focused), "{}", card.dump());
    click(&world, &card, "Manter");
    let page = no_card(&mut koema_comp, &mut loja, &world, "AppImages desligados");
    assert!(!page.all("list item").iter().any(|row| row.name == "AppImages"), "the page is still in the sidebar: {}", page.dump());
    assert!(store.record(&record.id).is_ok(), "removed without being asked");
    // and again, answering yes
    let page = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &page, "switch", "AppImage");
    koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("button", "Entendi").is_some());
    let page = koema_comp.read(&mut loja, &world.seen);
    click(&world, &page, "Entendi");
    let page = koema_comp.until(&mut loja, &world.seen, "the page again", |s| s.find("switch", "AppImage").is_some_and(|s| s.chosen && s.sensitive));
    seen_click(&world, &page, "switch", "AppImage");
    let card = card_with(&mut koema_comp, &mut loja, &world, "AppImages desligados");
    let card = koema_comp.until(&mut loja, &world.seen, "Remover todos", |s| s.find("button", "Remover todos").is_some_and(|b| b.sensitive) && card.find("heading", "AppImages desligados").is_some());
    click(&world, &card, "Remover todos");
    koema_comp.run_until(&mut loja, "removed", |_| kept_ids(&world).is_empty());
}

#[test]
fn a_still_appimages_page_and_a_waiting_card_sleep() {
    let server = Server::start();
    server.set("/App.AppImage", Resp::ok(app_bytes(None)));
    let url = server.url(1, "/App.AppImage");
    let (mut koema_comp, mut loja, world) = open("dorme", &setup(&server, vec![address(&url)], &ON));
    let card = card_with(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
    koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    drop(card);
    only_wakes_for_a_reason(&mut koema_comp, &mut loja);
}

impl World {
    /// Whether the Fila has any entry: its row is in the sidebar only then.
    fn queue_has_tasks(&self, koema_comp: &mut KoemaComp, loja: &mut Loja) -> bool {
        koema_comp.read(loja, &self.seen).all("list item").iter().any(|row| row.name.starts_with("Fila"))
    }
}
