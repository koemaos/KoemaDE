//! The AUR in the real window, against the fake PackageKit and a local server that plays the AUR:
//! the switch and what it asks, the search group, the page with the recipe in sight, the acceptance,
//! the Fila (dependencies, isolated build, installing the files) and the removal. Made-up recipes of
//! `arch=any` only, built in the library's own sandbox. Nothing here reaches the real AUR, nor this
//! machine's PackageKit, pacman, home or configuration: the Loja runs with the test's own folders
//! and bus, and its AUR is the address `KOEMA_LOJA_AUR` names (honoured only by a test build).

use super::*;

#[allow(dead_code)]
#[path = "../../../koema-aur/tests/common/mod.rs"]
mod aurcommon;

use aurcommon::{Resp, Server, TOY_PKGBUILD, snapshot, srcinfo};
use serde_json::json;

const ONLY_TRUSTED: u64 = 1 << 1;
const SIMULATE: u64 = 1 << 2;

pub fn fake(world: &World) -> &private_packagekit::Packagekit {
    world.packagekit.as_ref().unwrap()
}

/// Where a test drives the stubs of the root helper and of the plan's `pacman` (see `with_koema_comp.rs`).
pub fn ajudante(world: &World) -> std::path::PathBuf {
    world.runtime_dir.join("aur-ajudante")
}

/// What the helper was given, one call per entry: `[sha256, path, sha256, path...]`.
pub fn helper_calls(world: &World) -> Vec<Vec<String>> {
    let text = std::fs::read_to_string(ajudante(world).join("calls")).unwrap_or_default();
    text.lines().map(|line| line.split(' ').map(str::to_owned).collect()).collect()
}

/// The helper has said `start`: pacman is running, and Cancelar is out of reach.
pub fn running(world: &World) -> bool {
    ajudante(world).join("running").exists()
}

/// The helper waits at the password window (a test holds it with `hold_password`).
pub fn waiting(world: &World) -> bool {
    ajudante(world).join("waiting").exists()
}

pub fn hold_password(world: &World) {
    std::fs::write(ajudante(world).join("hold-password"), "").unwrap();
}

pub fn let_password_go(world: &World) {
    let _ = std::fs::remove_file(ajudante(world).join("hold-password"));
}

/// pacman finishes: the helper ends well, and PackageKit then lists `names` as installed.
pub fn release(world: &World, names: &[&str]) {
    for name in names {
        // as the real PackageKit says it: installed, with no word of where it came from
        let package = private_packagekit::Package { id: format!("{name};1-1;any;installed"), summary: format!("The {name} package"), size: Some(1_000), info: 1 };
        fake(world).script.lock().unwrap().packages.push(package);
    }
    std::fs::write(ajudante(world).join("release"), "").unwrap();
}

/// The fake system: the default packages, the build tools installed, and `libaurfoo` in a repository.
pub fn packages(tools: bool) -> Vec<private_packagekit::Package> {
    use private_packagekit::Package;
    let mut list = default_packages();
    list.push(Package::listed("base-devel", "1-1", 5_000_000, tools));
    list.push(Package::listed("passt", "1-1", 1_000_000, tools));
    list.push(Package::listed("libaurfoo", "1.0-1", 2_000_000, false));
    list.push(Package::listed("coreutils", "9.0-1", 9_000_000, false));
    list
}

/// What a package says of itself to the AUR's interface.
pub fn pkg(name: &str, base: &str, version: &str, maintainer: serde_json::Value, modified: i64) -> serde_json::Value {
    json!({"Name": name, "PackageBase": base, "Version": version, "Description": "a made-up package",
        "NumVotes": 42, "Popularity": 1.5, "Maintainer": maintainer, "OutOfDate": null,
        "FirstSubmitted": 1_000_000_000, "LastModified": modified, "URLPath": "/x"})
}

/// A package of the made-up AUR: its info, its search and its recipe (a PKGBUILD and its `.SRCINFO`).
pub fn serve(server: &Server, name: &str, pkgbuild: &str, extra: &str) {
    let (version, maintainer) = ("1-1", json!("someone"));
    let one = json!({"version": 5, "type": "multiinfo", "resultcount": 1, "results": [pkg(name, name, version, maintainer.clone(), 1_700_000_000)]});
    server.set(&format!("/rpc/v5/info?arg%5B%5D={name}"), Resp::json(one));
    let found = json!({"version": 5, "type": "search", "resultcount": 1, "results": [pkg(name, name, version, maintainer, 1_700_000_000)]});
    server.set(&format!("/rpc/v5/search/{name}?by=name-desc"), Resp::json(found));
    serve_recipe(server, name, pkgbuild, extra);
}

pub fn serve_recipe(server: &Server, name: &str, pkgbuild: &str, extra: &str) {
    let files = [("PKGBUILD", pkgbuild.to_owned()), (".SRCINFO", srcinfo(name, "1-1", extra))];
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
    server.set(&format!("/cgit/aur.git/snapshot/{name}.tar.gz"), Resp::ok(snapshot(name, &files)));
}

/// A harmless PKGBUILD that builds a package called `name` of nothing.
pub fn toy(name: &str, extra: &str, functions: &str) -> String {
    let base = TOY_PKGBUILD.replace("pkgname=toy", &format!("pkgname={name}")).replace("/usr/bin/toy", &format!("/usr/bin/{name}"));
    format!("{base}{extra}\n{functions}\n")
}

/// What pacman says of a name to the user: these are in a repository, nothing else is (the machine's
/// own databases are never asked).
fn pacman_of_the_tests() -> String {
    static PATH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("pacman-dos-testes-{}", std::process::id()));
        std::fs::write(&path, "#!/bin/sh\ncase \"$3\" in bash|coreutils|libaurfoo|htop|git) exit 0;; esac\nexit 1\n").unwrap();
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        path.display().to_string()
    })
    .clone()
}

/// A made-up `pacman` and `pacman-conf` with sync databases, in a folder of their own: the Loja asks
/// them (never the machine's) which dependencies the installed packages satisfy (`-T`) and which
/// repository packages answer the others (`-Sp`, and `extra.db`). What the packages `list` say is
/// installed satisfies; the others are in `extra`, and `provides` says which names they provide (the
/// first is pacman's pick). Every call is logged in `log`. Returns the environment that names it.
pub fn pacman_dir(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("pacman-{name}-{}", std::process::id()))
}

