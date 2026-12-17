//! The Menu Iniciar's finishing touches against Koema Comp and the real shell: the foot with its five
//! buttons (with large text and a long user name too), the room left for the Ilha at the top, and
//! the list of results never showing a row cut in half. Nothing here suspends, locks, restarts
//! or powers off the machine it runs on: the shell's system bus is the test's private one, where
//! a fake logind only records what it is asked, and locking and quitting are asked of the test's
//! own Koema Comp.

use super::*;
use crate::{private_accounts::Accounts, private_logind::Logind};

const ALT_S: &[u32] = &[56, 31];
const KEY_ESC: u32 = 1;
/// The Menu's window, as the accessibility tree names it.
const MENU: &str = "Menu Iniciar do monitor headless-1";
/// A user whose name is longer than the foot has room for.
const LONG_NAME: &str = "Maria Aparecida de Albuquerque e Souza Exemplo Cavalcanti";
const LARGE_TEXT: &str = "[accessibility]\ntext_scale = 1.5\n";

/// What a test of the Menu starts: the real shell with the apps of the pictures on a monitor of
/// `size`, a user, a fake logind and the shell's own `Seen`.
struct Session {
    // the shell goes first, then what it talks to
    shell: ShellSupervisor,
    koema_comp: KoemaComp,
    seen: Seen,
    logind: Logind,
    _accounts: Accounts,
    _system: Bus,
}

impl Session {
    /// `name` is the test's own, for its folder; `appearance` is the whole `appearance.toml`;
    /// `island_toml` the Ilha, which is none when it is `bar = []`.
    fn start(name: &str, size: (i32, i32), user: &str, appearance: &str, island_toml: &str) -> Self {
        Self::start_with(name, size, user, appearance, island_toml, |_| ())
    }

    /// [`start`](Self::start), with `prepare` given the runtime folder before the shell starts: the
    /// shell does not see app files put there after it did.
    fn start_with(
        name: &str,
        size: (i32, i32),
        user: &str,
        appearance: &str,
        island_toml: &str,
        prepare: impl FnOnce(&std::path::Path),
    ) -> Self {
        let runtime_dir = runtime_dir(name);
        pin(&runtime_dir, &[]);
        island(&runtime_dir, island_toml);
        pictures::menu::install_apps(&runtime_dir);
        prepare(&runtime_dir);
        std::fs::write(runtime_dir.join("config/koema/appearance.toml"), appearance).unwrap();
        let system = Bus::system(&runtime_dir);
        let logind = Logind::start(&system.address);
        let icons = runtime_dir.join("icons");
        std::fs::create_dir_all(&icons).unwrap();
        let uid = rustix::process::getuid().as_raw();
        let accounts = Accounts::start(&system.address, uid, "maria", user, false, &icons);
        let seen = Seen::start(&format!("shell-{name}"));
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", size);
        let data_dirs = format!(
            "XDG_DATA_DIRS={}",
            system_data_without_apps(&runtime_dir).display()
        );
        let command = [data_dirs.as_str(), env!("CARGO_BIN_EXE_koema-shell")];
        let mut shell = started_as_the_shell(&runtime_dir, Some("cairo"), None, Some(&seen), &command);
        koema_comp.run_until(&mut shell, "the bar", |k, s| k.bars_with_blur(s, 3));
        Self {
            shell,
            koema_comp,
            seen,
            logind,
            _accounts: accounts,
            _system: system,
        }
    }

    /// The Menu as the accessibility tree has it.
    fn menu(&self) -> seen::Screen {
        self.seen.screen().window(MENU)
    }

    /// Opens the Menu by the keyboard, once it has its parts, and gives its Painel.
    fn open(&mut self) -> Panel {
        self.koema_comp.chord(ALT_S);
        let panel = self
            .koema_comp
            .run_until(&mut self.shell, "the Menu with the keyboard", |k, s| {
                k.panel_with_the_keyboard(s)
            });
        let seen = &self.seen;
        self.koema_comp
            .run_until(&mut self.shell, "the Menu's parts", |_, _| {
                seen.screen()
                    .window(MENU)
                    .find("button", "Desligar")
                    .is_some()
                    .then_some(())
            });
        panel
    }

    /// Esc until the Menu is gone.
    fn close(&mut self) {
        while !self.koema_comp.panels(&self.shell).is_empty() {
            self.koema_comp.type_key(KEY_ESC);
            self.koema_comp.idle(&mut self.shell);
        }
    }

