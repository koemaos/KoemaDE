//! Pictures for a person to look at, not compared: the Loja in each look and size, written to the
//! folder `KOEMA_PICTURES` names (a folder of Cargo's test directory without it). `#[ignore]`d:
//! `cargo test -p koema-loja --test with_koema_comp -- --ignored pictures`.

use std::path::Path;

use super::*;

pub const DARK: &str = "";
pub const LIGHT: &str = "theme = \"Koema Claro\"\n";
pub const TEXT_BIG: &str = "[accessibility]\ntext_scale = 1.5\n";
pub const CONTRAST: &str = "[accessibility]\nhigh_contrast = true\n";

pub fn camera() -> camera::Camera {
    let dir = std::env::var_os("KOEMA_PICTURES")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_TARGET_TMPDIR")).join("loja-pictures"));
    camera::Camera::in_dir(dir)
}

/// Waits for the icons (read between frames) and takes the picture.
pub fn shoot(koema_comp: &mut KoemaComp, loja: &mut Loja, camera: &mut camera::Camera, name: &str) {
    koema_comp.wait(loja, Duration::from_millis(1800));
    let output = koema_comp.outputs[0].clone();
    camera.take(&mut koema_comp.state, &output, name);
}

pub fn look(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, shell: &str, appearance: &str) {
    std::fs::write(world.config.join("shell.toml"), shell).unwrap();
    std::fs::write(world.config.join("appearance.toml"), appearance).unwrap();
    koema_comp.wait(loja, Duration::from_millis(600));
}

/// The sections of the sidebar, in its order.
const SECTIONS: [&str; 12] = [
    "Início", "Instalados", "Áudio e vídeo", "Programação", "Educação", "Jogos", "Imagens e desenho",
    "Internet", "Escritório", "Ciência", "Sistema", "Utilitários",
];

/// A section of the sidebar, reached with the keyboard: from the search back to the sidebar's list.
pub fn section(koema_comp: &mut KoemaComp, loja: &mut Loja, _world: &World, name: &str) {
    koema_comp.chord(loja, &[CTRL, F]);
    // the search, then back into the sidebar: Configurações first, then the sections
    koema_comp.chord(loja, &[SHIFT, TAB]);
    if name == "Configurações" {
        koema_comp.type_key(loja, ENTER);
    } else {
        koema_comp.chord(loja, &[SHIFT, TAB]);
        koema_comp.type_key(loja, HOME);
        for _ in 0..SECTIONS.iter().position(|section| *section == name).unwrap() {
            koema_comp.type_key(loja, DOWN);
        }
    }
    koema_comp.wait(loja, Duration::from_millis(500));
}

/// The search typed, the first result taken to its page.
fn search_and_open(koema_comp: &mut KoemaComp, loja: &mut Loja, text: &str) {
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.type_text(loja, text);
    koema_comp.wait(loja, Duration::from_millis(900));
}

#[test]
#[ignore = "pictures"]
fn pictures_of_the_inicio() {
    let mut camera = camera();
    let (mut koema_comp, mut loja, world) = open("foto-inicio", &Setup::default());
    shoot(&mut koema_comp, &mut loja, &mut camera, "inicio-escuro");
    look(&mut koema_comp, &mut loja, &world, LIGHT, "");
    shoot(&mut koema_comp, &mut loja, &mut camera, "inicio-claro");
    // the ring of the keyboard on a Destaque
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_key(&mut loja, TAB);
    shoot(&mut koema_comp, &mut loja, &mut camera, "inicio-foco-no-destaque-claro");
    look(&mut koema_comp, &mut loja, &world, DARK, "");
    shoot(&mut koema_comp, &mut loja, &mut camera, "inicio-foco-no-destaque-escuro");
    drop((koema_comp, loja, world));
    let (mut koema_comp, mut loja, _world) = open("foto-inicio-larga", &Setup::default());
    koema_comp.chord(&mut loja, &[ALT, UP]);
    koema_comp.run_until(&mut loja, "Alt+Up maximises", |k| k.state.focused_window().is_some_and(|window| window.is_maximized()));
    shoot(&mut koema_comp, &mut loja, &mut camera, "maximizada-inicio-escuro");
    drop((koema_comp, loja, _world));
    let (mut koema_comp, mut loja, _world) = open("foto-inicio-estreita", &Setup::default());
    koema_comp.narrow(&mut loja, 600);
    shoot(&mut koema_comp, &mut loja, &mut camera, "estreita-inicio");
}