pub fn pacman_env(name: &str, list: &[private_packagekit::Package], provides: &[(&str, &[&str])]) -> Vec<(&'static str, String)> {
    use std::os::unix::fs::PermissionsExt;
    let dir = pacman_dir(name);
    let stage = dir.join("stage");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sync")).unwrap();
    let (mut installed, mut names, mut picks) = (String::new(), String::new(), String::new());
    for package in list {
        let pkg = package.id.split(';').next().unwrap().to_owned();
        let gives: Vec<&str> = provides.iter().filter(|(_, who)| who.contains(&pkg.as_str())).map(|(what, _)| *what).collect();
        if package.info == 1 {
            installed += &format!("{pkg}\n{}", gives.iter().map(|g| format!("{g}\n")).collect::<String>());
            continue;
        }
        names += &format!("{pkg}\n");
        let desc = format!("%NAME%\n{pkg}\n\n%VERSION%\n1-1\n\n%PROVIDES%\n{}\n", gives.iter().map(|g| format!("{g}=27")).collect::<Vec<_>>().join("\n"));
        std::fs::create_dir_all(stage.join(format!("{pkg}-1-1"))).unwrap();
        std::fs::write(stage.join(format!("{pkg}-1-1/desc")), desc).unwrap();
    }
    for (what, who) in provides {
        picks += &format!("{what} {}\n", who[0]);
    }
    for (file, text) in [("installed", installed), ("names", names), ("picks", picks)] {
        std::fs::write(dir.join(file), text).unwrap();
    }
    std::fs::create_dir_all(&stage).unwrap();
    let packed = std::process::Command::new("tar").args(["--sort=name", "-czf"]).arg(dir.join("sync/extra.db")).arg("-C").arg(&stage).arg(".").status().unwrap();
    assert!(packed.success());
    let script = "#!/bin/sh\nd=$(dirname \"$0\")\necho \"$@\" >> \"$d/log\"\ncase \"$1\" in\n-T) shift; [ \"$1\" = -- ] && shift; rc=0\n  for a in \"$@\"; do n=${a%%[<>=]*}; grep -qx -- \"$n\" \"$d/installed\" || { echo \"$a\"; rc=127; }; done; exit $rc;;\n-Sp) for a in \"$@\"; do :; done; n=${a%%[<>=]*}\n  p=$(grep \"^$n \" \"$d/picks\" | cut -d' ' -f2); [ -n \"$p\" ] && { echo \"$p\"; exit 0; }\n  grep -qx -- \"$n\" \"$d/names\" && { echo \"$n\"; exit 0; }; exit 1;;\n--repo-list) echo extra; exit 0;;\nesac\nexit 1\n";
    for program in ["pacman", "pacman-conf"] {
        std::fs::write(dir.join(program), script).unwrap();
        std::fs::set_permissions(dir.join(program), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    vec![("KOEMA_LOJA_PACMAN_DIR", dir.display().to_string()), ("KOEMA_LOJA_PACMAN_SYNC", dir.join("sync").display().to_string())]
}

pub fn setup(server: &Server) -> Setup {
    let list = packages(true);
    let mut extra_env = vec![("KOEMA_LOJA_AUR", server.host(1)), ("KOEMA_PACMAN", pacman_of_the_tests())];
    // one for all the tests of the process: they run in parallel
    static DEFAULT: std::sync::OnceLock<Vec<(&'static str, String)>> = std::sync::OnceLock::new();
    extra_env.extend(DEFAULT.get_or_init(|| pacman_env("padrao", &list, &[])).clone());
    Setup { files: vec![("store.toml", "[sources]\naur = true\n")], extra_env, packages: Some(list), ..Setup::default() }
}

/// Types `query` in the search and waits for the AUR's group.
pub fn search(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, query: &str) {
    koema_comp.chord(loja, &[CTRL, F]);
    // what was typed before goes: Ctrl+A is "A" of evdev (30)
    koema_comp.chord(loja, &[CTRL, 30]);
    koema_comp.type_text(loja, query);
    koema_comp.until(loja, &world.seen, "the AUR's group", |s| s.find("heading", "Do AUR").is_some() || s.says("Do AUR"));
}

pub fn has(screen: &seen::Screen, part: &str) -> bool {
    screen.nodes().iter().any(|n| n.name.contains(part))
}

/// Presses the button `name` with the keyboard: Tab until it has it, then Enter.
pub fn press(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, name: &str) {
    for _ in 0..60 {
        let screen = koema_comp.read(loja, &world.seen);
        if screen.find("button", name).is_some_and(|button| button.focused) {
            koema_comp.type_key(loja, ENTER);
            return;
        }
        koema_comp.type_key(loja, TAB);
    }
    panic!("the keyboard never reached {name}");
}

pub fn click(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, role: &str, name: &str) {
    let screen = koema_comp.until(loja, &world.seen, &format!("{role} {name}"), |s| s.find(role, name).is_some_and(|n| n.sensitive));
    seen_click(world, &screen, role, name);
}

#[test]
fn with_the_source_off_nothing_of_the_aur_is_asked_and_no_group_is_shown() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", ""), "");
    let off = Setup { files: vec![], ..setup(&server) };
    let (mut koema_comp, mut loja, world) = open("aur-desligado", &off);
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the results", |s| has(s, "Resultados para"));
    // longer than the AUR's idle time and the other packages' delay
    koema_comp.wait(&mut loja, Duration::from_millis(1500));
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(!has(&page, "Do AUR"), "{}", page.dump());
    assert!(server.hits().is_empty(), "the AUR was asked with the source off: {:?}", server.hits());
    // its page, if somebody got there, says it is off and asks nothing either
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let settings = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "AUR").is_some());
    assert!(!settings.find("switch", "AUR").unwrap().chosen);
    assert!(server.hits().is_empty());
}

#[test]
fn turning_the_aur_on_says_what_it_is_asks_with_cancelar_first_and_counts_as_on_only_after_the_tools() {
    let server = Server::start();
    let tools = Setup { files: vec![], packages: Some(packages(false)), ..setup(&server) };
    let (mut koema_comp, mut loja, world) = open("aur-ligar", &tools);
    let store = world.config.join("store.toml");
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let page = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "AUR").is_some());
    seen_click(&world, &page, "switch", "AUR");
    let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| s.find("button", "Ligar o AUR").is_some());
    for part in ["qualquer pessoa pode enviar", "Ninguém do KoemaOS nem do Arch Linux", "senha de administrador", "demora mais", "vai para o site aur.archlinux.org", "base-devel, passt"] {
        assert!(has(&page, part), "{part}: {}", page.dump());
    }
    // the size is the simulation's: 5 MB + 1 MB of the fake, in 2 packages
    koema_comp.until(&mut loja, &world.seen, "the size", |s| has(s, "2 pacotes") && s.find("button", "Ligar o AUR").is_some_and(|b| b.sensitive));
    // Cancelar is where the keyboard is, and says no
    let page = koema_comp.read(&mut loja, &world.seen);
    assert!(page.find("button", "Cancelar").unwrap().focused);
    // the question is one dialog for a screen reader: the first sentence is its name, the rest
    // (with the size, once it is known) its description, and none of it is said twice
    let dialog = page.all("dialog").into_iter().find(|node| node.name.contains("qualquer pessoa pode enviar")).unwrap_or_else(|| panic!("{}", page.dump()));
    let said = world.seen.description(dialog);
    for part in ["senha de administrador", "demora mais", "vai para o site aur.archlinux.org", "2 pacotes"] {
        assert!(said.contains(part) && !dialog.name.contains(part), "{part}: {said}");
    }
    assert!(!store.exists() || !std::fs::read_to_string(&store).unwrap().contains("aur = true"));
    koema_comp.until(&mut loja, &world.seen, "the switch waits, off", |s| s.find("switch", "AUR").is_some_and(|s| !s.chosen));
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "the question closed", |s| s.find("button", "Ligar o AUR").is_none());
    // only the simulation that said the size
    assert!(fake(&world).asked_of("InstallPackages").iter().all(|c| c.flags & SIMULATE != 0 && c.flags & ONLY_TRUSTED != 0));
    // yes: the tools go through the Fila, trusted, and only then is the source on
    let page = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &page, "switch", "AUR");
    click(&mut koema_comp, &mut loja, &world, "button", "Ligar o AUR");
    koema_comp.run_until(&mut loja, "the tools install", |_| fake(&world).updating());
    let calls = fake(&world).asked_of("InstallPackages");
    assert!(calls.iter().all(|c| c.flags & ONLY_TRUSTED != 0), "{calls:?}");
    assert!(calls.iter().any(|c| c.flags & SIMULATE == 0), "{calls:?}");
    assert!(calls.last().unwrap().ids.iter().any(|id| id.starts_with("base-devel;")) && calls.last().unwrap().ids.iter().any(|id| id.starts_with("passt;")));
    assert!(!store.exists() || !std::fs::read_to_string(&store).unwrap().contains("aur = true"), "on before the tools");
    fake(&world).finish();
    koema_comp.run_until(&mut loja, "the source is on", |_| std::fs::read_to_string(&store).is_ok_and(|t| t.contains("aur = true")));
    let page = koema_comp.until(&mut loja, &world.seen, "the switch is on", |s| s.find("switch", "AUR").is_some_and(|s| s.chosen));
    // turning it off removes nothing and says what stays
    seen_click(&world, &page, "switch", "AUR");
    let page = koema_comp.until(&mut loja, &world.seen, "what stays", |s| has(s, "Nada foi removido"));
    assert!(has(&page, "continuam no computador"), "{}", page.dump());
    koema_comp.run_until(&mut loja, "off", |_| std::fs::read_to_string(&store).is_ok_and(|t| !t.contains("aur =")));
    assert!(fake(&world).asked_of("RemovePackages").is_empty());
}

#[test]
fn in_the_live_session_the_aur_does_not_install_the_tools() {
    let server = Server::start();
    let live = std::env::temp_dir();
    let tools = Setup {
        files: vec![],
        packages: Some(packages(false)),
        extra_env: vec![("KOEMA_LOJA_AUR", server.host(1)), ("KOEMA_LIVE_SESSION", live.display().to_string())],
        ..setup(&server)
    };
    let (mut koema_comp, mut loja, world) = open("aur-ao-vivo", &tools);
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let page = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "AUR").is_some());
    seen_click(&world, &page, "switch", "AUR");
    let page = koema_comp.until(&mut loja, &world.seen, "the live session said", |s| has(s, "sessão ao vivo"));
    assert!(page.find("button", "Ligar o AUR").is_none(), "{}", page.dump());
    assert!(fake(&world).asked().iter().all(|c| c.method != "InstallPackages"));
    assert!(!world.config.join("store.toml").exists());
}

#[test]
fn the_search_asks_the_aur_when_the_typing_stops_and_only_for_the_last_text() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-busca", &setup(&server));
    search(&mut koema_comp, &mut loja, &world, "toyaur");
    let page = koema_comp.until(&mut loja, &world.seen, "the row", |s| s.all("list item").iter().any(|n| n.name == "toyaur"));
    assert!(has(&page, "a made-up package"), "{}", page.dump());
    // the whole word was typed key by key: only the last text was asked
    let hits = server.hits();
    assert!(hits.iter().all(|h| h.starts_with("/rpc/v5/search/toyaur")), "{hits:?}");
    assert_eq!(hits.len(), 1, "{hits:?}");
    // a failure is one quiet line, and the other results are not in the way
    koema_comp.chord(&mut loja, &[CTRL, F]);
    for _ in 0..6 {
        koema_comp.type_key(&mut loja, BACKSPACE);
    }
    server.set("/rpc/v5/search/cantiga?by=name-desc", Resp::status(500));
    koema_comp.type_text(&mut loja, "cantiga");
    let page = koema_comp.until(&mut loja, &world.seen, "the quiet line", |s| has(s, "Não consegui procurar no AUR"));
    assert!(page.all("list item").iter().any(|n| n.name.starts_with("Cantiga")), "{}", page.dump());
}

