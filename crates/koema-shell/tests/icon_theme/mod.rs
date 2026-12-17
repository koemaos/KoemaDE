//! The icons the Shell and the Painel ask the icon theme for, against the theme the image brings.
//!
//! Two things can put a wrong icon on the screen: a name the image's theme lacks, and a program
//! that is shown another theme than the image's (a developer's session hands its own settings
//! down to whatever a test starts). The first is read from the sources and the theme's files; the
//! second is asked of GTK itself, in the Shell's own test environment, which names the file it
//! chose for each name. Pictures would say it too, but only to a person, and they change with the
//! theme's version; the file chosen does not.

use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

use super::*;

/// The theme the image brings: GTK's own default, which `gtk4` depends on the package of.
const IMAGE_THEME: &str = "Adwaita";
/// Where the image keeps its icon themes.
const ICONS: &str = "/usr/share/icons";

/// Names the image's theme lacks that come after one it has, in the list that asks for them: the
/// name another theme (Breeze) gives the same icon. A list goes by the first name the theme has.
const ALTERNATIVES: [&str; 16] = [
    "clock-symbolic",
    "emblem-music-symbolic",
    "internet-web-browser-symbolic",
    "monitor-symbolic",
    "network-bluetooth-activated-symbolic",
    "network-bluetooth-inactive-symbolic",
    "network-bluetooth-symbolic",
    "network-wired-activated-symbolic",
    "network-wireless-disconnected-symbolic",
    "notifications-symbolic",
    "pin-symbolic",
    "preferences-desktop-keyboard-shortcut-symbolic",
    "preferences-desktop-theme-global-symbolic",
    "speedometer-symbolic",
    "system-software-update-symbolic",
    "window-symbolic",
];
/// The one name the image's theme lacks that comes first on purpose: the standard name of the
/// icon, which a theme that has it should show; the list goes on with Adwaita's stand-in.
const STANDARD_FIRST: [&str; 1] = ["system-suspend-symbolic"];
/// Names asked of the theme that the sources spell without the `-symbolic` that marks the others.
const PLAIN: [&str; 2] = ["application-x-executable", "start-here"];

/// The theme `theme` and those it inherits from, as GTK follows them, from its `index.theme`.
fn chain(theme: &str) -> Vec<String> {
    let mut chain = vec![theme.to_owned()];
    let mut next = 0;
    while next < chain.len() {
        let index =
            std::fs::read_to_string(format!("{ICONS}/{}/index.theme", chain[next])).unwrap_or_default();
        let parents = index.lines().find_map(|line| line.strip_prefix("Inherits="));
        for parent in parents
            .unwrap_or_default()
            .split(',')
            .filter(|name| !name.is_empty())
        {
            if !chain.iter().any(|known| known == parent) {
                chain.push(parent.to_owned());
            }
        }
        next += 1;
    }
    chain
}

/// Every icon name the themes of `chain(theme)` have a file for.
fn names_of(theme: &str) -> BTreeSet<String> {
    fn walk(dir: &Path, names: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                walk(&path, names);
            } else if let Some(file) = path.file_name().and_then(|file| file.to_str()) {
                let stem = file.strip_suffix(".symbolic.png").or_else(|| {
                    [".svg", ".svgz", ".png", ".xpm"]
                        .iter()
                        .find_map(|extension| file.strip_suffix(extension))
                });
                names.extend(stem.map(str::to_owned));
            }
        }
    }
    let mut names = BTreeSet::new();
    for theme in chain(theme) {
        walk(&Path::new(ICONS).join(theme), &mut names);
    }
    names
}