#[test]
#[ignore = "pictures"]
fn pictures_of_the_pages() {
    let mut camera = camera();
    let (mut koema_comp, mut loja, world) = open("foto-paginas", &Setup::default());
    for (scheme, shell) in [("escuro", DARK), ("claro", LIGHT)] {
        look(&mut koema_comp, &mut loja, &world, shell, "");
        section(&mut koema_comp, &mut loja, &world, "Início");
        search_and_open(&mut koema_comp, &mut loja, "cantga");
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("resultados-com-erro-{scheme}"));
        koema_comp.type_key(&mut loja, DOWN);
        koema_comp.type_key(&mut loja, ENTER);
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("pagina-do-aplicativo-{scheme}"));
        section(&mut koema_comp, &mut loja, &world, "Jogos");
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("categoria-{scheme}"));
        section(&mut koema_comp, &mut loja, &world, "Instalados");
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("instalados-{scheme}"));
        section(&mut koema_comp, &mut loja, &world, "Configurações");
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("configuracoes-{scheme}"));
    }
    // the other packages, below the apps
    section(&mut koema_comp, &mut loja, &world, "Início");
    search_and_open(&mut koema_comp, &mut loja, "ht");
    koema_comp.wait(&mut loja, Duration::from_millis(1500));
    shoot(&mut koema_comp, &mut loja, &mut camera, "resultados-outros-pacotes-claro");
}

#[test]
#[ignore = "pictures"]
fn pictures_of_the_states() {
    let mut camera = camera();
    let (mut koema_comp, mut loja, world) = open("foto-estados", &Setup { catalogue: false, packages: None, ..Setup::default() });
    shoot(&mut koema_comp, &mut loja, &mut camera, "estado-sem-catalogo");
    section(&mut koema_comp, &mut loja, &world, "Configurações");
    shoot(&mut koema_comp, &mut loja, &mut camera, "estado-configuracoes-sem-catalogo");
    drop((koema_comp, loja, world));
    let (mut koema_comp, mut loja, world) = open("foto-estados-pk", &Setup { packages: None, ..Setup::default() });
    section(&mut koema_comp, &mut loja, &world, "Instalados");
    shoot(&mut koema_comp, &mut loja, &mut camera, "estado-instalados-sem-servico");
    search_and_open(&mut koema_comp, &mut loja, "zzzz");
    shoot(&mut koema_comp, &mut loja, &mut camera, "estado-sem-resultado");
}

#[test]
#[ignore = "pictures"]
fn pictures_narrow_big_text_and_contrast() {
    let mut camera = camera();
    // a narrow window: the sidebar folds to its icons
    let (mut koema_comp, mut loja, world) = open("foto-estreita", &Setup::default());
    koema_comp.narrow(&mut loja, 600);
    shoot(&mut koema_comp, &mut loja, &mut camera, "estreita-inicio");
    search_and_open(&mut koema_comp, &mut loja, "cantiga");
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    shoot(&mut koema_comp, &mut loja, &mut camera, "estreita-pagina-do-aplicativo");
    section(&mut koema_comp, &mut loja, &world, "Configurações");
    shoot(&mut koema_comp, &mut loja, &mut camera, "estreita-configuracoes");
    drop((koema_comp, loja, world));
    for (name, appearance) in [("texto-1-5", TEXT_BIG), ("alto-contraste", CONTRAST)] {
        let (mut koema_comp, mut loja, world) = open(&format!("foto-{name}"), &Setup { files: vec![("appearance.toml", appearance)], ..Setup::default() });
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("{name}-inicio"));
        search_and_open(&mut koema_comp, &mut loja, "cantiga");
        koema_comp.type_key(&mut loja, DOWN);
        koema_comp.type_key(&mut loja, ENTER);
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("{name}-pagina-do-aplicativo"));
        section(&mut koema_comp, &mut loja, &world, "Configurações");
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("{name}-configuracoes"));
    }
}

#[test]
#[ignore = "pictures"]
fn pictures_of_a_page_with_little_and_one_without_pictures() {
    let mut camera = camera();
    let (mut koema_comp, mut loja, world) = open("foto-sem-licenca", &Setup::default());
    // an app with no licence and no picture
    look(&mut koema_comp, &mut loja, &world, LIGHT, "");
    search_and_open(&mut koema_comp, &mut loja, "paleta");
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    shoot(&mut koema_comp, &mut loja, &mut camera, "pagina-sem-licenca-nem-fotos-claro");
    drop((koema_comp, loja, world));
    // the pictures that do not come
    let refused = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let setup = Setup { trap_port: Some(refused), refused_port: Some(refused), cached_screenshots: false, ..Setup::default() };
    let (mut koema_comp, mut loja, _world) = open("foto-sem-rede", &setup);
    search_and_open(&mut koema_comp, &mut loja, "recusada");
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    shoot(&mut koema_comp, &mut loja, &mut camera, "pagina-sem-as-fotos-escuro");
}