/// Opens the page of the AUR package `name` from the search.
pub fn open_page(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, name: &str) -> seen::Screen {
    search(koema_comp, loja, world, name);
    koema_comp.until(loja, &world.seen, "the row", |s| s.all("list item").iter().any(|n| n.name == name));
    // the keyboard: out of the search into the page, to the row, and Enter
    koema_comp.type_key(loja, DOWN);
    for _ in 0..40 {
        if koema_comp.read(loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name == name) {
            break;
        }
        koema_comp.type_key(loja, TAB);
    }
    koema_comp.type_key(loja, ENTER);
    koema_comp.until(loja, &world.seen, "the page", |s| s.find("heading", name).is_some() && s.find("button", "Voltar").is_some())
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

fn record_of(world: &World, base: &str) -> std::path::PathBuf {
    world.runtime_dir.join("data/koema/aur").join(base)
}

fn work_of(world: &World) -> std::path::PathBuf {
    world.runtime_dir.join("cache/koema/aur-work")
}

/// What is left of builds: the private folders, which must be none once a request is over.
fn leftovers(world: &World) -> Vec<String> {
    std::fs::read_dir(work_of(world))
        .map(|dir| dir.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n != ".lock").collect())
        .unwrap_or_default()
}

/// The text of the file `name` of the page shown.
fn file_text(world: &World, screen: &seen::Screen, name: &str) -> String {
    world.seen.text(screen.find("text box", &format!("Arquivo {name}")).unwrap_or_else(|| panic!("{name}: {}", screen.dump())))
}

/// The title of the window of the recipe.
pub const WINDOW: &str = "Receita da comunidade (AUR)";

/// The page's own button is there and within reach: the page is ready to be read.
pub fn ready(screen: &seen::Screen) -> bool {
    screen.find("button", "Instalar").is_some_and(|b| b.sensitive)
}

/// What is inside the window of the recipe (nothing, while it is not up).
pub fn window_of(screen: &seen::Screen) -> seen::Screen {
    screen.named("dialog", WINDOW)
}

/// The page's button `button` opens the window; its yes is out of reach for a moment, which passes.
/// The page of a package that is installed here: Remover is there.
pub fn installed_here(screen: &seen::Screen) -> bool {
    screen.find("button", "Remover").is_some()
}

pub fn open_window(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, button: &str) -> seen::Screen {
    click(koema_comp, loja, world, "button", button);
    koema_comp.until(loja, &world.seen, "the window", |s| s.find("dialog", WINDOW).is_some());
    koema_comp.wait(loja, Duration::from_millis(900));
    koema_comp.read(loja, &world.seen)
}

/// The yes of the window (`Instalar` or `Atualizar`).
pub fn say_yes(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, yes: &str) {
    let screen = koema_comp.until(loja, &world.seen, "the yes", |s| window_of(s).find("button", yes).is_some_and(|b| b.sensitive));
    seen_click(world, &window_of(&screen), "button", yes);
}

fn accept(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World) {
    open_window(koema_comp, loja, world, "Instalar");
    say_yes(koema_comp, loja, world, "Instalar");
}

#[test]
fn the_page_has_the_button_at_the_top_and_the_window_shows_the_recipe_as_plain_text_with_the_marks_the_findings_and_the_caveat() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "# hidden: \u{202E}x\u{200b}y\n", ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-pagina", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    let page = koema_comp.until(&mut loja, &world.seen, "the button", ready);
    for part in ["Mantenedor", "someone", "Votos", "42", "Última mudança", "AUR, receita da comunidade", "1-1"] {
        assert!(has(&page, part), "{part}: {}", page.dump());
    }
    // the recipe is not on the page: the button is, at the top, before what the AUR says
    assert!(page.find("text box", "Arquivo PKGBUILD").is_none() && !has(&page, "A leitura achou") && !has(&page, "Os arquivos da receita"), "{}", page.dump());
    let at = |role: &str, name: &str| page.nodes().iter().position(|n| n.role == role && n.name == name).unwrap_or_else(|| panic!("{name}: {}", page.dump()));
    assert!(at("heading", "toyaur") < at("button", "Instalar") && at("button", "Instalar") < at("label", "O que o AUR diz"), "{}", page.dump());
    // one window: its sentence, the reading's result with the caveat, the link to the recipe, the two buttons
    let page = open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    let window = window_of(&page);
    for part in ["Ao aceitar, você diz", "A leitura achou", "Não ver nada não quer dizer que a receita seja segura"] {
        assert!(has(&window, part), "{part}: {}", page.dump());
    }
    for button in ["Ver a receita", "Cancelar", "Instalar"] {
        assert!(window.find("button", button).is_some(), "{button}: {}", page.dump());
    }
    // the files wait behind "Ver a receita"
    assert!(page.find("text box", "Arquivo PKGBUILD").is_none(), "{}", page.dump());
    // a screen reader enters a finding and hears its severity and title, then the explanation
    let groups: Vec<_> = window.all("panel").into_iter().chain(window.all("grouping")).chain(window.all("group")).filter(|g| g.name.starts_with("Perigo: ") || g.name.starts_with("Atenção: ") || g.name.starts_with("Aviso: ")).collect();
    assert!(!groups.is_empty(), "{}", page.dump());
    for group in &groups {
        assert!(!world.seen.description(group).is_empty(), "{}", group.name);
    }
    // each finding leads to its line: the recipe opens and the file's text has the keyboard
    let go = window.all("button").into_iter().find(|b| b.name.starts_with("Ver a linha")).unwrap_or_else(|| panic!("{}", page.dump()));
    world.seen.click(go);
    let page = koema_comp.until(&mut loja, &world.seen, "the line", |s| s.find("text box", "Arquivo PKGBUILD").is_some_and(|t| t.focused));
    // the hidden characters are marks, never characters
    let text = file_text(&world, &page, "PKGBUILD");
    assert!(text.contains("pkgname=toyaur") && text.contains("⟨U+202E⟩") && text.contains("⟨U+200B⟩"), "{text}");
    assert!(!text.contains('\u{202E}') && !text.contains('\u{200b}'));
    // nothing was accepted by looking, and the AUR was asked only for this page's package
    assert!(!record_of(&world, "toyaur").exists());
    assert!(server.hits().iter().all(|h| h.contains("toyaur")), "{:?}", server.hits());
}

#[test]
fn cancelar_in_the_window_touches_nothing_and_the_keyboard_goes_back_to_the_button() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-janela-cancelar", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the button", ready);
    // by the button: the keyboard starts on Cancelar, and Enter on it closes
    let page = open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    assert!(window_of(&page).find("button", "Cancelar").is_some_and(|b| b.focused), "{}", page.dump());
    // a clean recipe: the reading says it found nothing, and the files are still behind the link
    assert!(has(&window_of(&page), "A leitura não achou nada") && !has(&window_of(&page), "Ver a linha"), "{}", page.dump());
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "closed", |s| s.find("dialog", WINDOW).is_none());
    // the focus is where it was: on the page's button
    assert!(page.find("button", "Instalar").is_some_and(|b| b.focused), "{}", page.dump());
    // by Esc
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "closed by Esc", |s| s.find("dialog", WINDOW).is_none());
    // nothing was accepted, built, asked of the system or left behind
    assert!(!record_of(&world, "toyaur").exists());
    assert!(real_calls(&world).is_empty() && helper_calls(&world).is_empty() && leftovers(&world).is_empty());
    assert!(fake(&world).asked().iter().all(|c| c.method != "InstallFiles" && c.method != "InstallPackages"));
}

#[test]
fn a_recipe_that_changes_while_it_is_read_is_shown_again_and_nothing_is_accepted() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-mudou", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the button", ready);
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    // somebody pushes a new recipe while the person reads
    serve_recipe(&server, "toyaur", &toy("toyaur", "# a line that was not here\n", ""), "");
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    // the window comes back with the new recipe and says so
    let page = koema_comp.until(&mut loja, &world.seen, "the new one", |s| has(&window_of(s), "A receita mudou enquanto você lia"));
    assert!(window_of(&page).find("button", "Ver a receita").is_some(), "{}", page.dump());
    world.seen.click(window_of(&page).find("button", "Ver a receita").unwrap());
    let page = koema_comp.until(&mut loja, &world.seen, "files", |s| s.find("text box", "Arquivo PKGBUILD").is_some());
    assert!(file_text(&world, &page, "PKGBUILD").contains("a line that was not here"), "{}", page.dump());
    assert!(!record_of(&world, "toyaur").exists(), "nothing is accepted that was not seen");
    assert!(fake(&world).asked().iter().all(|c| c.method != "InstallFiles" && c.method != "InstallPackages"));
    assert!(leftovers(&world).is_empty());
}