    /// Where each button of the foot is, in the Menu: `(x, y, width, height)`.
    fn foot(&self, names: &[&str]) -> Vec<(i32, i32, i32, i32)> {
        let menu = self.menu();
        names
            .iter()
            .map(|name| {
                let button = menu
                    .find("button", name)
                    .unwrap_or_else(|| panic!("{name:?}: {}", menu.dump()));
                self.seen.place(button).expect("the button is there")
            })
            .collect()
    }

    /// Where the list the Menu shows rests on the foot: how many of its rows are whole above the
    /// foot, how many are not shown at all, and the rows that the foot's top edge cuts, each with
    /// its name, top and bottom. The foot's top is found from its buttons: the accessibility tree
    /// puts a button's top where the foot's own is, less a pixel, since it leaves out the foot's
    /// border and padding (which the pictures show: the list ends where the foot's line is).
    fn rows(&self) -> (usize, usize, Vec<(String, i32, i32)>) {
        let menu = self.menu();
        let button = menu.find("button", "Desligar").expect("the foot");
        let foot_top = self.seen.place(button).expect("the button is there").1 + 1;
        let (mut whole, mut hidden, mut cut) = (0, 0, Vec::new());
        for row in menu.nodes().iter().filter(|node| node.role == "list item") {
            let (_, top, _, height) = self.seen.place(row).expect("the row is there");
            // a pixel or two of the tree's rounding
            match (top + height <= foot_top + 2, top >= foot_top - 2) {
                (true, _) => whole += 1,
                (_, true) => hidden += 1,
                _ => cut.push((row.name.clone(), top, top + height)),
            }
        }
        (whole, hidden, cut)
    }
}

/// The power menu's order, the foot's too.
const POWER: [&str; 5] = ["Bloquear", "Suspender", "Reiniciar", "Desligar", "Sair"];

/// The foot has the five buttons of the power menu, in its order, to the right of the user, all
/// of one size and in one line; Suspender asks nothing and suspends through logind (the test's own,
/// which does nothing); the question of the others still takes the foot's place.
#[test]
fn the_foot_has_the_power_menus_five_buttons_in_its_order_and_suspending_asks_nothing() {
    let mut menu = Session::start(
        "menu-rodape-cinco",
        (1920, 1080),
        "Maria Exemplo",
        "",
        "bar = []\n",
    );
    let panel = menu.open();
    let user = menu.foot(&["Maria Exemplo"])[0];
    let buttons = menu.foot(&POWER);
    for pair in buttons.windows(2) {
        assert!(
            pair[0].0 + pair[0].2 <= pair[1].0,
            "left to right, none over another: {buttons:?}"
        );
    }
    assert!(
        user.0 + user.2 <= buttons[0].0,
        "the user is at the left of the buttons: {user:?} {buttons:?}"
    );
    assert!(
        buttons
            .iter()
            .all(|button| (button.2, button.3) == (buttons[0].2, buttons[0].3)),
        "one size: {buttons:?}"
    );
    assert!(
        buttons.iter().all(|button| button.1 == buttons[0].1),
        "one line: {buttons:?}"
    );
    let right = buttons[4].0 + buttons[4].2;
    assert!(
        right <= panel.geometry.size.w - 12,
        "the last button ends inside the foot's padding: {right} in {}",
        panel.geometry.size.w
    );
    // this Koema Comp cannot lock: the button is there, dimmed
    let screen = menu.menu();
    assert!(!screen.find("button", "Bloquear").unwrap().sensitive);
    for name in &POWER[1..] {
        assert!(screen.find("button", name).unwrap().sensitive, "{name}");
    }

    // Suspender acts at the click and the Menu goes on as it was, with no question
    assert!(menu.logind.acted().is_empty());
    let suspend = screen.find("button", "Suspender").unwrap();
    menu.seen.click(suspend);
    let logind = &menu.logind;
    menu.koema_comp
        .run_until(&mut menu.shell, "logind is asked to suspend", |_, _| {
            (logind.acted().len() == 1).then_some(())
        });
    assert_eq!(menu.logind.acted(), [("Suspend".to_owned(), false)]);
    menu.koema_comp.idle(&mut menu.shell);
    let screen = menu.menu();
    assert!(screen.find("button", "Cancelar").is_none() && screen.find("button", "Desligar").is_some());

    // Sair asks first, in place of the buttons, as Reiniciar and Desligar do
    menu.seen.click(screen.find("button", "Sair").unwrap());
    let seen = &menu.seen;
    menu.koema_comp
        .run_until(&mut menu.shell, "the question", |_, _| {
            seen.screen().window(MENU).says("Sair agora?").then_some(())
        });
    assert!(menu.menu().find("button", "Suspender").is_none());
    menu.koema_comp.type_key(KEY_ESC);
    let seen = &menu.seen;
    menu.koema_comp
        .run_until(&mut menu.shell, "Esc gives up", |_, _| {
            seen.screen().window(MENU).find("button", "Suspender").map(|_| ())
        });
    assert_eq!(menu.logind.acted().len(), 1, "nothing else was done");
}