/// Whether `text` is an icon name as the sources spell the symbolic ones.
fn is_icon(text: &str) -> bool {
    text.ends_with("-symbolic")
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The icon names in `source` (Rust), in the lists they are written in: names that follow one
/// another, apart from a `=>` or, in an array, a comma, and comments, are one list, the first being
/// the one asked for first (`?` stands for a first that is not written as a name, a constant or a
/// variable). A name alone is a list of its own. Anything but a name ends a list.
fn lists_in(source: &str) -> Vec<Vec<String>> {
    // the constant that stands for a name in the lists that end with it
    let source = source.replace(
        "FALLBACK_ICON",
        &format!("{:?}", koema_shell::volume::FALLBACK_ICON),
    );
    let mut lists = Vec::new();
    let mut list: Vec<String> = Vec::new();
    // what came since the last string, comments and blanks aside, and the brackets open
    let mut between = String::new();
    let mut open: Vec<char> = Vec::new();
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if chars.peek() == Some(&'/') => while chars.next_if(|&c| c != '\n').is_some() {},
            '/' if chars.peek() == Some(&'*') => {
                let mut last = ' ';
                for c in chars.by_ref() {
                    if (last, c) == ('*', '/') {
                        break;
                    }
                    last = c;
                }
            }
            // the character '"' is no string
            '\'' if chars.peek() == Some(&'"') => {
                chars.nth(1);
            }
            '"' => {
                let hashes = between.chars().rev().take_while(|&c| c == '#').count();
                let raw = between[..between.len() - hashes]
                    .strip_suffix('r')
                    .is_some_and(|before| !before.ends_with(|c: char| c.is_alphanumeric() || c == '_'));
                let mut text = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' if !raw => {
                            chars.next();
                        }
                        '"' if !raw => break,
                        '"' if (0..hashes).all(|_| chars.next_if_eq(&'#').is_some()) => break,
                        c => text.push(c),
                    }
                }
                let in_array = open.last() == Some(&'[');
                let joins = !list.is_empty() && (between.trim() == "=>" || in_array && between.trim() == ",");
                if !joins && !list.is_empty() {
                    lists.push(std::mem::take(&mut list));
                }
                // an array whose element before this name is not a name
                let unknown_before = between.trim_end().strip_suffix(',').is_some_and(|before| {
                    in_array
                        && list.is_empty()
                        && !before
                            .rsplit(['[', ','])
                            .next()
                            .unwrap_or_default()
                            .trim()
                            .is_empty()
                });
                if is_icon(&text) {
                    if unknown_before {
                        list.push("?".to_owned());
                    }
                    list.push(text);
                } else if !list.is_empty() {
                    lists.push(std::mem::take(&mut list));
                }
                between.clear();
            }
            c => {
                match c {
                    '[' | '(' | '{' => open.push(c),
                    ']' | ')' | '}' => {
                        open.pop();
                    }
                    _ => {}
                }
                between.push(c);
            }
        }
    }
    lists.extend((!list.is_empty()).then_some(list));
    lists
}

/// The lists of icon names in the Shell's and the Painel's sources.
fn lists_asked_for() -> Vec<Vec<String>> {
    fn files(dir: &Path, found: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                files(&path, found);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                found.push(path);
            }
        }
    }
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found = Vec::new();
    for crate_name in ["koema-shell", "koema-painel"] {
        files(&crates.join(crate_name).join("src"), &mut found);
    }
    assert!(
        found.len() > 50,
        "the sources are where {crates:?} says: {} files",
        found.len()
    );
    let mut lists: Vec<_> = found
        .iter()
        .flat_map(|file| lists_in(&std::fs::read_to_string(file).unwrap()))
        .collect();
    lists.extend(PLAIN.iter().map(|name| vec![(*name).to_owned()]));
    lists
}

/// The names of icons the products ask for that the image's theme must have a file for: all but the
/// alternatives.
fn names_that_must_exist() -> BTreeSet<String> {
    let have = names_of(IMAGE_THEME);
    lists_asked_for()
        .into_iter()
        .flatten()
        .filter(|name| have.contains(name))
        .collect()
}

#[test]
fn the_icon_theme_of_the_image_is_there_to_read() {
    assert_eq!(chain(IMAGE_THEME)[0], IMAGE_THEME);
    let have = names_of(IMAGE_THEME);
    for name in ["folder", "weather-few-clouds-symbolic", "image-missing"] {
        assert!(
            have.contains(name),
            "{name} is in {IMAGE_THEME} and what it inherits"
        );
    }
}

#[test]
fn the_lists_of_icon_names_are_read_from_the_sources() {
    let source = r##"
        const A: [&str; 2] = ["a-symbolic", "b-symbolic"]; // not "x-symbolic"
        let c = 'c'; let q = '"'; /* "y-symbolic" */
        match n { 1 => "c-symbolic", 2 => "d-symbolic" }
        "e-symbolic" => "f-symbolic",
        "e2-symbolic" => "f2-symbolic",
        ["g-symbolic", FALLBACK_ICON, "h-symbolic"];
        from_names(&[name, "l-symbolic"]);
        r#"<node name="i-symbolic"/>"#; "j-symbolic" "k-symbolic" "text"
    "##;
    let fallback = koema_shell::volume::FALLBACK_ICON.to_owned();
    let lists = lists_in(source);
    let expected: Vec<Vec<String>> = vec![
        vec!["a-symbolic".into(), "b-symbolic".into()],
        vec!["c-symbolic".into()],
        vec!["d-symbolic".into()],
        vec!["e-symbolic".into(), "f-symbolic".into()],
        vec!["e2-symbolic".into(), "f2-symbolic".into()],
        vec!["g-symbolic".into(), fallback, "h-symbolic".into()],
        vec!["?".into(), "l-symbolic".into()],
        vec!["j-symbolic".into()],
        vec!["k-symbolic".into()],
    ];
    assert_eq!(lists, expected);
}