#[test]
fn what_was_accepted_is_what_is_built_and_installed_and_the_build_leaves_nothing_behind() {
    let server = Server::start();
    let pkgbuild = toy("toyaur", "", "");
    serve(&server, "toyaur", &pkgbuild, "");
    let (mut koema_comp, mut loja, world) = open("aur-instalar", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the review", ready);
    accept(&mut koema_comp, &mut loja, &world);
    // the real call for the file, after the simulation: the password is asked now
    koema_comp.run_until(&mut loja, "the files are installing", |_| running(&world));
    // pacman runs: Cancelar is out of reach, and the line says what is being done
    let page = koema_comp.until(&mut loja, &world.seen, "the Fila's line", |s| has(s, "Ver o que a montagem escreveu") && has(s, "Instalando o pacote"));
    assert!(has(&page, "AUR") && page.find("button", "Cancelar").is_none_or(|b| !b.sensitive), "{}", page.dump());
    // the helper got the hash and the path of the file the build left, and nothing else
    let calls = helper_calls(&world);
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].len(), 2, "{calls:?}");
    let file = calls[0][1].clone();
    assert!(file.contains("/aur-work/") && file.ends_with("/out/toyaur-1-1-any.pkg.tar.xz"), "{file}");
    assert_eq!(calls[0][0], koema_aur::recipe::sha256(&std::fs::read(&file).unwrap()));
    // what is on disk now is the record of exactly the recipe that was served and shown
    let seen_recipe = aurcommon::recipe("toyaur", &[("PKGBUILD", &pkgbuild), (".SRCINFO", &srcinfo("toyaur", "1-1", ""))]);
    let record = std::fs::read_to_string(record_of(&world, "toyaur").join("record.json")).unwrap();
    assert!(record.contains(&seen_recipe.digest), "{record}");
    // accepted is not installed: until the files are in, the record is not the package's
    assert!(record.contains("\"installed\": false"), "{record}");
    assert_eq!(std::fs::read_to_string(record_of(&world, "toyaur").join("recipe/PKGBUILD")).unwrap(), pkgbuild);
    // PackageKit installed nothing: the file went by the helper alone
    assert!(real_calls(&world).is_empty());
    release(&world, &["toyaur"]);
    // the page now says it is installed, with Remover
    koema_comp.until(&mut loja, &world.seen, "installed", installed_here);
    // the Fila says how it ended, and names no folder of the build
    open_the_fila(&mut koema_comp, &mut loja, &world);
    let page = koema_comp.until(&mut loja, &world.seen, "done", |s| has(s, "toyaur foi instalado"));
    assert!(!has(&page, "aur-work"), "{}", page.dump());
    assert!(!std::path::Path::new(&file).exists(), "the built file stayed behind");
    let record = std::fs::read_to_string(record_of(&world, "toyaur").join("record.json")).unwrap();
    assert!(record.contains("\"installed\": true"), "{record}");
    assert!(leftovers(&world).is_empty(), "{:?}", leftovers(&world));
}

#[test]
fn updates_that_wait_hold_what_was_built_and_it_goes_on_by_itself_when_they_are_done() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-espera", &setup(&server));
    // the system has an update waiting, and the plan of the file says it would need it
    fake(&world).change_updates(vec![private_packagekit::Package::new("cantiga", "2.0-1", None)]);
    std::fs::write(ajudante(&world).join("plan-extra"), "cantiga 2.0-1\n").unwrap();
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the review", ready);
    accept(&mut koema_comp, &mut loja, &world);
    koema_comp.until(&mut loja, &world.seen, "the wait", |s| has(s, "Há 1 atualização do sistema") && s.find("button", "Abrir Atualizações").is_some());
    assert!(real_calls(&world).is_empty() && helper_calls(&world).is_empty());
    let built = leftovers(&world);
    assert!(!built.is_empty(), "what was built waits too");
    // done in the Painel: the same file goes on, with no second build
    std::fs::remove_file(ajudante(&world).join("plan-extra")).unwrap();
    fake(&world).change_updates(Vec::new());
    koema_comp.run_until(&mut loja, "the file installs", |_| running(&world));
    assert_eq!(leftovers(&world), built);
    assert_eq!(helper_calls(&world).len(), 1);
    release(&world, &["toyaur"]);
    koema_comp.until(&mut loja, &world.seen, "installed", installed_here);
    assert!(leftovers(&world).is_empty(), "{:?}", leftovers(&world));
}

#[test]
fn a_package_that_would_take_an_installed_one_away_is_refused_and_what_came_before_it_is_said() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "makedepends=(coreutils)\nconflicts=(cantiga)\n", ""), "\tmakedepends = coreutils\n\tconflicts = cantiga");
    let (mut koema_comp, mut loja, world) = open("aur-recusa", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the review", |s| ready(s) && has(s, "vai instalar antes: coreutils"));
    accept(&mut koema_comp, &mut loja, &world);
    koema_comp.run_until(&mut loja, "the repository package installs", |_| fake(&world).updating());
    fake(&world).finish();
    let page = koema_comp.until(&mut loja, &world.seen, "the refusal", |s| has(s, "toyaur diz que não convive com cantiga"));
    assert!(has(&page, "O pacote não foi instalado") && has(&page, "O que veio antes ficou instalado: coreutils."), "{}", page.dump());
    assert_eq!(real_calls(&world), ["InstallPackages"]);
    assert!(leftovers(&world).is_empty(), "{:?}", leftovers(&world));
    // a refused build never shows as installed from the recipe ...
    let record = std::fs::read_to_string(record_of(&world, "toyaur").join("record.json")).unwrap();
    assert!(record.contains("\"installed\": false"), "{record}");
    // ... and the request has ended: the button is back without closing its line
    let page = koema_comp.until(&mut loja, &world.seen, "the button again", ready);
    assert!(has(&page, "toyaur diz que não convive com cantiga"), "the line stays: {}", page.dump());
}

#[test]
fn a_recipe_that_needs_the_internet_to_build_has_it_only_after_a_yes() {
    let server = Server::start();
    // the build works only where there is a network interface besides the loopback
    serve(&server, "toyaur", &toy("toyaur", "", "build() { tail -n +3 /proc/net/dev | grep -qv ' lo:' || { echo 'curl: (6) Could not resolve host: example.org'; false; }; }"), "");
    let (mut koema_comp, mut loja, world) = open("aur-internet", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the review", ready);
    accept(&mut koema_comp, &mut loja, &world);
    koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "A montagem de toyaur não deu certo sem internet"));
    assert!(helper_calls(&world).is_empty() && leftovers(&world).is_empty());
    click(&mut koema_comp, &mut loja, &world, "button", "Montar com internet");
    koema_comp.run_until(&mut loja, "the file installs", |_| running(&world));
    release(&world, &["toyaur"]);
    koema_comp.until(&mut loja, &world.seen, "installed", installed_here);
}

#[test]
fn cancelar_works_in_each_step_and_nothing_stays_behind() {
    // (what the recipe does, what the line says while it does it)
    let cases = [
        ("prepare", "prepare() { sleep 300; }", "Baixando e preparando os arquivos"),
        ("build", "build() { sleep 300; }", "Montando toyaur neste computador"),
        ("install", "", "Esperando a senha de administrador"),
        // the password was given and the files are being checked: no signal of ours reaches root's process
        ("checking", "", "Esperando a senha de administrador"),
    ];
    for (step, function, doing) in cases {
        let server = Server::start();
        serve(&server, "toyaur", &toy("toyaur", "", function), "");
        let (mut koema_comp, mut loja, world) = open(&format!("aur-cancelar-{step}"), &setup(&server));
        open_page(&mut koema_comp, &mut loja, &world, "toyaur");
        koema_comp.until(&mut loja, &world.seen, "the review", ready);
        let asks = ["install", "checking"].contains(&step);
        if asks {
            hold_password(&world);
        }
        if step == "checking" {
            std::fs::write(ajudante(&world).join("deaf"), "").unwrap();
        }
        accept(&mut koema_comp, &mut loja, &world);
        koema_comp.until(&mut loja, &world.seen, doing, |s| has(s, doing) && s.find("button", "Cancelar").is_some_and(|b| b.sensitive));
        if asks {
            koema_comp.run_until(&mut loja, "the helper waits for the password", |_| waiting(&world));
        }
        click(&mut koema_comp, &mut loja, &world, "button", "Cancelar");
        if step == "checking" {
            koema_comp.wait(&mut loja, Duration::from_millis(300));
            assert!(waiting(&world), "the helper is deaf: it is still there");
            let_password_go(&world);
        }
        let page = koema_comp.until(&mut loja, &world.seen, "cancelled", |s| s.find("button", "Instalar").is_some() || has(s, "Foi cancelado"));
        koema_comp.wait(&mut loja, Duration::from_millis(500));
        assert!(!has(&page, "foi instalado"), "{step}: {}", page.dump());
        assert!(leftovers(&world).is_empty(), "{step}: {:?}", leftovers(&world));
        // what was built stays out of the system: nothing is installed
        assert!(!fake(&world).script.lock().unwrap().packages.iter().any(|p| p.id.starts_with("toyaur;") && p.info == 1), "{step}");
        // the password window was asked for in the last two steps only, and pacman never ran
        assert_eq!(helper_calls(&world).len(), usize::from(asks), "{step}");
        assert!(!running(&world), "{step}");
        // no process of the build is left running
        assert!(!std::fs::read_dir("/proc").unwrap().flatten().any(|e| std::fs::read(e.path().join("cmdline"))
            .is_ok_and(|c| String::from_utf8_lossy(&c).contains("sleep\0300"))), "{step}: a build process is still running");
    }
}

