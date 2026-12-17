//! Not compared: pictures of the pages that say once why every line of them is out of reach (a
//! service that is not there, the window mode) and of one that is dimmed in part, which keeps its
//! lines' own reasons, in both Temas, in the window the Painel opens with on a 1280x800 monitor.
//! Run with the folder for the PNGs in `KOEMA_PICTURES`; each picture has its tree in `<name>.txt`:
//!
//! `KOEMA_PICTURES=<folder> cargo test -p koema-painel --test with_koema_comp pictures_of_the_page_notice -- --ignored`
use super::*;

/// The pages: the id, what the search finds it by, and whether the service answers.
const PAGES: [(&str, &str, bool); 10] = [
    ("rede", "rede", false),
    ("bluetooth", "bluetooth", false),
    ("energia", "energia", false),
    ("impressoras", "impressoras", false),
    ("datahora", "data e hora", false),
    ("idioma", "idioma", false),
    ("atualizacoes", "atualizacoes", false),
    ("usuarios", "usuarios", false),
    // the window mode, with no service to ask
    ("mouse", "mouse e touchpad", true),
    // dimmed in part: only the scale is there in the window mode
    ("monitores", "monitores", true),
];

#[test]
#[ignore]
fn pictures_of_the_page_notice() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let dir = PathBuf::from(std::env::var_os("KOEMA_PICTURES").unwrap());
    std::fs::create_dir_all(&dir).unwrap();
    let wanted = std::env::var("KOEMA_PAGES").unwrap_or_default();
    for (id, search, present) in PAGES
        .iter()
        .filter(|(id, ..)| wanted.is_empty() || wanted.split(',').any(|wanted| wanted == *id))
    {
        let mut fakes = None;
        let name = format!("n233-{id}");
        let prepare = |runtime_dir: &Path| {
            fakes = Some(service_pictures::backing(id, *present && *id != "mouse", runtime_dir))
        };
        let (mut koema_comp, mut painel, config, seen) = open_sized(&name, (1280, 800), prepare);
        koema_comp.search(&mut painel, &seen, search);
        koema_comp.wait(&mut painel, Duration::from_secs(3));
        for (look, accessibility, shell) in &LOOKS[..2] {
            std::fs::write(config.join("appearance.toml"), accessibility).unwrap();
            std::fs::write(config.join("shell.toml"), shell).unwrap();
            koema_comp.wait(&mut painel, Duration::from_secs(2));
            let picture = format!("{id}-{look}");
            let output = koema_comp.outputs[0].clone();
            camera.take(&mut koema_comp.state, &output, &picture);
            let page = koema_comp.read(&mut painel, &seen);
            std::fs::write(dir.join(format!("{picture}.txt")), page.dump()).unwrap();
        }
        assert_eq!(painel.ended, None, "{name}");
        drop(fakes);
    }
}

/// With no network service every line of Rede is dimmed for the same reason: the page says it once,
/// and each line keeps it for the screen reader.
#[test]
fn a_page_whose_lines_are_all_out_of_reach_for_one_reason_says_it_once() {
    let why = "O serviço de rede não está rodando";
    let mut fakes = None;
    let prepare = |runtime_dir: &Path| fakes = Some(service_pictures::backing("rede", false, runtime_dir));
    let (mut koema_comp, mut painel, _config, seen) = open_sized("n233-rede", (1280, 800), prepare);
    koema_comp.search(&mut painel, &seen, "rede");
    let page = koema_comp.until(&mut painel, &seen, "the notice", |page| {
        page.names("label").contains(&why)
    });
    let said = page.names("label").into_iter().filter(|label| *label == why).count();
    assert_eq!(said, 1, "{}", page.dump());
    let lines = page
        .all("group")
        .into_iter()
        .filter(|line| seen.description(line) == why)
        .count();
    assert_eq!(lines, 2, "{}", page.dump());
    drop(fakes);
}