#[test]
#[ignore = "pictures"]
fn pictures_of_the_window_maximised_on_a_wide_monitor() {
    let mut camera = camera();
    let (mut koema_comp, mut loja, world) = open("foto-larga", &Setup::default());
    koema_comp.chord(&mut loja, &[ALT, UP]);
    koema_comp.run_until(&mut loja, "Alt+Up maximises", |k| k.state.focused_window().is_some_and(|window| window.is_maximized()));
    search_and_open(&mut koema_comp, &mut loja, "cantiga");
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    shoot(&mut koema_comp, &mut loja, &mut camera, "maximizada-pagina-do-aplicativo-escuro");
    section(&mut koema_comp, &mut loja, &world, "Instalados");
    shoot(&mut koema_comp, &mut loja, &mut camera, "maximizada-instalados-escuro");
}

/// The page shown after others is the page alone: the same pixels as after the whole window is drawn
/// again. (The top of the "ã" of "Programação" used to stay beside the next titles.)
#[test]
#[ignore = "pictures"]
fn a_page_leaves_nothing_of_itself_on_the_next_one() {
    let mut camera = camera();
    let (mut koema_comp, mut loja, world) = open("rastro", &Setup::default());
    // by the arrows, past Áudio e vídeo, Programação and Educação
    section(&mut koema_comp, &mut loja, &world, "Jogos");
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    let output = koema_comp.outputs[0].clone();
    let before = camera.take(&mut koema_comp.state, &output, "rastro-antes");
    look(&mut koema_comp, &mut loja, &world, LIGHT, "");
    look(&mut koema_comp, &mut loja, &world, DARK, "");
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    let after = camera.take(&mut koema_comp.state, &output, "rastro-depois");
    let odd = before.chunks(4).zip(after.chunks(4)).filter(|(a, b)| a != b).count();
    assert_eq!(odd, 0, "pixels of another page");
}

#[test]
#[ignore = "pictures"]
fn pictures_in_english_and_in_spanish() {
    let mut camera = camera();
    for language in ["en", "es"] {
        let (mut koema_comp, mut loja, world) = open(&format!("foto-{language}"), &Setup { locale: "en_US.UTF-8", language: Some(language), ..Setup::default() });
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("{language}-inicio"));
        koema_comp.chord(&mut loja, &[CTRL, F]);
        koema_comp.type_text(&mut loja, "cantiga");
        koema_comp.wait(&mut loja, Duration::from_millis(900));
        koema_comp.type_key(&mut loja, DOWN);
        koema_comp.type_key(&mut loja, ENTER);
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("{language}-pagina-do-aplicativo"));
        section(&mut koema_comp, &mut loja, &world, "Configurações");
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("{language}-configuracoes"));
    }
}