/// Closes the window (Alt+F4) and waits until the Loja has none.
fn close_window(koema_comp: &mut KoemaComp, loja: &mut Loja) {
    koema_comp.chord(loja, &[ALT, F4]);
    koema_comp.run_until(loja, "the window closes", |k| !k.a_window_has_the_keyboard());
}

#[test]
fn closing_the_window_in_the_middle_of_a_build_lets_the_request_end_and_say_so() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", "build() { sleep 3; }"), "");
    let (mut koema_comp, mut loja, world) = open("aur-fechar", &Setup { session: true, ..setup(&server) });
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the review", ready);
    accept(&mut koema_comp, &mut loja, &world);
    koema_comp.until(&mut loja, &world.seen, "building", |s| has(s, "Montando toyaur") || has(s, "Baixando e preparando"));
    close_window(&mut koema_comp, &mut loja);
    // it lives on, builds, and asks the system for the password with nobody looking
    koema_comp.run_until(&mut loja, "the files are installing", |_| running(&world));
    assert_eq!(loja.ended, None);
    release(&world, &["toyaur"]);
    let notifications = world.notifications.as_ref().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while loja.ended.is_none() {
        koema_comp.turn(&mut loja);
        assert!(Instant::now() < deadline, "the Loja did not end: {:?}", notifications.shown());
        thread::sleep(Duration::from_millis(5));
    }
    assert!(notifications.shown().iter().any(|(title, body)| title == "toyaur" && body.starts_with("toyaur foi instalado")), "{:?}", notifications.shown());
    assert!(leftovers(&world).is_empty());
}

#[test]
fn a_hostile_recipe_is_plain_text_and_a_huge_one_does_not_freeze_the_window() {
    let server = Server::start();
    // markup in the recipe's own words and in a file's name, a 1.9 MB file of one line, hidden characters
    let pkgbuild = toy("toyaur", "# <b>bold</b> &amp; <span foreground=\"red\">red</span> \u{202E}\u{200b}\u{0}end\n", "");
    let huge = "A".repeat(1_900_000);
    let files = [("PKGBUILD", pkgbuild.as_str()), (".SRCINFO", &srcinfo("toyaur", "1-1", "")), ("a<b>b.patch", "x"), ("huge.patch", huge.as_str())];
    let info = json!({"version": 5, "type": "multiinfo", "resultcount": 1, "results": [pkg("toyaur", "toyaur", "1-1", json!("<i>mallory</i>"), 1_700_000_000)]});
    server.set("/rpc/v5/info?arg%5B%5D=toyaur", Resp::json(info));
    server.set("/rpc/v5/search/toyaur?by=name-desc", Resp::json(json!({"version": 5, "type": "search", "resultcount": 1, "results": [pkg("toyaur", "toyaur", "1-1", json!("<i>mallory</i>"), 1_700_000_000)]})));
    server.set("/cgit/aur.git/snapshot/toyaur.tar.gz", Resp::ok(snapshot("toyaur", &files)));
    let (mut koema_comp, mut loja, world) = open("aur-hostil", &setup(&server));
    let started = Instant::now();
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    let page = koema_comp.until(&mut loja, &world.seen, "the review", ready);
    assert!(started.elapsed() < Duration::from_secs(30), "the page took {:?}", started.elapsed());
    // the markup is text everywhere: the maintainer, the file's name, the comment
    assert!(has(&page, "<i>mallory</i>"), "{}", page.dump());
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    world.seen.click(window_of(&koema_comp.read(&mut loja, &world.seen)).find("button", "Ver a receita").unwrap());
    let page = koema_comp.until(&mut loja, &world.seen, "the files", |s| s.find("text box", "Arquivo PKGBUILD").is_some());
    assert!(page.all("button").iter().any(|b| b.name.starts_with("a<b>b.patch")), "{}", page.dump());
    let text = file_text(&world, &page, "PKGBUILD");
    assert!(text.contains("<b>bold</b> &amp; <span foreground=\"red\">red</span>") && text.contains("⟨U+202E⟩") && text.contains("⟨U+200B⟩") && text.contains('␀') && !text.contains('\0'), "{text}");
    // the huge file opens in pieces, and the window still answers the keyboard
    let opener = page.all("button").into_iter().find(|b| b.name.starts_with("huge.patch")).unwrap_or_else(|| panic!("{}", page.dump()));
    world.seen.click(opener);
    let page = koema_comp.until(&mut loja, &world.seen, "the huge file", |s| s.find("text box", "Arquivo huge.patch").is_some());
    let shown = world.seen.text(page.find("text box", "Arquivo huge.patch").unwrap());
    assert!(shown.contains("↪ AAAA") && shown.len() >= 1_900_000, "pieces of 300, {} bytes", shown.len());
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "the window closed", |s| s.find("dialog", WINDOW).is_none());
    koema_comp.chord(&mut loja, &[ALT, LEFT]);
    koema_comp.until(&mut loja, &world.seen, "back to the results", |s| has(s, "Resultados para"));
    assert_eq!(loja.ended, None);
}

#[test]
fn a_recipe_over_the_limit_is_refused_in_a_line_and_the_window_goes_on() {
    let server = Server::start();
    serve(&server, "toybig", &toy("toybig", "", ""), "");
    // 5 MB where the library takes 4
    server.set("/cgit/aur.git/snapshot/toybig.tar.gz", Resp::ok(vec![7u8; 5 * 1024 * 1024]));
    let (mut koema_comp, mut loja, world) = open("aur-grande", &setup(&server));
    search(&mut koema_comp, &mut loja, &world, "toybig");
    koema_comp.until(&mut loja, &world.seen, "the row", |s| s.all("list item").iter().any(|n| n.name == "toybig"));
    koema_comp.type_key(&mut loja, DOWN);
    for _ in 0..40 {
        if koema_comp.read(&mut loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name == "toybig") {
            break;
        }
        koema_comp.type_key(&mut loja, TAB);
    }
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the refusal", |s| has(s, "Não consegui abrir a receita"));
    assert!(page.find("button", "Instalar").is_none(), "{}", page.dump());
    assert!(record_of(&world, "toybig").exists().eq(&false));
    click(&mut koema_comp, &mut loja, &world, "button", "Voltar");
    koema_comp.until(&mut loja, &world.seen, "back", |s| has(s, "Resultados para"));
}

/// The calls to PackageKit that changed something (no simulation, no read), in order. The AUR's files
/// never go by it (`InstallFiles` is not here: it would be a fault).
fn real_calls(world: &World) -> Vec<String> {
    fake(world)
        .asked()
        .into_iter()
        .filter(|c| ["InstallPackages", "InstallFiles", "RemovePackages"].contains(&c.method.as_str()) && c.flags & SIMULATE == 0)
        .map(|c| c.method)
        .collect()
}

