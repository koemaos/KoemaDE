//! The Aplicativos padrão page: fake app files and a made-up config folder go in, the rows and the
//! lines of `mimeapps.list` come out. Every case has a folder of its own under the tests' target
//! folder, and the model takes its folders in an `Env`, never from this machine's environment:
//! `$HOME/.config/mimeapps.list` cannot be reached from here.

use std::path::{Path, PathBuf};

use koema_painel::{
    aplicativos::{self, Env, Row},
    pages, pages_named,
};

use crate::config_dir;

struct Case {
    dir: PathBuf,
    env: Env,
}

fn case(name: &str) -> Case {
    let root = config_dir(name);
    let env = Env {
        config_home: root.join("config"),
        config_dirs: vec![root.join("etc-xdg")],
        data_home: root.join("data"),
        data_dirs: vec![root.join("share")],
    };
    Case {
        dir: root.join("config/koema"),
        env,
    }
}

fn app(case: &Case, id: &str, name: &str, extra: &str) {
    let dir = case.env.data_dirs[0].join("applications");
    std::fs::create_dir_all(&dir).unwrap();
    let entry = format!("[Desktop Entry]\nType=Application\nName={name}\nExec=true\n{extra}\n");
    std::fs::write(dir.join(id), entry).unwrap();
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn row(case: &Case, kind: &str) -> Row {
    aplicativos::rows(&case.dir, &case.env)
        .into_iter()
        .find(|row| row.kind == kind)
        .unwrap()
}

fn ids(row: &Row) -> Vec<&str> {
    row.apps.iter().map(|app| app.id.as_str()).collect()
}

#[test]
fn the_candidates_are_the_apps_that_declare_the_main_type() {
    let case = case("aplicativos-candidates");
    app(
        &case,
        "zeta.desktop",
        "Zeta",
        "MimeType=x-scheme-handler/https;x-scheme-handler/http;",
    );
    app(&case, "alfa.desktop", "Alfa", "MimeType=x-scheme-handler/https;");
    app(&case, "so-html.desktop", "Só HTML", "MimeType=text/html;");
    app(
        &case,
        "escondido.desktop",
        "Escondido",
        "NoDisplay=true\nMimeType=x-scheme-handler/https;",
    );
    let browser = row(&case, "navegador");
    // by name, and only the ones that declare https
    assert_eq!(ids(&browser), ["alfa.desktop", "zeta.desktop"]);
    assert_eq!(browser.chosen, None);
    assert_eq!(browser.missing, None);
}

#[test]
fn a_kind_with_no_app_has_no_candidate() {
    let case = case("aplicativos-none");
    app(&case, "alfa.desktop", "Alfa", "MimeType=application/pdf;");
    assert!(row(&case, "email").apps.is_empty());
    assert_eq!(ids(&row(&case, "pdf")), ["alfa.desktop"]);
}

#[test]
fn choosing_writes_every_type_of_the_kind_and_keeps_the_rest_of_the_file() {
    let case = case("aplicativos-choose");
    app(&case, "alfa.desktop", "Alfa", "MimeType=x-scheme-handler/https;");
    let list = case.env.user_list();
    write(
        &list,
        "# meu arquivo\n[Default Applications]\nimage/png=visor.desktop;\nx-scheme-handler/http=velho.desktop;\n\n\
         [Added Associations]\ntext/plain=editor.desktop;\n",
    );
    aplicativos::choose(&case.dir, &case.env, "navegador", "alfa.desktop").unwrap();
    let text = std::fs::read_to_string(&list).unwrap();
    for line in [
        "# meu arquivo",
        "image/png=visor.desktop;",
        "x-scheme-handler/https=alfa.desktop;",
        "x-scheme-handler/http=alfa.desktop;",
        "text/html=alfa.desktop;",
        "[Added Associations]",
        "text/plain=editor.desktop;",
    ] {
        assert!(text.lines().any(|one| one == line), "{line}\n{text}");
    }
    assert!(!text.contains("velho.desktop"), "{text}");
    // at once: the row reads it back
    assert_eq!(row(&case, "navegador").chosen.as_deref(), Some("alfa.desktop"));
}

#[test]
fn choosing_makes_the_file_and_its_folder_when_there_are_none() {
    let case = case("aplicativos-new-file");
    app(&case, "leitor.desktop", "Leitor", "MimeType=application/pdf;");
    aplicativos::choose(&case.dir, &case.env, "pdf", "leitor.desktop").unwrap();
    let text = std::fs::read_to_string(case.env.user_list()).unwrap();
    assert_eq!(text, "[Default Applications]\napplication/pdf=leitor.desktop;\n");
}

#[test]
fn a_chosen_app_that_is_gone_is_said_and_the_system_default_stands_in() {
    let case = case("aplicativos-gone");
    app(&case, "alfa.desktop", "Alfa", "MimeType=x-scheme-handler/https;");
    write(
        &case.env.data_dirs[0].join("applications/mimeapps.list"),
        "[Default Applications]\nx-scheme-handler/https=alfa.desktop;\n",
    );
    write(
        &case.env.user_list(),
        "[Default Applications]\nx-scheme-handler/https=desinstalado.desktop;\n",
    );
    let browser = row(&case, "navegador");
    assert_eq!(browser.missing.as_deref(), Some("desinstalado.desktop"));
    assert_eq!(browser.chosen.as_deref(), Some("alfa.desktop"));
    // and with no other default, nothing is shown as chosen
    std::fs::remove_file(case.env.data_dirs[0].join("applications/mimeapps.list")).unwrap();
    let browser = row(&case, "navegador");
    assert_eq!(browser.chosen, None);
    assert_eq!(browser.missing.as_deref(), Some("desinstalado.desktop"));
}

#[test]
fn a_file_that_is_not_readable_is_never_overwritten() {
    let case = case("aplicativos-broken");
    app(&case, "alfa.desktop", "Alfa", "MimeType=application/pdf;");
    write(&case.env.user_list(), "isto nao e um arquivo de chaves\n");
    assert!(aplicativos::choose(&case.dir, &case.env, "pdf", "alfa.desktop").is_err());
    assert_eq!(
        std::fs::read_to_string(case.env.user_list()).unwrap(),
        "isto nao e um arquivo de chaves\n"
    );
}

#[test]
fn the_terminal_is_the_shortcuts_terminal_and_the_browser_clears_the_shortcuts_browser() {
    let case = case("aplicativos-shared");
    app(
        &case,
        "kitty.desktop",
        "kitty",
        "Categories=System;TerminalEmulator;",
    );
    app(
        &case,
        "foot.desktop",
        "foot",
        "Categories=System;TerminalEmulator;",
    );
    app(&case, "alfa.desktop", "Alfa", "MimeType=x-scheme-handler/https;");
    app(&case, "beta.desktop", "Beta", "MimeType=x-scheme-handler/https;");
    let file = case.dir.join("koema-comp.toml");
    write(
        &file,
        "[shortcuts]\nterminal = \"kitty.desktop\"\nbrowser = \"beta.desktop\"\nopen_terminal = \"Mod+T\"\n",
    );
    // what the shortcuts already have is what the page shows
    let terminal = row(&case, "terminal");
    assert_eq!(ids(&terminal), ["", "foot.desktop", "kitty.desktop"]);
    assert_eq!(terminal.chosen.as_deref(), Some("kitty.desktop"));
    assert_eq!(row(&case, "navegador").chosen.as_deref(), Some("beta.desktop"));

    aplicativos::choose(&case.dir, &case.env, "terminal", "foot.desktop").unwrap();
    aplicativos::choose(&case.dir, &case.env, "navegador", "alfa.desktop").unwrap();
    let text = std::fs::read_to_string(&file).unwrap();
    assert_eq!(
        text,
        "[shortcuts]\nterminal = \"foot.desktop\"\nopen_terminal = \"Mod+T\"\n"
    );
    assert_eq!(row(&case, "navegador").chosen.as_deref(), Some("alfa.desktop"));
    // the Atalhos page shows the same terminal
    let atalhos = koema_painel::shortcuts::page_for(
        &case.dir,
        None,
        &koema_painel::shortcuts::Programs { terminals: vec![] },
    );
    let terminal = atalhos
        .settings
        .iter()
        .find(|s| s.path == ["shortcuts", "terminal"])
        .unwrap();
    assert_eq!(terminal.value.as_str(), Some("foot.desktop"));

    // the default of the terminal takes the key out; one that is gone is said
    aplicativos::choose(&case.dir, &case.env, "terminal", "").unwrap();
    assert!(!std::fs::read_to_string(&file).unwrap().contains("\nterminal = "));
    write(&file, "[shortcuts]\nterminal = \"sumiu.desktop\"\n");
    let terminal = row(&case, "terminal");
    assert_eq!(terminal.missing.as_deref(), Some("sumiu.desktop"));
    assert_eq!(terminal.chosen.as_deref(), Some(""));
}

#[test]
fn the_page_is_in_the_sistema_group_and_found_by_its_name() {
    let dir = config_dir("aplicativos-search");
    let all = pages(&dir);
    let page = all.iter().find(|page| page.id == aplicativos::ID).unwrap();
    assert_eq!(
        (page.group.as_str(), page.name.as_str()),
        ("Sistema", "Aplicativos padrão")
    );
    let named = pages_named(&all, "aplicativos padrao");
    assert_eq!(
        named.iter().map(|&i| all[i].id).collect::<Vec<_>>(),
        [aplicativos::ID]
    );
}

#[test]
fn choosing_images_also_writes_the_other_image_types_the_app_declares_and_nothing_else() {
    let case = case("aplicativos-subject-family-92");
    app(
        &case,
        "visor.desktop",
        "Visor",
        "MimeType=image/png;image/bmp;image/svg+xml;video/mp4;",
    );
    aplicativos::choose(&case.dir, &case.env, "imagens", "visor.desktop").unwrap();
    let text = std::fs::read_to_string(case.env.user_list()).unwrap();
    for line in ["image/png", "image/bmp", "image/svg+xml"] {
        assert!(text.contains(&format!("{line}=visor.desktop;")), "{line}\n{text}");
    }
    assert!(!text.contains("video/mp4"), "{text}");
}

#[test]
fn choosing_a_text_editor_leaves_the_browsers_html_alone() {
    let case = case("aplicativos-texto-leaves-html-92");
    app(
        &case,
        "editor.desktop",
        "Editor",
        "MimeType=text/plain;text/markdown;text/html;",
    );
    aplicativos::choose(&case.dir, &case.env, "texto", "editor.desktop").unwrap();
    let text = std::fs::read_to_string(case.env.user_list()).unwrap();
    assert!(text.contains("text/markdown=editor.desktop;"), "{text}");
    assert!(!text.contains("text/html"), "{text}");
}

#[test]
fn switching_back_takes_out_the_lines_written_for_the_previous_app_only() {
    let case = case("aplicativos-switch-back-93");
    let types = "image/png;image/jpeg;image/gif;image/webp;";
    app(
        &case,
        "eog.desktop",
        "Eog",
        &format!("MimeType={types}image/bmp;image/svg+xml;"),
    );
    app(&case, "loupe.desktop", "Loupe", &format!("MimeType={types}"));
    app(&case, "other.desktop", "Other", "MimeType=image/tiff;");
    write(
        &case.env.user_list(),
        "# mine\n[Default Applications]\nimage/tiff=other.desktop;\ntext/html=eog.desktop;\n\
         video/mp4=eog.desktop;\nimage/jpg=eog.desktop;other.desktop;\n\
         [Added Associations]\nimage/bmp=eog.desktop;\n",
    );
    aplicativos::choose(&case.dir, &case.env, "imagens", "eog.desktop").unwrap();
    let text = std::fs::read_to_string(case.env.user_list()).unwrap();
    assert!(text.contains("image/svg+xml=eog.desktop;"), "{text}");
    aplicativos::choose(&case.dir, &case.env, "imagens", "loupe.desktop").unwrap();
    let text = std::fs::read_to_string(case.env.user_list()).unwrap();
    assert!(!text.contains("image/svg+xml"), "{text}");
    assert!(!text.contains("[Default Applications]\nimage/bmp"), "{text}");
    for kept in [
        "# mine",
        "image/png=loupe.desktop;",
        "image/tiff=other.desktop;",
        "text/html=eog.desktop;",
        "video/mp4=eog.desktop;",
        "image/jpg=eog.desktop;other.desktop;",
        "image/bmp=eog.desktop;",
    ] {
        assert!(text.contains(kept), "{kept}\n{text}");
    }
}