/// The rule for every list the Shell and the Painel ask for: the first name is in the theme the
/// image brings, and a name that is not comes after one that is, as an alternative of another
/// theme's. A name that is not, alone or first, is an icon of a missing-icon picture.
#[test]
fn the_first_name_of_every_list_of_icons_is_in_the_theme_the_image_brings() {
    let have = names_of(IMAGE_THEME);
    let lists = lists_asked_for();
    let mut wrong = Vec::new();
    let mut used = BTreeSet::new();
    for list in &lists {
        for (at, name) in list.iter().enumerate() {
            let before = list[..at]
                .iter()
                .any(|before| before == "?" || have.contains(before));
            if name == "?" || have.contains(name) {
                continue;
            }
            let alternative = ALTERNATIVES.contains(&name.as_str()) && before;
            let standard_first = STANDARD_FIRST.contains(&name.as_str())
                && at == 0
                && list.iter().any(|next| have.contains(next));
            if alternative || standard_first {
                used.insert(name.clone());
            } else {
                wrong.push(format!("{name} in {list:?}"));
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "names {IMAGE_THEME} lacks, not an alternative that comes after one it has: {wrong:#?}"
    );
    // an exception that no list needs any more is a name that can go
    let known: BTreeSet<_> = ALTERNATIVES
        .iter()
        .chain(&STANDARD_FIRST)
        .map(|name| (*name).to_owned())
        .collect();
    assert_eq!(
        used, known,
        "the alternatives the lists use, and the ones this test knows"
    );
}

/// The icon of each type of Widget of `koema_config`, the one the Painel's Galeria gives it (a
/// type with no entry there is a test of the Painel's to find), is in the theme the image brings.
#[test]
fn every_type_of_widget_has_an_icon_in_the_theme_the_image_brings() {
    let table = Path::new(env!("CARGO_MANIFEST_DIR")).join("../koema-painel/src/island/gallery.rs");
    let table = std::fs::read_to_string(table).unwrap();
    let have = names_of(IMAGE_THEME);
    let mut wrong = Vec::new();
    for widget in &koema_config::island::Widget::TYPES {
        let name = widget.type_name();
        // the entry reads `entry("<type>", "<icon>", ...`
        let icon = table
            .match_indices(&format!("\"{name}\","))
            .find_map(|(at, found)| {
                let rest = table[at + found.len()..].trim_start().strip_prefix('"')?;
                Some(rest.split('"').next()?.to_owned()).filter(|icon| is_icon(icon))
            });
        if !icon.as_ref().is_some_and(|icon| have.contains(icon)) {
            wrong.push(format!("{name}: {icon:?}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "types of Widget without an icon in {IMAGE_THEME}: {wrong:#?}"
    );
}

/// What the Shell, started by the test as every test starts it, says of the icon theme it is shown
/// and of the file it chooses for each name in `KOEMA_ICON_NAMES`, written to `KOEMA_ICON_REPORT`:
/// the theme, the folders of settings it reads, and a line `<name> <file>` for each.
#[test]
#[ignore]
fn icon_report() {
    use gtk4::{self as gtk, prelude::*};
    let (Some(report), Some(names)) = (
        std::env::var_os("KOEMA_ICON_REPORT"),
        std::env::var_os("KOEMA_ICON_NAMES"),
    ) else {
        return;
    };
    gtk::init().unwrap();
    let display = gtk::gdk::Display::default().unwrap();
    let theme = gtk::IconTheme::for_display(&display);
    let settings = gtk::Settings::default().unwrap();
    let mut text = format!(
        "theme {}\nconfig-dirs {}\n",
        settings.gtk_icon_theme_name().unwrap_or_default(),
        std::env::var("XDG_CONFIG_DIRS").unwrap_or_default()
    );
    for name in std::fs::read_to_string(names).unwrap().lines() {
        let icon = theme.lookup_icon(
            name,
            &[],
            16,
            1,
            gtk::TextDirection::Ltr,
            gtk::IconLookupFlags::empty(),
        );
        let file = icon.file().and_then(|file| file.path());
        text += &format!(
            "{name} {}\n",
            file.map_or("(none)".into(), |file| file.display().to_string())
        );
    }
    std::fs::write(report, text).unwrap();
    loop {
        glib::MainContext::default().iteration(true);
    }
}

/// What [`icon_report`] says when started with `settings` before the program, as `env` takes them.
fn reported_by_the_shell(name: &str, settings: &[&str]) -> (Vec<(String, String)>, PathBuf) {
    let runtime_dir = runtime_dir(name);
    let names = runtime_dir.join("icon-names");
    std::fs::write(
        &names,
        names_that_must_exist().into_iter().collect::<Vec<_>>().join("\n"),
    )
    .unwrap();
    let report = runtime_dir.join("icon-report");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let this = std::env::current_exe().unwrap();
    let (report_setting, names_setting) = (
        format!("KOEMA_ICON_REPORT={}", report.display()),
        format!("KOEMA_ICON_NAMES={}", names.display()),
    );
    let mut command = vec![report_setting.as_str(), names_setting.as_str()];
    command.extend(settings);
    command.extend([
        this.to_str().unwrap(),
        "--ignored",
        "--exact",
        "icon_theme::icon_report",
    ]);
    let mut shell = started_as_the_shell(&runtime_dir, None, None, None, &command);
    koema_comp.run_until(&mut shell, "the report of the icons", |_, _| {
        report.exists().then_some(())
    });
    let text = std::fs::read_to_string(&report).unwrap();
    let lines = text
        .lines()
        .filter_map(|line| line.split_once(' '))
        .map(|(name, file)| (name.to_owned(), file.to_owned()))
        .collect();
    (lines, runtime_dir)
}

/// The test environment shows the Shell the theme the image brings, whatever the machine's own
/// session says of icons, and each icon the Shell and the Painel ask for is drawn from a file of
/// that theme: none of another theme's, none the missing-icon picture.
#[test]
fn the_shell_of_the_tests_is_shown_the_icon_theme_the_image_brings_and_draws_every_icon_from_it() {
    let (report, runtime_dir) = reported_by_the_shell("icon-theme-image", &[]);
    let said = |key: &str| {
        report
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.clone())
    };
    assert_eq!(
        said("theme").as_deref(),
        Some(IMAGE_THEME),
        "the icon theme the Shell is shown"
    );
    // no settings of the machine's session: the folders of settings are the test's own
    let config_dirs = said("config-dirs").unwrap_or_default();
    assert!(
        config_dirs
            .split(':')
            .all(|dir| Path::new(dir).starts_with(&runtime_dir)),
        "the folders of settings of the Shell: {config_dirs}"
    );
    let folders: Vec<_> = chain(IMAGE_THEME)
        .iter()
        .map(|theme| format!("{ICONS}/{theme}/"))
        .collect();
    let wanted = names_that_must_exist();
    let mut wrong = Vec::new();
    for name in &wanted {
        let file = said(name).unwrap_or_default();
        let missing =
            file.ends_with("/image-missing.svg") || file.ends_with("/image-missing.png") || file == "(none)";
        if missing || !folders.iter().any(|folder| file.starts_with(folder)) {
            wrong.push(format!("{name}: {file}"));
        }
    }
    assert!(wrong.is_empty(), "icons not drawn from {IMAGE_THEME}: {wrong:#?}");
    assert!(
        wanted.len() > 100,
        "the names asked of the theme: {}",
        wanted.len()
    );
}

/// Not a test: a window that draws two icons by each way the products have of asking for one
/// (a name, a list of names, the paintable the theme gives) and by the Ilha's own Widget, with
/// the file GTK chooses for each, which it writes to `KOEMA_ICON_PATHS`.
#[test]
#[ignore]
fn icon_paths() {
    use gtk4::{self as gtk, gio, prelude::*};
    let Some(report) = std::env::var_os("KOEMA_ICON_PATHS") else {
        return;
    };
    gtk::init().unwrap();
    let theme = gtk::IconTheme::for_display(&gtk::gdk::Display::default().unwrap());
    let settings = gtk::Settings::default().unwrap();
    let mut text = format!("theme {}\n", settings.gtk_icon_theme_name().unwrap_or_default());
    let grid = gtk::Grid::builder()
        .row_spacing(10)
        .column_spacing(24)
        .margin_top(16)
        .margin_bottom(16)
        .margin_start(16)
        .margin_end(16)
        .build();
    let label = |text: &str| gtk::Label::builder().label(text).xalign(0.0).build();
    let cases: [&[&str]; 2] = [
        &["weather-few-clouds-symbolic"],
        &["network-offline-symbolic", "network-wired-disconnected-symbolic"],
    ];
    let ways = [
        "Image::from_icon_name",
        "Image::from_gicon(ThemedIcon)",
        "IconPaintable",
        "the Ilha's Widget",
    ];
    for (row, way) in ways.iter().enumerate() {
        grid.attach(&label(way), 0, row as i32 + 1, 1, 1);
    }
    let direction = gtk::TextDirection::Ltr;
    let flags = gtk::IconLookupFlags::empty();
    for (column, names) in cases.iter().enumerate() {
        let column = column as i32 + 1;
        grid.attach(&label(names[0]), column, 0, 1, 1);
        let themed = gio::ThemedIcon::from_names(names);
        let by_name = theme.lookup_icon(names[0], &[], 48, 1, direction, flags);
        let by_list = theme.lookup_by_gicon(&themed, 48, 1, direction, flags);
        let by_paintable = theme.lookup_icon(names[0], &names[1..], 48, 1, direction, flags);
        let images = [
            gtk::Image::from_icon_name(names[0]),
            gtk::Image::from_gicon(&themed),
            gtk::Image::from_paintable(Some(&by_paintable)),
        ];
        for (row, image) in images.iter().enumerate() {
            image.set_pixel_size(48);
            grid.attach(image, column, row as i32 + 1, 1, 1);
        }
        let weather = koema_shell::weather::view::island_weather(&koema_shell::weather::view::sample());
        grid.attach(&weather, column, 4, 1, 1);
        if column == 2 {
            weather.set_visible(false);
        }
        for (way, found) in
            ["by name", "by list", "by paintable"]
                .iter()
                .zip([by_name, by_list, by_paintable])
        {
            let file = found.file().and_then(|file| file.path());
            text += &format!(
                "case {column} {way} {}\n",
                file.map_or("(none)".into(), |file| file.display().to_string())
            );
        }
    }
    let window = gtk::Window::builder()
        .title("Caminhos do ícone")
        .default_width(560)
        .child(&grid)
        .build();
    window.present();
    glib::timeout_add_local_once(Duration::from_millis(500), move || {
        std::fs::write(report, text).unwrap()
    });
    loop {
        glib::MainContext::default().iteration(true);
    }
}

/// The two icons, by each way, in the environment the tests give the Shell and in the one a
/// developer's session would hand down (`XDG_CONFIG_DIRS` as this process has it), as pictures
/// in `KOEMA_PICTURES` and the files GTK chose for each, printed.
#[test]
#[ignore]
fn pictures_of_the_icon_paths_in_both_environments() {
    let Some(mut camera) = super::camera::Camera::new() else {
        return;
    };
    let session = std::env::var("XDG_CONFIG_DIRS").unwrap_or_default();
    let handed_down = format!("XDG_CONFIG_DIRS={session}");
    for (name, setting) in [
        ("ambiente-da-sessao", Some(&handed_down)),
        ("ambiente-da-imagem", None),
    ] {
        let runtime_dir = runtime_dir(&format!("icon-paths-{name}"));
        let report = runtime_dir.join("icon-paths");
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", (1280, 720));
        let this = std::env::current_exe().unwrap();
        let report_setting = format!("KOEMA_ICON_PATHS={}", report.display());
        let mut command = vec![report_setting.as_str()];
        command.extend(setting.map(String::as_str));
        command.extend([
            this.to_str().unwrap(),
            "--ignored",
            "--exact",
            "icon_theme::icon_paths",
        ]);
        let mut shell = started_as_the_shell(&runtime_dir, None, None, None, &command);
        koema_comp.run_until(&mut shell, "the window of the icons", |_, _| {
            report.exists().then_some(())
        });
        koema_comp.idle(&mut shell);
        let output = koema_comp.outputs[0].clone();
        camera.take(
            &mut koema_comp.state,
            &output,
            &format!("caminhos-do-icone-{name}"),
        );
        eprintln!("PATHS {name}\n{}", std::fs::read_to_string(&report).unwrap());
    }
}
