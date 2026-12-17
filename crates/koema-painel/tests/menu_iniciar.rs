//! The Painel de Configurações in the Menu Iniciar: its app file, as shipped in `data/`, goes
//! into an applications folder of its own, and the Menu Iniciar's real source of apps lists it.
//! GIO reads the app folders and the desktop's name once per process, so this binary has this
//! one test, which sets them before any GIO call. Never starts the Painel.

use std::path::{Path, PathBuf};

use gtk4::prelude::*;
use koema_painel::{APP_ID, App, Control, taskbar};
use koema_shell::start_menu::{installed, search};

#[test]
fn the_menu_iniciar_lists_the_painel_by_its_app_file_with_its_name_and_icon() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("menu-iniciar");
    let _ = std::fs::remove_dir_all(&root);
    let applications = root.join("data/applications");
    let system = root.join("system");
    std::fs::create_dir_all(&applications).unwrap();
    std::fs::create_dir_all(&system).unwrap();
    let file = format!("{APP_ID}.desktop");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("data").join(&file),
        applications.join(&file),
    )
    .unwrap();
    // an app is listed only when its command is installed: as a package puts it on the PATH
    let installed_at = Path::new(env!("CARGO_BIN_EXE_koema-painel")).parent().unwrap();
    // SAFETY: the only test of this binary, before anything reads the environment
    unsafe {
        std::env::set_var("XDG_DATA_HOME", root.join("data"));
        // none of this machine's apps
        std::env::set_var("XDG_DATA_DIRS", &system);
        // as Koema Comp sets it for what it starts
        std::env::set_var("XDG_CURRENT_DESKTOP", "Koema");
        std::env::set_var("PATH", installed_at);
        // the app file's Name[pt_BR] and Keywords[pt_BR]: GLib takes the language from the
        // variables, a locale that is not generated is no matter
        std::env::set_var("LANGUAGE", "pt_BR");
    }

    let (entries, infos) = installed();
    let ids: Vec<_> = entries.iter().map(|e| e.id.as_str()).collect();
    // named after the app id, the window's app id, which ties the window to its app file
    assert_eq!(ids, [file.as_str()]);
    assert_eq!(entries[0].name, "Painel de Configurações");
    assert_eq!(
        infos[0]
            .icon()
            .and_then(|icon| IconExt::to_string(&icon))
            .as_deref(),
        Some("org.koema.PainelDeConfiguracoes")
    );
    assert_eq!(infos[0].executable(), Some(PathBuf::from("koema-painel")));
    for text in ["painel", "configuracoes", "preferências", "papel de parede"] {
        assert_eq!(search(&entries, text).len(), 1, "typed {text:?}");
    }

    // pinned, on the Barra de Tarefas page and its preview: an installed app by its name and
    // icon, one not installed by its id
    let config = root.join("config");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("pinned.toml"),
        format!("apps = [\"gone.desktop\", \"{file}\"]\n"),
    )
    .unwrap();
    let page = taskbar::page(&config);
    let shown = vec![
        App {
            id: "gone.desktop".into(),
            name: "gone.desktop".into(),
            icon: None,
        },
        App {
            id: file.clone(),
            name: "Painel de Configurações".into(),
            icon: Some("org.koema.PainelDeConfiguracoes".into()),
        },
    ];
    assert_eq!(page.settings[0].control, Control::Apps(shown.clone()));
    assert_eq!(page.preview.unwrap().apps, shown);
}