#[test]
fn the_dependencies_recipes_are_seen_one_by_one_then_built_in_order_and_what_only_built_is_offered_for_removal() {
    let server = Server::start();
    // `gzip` (the dependency, from the AUR in this test) and `coreutils` (from the repositories) are what
    // this machine's makepkg finds installed when the sandbox checks the dependencies of the build
    let extra = "\tmakedepends = coreutils\n\tdepends = gzip";
    serve(&server, "toyroot", &toy("toyroot", "depends=(gzip)\nmakedepends=(coreutils)\n", ""), extra);
    serve(&server, "gzip", &toy("gzip", "", ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-dependencias", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    // said at the start: how many recipes of the AUR to see, what comes from the repositories, what is only for building
    let page = koema_comp.until(&mut loja, &world.seen, "the needs", |s| has(s, "Precisa de 1 pacote do AUR além deste: gzip"));
    assert!(has(&page, "Dos repositórios, a Loja vai instalar antes: coreutils"), "{}", page.dump());
    assert!(has(&page, "Só servem para montar: coreutils"), "{}", page.dump());
    accept(&mut koema_comp, &mut loja, &world);
    // the dependency's recipe is shown before anything is built or installed
    let page = koema_comp.until(&mut loja, &world.seen, "the dependency", |s| s.find("heading", "gzip").is_some() && ready(s));
    assert!(has(&page, "dependência de toyroot"), "{}", page.dump());
    assert!(real_calls(&world).is_empty() && leftovers(&world).is_empty());
    assert!(record_of(&world, "toyroot").exists() && !record_of(&world, "gzip").exists());
    accept(&mut koema_comp, &mut loja, &world);
    // 1. the repositories' packages, trusted, in a transaction of their own
    koema_comp.run_until(&mut loja, "the repository package installs", |_| fake(&world).updating());
    let call = fake(&world).asked_of("InstallPackages").into_iter().find(|c| c.flags & SIMULATE == 0).unwrap();
    assert!(call.flags & ONLY_TRUSTED != 0 && call.ids == ["coreutils;9.0-1;x86_64;extra"], "{call:?}");
    assert!(helper_calls(&world).is_empty(), "nothing was built before the repositories' part");
    fake(&world).finish();
    // 2. the dependency, built and installed by the helper
    koema_comp.run_until(&mut loja, "the dependency installs", |_| running(&world));
    let calls = helper_calls(&world);
    assert!(calls.len() == 1 && calls[0][1].ends_with("/gzip-1-1-any.pkg.tar.xz"), "{calls:?}");
    release(&world, &["gzip"]);
    // 3. the package asked for
    koema_comp.run_until(&mut loja, "the package installs", |_| running(&world) && helper_calls(&world).len() == 2);
    let calls = helper_calls(&world);
    assert!(calls[1][1].ends_with("/toyroot-1-1-any.pkg.tar.xz"), "{calls:?}");
    release(&world, &["toyroot"]);
    // 4. what only the build needed: a question, never by itself
    let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "coreutils só serviu para montar toyroot"));
    assert!(!fake(&world).asked().iter().any(|c| c.method == "RemovePackages" && c.flags & SIMULATE == 0), "{}", page.dump());
    click(&mut koema_comp, &mut loja, &world, "button", "Remover");
    koema_comp.run_until(&mut loja, "the removal", |_| fake(&world).updating());
    let call = fake(&world).asked_of("RemovePackages").into_iter().find(|c| c.flags & SIMULATE == 0).unwrap();
    assert!(call.flags & ONLY_TRUSTED != 0 && call.ids[0].starts_with("coreutils;"), "{call:?}");
    fake(&world).finish();
    assert_eq!(real_calls(&world), ["InstallPackages", "RemovePackages"]);
    assert_eq!(helper_calls(&world).len(), 2);
    koema_comp.until(&mut loja, &world.seen, "installed", installed_here);
    assert!(leftovers(&world).is_empty(), "{:?}", leftovers(&world));
    assert!(record_of(&world, "toyroot").exists() && record_of(&world, "gzip").exists());
}

/// A made-up root recipe that needs `java-runtime`, a name only a `provides` answers, and a system
/// with the repository packages `names` (installed or not, as `installed` says).
pub fn provides_world(server: &Server, name: &str, names: &[&str], installed: &[&str]) -> (KoemaComp, Loja, World) {
    use private_packagekit::Package;
    serve(server, "toyroot", &toy("toyroot", "depends=(java-runtime)\n", ""), "\tdepends = java-runtime");
    let mut list = packages(true);
    list.extend(names.iter().map(|n| Package::listed(n, "1-1", 3_000_000, installed.contains(n))));
    let mut tools = Setup { packages: Some(list.clone()), ..setup(server) };
    tools.extra_env.retain(|(key, _)| !key.starts_with("KOEMA_LOJA_PACMAN"));
    tools.extra_env.extend(pacman_env(name, &list, &[("java-runtime", names)]));
    open(name, &tools)
}

/// The pick's button (its description says which package it is for).
const TROCAR: &str = "Trocar";

fn radio_of(screen: &seen::Screen, start: &str) -> Option<seen::Node> {
    screen.nodes().iter().find(|n| n.role != "label" && n.name.starts_with(start)).cloned()
}

#[test]
fn a_name_only_a_provides_answers_is_picked_by_the_loja_with_trocar_and_changing_it_changes_what_is_installed() {
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = provides_world(&server, "aur-provides", &["jre-a", "jre-b"], &[]);
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    // the page says the pick in one line, and there is no question, no list page, no AUR search
    let page = koema_comp.until(&mut loja, &world.seen, "the pick", |s| has(s, "Para java-runtime: jre-a (dos repositórios)"));
    assert!(page.find("button", TROCAR).is_some() && !has(&page, "não escolhe sozinha") && !has(&page, "qual você quer"), "{}", page.dump());
    assert!(has(&page, "Dos repositórios, a Loja vai instalar antes: jre-a"), "{}", page.dump());
    let log = std::fs::read_to_string(pacman_dir("aur-provides").join("log")).unwrap();
    assert!(log.contains("-T -- java-runtime") && log.contains("-Sp -dd --noconfirm --print-format %n -- java-runtime"), "{log}");
    assert!(fake(&world).asked_of("WhatProvides").is_empty());
    assert!(server.hits().iter().all(|h| !h.contains("by=provides")), "{:?}", server.hits());
    // the window has the same line and the button; changing it says so at once and the keyboard stays on the button
    let page = open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    let window = window_of(&page);
    assert!(has(&window, "Para java-runtime: jre-a (dos repositórios)") && window.find("button", TROCAR).is_some(), "{}", page.dump());
    assert!(radio_of(&window, "jre-b, ").is_none(), "the list is closed: {}", page.dump());
    seen_click(&world, &window, "button", TROCAR);
    let page = koema_comp.until(&mut loja, &world.seen, "the list", |s| radio_of(s, "jre-b, dos repositórios").is_some());
    assert!(radio_of(&page, "jre-a, dos repositórios").is_some_and(|r| r.chosen && !radio_of(&page, "jre-b, ").unwrap().chosen), "the current one is marked: {}", page.dump());
    world.seen.click(&radio_of(&page, "jre-b, dos repositórios").unwrap());
    let page = koema_comp.until(&mut loja, &world.seen, "the new pick", |s| has(&window_of(s), "Para java-runtime: jre-b (dos repositórios)"));
    assert!(radio_of(&page, "jre-b, ").is_none(), "the list closed: {}", page.dump());
    assert!(window_of(&page).find("button", TROCAR).is_some_and(|b| b.focused), "{}", page.dump());
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.run_until(&mut loja, "the repository package installs", |_| fake(&world).updating());
    let call = fake(&world).asked_of("InstallPackages").into_iter().find(|c| c.flags & SIMULATE == 0).unwrap();
    assert_eq!(call.ids, ["jre-b;1-1;x86_64;extra"], "{call:?}");
    assert!(server.hits().iter().all(|h| !h.contains("by=provides")), "{:?}", server.hits());
}

#[test]
fn the_list_of_trocar_works_with_the_keyboard_tab_enter_and_esc() {
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = provides_world(&server, "aur-provides-teclado", &["jre-a", "jre-b"], &[]);
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    koema_comp.until(&mut loja, &world.seen, "the pick", |s| has(s, "Para java-runtime: jre-a (dos repositórios)"));
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    // Enter opens the list; Esc closes the list and not the window; the keyboard is on the button again
    let reach = |koema_comp: &mut KoemaComp, loja: &mut Loja, start: &str| {
        for _ in 0..60 {
            let screen = koema_comp.read(loja, &world.seen);
            if screen.nodes().iter().any(|n| n.focused && n.role != "label" && n.name.starts_with(start)) {
                return;
            }
            koema_comp.type_key(loja, TAB);
        }
        panic!("the keyboard never reached {start}");
    };
    reach(&mut koema_comp, &mut loja, TROCAR);
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "the list", |s| radio_of(s, "jre-b, ").is_some());
    koema_comp.type_key(&mut loja, ESC);
    let page = koema_comp.until(&mut loja, &world.seen, "the list closed", |s| radio_of(s, "jre-b, ").is_none());
    assert!(window_of(&page).find("button", TROCAR).is_some_and(|b| b.focused), "Esc leaves the window up: {}", page.dump());
    // open again, Tab to the other package, Enter takes it
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "the list", |s| radio_of(s, "jre-b, ").is_some());
    reach(&mut koema_comp, &mut loja, "jre-b, ");
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the new pick", |s| has(&window_of(s), "Para java-runtime: jre-b (dos repositórios)"));
    assert!(window_of(&page).find("button", TROCAR).is_some_and(|b| b.focused), "{}", page.dump());
}

#[test]
fn an_installed_provider_satisfies_the_name_and_nothing_is_picked_nor_installed() {
    let server = Server::start();
    let (mut koema_comp, mut loja, world) = provides_world(&server, "aur-provides-instalado", &["jre-a", "jre-b"], &["jre-b"]);
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    let page = koema_comp.until(&mut loja, &world.seen, "the needs", |s| has(s, "Não precisa de nada de outras receitas do AUR."));
    assert!(!has(&page, "Para java-runtime") && !has(&page, "Dos repositórios, a Loja vai instalar") && !has(&page, "Não achei em lugar nenhum") && !has(&page, "Trocar"), "{}", page.dump());
    assert!(server.hits().iter().all(|h| !h.contains("by=provides")), "{:?}", server.hits());
}

