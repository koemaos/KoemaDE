//! Pictures of every new state of the AppImages, for a person to look at, in each look: dark,
//! light, high contrast, text 1.5 and a narrow window. Written to the folder `KOEMA_PICTURES` names.
//! `#[ignore]`d: `cargo test -p koema-loja --test with_koema_comp -- --ignored appimages::photos`.

use super::*;

const LOOKS: [(&str, &str, &str); 5] = [
    ("escuro", "", ""),
    ("claro", "theme = \"Koema Claro\"\n", ""),
    ("alto-contraste", "", "[accessibility]\nhigh_contrast = true\n"),
    ("texto-1-5", "", "[accessibility]\ntext_scale = 1.5\n"),
    ("estreita", "", ""),
];

fn camera() -> camera::Camera {
    let dir = std::env::var_os("KOEMA_PICTURES")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_TARGET_TMPDIR")).join("loja-pictures-254"));
    camera::Camera::in_dir(dir)
}

fn shoot(koema_comp: &mut KoemaComp, loja: &mut Loja, camera: &mut camera::Camera, name: &str) {
    koema_comp.wait(loja, Duration::from_millis(1500));
    let output = koema_comp.outputs[0].clone();
    camera.take(&mut koema_comp.state, &output, name);
}

/// The next card from outside, past the pause that follows an answer.
fn ask_again(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, arg: &str) {
    koema_comp.wait(loja, Duration::from_millis(3300));
    second_start(koema_comp, loja, world, &[arg.to_owned()]);
}

fn keep_two(world: &World) {
    let store = kept(world);
    let made = |name: &str, version: &str| {
        let file = world_file("fotos", name, &app_bytes(None));
        let info = koema_appimage::read(&file);
        let info = koema_appimage::Info { name: name.trim_end_matches(".AppImage").to_owned(), version: Some(version.to_owned()), ..info };
        let record = store.keep(&file, &info, "https://example.org/x.AppImage", None).unwrap();
        store.confirm_executable(&record.id).unwrap();
        record
    };
    made("Pintor Livre.AppImage", "4.2");
    let changed = made("Editor de Notas.AppImage", "1.0");
    std::fs::write(store.folder(&changed.id).join("app.AppImage"), b"changed").unwrap();
}