/// The five buttons fit and stay where they are with the text 1.5 times larger and a user whose
/// name is longer than the foot: the Menu keeps its width, the name gives way (it is cut with an
/// ellipsis), the buttons stay whole and in one line, and the user's button keeps its place.
#[test]
fn the_foot_keeps_five_buttons_whole_with_large_text_and_a_long_user_name() {
    for (monitor, width) in [((1920, 1080), 648), ((640, 480), 616)] {
        for (scale, appearance) in [("normal", ""), ("grande", LARGE_TEXT)] {
            let name = format!("menu-rodape-longo-{width}-{scale}");
            let mut menu = Session::start(&name, monitor, LONG_NAME, appearance, "bar = []\n");
            let panel = menu.open();
            assert_eq!(panel.geometry.size.w, width, "{scale}: the Menu's width");
            let buttons = menu.foot(&POWER);
            let user = menu.foot(&[LONG_NAME])[0];
            assert!(
                user.0 + user.2 <= buttons[0].0,
                "{width} {scale}: the user ends before the buttons: {user:?} {buttons:?}"
            );
            for pair in buttons.windows(2) {
                assert!(pair[0].0 + pair[0].2 <= pair[1].0, "{scale}: {buttons:?}");
            }
            assert!(
                buttons
                    .iter()
                    .all(|button| button.1 == buttons[0].1 && button.3 >= 36),
                "{width} {scale}: one line, tall enough to click: {buttons:?}"
            );
            let right = buttons[4].0 + buttons[4].2;
            assert!(
                right <= width - 12,
                "{width} {scale}: the last button is inside: {right}: {buttons:?}"
            );
            // the name is shortened, not the Menu widened: the user's button is at most what is
            // left of the foot
            assert!(
                user.2 <= width - 24 - 5 * 40 - 4 * 4 - 8,
                "{width} {scale}: {user:?}"
            );
            menu.close();
        }
    }
}

/// The room the Menu leaves at the top is what the bars of the Ilha really take, not a number
/// that suits the Ilha of the Tema in the box: two bars, one over the other, or the text 1.5 times
/// larger, which makes the bar taller. The Menu starts 12 px below the last bar, and is as tall as
/// that leaves it room for (less what makes its list end on a whole row).
#[test]
fn the_menu_leaves_the_top_to_the_ilha_as_tall_as_it_really_is() {
    let one = "[[bar]]\nname = \"main\"\ncenter = [\"clock\"]\n";
    let two = format!("{one}\n[[bar]]\nname = \"second\"\ncenter = [\"clock\"]\n");
    let mut heights = Vec::new();
    for (case, island_toml, bars, appearance) in [
        ("uma-barra", one.to_owned(), 1, ""),
        ("duas-barras", two, 2, ""),
        ("texto-grande", one.to_owned(), 1, LARGE_TEXT),
    ] {
        let mut menu = Session::start(
            &format!("menu-ilha-{case}"),
            (640, 480),
            "Maria Exemplo",
            appearance,
            &island_toml,
        );
        let islands = menu
            .koema_comp
            .run_until(&mut menu.shell, "the Ilha", |k, s| k.islands(s, bars));
        let bottom = islands[0]
            .last()
            .map(|bar| bar.geometry.loc.y + bar.geometry.size.h)
            .unwrap();
        let panel = menu.open();
        let top = panel.geometry.loc.y;
        let bar_top = menu.koema_comp.bars(&menu.shell)[0]
            .as_ref()
            .unwrap()
            .geometry
            .loc
            .y;
        assert_eq!(
            panel.geometry.loc.y + panel.geometry.size.h,
            bar_top - 12,
            "{case}: 12 px above the bar"
        );
        assert!(
            (bottom + 12..=bottom + 12 + 60).contains(&top),
            "{case}: the Menu starts 12 px below the Ilha's last bar, which ends at {bottom}: {panel:?}"
        );
        heights.push(bottom);
    }
    // the cases differ in what the Ilha takes: two bars more than one, the larger text more
    assert!(
        heights[1] > heights[0] + 30 && heights[2] > heights[0],
        "{heights:?}"
    );
}