#[test]
fn a_picked_aur_dependency_still_has_its_own_recipe_window_and_changing_the_pick_changes_which() {
    let server = Server::start();
    serve(&server, "toyroot", &toy("toyroot", "depends=(java-runtime)\n", ""), "\tdepends = java-runtime");
    // two packages of the AUR provide it; the one with more votes and not out of date is picked
    let voted = |name: &str, votes: u32, out_of_date: bool| {
        let mut p = pkg(name, name, "1-1", json!("someone"), 1_700_000_000);
        p["NumVotes"] = json!(votes);
        p["OutOfDate"] = if out_of_date { json!(5) } else { json!(null) };
        p
    };
    server.set("/rpc/v5/info?arg%5B%5D=java-runtime", Resp::json(json!({"version": 5, "type": "multiinfo", "resultcount": 0, "results": []})));
    let found = vec![voted("jre-few", 3, false), voted("jre-many", 90, false), voted("jre-old", 500, true)];
    server.set("/rpc/v5/search/java-runtime?by=provides", Resp::json(json!({"version": 5, "type": "search", "resultcount": 3, "results": found})));
    for name in ["jre-few", "jre-many"] {
        serve_recipe(&server, name, &toy(name, "", ""), "");
        server.set(&format!("/rpc/v5/info?arg%5B%5D={name}"), Resp::json(json!({"version": 5, "type": "multiinfo", "resultcount": 1, "results": [voted(name, if name == "jre-few" { 3 } else { 90 }, false)]})));
    }
    let (mut koema_comp, mut loja, world) = open("aur-provides-aur", &setup(&server));
    open_page(&mut koema_comp, &mut loja, &world, "toyroot");
    let page = koema_comp.until(&mut loja, &world.seen, "the pick", |s| has(s, "Para java-runtime: jre-many (do AUR)"));
    assert!(has(&page, "Precisa de 1 pacote do AUR além deste: jre-many") && !has(&page, "não escolhe sozinha"), "{}", page.dump());
    // the list says where each comes from, the votes, and the out-of-date one
    let page = open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    seen_click(&world, &window_of(&page), "button", TROCAR);
    let page = koema_comp.until(&mut loja, &world.seen, "the list", |s| radio_of(s, "jre-few, ").is_some());
    for part in ["jre-many, do AUR, 90 votos", "jre-few, do AUR, 3 votos", "jre-old, do AUR, 500 votos, marcado como desatualizado"] {
        assert!(radio_of(&page, part).is_some(), "{part}: {}", page.dump());
    }
    world.seen.click(&radio_of(&page, "jre-few, ").unwrap());
    koema_comp.until(&mut loja, &world.seen, "the new pick", |s| has(&window_of(s), "Para java-runtime: jre-few (do AUR)"));
    say_yes(&mut koema_comp, &mut loja, &world, "Instalar");
    // the pick is an AUR need like any other: its recipe is shown, nothing is built before it is accepted
    let page = koema_comp.until(&mut loja, &world.seen, "the dependency", |s| s.find("heading", "jre-few").is_some() && ready(s));
    assert!(has(&page, "dependência de toyroot") && !has(&page, "não escolhe sozinha"), "{}", page.dump());
    assert!(real_calls(&world).is_empty() && helper_calls(&world).is_empty() && !record_of(&world, "jre-few").exists());
    open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    assert!(record_of(&world, "toyroot").exists() && !record_of(&world, "jre-many").exists());
}

/// What the person accepted before: written by the library into the test's own data folder.
fn accepted_before(server: &Server, world: &World, name: &str, pkgbuild: &str) {
    let host = server.host(1);
    let client = koema_aur::Client::local([(host.as_str(), "http://127.0.0.1:1"); 3]);
    let aur = koema_aur::Aur::with(client, format!("http://{host}"), world.runtime_dir.join("data"), world.runtime_dir.join("cache/koema/aur-work-test"));
    let recipe = aurcommon::recipe(name, &[("PKGBUILD", pkgbuild), (".SRCINFO", &srcinfo(name, "1-1", ""))]);
    aur.accept(&recipe, Some("someone"), 1).unwrap();
    aur.mark_installed(name).unwrap();
}

#[test]
fn what_changed_since_the_recipe_that_was_accepted_is_shown_as_a_difference() {
    let server = Server::start();
    let before = toy("toyaur", "", "");
    serve(&server, "toyaur", &toy("toyaur", "# the new line\n", ""), "");
    let (mut koema_comp, mut loja, world) = open("aur-diferenca", &setup(&server));
    accepted_before(&server, &world, "toyaur", &before);
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the button", ready);
    // the difference is in the window, not on the page
    assert!(!has(&koema_comp.read(&mut loja, &world.seen), "O que mudou desde a receita que você aceitou"));
    let page = open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    assert!(has(&window_of(&page), "O que mudou desde a receita que você aceitou"), "{}", page.dump());
    assert!(has(&page, "A receita aceita era da versão 1-1; esta é da 1-1"), "{}", page.dump());
    let diff = world.seen.text(page.find("text box", "Diferença entre a receita aceita e esta").unwrap_or_else(|| panic!("{}", page.dump())));
    assert!(diff.contains("+# the new line") && diff.contains("--- old/PKGBUILD") && diff.contains("+++ new/PKGBUILD"), "{diff}");
    // the same recipe again: it says so, with no difference to read
    click(&mut koema_comp, &mut loja, &world, "button", "Cancelar");
    drop((koema_comp, loja, world));
    serve_recipe(&server, "toyaur", &before, "");
    let (mut koema_comp, mut loja, world) = open("aur-diferenca-igual", &setup(&server));
    accepted_before(&server, &world, "toyaur", &before);
    open_page(&mut koema_comp, &mut loja, &world, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the button", ready);
    let page = open_window(&mut koema_comp, &mut loja, &world, "Instalar");
    assert!(has(&window_of(&page), "Os arquivos da receita são os mesmos"), "{}", page.dump());
    assert!(page.find("text box", "Diferença entre a receita aceita e esta").is_none());
}

#[test]
fn an_installed_package_of_the_aur_is_recognised_in_instalados_and_removing_it_forgets_the_record() {
    let server = Server::start();
    let pkgbuild = toy("toyaur", "", "");
    serve(&server, "toyaur", &pkgbuild, "");
    let mut with = packages(true);
    with.push(private_packagekit::Package { id: "toyaur;1-1;any;installed".into(), summary: "a made-up package".into(), size: Some(1_000), info: 1 });
    // one nobody built through the Loja is not the AUR's
    with.push(private_packagekit::Package { id: "avulso;1-1;any;installed".into(), summary: "by hand".into(), size: Some(1_000), info: 1 });
    let (mut koema_comp, mut loja, world) = open("aur-instalados", &Setup { packages: Some(with), ..setup(&server) });
    accepted_before(&server, &world, "toyaur", &pkgbuild);
    pictures::section(&mut koema_comp, &mut loja, &world, "Instalados");
    let page = koema_comp.until(&mut loja, &world.seen, "the AUR's part", |s| s.all("list item").iter().any(|n| n.name == "toyaur"));
    assert!(has(&page, "Do AUR") && !page.all("list item").iter().any(|n| n.name == "avulso"), "{}", page.dump());
    for _ in 0..60 {
        if koema_comp.read(&mut loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name == "toyaur") {
            break;
        }
        koema_comp.type_key(&mut loja, TAB);
    }
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "its page", |s| s.find("heading", "toyaur").is_some() && installed_here(s));
    press(&mut koema_comp, &mut loja, &world, "Remover");
    // the question of the repositories' removal, with Cancelar as the default
    let page = koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "Remover toyaur?"));
    assert!(page.find("button", "Cancelar").is_some_and(|b| b.focused), "{}", page.dump());
    click(&mut koema_comp, &mut loja, &world, "button", "Remover");
    koema_comp.run_until(&mut loja, "the removal", |_| fake(&world).updating());
    let call = fake(&world).asked_of("RemovePackages").into_iter().find(|c| c.flags & SIMULATE == 0).unwrap();
    assert!(call.flags & ONLY_TRUSTED != 0 && call.ids[0].starts_with("toyaur;"), "{call:?}");
    assert!(record_of(&world, "toyaur").exists(), "the record stays until it is gone");
    fake(&world).finish();
    koema_comp.run_until(&mut loja, "the record is forgotten", |_| !record_of(&world, "toyaur").exists());
}

mod pictures_of_the_aur;

#[test]
fn the_option_aur_opens_the_page_with_nothing_accepted_and_with_the_source_off_a_card_says_so() {
    let server = Server::start();
    serve(&server, "toyaur", &toy("toyaur", "", ""), "");
    let args = vec!["--aur".to_owned(), "toyaur".to_owned()];
    let (mut koema_comp, mut loja, world) = open("aur-abrir", &Setup { args: args.clone(), ..setup(&server) });
    let page = koema_comp.until(&mut loja, &world.seen, "the page", |s| s.find("button", "Instalar").is_some());
    assert!(page.find("heading", "toyaur").is_some(), "{}", page.dump());
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    only_reads(fake(&world));
    drop((koema_comp, loja, world));
    // the source off: a card that offers the settings, and nothing asked of the AUR
    let (mut koema_comp, mut loja, world) = open("aur-abrir-desligado", &Setup { files: vec![], args, ..setup(&server) });
    let hits = server.hits().len();
    let card = koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("heading", "O AUR está desligado").is_some());
    assert!(card.find("button", "Ver as configurações").is_some() && card.find("button", "Instalar").is_none(), "{}", card.dump());
    assert_eq!(server.hits().len(), hits);
}