#[test]
#[ignore = "pictures"]
fn pictures_of_the_appimages() {
    let mut camera = camera();
    for (look, shell, appearance) in LOOKS {
        let server = Server::start();
        server.set("/Tool-1.0-x86_64.AppImage", Resp::ok(app_bytes(None)));
        let link = address(&server.url(1, "/Tool-1.0-x86_64.AppImage"));
        let files: Vec<(&'static str, &'static str)> = vec![("store.toml", "[sources]\nappimage = true\n"), ("shell.toml", shell), ("appearance.toml", appearance)];
        let (mut koema_comp, mut loja, world) = open(&format!("foto-appimages-{look}"), &setup(&server, vec![link], &files));
        if look == "estreita" {
            koema_comp.narrow(&mut loja, 600);
        }
        // the confirmation of a link, with what the site said, then what the file says in the Fila
        card_with(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
        koema_comp.until(&mut loja, &world.seen, "the file", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("cartao-do-link-{look}"));
        let screen = koema_comp.read(&mut loja, &world.seen);
        click(&world, &screen, "Instalar");
        koema_comp.until(&mut loja, &world.seen, "the question", |s| s.find("button", "Guardar").is_some());
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("pergunta-depois-de-ler-{look}"));
        let screen = koema_comp.read(&mut loja, &world.seen);
        click(&world, &screen, "Cancelar");
        // the refusals, and the file of the disk
        ask_again(&mut koema_comp, &mut loja, &world, &address(&disguised()));
        card_with(&mut koema_comp, &mut loja, &world, "Não deu para abrir");
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("cartao-recusado-{look}"));
        let screen = koema_comp.read(&mut loja, &world.seen);
        click(&world, &screen, "Fechar");
        let file = world_file("fotos-arquivo", "Planilha-2.1.AppImage", &app_bytes(None));
        ask_again(&mut koema_comp, &mut loja, &world, &file.display().to_string());
        card_with(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
        koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("cartao-do-arquivo-{look}"));
        let screen = koema_comp.read(&mut loja, &world.seen);
        click(&world, &screen, "Cancelar");
        // a site that does not answer
        ask_again(&mut koema_comp, &mut loja, &world, &address(&server.url(1, "/Nao-existe.AppImage")));
        card_with(&mut koema_comp, &mut loja, &world, "Instalar um AppImage?");
        koema_comp.until(&mut loja, &world.seen, "the failure", |s| s.find("label", "O site não tem este arquivo, ou ele saiu do ar.").is_some() || labels_with(s, "arquivo").len() > 2);
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("cartao-com-erro-{look}"));
        let screen = koema_comp.read(&mut loja, &world.seen);
        click(&world, &screen, "Cancelar");
        // the page, empty and then with what is installed
        go_to_the_page(&mut koema_comp, &mut loja);
        koema_comp.until(&mut loja, &world.seen, "the page", |s| s.says("Nenhum AppImage instalado ainda."));
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("pagina-vazia-{look}"));
        keep_two(&world);
        koema_comp.type_key(&mut loja, HOME);
        koema_comp.type_key(&mut loja, DOWN);
        koema_comp.type_key(&mut loja, UP);
        koema_comp.type_key(&mut loja, DOWN);
        koema_comp.type_key(&mut loja, DOWN);
        koema_comp.until(&mut loja, &world.seen, "the apps", |s| s.says("Pintor Livre") || s.find("button", "Remover Pintor Livre").is_some());
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("pagina-com-aplicativos-{look}"));
        // the end of the page: the installed ones
        koema_comp.chord(&mut loja, &[CTRL, F]);
        koema_comp.type_key(&mut loja, DOWN);
        for _ in 0..3 {
            koema_comp.type_key(&mut loja, 109);
        }
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("pagina-instalados-{look}"));
        // the card of the removal, of the last of the list
        let screen = koema_comp.read(&mut loja, &world.seen);
        let remove = screen.all("button").into_iter().rfind(|b| b.name == "Remover").expect("a Remover");
        world.seen.click(remove);
        card_with(&mut koema_comp, &mut loja, &world, "Remover Pintor Livre?");
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("cartao-de-remover-{look}"));
    }
}

#[test]
#[ignore = "pictures"]
fn pictures_of_the_switch_and_the_extension() {
    let mut camera = camera();
    for (look, shell, appearance) in LOOKS {
        let server = Server::start();
        let files: Vec<(&'static str, &'static str)> = vec![("shell.toml", shell), ("appearance.toml", appearance)];
        let setup = Setup { browsers: vec!["firefox.desktop", "brave-browser.desktop", "chromium.desktop"], ..setup(&server, vec![], &files) };
        let (mut koema_comp, mut loja, world) = open(&format!("foto-extensao-{look}"), &setup);
        if look == "estreita" {
            koema_comp.narrow(&mut loja, 600);
        }
        pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
        let page = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "AppImage").is_some());
        seen_click(&world, &page, "switch", "AppImage");
        card_with(&mut koema_comp, &mut loja, &world, "AppImages ligados");
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("cartao-ligar-{look}"));
        let screen = koema_comp.read(&mut loja, &world.seen);
        click(&world, &screen, "Ver a extensão");
        koema_comp.until(&mut loja, &world.seen, "the lines", |s| s.says("Firefox") && s.says("Extensão da Loja"));
        // down to the section
        for _ in 0..12 {
            koema_comp.type_key(&mut loja, DOWN);
        }
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("configuracoes-extensao-{look}"));
        let page = koema_comp.read(&mut loja, &world.seen);
        seen_click(&world, &page, "switch", "AppImage");
        koema_comp.run_until(&mut loja, "off", |_| !std::fs::read_to_string(world.config.join("store.toml")).unwrap_or_default().contains("appimage = true"));
        // a file or an address with the source off
        let file = world_file("fotos-desligado", "Tool.AppImage", &app_bytes(None));
        ask_again(&mut koema_comp, &mut loja, &world, &file.display().to_string());
        card_with(&mut koema_comp, &mut loja, &world, "Os AppImages estão desligados");
        shoot(&mut koema_comp, &mut loja, &mut camera, &format!("cartao-desligado-{look}"));
    }
}