/// Where a list rests on the foot, at rest, no row is cut in half: neither the list of every app
/// (which was fixed first) nor the results of a search that has more than fit, with the text at
/// its normal size and 1.5 times larger, when a result with its description is taller.
#[test]
fn no_list_rests_on_a_row_cut_in_half() {
    for (scale, appearance) in [("normal", ""), ("grande", LARGE_TEXT)] {
        let mut menu = Session::start(
            &format!("menu-linhas-{scale}"),
            (1920, 1080),
            "Maria Exemplo",
            appearance,
            "bar = []\n",
        );
        let panel = menu.open();
        menu.koema_comp.idle(&mut menu.shell);
        let height = panel.geometry.size.h;
        let (whole, hidden, cut) = menu.rows();
        assert!(
            whole >= 5 && hidden >= 1,
            "{scale}: the list of every app overflows: {whole} {hidden}"
        );
        assert_eq!(cut, [], "{scale}: every app");

        // "e" is in most names and in most descriptions: more results than fit
        menu.koema_comp.type_text("e");
        let seen = &menu.seen;
        menu.koema_comp.run_until(&mut menu.shell, "the results", |_, _| {
            let screen = seen.screen().window(MENU);
            screen.find("list", "Resultados da busca").map(|_| ())
        });
        menu.koema_comp.idle(&mut menu.shell);
        assert_eq!(
            menu.koema_comp.panels(&menu.shell)[0].geometry.size.h,
            height,
            "{scale}: the same height as the list of every app"
        );
        let (whole, hidden, cut) = menu.rows();
        assert!(
            whole >= 5 && hidden >= 1,
            "{scale}: the results overflow: {whole} {hidden}"
        );
        assert_eq!(cut, [], "{scale}: the results");
        menu.close();
    }
}

/// The names under the pinned apps break between words, never inside one, at the normal text size
/// and 1.5 times larger, where "Visualizador" is about as wide as the room it has. A word that
/// does not fit stays whole and the name is cut with an ellipsis (which the layout's lines do not
/// show, as the picture does).
#[test]
fn the_grid_names_never_break_inside_a_word() {
    for (scale, appearance) in [("normal", ""), ("grande", LARGE_TEXT)] {
        let mut menu = Session::start(
            &format!("menu-nomes-{scale}"),
            (1920, 1080),
            "Maria Exemplo",
            appearance,
            "bar = []\n",
        );
        menu.open();
        let screen = menu.menu();
        // the first six labels are the grid's
        let names: Vec<_> = (screen.nodes().iter())
            .filter(|node| node.role == "label")
            .take(6)
            .collect();
        assert_eq!(names.len(), 6, "{}", screen.dump());
        let mut seen_lines = Vec::new();
        for label in names {
            let words: Vec<&str> = label.name.split_whitespace().collect();
            let lines = menu.seen.lines(label);
            assert!(
                !lines.is_empty(),
                "{scale}: {:?} has lines: {}",
                label.name,
                screen.dump()
            );
            for line in &lines {
                assert!(
                    line.split_whitespace().all(|word| words.contains(&word)),
                    "{scale}: {:?} breaks inside a word: {lines:?}",
                    label.name
                );
            }
            seen_lines.push((label.name.clone(), lines));
        }
        eprintln!("{scale}: {seen_lines:?}");
        menu.close();
    }
}