/// Every state of installing and removing, in each look (`looks`: the name, `shell.toml`,
/// `appearance.toml`), with the same words a person reads.
fn installing_states(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, camera: &mut camera::Camera, looks: &[(&str, &str, &str)], prefix: &str) {
    let fake = world.packagekit.as_ref().unwrap();
    let id = "compilador-facil;5.1-1;x86_64;extra";
    let all = |koema_comp: &mut KoemaComp, loja: &mut Loja, camera: &mut camera::Camera, name: &str| {
        for (look_name, shell, appearance) in looks {
            look(koema_comp, loja, world, shell, appearance);
            shoot(koema_comp, loja, camera, &format!("{prefix}{name}-{look_name}"));
        }
    };
    let press = |koema_comp: &mut KoemaComp, loja: &mut Loja, name: &str| {
        for _ in 0..40 {
            if koema_comp.read(loja, &world.seen).find("button", name).is_some_and(|button| button.focused) {
                koema_comp.type_key(loja, ENTER);
                return;
            }
            koema_comp.type_key(loja, TAB);
        }
        panic!("the keyboard never reached {name}");
    };
    search_and_open(koema_comp, loja, "compilador");
    koema_comp.type_key(loja, DOWN);
    koema_comp.type_key(loja, ENTER);
    koema_comp.until(loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    all(koema_comp, loja, camera, "pagina-instalar");
    // the system has updates: the question
    fake.script.lock().unwrap().updates = (1..=3).map(|n| private_packagekit::Package::new(&format!("pacote-{n}"), "2", Some(1_000_000))).collect();
    press(koema_comp, loja, "Instalar");
    koema_comp.until(loja, &world.seen, "the question", |s| s.find("button", "Abrir Atualizações").is_some());
    all(koema_comp, loja, camera, "pergunta-atualizacoes");
    // updated by somebody else: it goes on by itself
    fake.change_updates(vec![]);
    koema_comp.run_until(loja, "it runs", |_| fake.updating());
    fake.progress(8, 45, id);
    koema_comp.until(loja, &world.seen, "the progress", |s| s.says("Instalando 45%"));
    all(koema_comp, loja, camera, "andamento");
    fake.finish();
    koema_comp.until(loja, &world.seen, "Remover", |s| s.find("button", "Remover").is_some() && s.find("button", "Abrir").is_some());
    all(koema_comp, loja, camera, "pagina-instalado");
    // removing: what goes along is said
    fake.script.lock().unwrap().plans.insert(format!("compilador-facil;5.1-1;x86_64;installed:extra"), vec![
        (13, "libcompilador;5.1-1;x86_64;installed:extra".to_owned()),
        (13, "ferramentas-de-c;2.0-1;x86_64;installed:extra".to_owned()),
    ]);
    press(koema_comp, loja, "Remover");
    koema_comp.until(loja, &world.seen, "the question", |s| !labels_with(s, "Remover Compilador Fácil?").is_empty());
    all(koema_comp, loja, camera, "pergunta-remover");
    press(koema_comp, loja, "Remover");
    koema_comp.run_until(loja, "it runs", |_| fake.updating());
    fake.finish();
    koema_comp.until(loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    // a refused password
    fake.script.lock().unwrap().refused = Some("org.freedesktop.PackageKit.Transaction.RefusedByPolicy");
    press(koema_comp, loja, "Instalar");
    koema_comp.until(loja, &world.seen, "the failure", |s| !labels_with(s, "A senha de administrador não foi aceita").is_empty());
    all(koema_comp, loja, camera, "falhou");
    fake.script.lock().unwrap().refused = None;
    press(koema_comp, loja, "Fechar");
    koema_comp.until(loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    // one more running, behind a finished one, and the Fila's page
    press(koema_comp, loja, "Instalar");
    koema_comp.run_until(loja, "it runs", |_| fake.updating());
    fake.progress(9, 70, id);
    koema_comp.until(loja, &world.seen, "the progress", |s| s.says("Instalando 70%"));
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.chord(loja, &[SHIFT, TAB]);
    if !koema_comp.read(loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name.starts_with("Fila")) {
        koema_comp.type_key(loja, UP);
    }
    koema_comp.type_key(loja, ENTER);
    koema_comp.until(loja, &world.seen, "the Fila", |s| s.says("Fila") && s.find("progress bar", "Andamento").is_some());
    all(koema_comp, loja, camera, "fila");
    fake.finish();
}

#[test]
#[ignore = "pictures"]
fn pictures_of_installing_and_removing() {
    let mut camera = camera();
    let setup = Setup { entries: vec![("compilador-facil.desktop", "Compilador Fácil")], ..Setup::default() };
    let looks = [("escuro", DARK, ""), ("claro", LIGHT, ""), ("alto-contraste", DARK, CONTRAST), ("texto-1-5", DARK, TEXT_BIG)];
    let (mut koema_comp, mut loja, world) = open("foto-instalar", &setup);
    installing_states(&mut koema_comp, &mut loja, &world, &mut camera, &looks, "");
    drop((koema_comp, loja, world));
    let (mut koema_comp, mut loja, world) = open("foto-instalar-estreita", &setup);
    koema_comp.narrow(&mut loja, 600);
    installing_states(&mut koema_comp, &mut loja, &world, &mut camera, &[("escuro", DARK, "")], "estreita-");
    drop((koema_comp, loja, world));
}

#[test]
#[ignore = "pictures"]
fn pictures_of_a_package_page() {
    let mut camera = camera();
    let looks = [("escuro", DARK, ""), ("claro", LIGHT, ""), ("alto-contraste", DARK, CONTRAST), ("texto-1-5", DARK, TEXT_BIG)];
    let (mut koema_comp, mut loja, world) = open("foto-pacote", &Setup::default());
    search_and_open(&mut koema_comp, &mut loja, "htop");
    koema_comp.wait(&mut loja, Duration::from_millis(1500));
    for _ in 0..30 {
        koema_comp.type_key(&mut loja, TAB);
        if koema_comp.read(&mut loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name == "htop") {
            break;
        }
    }
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "its page", |s| s.find("heading", "htop").is_some() && s.says("3.4.1-1"));
    for (name, shell, appearance) in looks {
        look(&mut koema_comp, &mut loja, &world, shell, appearance);
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("pacote-sem-ficha-{name}"));
    }
}

/// One state of Flatpak in each look.
fn every_look(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, camera: &mut camera::Camera, name: &str) {
    for (look_name, shell, appearance) in [("escuro", DARK, ""), ("claro", LIGHT, ""), ("alto-contraste", DARK, CONTRAST), ("texto-1-5", DARK, TEXT_BIG)] {
        look(koema_comp, loja, world, shell, appearance);
        shoot(koema_comp, loja, camera, &format!("flatpak-{name}-{look_name}"));
    }
}

/// The page of the card the search finds first, from the Início.
fn card_page(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, query: &str) {
    section(koema_comp, loja, world, "Início");
    search_and_open(koema_comp, loja, query);
    koema_comp.type_key(loja, DOWN);
    koema_comp.type_key(loja, ENTER);
}

#[test]
#[ignore = "pictures"]
fn pictures_of_flatpak() {
    use flatpak::{answer_yes, focus, has, press, setup, shown_under, switch_on, turning_on};
    use flatpak_world::{Hub, Inst, flag, write};
    let mut camera = camera();
    let server = server::Server::start();
    server.set("GET /stats/org.lagoa.Faisca?days=1", server::Reply::Body(200, br#"{"installs_total":48213,"installs_last_month":1534,"installs_last_7_days":402}"#.to_vec()));
    server.set(
        "GET /collection/popular?page=1&per_page=24",
        server::Reply::Body(200, br#"{"hits":[{"app_id":"org.lagoa.Faisca"},{"app_id":"org.lagoa.Zimbro"},{"app_id":"org.lagoa.Chama"}]}"#.to_vec()),
    );
    let mut setup = setup();
    setup.flatpak.stats = Some(server.address.clone());
    // few packages of the repositories, so that Instalados shows the Flatpaks without scrolling
    let list = koema_loja::destaques_list();
    setup.packages = Some(vec![
        private_packagekit::Package::listed(&list[0], "1.0-1", 1_000_000, true),
        private_packagekit::Package::listed("faisca-bin", "1.0-1", 10_000_000, false),
    ]);
    let (mut koema_comp, mut loja, world) = open("foto-flatpak", &setup);
    let (k, l, c) = (&mut koema_comp, &mut loja, &mut camera);
    // the Início with the row of Flathub's most installed
    k.until(l, &world.seen, "the row", |s| shown_under(s, "Mais baixados no Flathub").len() == 3);
    every_look(k, l, &world, c, "inicio-mais-baixados");
    // one card, the badge of each source in the list
    section(k, l, &world, "Início");
    search_and_open(k, l, "faisca");
    every_look(k, l, &world, c, "resultados-fontes");
    k.type_key(l, DOWN);
    k.type_key(l, ENTER);
    k.until(l, &world.seen, "the numbers", |s| has(s, "48213 instalações") && s.find("radio", "Do Arch").is_some());
    every_look(k, l, &world, c, "pagina-repositorio-escolhido");
    focus(k, l, &world, "radio", "Do Arch");
    k.type_key(l, DOWN);
    k.until(l, &world.seen, "Flatpak chosen", |s| s.find("radio", "Flatpak").is_some_and(|r| r.chosen));
    every_look(k, l, &world, c, "pagina-flatpak-escolhido");
    // the question: what comes along, the sizes, what it may do
    press(k, l, &world, "Instalar");
    k.until(l, &world.seen, "the question", |s| has(s, "Instalar Faísca do Flathub?"));
    every_look(k, l, &world, c, "pergunta-instalar");
    answer_yes(k, l, &world, "Instalar");
    k.until(l, &world.seen, "the progress", |s| has(s, "Instalando"));
    every_look(k, l, &world, c, "andamento");
    let mut now = flatpak::flatpak().installed;
    now.push(Inst { id: "org.lagoa.Faisca", name: "Faísca", size: 410_000_000, eol: None });
    flatpak::after(&world, "install", &now);
    flag(&world.flat, "finish");
    k.until(l, &world.seen, "installed", |s| s.find("button", "Remover").is_some());
    every_look(k, l, &world, c, "pagina-instalado");
    // Instalados with the Flatpaks, one end of life
    section(k, l, &world, "Instalados");
    k.until(l, &world.seen, "the Flatpaks", |s| s.find("list item", "Órfão").is_some());
    every_look(k, l, &world, c, "instalados");
    // removing: the tick is never set beforehand
    let _ = std::fs::remove_file(world.flat.join("finish"));
    flatpak::after(&world, "remove", &[]);
    card_page(k, l, &world, "chama");
    k.until(l, &world.seen, "Remover", |s| s.find("button", "Remover").is_some());
    press(k, l, &world, "Remover");
    k.until(l, &world.seen, "the question", |s| has(s, "Remover Chama?"));
    every_look(k, l, &world, c, "pergunta-remover");
    let name = k.read(l, &world.seen).all("checkbox").iter().find(|n| n.name.starts_with("Apagar")).map(|n| n.name.clone()).unwrap();
    focus(k, l, &world, "checkbox", &name);
    k.type_key(l, SPACE);
    k.until(l, &world.seen, "ticked", |s| s.all("checkbox").iter().any(|n| n.chosen));
    every_look(k, l, &world, c, "pergunta-remover-marcada");
    press(k, l, &world, "Cancelar");
    k.until(l, &world.seen, "back", |s| s.find("button", "Remover").is_some());
    // the password refused
    card_page(k, l, &world, "zimbro");
    k.until(l, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    write(&world.flat, "fail-Run", &flatpak::failure(koema_flatpak::protocol::Failure::NotAuthorized));
    press(k, l, &world, "Instalar");
    k.until(l, &world.seen, "the question", |s| has(s, "Instalar Zimbro do Flathub?"));
    answer_yes(k, l, &world, "Instalar");
    k.until(l, &world.seen, "the failure", |s| has(s, "A senha foi recusada"));
    every_look(k, l, &world, c, "senha-recusada");
    drop((koema_comp, loja, world));

    // turning it on: the question with the cost, the work and a step that fails
    let (mut koema_comp, mut loja, world) = open("foto-flatpak-ligar", &turning_on(false, Hub::Absent));
    let (k, l, c) = (&mut koema_comp, &mut loja, &mut camera);
    section(k, l, &world, "Configurações");
    k.until(l, &world.seen, "Configurações", |s| s.find("switch", "Flatpak").is_some());
    every_look(k, l, &world, c, "configuracoes-desligado");
    switch_on(k, l, &world);
    every_look(k, l, &world, c, "ligar-pergunta");
    press(k, l, &world, "Ligar o Flatpak");
    let fake = world.packagekit.as_ref().unwrap();
    k.run_until(l, "the package", |_| fake.updating());
    fake.progress(8, 45, "flatpak;1.16.1-1;x86_64;extra");
    k.until(l, &world.seen, "the progress", |s| has(s, "45%"));
    every_look(k, l, &world, c, "ligar-andamento");
    let flat = world.flat.join("installation");
    write(&world.flat, "state.json", &flatpak_world::state_json(&flat, true, Hub::Absent, &[]));
    write(&world.flat, "fail-AddFlathub", &flatpak::failure(koema_flatpak::protocol::Failure::Offline));
    fake.finish();
    k.until(l, &world.seen, "the failure", |s| has(s, "Não consegui acrescentar o Flathub."));
    every_look(k, l, &world, c, "ligar-falhou");
    drop((koema_comp, loja, world));
    // a flathub of the machine that is not Flathub
    let mut wrong = turning_on(true, Hub::Wrong);
    wrong.files.clear();
    let (mut koema_comp, mut loja, world) = open("foto-flatpak-falso", &wrong);
    let (k, l, c) = (&mut koema_comp, &mut loja, &mut camera);
    section(k, l, &world, "Configurações");
    k.until(l, &world.seen, "Configurações", |s| s.find("switch", "Flatpak").is_some());
    focus(k, l, &world, "switch", "Flatpak");
    k.type_key(l, SPACE);
    k.until(l, &world.seen, "the failure", |s| has(s, "Já existe um repositório chamado flathub"));
    every_look(k, l, &world, c, "flathub-falso");
    drop((koema_comp, loja, world));
    // on, and turned off: what stays
    let (mut koema_comp, mut loja, world) = open("foto-flatpak-desligar", &setup);
    let (k, l, c) = (&mut koema_comp, &mut loja, &mut camera);
    section(k, l, &world, "Configurações");
    let page = k.until(l, &world.seen, "on", |s| s.find("switch", "Flatpak").is_some_and(|s| s.chosen));
    every_look(k, l, &world, c, "configuracoes-ligado");
    k.until(l, &world.seen, "state", |_| !flatpak_world::calls_of(&world.flat, "State").is_empty());
    k.wait(l, Duration::from_millis(500));
    world.seen.click(page.find("switch", "Flatpak").unwrap());
    k.until(l, &world.seen, "what stays", |s| s.find("button", "Remover esses aplicativos").is_some());
    every_look(k, l, &world, c, "desligar-pergunta");
    drop((koema_comp, loja, world));

    // an app with markup in everything, in the narrow window
    let mut hostile = flatpak::setup();
    hostile.flatpak.apps.push(flatpak_world::HubApp {
        id: "org.mal.Hostil",
        name: "<b>Negrito</b> & <i>x</i>",
        summary: "<a href=\"http://127.0.0.1:1/x\">clique</a> <img src=\"http://127.0.0.1:1/i.png\"/>",
        version: "<u>9</u>",
        extra: flatpak_world::VERIFIED,
    });
    let (mut koema_comp, mut loja, world) = open("foto-flatpak-estreita", &hostile);
    let (k, l, c) = (&mut koema_comp, &mut loja, &mut camera);
    k.narrow(l, 600);
    let metadata = "[Application]\nname=org.mal.Hostil\n\n[Context]\nfilesystems=host;\nsockets=x11;\n\n[Session Bus Policy]\norg.evil.<b>Bus</b>=talk\n";
    write(&world.flat, "plan-install.json", &flatpak_world::plan_json(flatpak_world::operations("org.mal.Hostil", koema_flatpak::Action::Install, metadata, true)));
    search_and_open(k, l, "faisca");
    shoot(k, l, c, "flatpak-estreita-resultados-fontes");
    k.type_key(l, DOWN);
    k.type_key(l, ENTER);
    k.until(l, &world.seen, "the chooser", |s| s.find("radio", "Do Arch").is_some());
    shoot(k, l, c, "flatpak-estreita-pagina-fontes");
    card_page(k, l, &world, "negrito");
    k.until(l, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    shoot(k, l, c, "flatpak-estreita-pagina-hostil");
    press(k, l, &world, "Instalar");
    k.until(l, &world.seen, "the question", |s| has(s, "Instalar <b>Negrito</b>"));
    shoot(k, l, c, "flatpak-estreita-pergunta-hostil");
    section(k, l, &world, "Instalados");
    k.until(l, &world.seen, "the Flatpaks", |s| s.find("list item", "Órfão").is_some());
    shoot(k, l, c, "flatpak-estreita-instalados");
}

#[test]
#[ignore = "pictures"]
fn pictures_of_flatpak_notices_and_lists() {
    use flatpak::{focus, has, setup};
    let mut camera = camera();
    // the live session: the switch says why it does not turn on, Instalar shows and does not install
    let mut live = setup();
    live.files.clear();
    live.live = true;
    let (mut koema_comp, mut loja, world) = open("foto-flatpak-ao-vivo", &live);
    let (k, l, c) = (&mut koema_comp, &mut loja, &mut camera);
    section(k, l, &world, "Configurações");
    k.until(l, &world.seen, "Configurações", |s| s.find("switch", "Flatpak").is_some());
    focus(k, l, &world, "switch", "Flatpak");
    k.type_key(l, SPACE);
    k.until(l, &world.seen, "the notice", |s| has(s, "Na sessão ao vivo não dá para ligar o Flatpak"));
    every_look(k, l, &world, c, "ao-vivo-configuracoes");
    card_page(k, l, &world, "compilador");
    k.until(l, &world.seen, "the note", |s| has(s, "Na sessão ao vivo a Loja só mostra os aplicativos"));
    every_look(k, l, &world, c, "ao-vivo-pagina");
    drop((koema_comp, loja, world));
    // Flatpak does not answer: the page of a Flatpak app says so
    let mut broken = setup();
    broken.flatpak.files = vec![("fail-State", flatpak::failure(koema_flatpak::protocol::Failure::Other))];
    let (mut koema_comp, mut loja, world) = open("foto-flatpak-sem-resposta", &broken);
    let (k, l, c) = (&mut koema_comp, &mut loja, &mut camera);
    section(k, l, &world, "Configurações");
    k.until(l, &world.seen, "the notice", |s| has(s, "Não consegui ver como o Flatpak está neste computador"));
    every_look(k, l, &world, c, "sem-resposta");
    drop((koema_comp, loja, world));
    // the lists with the source of each card
    let (mut koema_comp, mut loja, world) = open("foto-flatpak-listas", &setup());
    let (k, l, c) = (&mut koema_comp, &mut loja, &mut camera);
    k.until(l, &world.seen, "the Início", |s| s.find("heading", "Destaques").is_some());
    every_look(k, l, &world, c, "inicio-com-fontes");
    section(k, l, &world, "Utilitários");
    k.until(l, &world.seen, "the category", |s| s.find("grid cell", "Zimbro").is_some());
    every_look(k, l, &world, c, "categoria-com-fontes");
}

/// "Abrir" that did not open (folded and open), in the dark and the light look; and the
/// question of installing with the same id twice. Names are made up; no real name is in them.
#[test]
#[ignore = "pictures"]
fn pictures_of_abrir_that_did_not_open_and_what_comes_along() {
    use flatpak::{focus, has, open_chama_page, open_card, press, setup};
    let mut camera = camera();
    let looks = [("escuro", DARK, ""), ("claro", LIGHT, "")];
    // 1. Abrir of a Flatpak whose runtime is missing
    let (mut koema_comp, mut loja, world) = open("foto-273-abrir", &setup());
    let script = world.runtime_dir.join("bin/abrir-falha");
    executable_file::write_executable(&script, "#!/bin/sh\necho 'error: runtime/org.freedesktop.Platform/x86_64/24.08 not installed' >&2\nexit 1\n".to_owned());
    let entry = format!("[Desktop Entry]\nType=Application\nName=Chama\nExec={}\n", script.display());
    std::fs::write(world.flat.join("exports/share/applications/org.lagoa.Chama.desktop"), entry).unwrap();
    let page = open_chama_page(&mut koema_comp, &mut loja, &world);
    seen_click(&world, &page, "button", "Abrir");
    let page = koema_comp.until(&mut loja, &world.seen, "the sentence", |s| s.says("Não deu para abrir Chama."));
    for (name, shell, appearance) in looks {
        look(&mut koema_comp, &mut loja, &world, shell, appearance);
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("273-abrir-dobrado-{name}"));
    }
    seen_click(&world, &page, "button", "Ver o que o programa escreveu");
    for (name, shell, appearance) in looks {
        look(&mut koema_comp, &mut loja, &world, shell, appearance);
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("273-abrir-aberto-{name}"));
    }
    drop((koema_comp, loja, world));
    // 2. The question of installing: the same id on two branches
    let mut setup = setup();
    let mut ops = flatpak_world::operations("org.lagoa.Faisca", koema_flatpak::types::Action::Install, flatpak_world::METADATA, true);
    let template = ops[0].clone();
    for (branch, download) in [("24.08", 147_800_000), ("23.08", 147_900_000)] {
        let mut extra = template.clone();
        (extra.id, extra.branch, extra.download) = ("org.x.Platform.GL.default".to_owned(), branch.to_owned(), download);
        ops.insert(0, extra);
    }
    setup.flatpak.files.push(("plan-install.json", flatpak_world::plan_json(ops)));
    let (mut koema_comp, mut loja, world) = open("foto-273-vem-junto", &setup);
    open_card(&mut koema_comp, &mut loja, &world, "faisca", "Faísca");
    koema_comp.until(&mut loja, &world.seen, "the chooser", |s| s.find("radio", flatpak::FLATPAK_RADIO).is_some());
    focus(&mut koema_comp, &mut loja, &world, "radio", "Do Arch");
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.until(&mut loja, &world.seen, "the Flatpak chosen", |s| s.find("radio", flatpak::FLATPAK_RADIO).is_some_and(|radio| radio.chosen) && s.find("button", "Instalar").is_some_and(|b| b.sensitive));
    press(&mut koema_comp, &mut loja, &world, "Instalar");
    koema_comp.until(&mut loja, &world.seen, "the question", |s| has(s, "Instalar Faísca do Flathub?") && s.find("button", "Cancelar").is_some());
    for (name, shell, appearance) in looks {
        look(&mut koema_comp, &mut loja, &world, shell, appearance);
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("273-vem-junto-{name}"));
    }
}