#[test]
fn the_page_of_an_installed_package_offers_the_update_after_what_changed_and_only_when_there_is_one() {
    use private_packagekit::Package;
    for (installed, newer) in [("0.9-1", true), ("1-1", true), ("2-1", false), ("3-1", false)] {
        let server = Server::start();
        serve(&server, "toyaur", &toy("toyaur", "# new", ""), "");
        // the recipe the person accepted when it was version 1-1, and the one the AUR has now (2-1)
        let new_files = [("PKGBUILD", toy("toyaur", "# new", "")), (".SRCINFO", srcinfo("toyaur", "2-1", ""))];
        let new_files: Vec<(&str, &str)> = new_files.iter().map(|(n, t)| (*n, t.as_str())).collect();
        server.set("/cgit/aur.git/snapshot/toyaur.tar.gz", Resp::ok(snapshot("toyaur", &new_files)));
        server.set("/rpc/v5/info?arg%5B%5D=toyaur", Resp::json(json!({"version": 5, "type": "multiinfo", "resultcount": 1, "results": [pkg("toyaur", "toyaur", "2-1", json!("someone"), 1_700_000_000)]})));
        let mut list = packages(true);
        list.push(Package::listed("toyaur", installed, 1_000, true));
        let (mut koema_comp, mut loja, world) = open(&format!("aur-atualizar-{installed}"), &Setup { packages: Some(list), session: true, ..setup(&server) });
        aurcommon::aur(&server, &world.runtime_dir).accept(&aurcommon::simple("toyaur", &toy("toyaur", "", "")), Some("someone"), 1_700_000_000).unwrap();
        aurcommon::aur(&server, &world.runtime_dir).mark_installed("toyaur").unwrap();
        crate::appimages::second_start(&mut koema_comp, &mut loja, &world, &["--aur".to_owned(), "toyaur".to_owned()]);
        koema_comp.until(&mut loja, &world.seen, "the page", installed_here);
        koema_comp.wait(&mut loja, Duration::from_millis(1500));
        let page = koema_comp.read(&mut loja, &world.seen);
        assert_eq!(page.find("button", "Atualizar").is_some(), newer, "{installed}: {}", page.dump());
        assert_eq!(has(&page, "Há uma versão nova no AUR"), newer, "{installed}");
        assert!(page.find("button", "Instalar").is_none());
        if newer {
            // the button is at the top; what changed in the recipe is in the window, with the yes
            let at = |part: &str| page.nodes().iter().position(|n| n.name.contains(part)).unwrap_or_else(|| panic!("{part}: {}", page.dump()));
            assert!(at("Atualizar") < at("O que o AUR diz") && !has(&page, "O que mudou desde a receita que você aceitou"), "{}", page.dump());
            let page = open_window(&mut koema_comp, &mut loja, &world, "Atualizar");
            let window = window_of(&page);
            assert!(has(&window, "O que mudou desde a receita que você aceitou") && has(&window, "A receita aceita era da versão 1-1; esta é da 2-1."), "{}", page.dump());
            assert!(window.find("button", "Atualizar").is_some() && window.find("button", "Cancelar").is_some(), "{}", page.dump());
            koema_comp.type_key(&mut loja, ESC);
        }
        only_reads(fake(&world));
    }
}

#[test]
fn with_only_packages_of_no_repository_installed_instalados_shows_the_aur_s_or_says_there_is_none() {
    let installed = |name: &str| private_packagekit::Package { id: format!("{name};1-1;any;installed"), summary: "a made-up package".into(), size: Some(1_000), info: 1 };
    let server = Server::start();
    let pkgbuild = toy("toyaur", "", "");
    serve(&server, "toyaur", &pkgbuild, "");
    // one put in by hand is nobody's here
    let (mut koema_comp, mut loja, world) = open("aur-avulso", &Setup { packages: Some(vec![installed("avulso")]), ..setup(&server) });
    pictures::section(&mut koema_comp, &mut loja, &world, "Instalados");
    koema_comp.until(&mut loja, &world.seen, "the empty page", |s| s.says("Nenhum aplicativo instalado por aqui ainda"));
    drop((koema_comp, loja, world));
    let (mut koema_comp, mut loja, world) = open("aur-sozinho", &Setup { packages: Some(vec![installed("toyaur")]), ..setup(&server) });
    accepted_before(&server, &world, "toyaur", &pkgbuild);
    pictures::section(&mut koema_comp, &mut loja, &world, "Instalados");
    let page = koema_comp.until(&mut loja, &world.seen, "the AUR's part", |s| s.all("list item").iter().any(|n| n.name == "toyaur"));
    assert!(!page.says("Nenhum aplicativo instalado por aqui ainda"), "{}", page.dump());
}

#[test]
fn the_page_of_a_name_that_is_the_systems_says_so_at_the_top_and_has_no_button_to_accept() {
    use private_packagekit::Package;
    let server = Server::start();
    serve(&server, "bash", &toy("bash", "", ""), "");
    for installed in [false, true] {
        let mut list = packages(true);
        list.push(Package::listed("bash", "0.5-1", 1_000, installed));
        let (mut koema_comp, mut loja, world) = open(&format!("aur-sistema-{installed}"), &Setup { packages: Some(list), session: true, ..setup(&server) });
        crate::appimages::second_start(&mut koema_comp, &mut loja, &world, &["--aur".to_owned(), "bash".to_owned()]);
        koema_comp.until(&mut loja, &world.seen, "the notice", |s| has(s, "bash já está nos repositórios do sistema"));
        koema_comp.wait(&mut loja, Duration::from_millis(1500));
        let page = koema_comp.read(&mut loja, &world.seen);
        assert!(page.find("button", "Instalar").is_none() && page.find("button", "Atualizar").is_none(), "{}", page.dump());
        assert!(!has(&page, "Há uma versão nova no AUR"), "{}", page.dump());
        // the notice comes before what the AUR says
        let at = |part: &str| page.nodes().iter().position(|n| n.name.contains(part)).unwrap_or_else(|| panic!("{part}: {}", page.dump()));
        assert!(at("já está nos repositórios do sistema") < at("O que o AUR diz"));
    }
}

/// The lines named `name` that the search shows, once the other packages have been looked for.
fn lines_of(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, name: &str) -> usize {
    koema_comp.until(loja, &world.seen, "the other packages", |s| !s.says("Procurando outros pacotes"));
    koema_comp.wait(loja, Duration::from_millis(1000));
    koema_comp.read(loja, &world.seen).all("list item").iter().filter(|n| n.name == name).count()
}

#[test]
fn a_package_built_from_the_aur_has_one_line_in_the_search_and_never_says_dos_repositorios() {
    let installed = |name: &str| private_packagekit::Package { id: format!("{name};1-1;any;installed"), summary: "a made-up package".into(), size: Some(1_000), info: 1 };
    let server = Server::start();
    let pkgbuild = toy("toyaur", "", "");
    serve(&server, "toyaur", &pkgbuild, "");
    // with the AUR on: in "Do AUR" only
    let (mut koema_comp, mut loja, world) = open("aur-uma-linha", &Setup { packages: Some(vec![installed("toyaur")]), ..setup(&server) });
    accepted_before(&server, &world, "toyaur", &pkgbuild);
    search(&mut koema_comp, &mut loja, &world, "toyaur");
    assert_eq!(lines_of(&mut koema_comp, &mut loja, &world, "toyaur"), 1);
    assert!(!koema_comp.read(&mut loja, &world.seen).says("Outros pacotes: toyaur"));
    drop((koema_comp, loja, world));
    // with the AUR off: in "Outros pacotes", and its page does not say "Dos repositórios"
    let off = Setup { packages: Some(vec![installed("toyaur")]), files: vec![("store.toml", "")], ..setup(&server) };
    let (mut koema_comp, mut loja, world) = open("aur-uma-linha-desligado", &off);
    accepted_before(&server, &world, "toyaur", &pkgbuild);
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "toyaur");
    koema_comp.until(&mut loja, &world.seen, "the row", |s| s.all("list item").iter().any(|n| n.name == "toyaur"));
    koema_comp.type_key(&mut loja, DOWN);
    for _ in 0..40 {
        if koema_comp.read(&mut loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name == "toyaur") {
            break;
        }
        koema_comp.type_key(&mut loja, TAB);
    }
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "its page", |s| s.find("heading", "toyaur").is_some() && s.says("Do AUR"));
    assert!(!page.says("Dos repositórios"), "{}", page.dump());
}