/// A name with a word wider than its cell (the text at its largest) is one line cut with an
/// ellipsis: it neither breaks inside the word nor widens the Menu, which a wrapped label would,
/// being never narrower than its longest word.
#[test]
fn a_word_wider_than_its_cell_cuts_the_name_and_leaves_the_menu_as_wide_as_it_was() {
    let long = [
        "Supercalifragilisticoespialidoso Teste",
        "Hiperextraordinariamente",
    ];
    let ids = [
        "org.koemaos.Navegador",
        "org.koemaos.Longa",
        "org.koemaos.Imagens",
        "org.koemaos.Longa2",
        "org.koemaos.Terminal",
        "org.koema.PainelDeConfiguracoes",
    ];
    let mut menu = Session::start_with(
        "menu-nomes-longos",
        (1920, 1080),
        "Maria Exemplo",
        LARGE_TEXT,
        "bar = []\n",
        |runtime_dir| {
            install_app(runtime_dir, "Longa", long[0]);
            install_app(runtime_dir, "Longa2", long[1]);
            let listed: Vec<String> = ids.iter().map(|id| format!("\"{id}.desktop\"")).collect();
            std::fs::write(
                runtime_dir.join("config/koema/pinned.toml"),
                format!("apps = []\nstart_apps = [{}]\n", listed.join(", ")),
            )
            .unwrap();
        },
    );
    let panel = menu.open();
    assert_eq!(panel.geometry.size.w, 648, "the Menu keeps its width");
    let screen = menu.menu();
    let names: Vec<_> = (screen.nodes().iter())
        .filter(|node| node.role == "label")
        .take(6)
        .collect();
    assert_eq!(names.len(), 6, "{}", screen.dump());
    for label in names {
        let (_, _, width, _) = menu.seen.place(label).unwrap();
        assert_eq!(width, 104 - 8, "{:?}: the cell's whole room, no more", label.name);
        if long.contains(&label.name.as_str()) {
            assert_eq!(
                menu.seen.lines(label),
                std::slice::from_ref(&label.name),
                "one line, whole, cut with an ellipsis where it is shown"
            );
        }
    }
}

/// What a few common words find now that the description is searched too, with the apps of the
/// pictures (their names and descriptions are invented): the apps found by name come first, as
/// before, and the ones found only by the description follow them. A word of less than three
/// letters is not looked for in the description, so "de" and a single letter find what they
/// found by the name, and no more.
#[test]
fn common_words_list_the_apps_found_by_name_and_then_the_ones_found_only_by_description() {
    use koema_shell::start_menu::{Entry, search};
    let apps: Vec<Entry> = pictures::menu::APPS
        .iter()
        .map(|(id, name, _, comment, _)| Entry {
            id: format!("org.koemaos.{id}.desktop"),
            name: (*name).to_owned(),
            generic_name: None,
            keywords: Vec::new(),
            description: Some((*comment).to_owned()),
        })
        .collect();
    let without: Vec<Entry> = apps
        .iter()
        .map(|app| Entry {
            description: None,
            ..app.clone()
        })
        .collect();
    let names = |apps: &[Entry], word: &str| -> Vec<String> {
        search(apps, word)
            .into_iter()
            .map(|app| app.name.clone())
            .collect()
    };
    // (the word, the apps found by the name, the ones found only by the description)
    let cases: [(&str, &[&str], &[&str]); 4] = [
        (
            "de",
            &[
                "Compactador de Arquivos",
                "Comparador de Arquivos",
                "Editor de Imagens",
                "Editor de Partições",
                "Editor de Texto",
                "Leitor de Documentos",
                "Painel de Configurações",
                "Reprodutor de Música",
                "Reprodutor de Vídeo",
                "Visualizador de Imagens",
            ],
            // "de comando", "Rode" and "vídeos" have it, but it has two letters
            &[],
        ),
        (
            "arquivo",
            &["Arquivos", "Compactador de Arquivos", "Comparador de Arquivos"],
            &["Editor de Texto"],
        ),
        ("web", &["Navegador Web"], &[]),
        (
            "foto",
            &[],
            &["Câmera", "Editor de Imagens", "Visualizador de Imagens"],
        ),
    ];
    for (word, by_name, by_description) in cases {
        let before = names(&without, word);
        let after = names(&apps, word);
        assert_eq!(before, by_name, "{word}: what it found before");
        assert_eq!(
            after[..by_name.len()],
            *by_name,
            "{word}: the ones found by the name stay first, in their order"
        );
        assert_eq!(
            after[by_name.len()..],
            *by_description,
            "{word}: the description's, after"
        );
    }
    // a single letter: the apps with it in the name, the description does not add any
    assert_eq!(names(&without, "e").len(), 16);
    assert_eq!(names(&apps, "e"), names(&without, "e"));
}

pub(crate) mod loja;

mod medir;
