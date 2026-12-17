//! The password window of the Koema's polkit agent, with the real shell, a
//! fake polkitd on the test's own system bus (`private_polkit`) and the shell's scripted helper
//! (`KOEMA_POLKIT_HELPER`, which the harness always sets): no test reaches this machine's polkit
//! or PAM, and no password is ever checked by anything but the script's first line.

use super::*;
use crate::seen::{Node, Screen};
use crate::{
    camera::Camera,
    private_polkit::{Polkitd, Reply, answered},
};
use koema_shell::polkit::{account, own_uid};

const TITLE: &str = "Autenticação necessária";
const MESSAGE: &str = "Autenticação é necessária para executar o programa como administrador";
const WRONG: &str = "A senha não está certa. Tente de novo.";
const CANCELLED: &str = "org.freedesktop.PolicyKit1.Error.Cancelled";

/// The shell in the Koema's session (or, `in_window_mode`, in another desktop's), its stderr in
/// a file, with a fake polkitd on its system bus, taking the password `password`.
struct Session {
    runtime_dir: PathBuf,
    _system: Bus,
    polkitd: Polkitd,
    seen: Seen,
    koema_comp: KoemaComp,
    shell: ShellSupervisor,
}

impl KoemaComp {
    /// The popups the window has open, as the compositor has them.
    fn password_popups(&self, shell: &ShellSupervisor) -> Vec<Rectangle<i32, Logical>> {
        let client = shell.client().map(|c| c.id());
        let mut found = Vec::new();
        for output in &self.outputs {
            let map = layer_map_for_output(output);
            for layer in map.layers().filter(|l| {
                l.namespace() == "koema-password" && l.wl_surface().client().map(|c| c.id()) == client
            }) {
                for (popup, place) in PopupManager::popups_for_surface(layer.wl_surface()) {
                    found.push(Rectangle::new(place, popup.geometry().size));
                }
            }
        }
        found
    }
}

impl Session {
    fn start(name: &str, password: &str, in_window_mode: bool) -> Self {
        let runtime_dir = runtime_dir(name);
        pin(&runtime_dir, &[]);
        std::fs::write(runtime_dir.join("polkit-helper"), format!("{password}\n")).unwrap();
        let system = Bus::system(&runtime_dir);
        let polkitd = Polkitd::start(&system.address);
        let seen = Seen::start(&format!("senha-{name}"));
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", (1280, 720));
        // the shell's stderr in a file, to look for what it must never say
        let log = runtime_dir.join("shell.log");
        let desktop = if in_window_mode {
            "XDG_CURRENT_DESKTOP=KDE"
        } else {
            "XDG_CURRENT_DESKTOP=Koema"
        };
        let command = [
            desktop,
            "sh",
            "-c",
            "exec \"$0\" 2>>\"$1\"",
            env!("CARGO_BIN_EXE_koema-shell"),
            log.to_str().unwrap(),
        ];
        let shell = started_as_the_shell(&runtime_dir, Some("cairo"), None, Some(&seen), &command);
        let mut session = Self {
            runtime_dir,
            _system: system,
            polkitd,
            seen,
            koema_comp,
            shell,
        };
        let Session {
            koema_comp,
            shell,
            polkitd,
            ..
        } = &mut session;
        koema_comp.run_until(
            shell,
            "the bar, and the agent registered in the Koema's session",
            |k, s| {
                let ready = k.bars(s)[0].is_some() && (in_window_mode || polkitd.registered());
                ready.then_some(())
            },
        );
        session
    }

    /// A moment for the shell to draw, then the monitor's picture, if pictures are wanted.
    fn shoot(&mut self, camera: &mut Camera, name: &str) {
        self.koema_comp.idle(&mut self.shell);
        let output = self.koema_comp.outputs[0].clone();
        camera.take(&mut self.koema_comp.state, &output, name);
    }

    fn log(&self) -> String {
        std::fs::read_to_string(self.runtime_dir.join("shell.log")).unwrap_or_default()
    }

    /// What the window shows.
    fn window(&self) -> Screen {
        self.seen.screen().window(TITLE)
    }

    /// The password entry, named by what PAM asks.
    fn entry(&self) -> Option<Node> {
        let window = self.window();
        (window.nodes().iter())
            .find(|node| node.name == "Senha" && node.role != "label")
            .cloned()
    }

    fn says(&self, text: &str) -> bool {
        self.window().says(text)
    }

    /// Where the window's surface is on the first monitor.
    fn geometry(&self) -> Option<Rectangle<i32, Logical>> {
        let map = layer_map_for_output(&self.koema_comp.outputs[0]);
        let layer = map.layers().find(|layer| layer.namespace() == "koema-password")?;
        map.layer_geometry(layer)
    }

    fn open(&self) -> bool {
        self.koema_comp
            .layers()
            .iter()
            .flatten()
            .any(|layer| layer == "koema-password")
    }

    /// Runs Koema Comp until `done` holds of the window.
    fn wait<T>(&mut self, what: &str, mut done: impl FnMut(&Screen, &Seen) -> Option<T>) -> T {
        let Self {
            koema_comp,
            shell,
            seen,
            ..
        } = self;
        koema_comp.run_until(shell, what, |_, _| done(&seen.screen().window(TITLE), seen))
    }

    /// Runs Koema Comp until the window is there, or gone.
    fn wait_open(&mut self, what: &str, open: bool) {
        let Self {
            koema_comp, shell, ..
        } = self;
        koema_comp.run_until(shell, what, |k, _| {
            let there = k.layers().iter().flatten().any(|layer| layer == "koema-password");
            (there == open).then_some(())
        });
    }

    /// Waits until polkitd has the answer to `reply`.
    fn answer_of(&mut self, what: &str, reply: &Reply) -> Result<(), String> {
        let Self {
            koema_comp, shell, ..
        } = self;
        koema_comp.run_until(shell, what, |_, _| answered(reply))
    }

    /// The uids the helper was started for, in order.
    fn asked(&self) -> Vec<String> {
        let tries = std::fs::read_to_string(self.runtime_dir.join("polkit-helper.tries"));
        tries.unwrap_or_default().lines().map(str::to_owned).collect()
    }

    /// Waits for the entry to have the keyboard, as a person would before typing.
    fn until_the_entry_has_the_keyboard(&mut self) -> Node {
        let Self {
            koema_comp,
            shell,
            seen,
            ..
        } = self;
        koema_comp.run_until(shell, "the entry, with the keyboard", |_, _| {
            let window = seen.screen().window(TITLE);
            (window.nodes().iter())
                .find(|node| node.name == "Senha" && node.role != "label" && node.focused && node.sensitive)
                .cloned()
        })
    }

    /// Nothing a screen reader is told, or the shell's log, says `word`.
    fn never_said(&self, word: &str) {
        let screen = self.seen.screen();
        assert!(!screen.dump().contains(word), "{}", screen.dump());
        for node in screen.nodes() {
            assert!(!self.seen.description(node).contains(word), "{node:?}");
        }
        assert!(!self.log().contains(word), "{}", self.log());
    }
}

#[test]
fn the_window_asks_the_password_and_passes_it_to_the_helper_only() {
    let mut s = Session::start("janela", "segredo", false);
    let uid = own_uid();
    assert!(!s.open(), "nothing asked, no window");
    let reply = s.polkitd.begin("cookie-1", MESSAGE, "", &[uid]);
    let entry = s.until_the_entry_has_the_keyboard();
    assert!(
        s.open() && s.says(MESSAGE) && s.says(&account(uid).shown()),
        "{}",
        s.window().dump()
    );
    assert!(
        s.window()
            .find("button", "Autenticar")
            .is_some_and(|button| button.sensitive),
        "{}",
        s.window().dump()
    );
    assert_eq!(s.asked(), [uid.to_string()]);
    // over the whole monitor, on the Overlay layer
    assert_eq!(
        s.geometry().map(|geometry| (geometry.size.w, geometry.size.h)),
        Some((1280, 720))
    );

    // typed: a screen reader, the tooltips and the log are told nothing of it
    s.koema_comp.type_text("errada");
    s.wait("six letters typed, hidden", |_, seen| {
        (seen.text(&entry).chars().count() == 6).then_some(())
    });
    assert_ne!(s.seen.text(&entry), "errada");
    s.never_said("errada");
    // a wrong one: said in the window's words, which stays open with the keyboard on the entry
    s.koema_comp.type_key(28);
    s.wait("the wrong password said", |window, _| {
        window.says(WRONG).then_some(())
    });
    let entry = s.until_the_entry_has_the_keyboard();
    assert_eq!(s.seen.text(&entry), "", "what was typed is gone");
    assert_eq!(answered(&reply), None);
    s.never_said("errada");
    // the right one, by the button's key
    s.koema_comp.type_text("segredo");
    s.wait("seven letters typed", |_, seen| {
        (seen.text(&entry).chars().count() == 7).then_some(())
    });
    s.never_said("segredo");
    s.koema_comp.type_key(28);
    assert_eq!(s.answer_of("polkitd's answer", &reply), Ok(()));
    s.wait_open("the window gone", false);
    s.never_said("segredo");
    assert_eq!(s.asked().len(), 2, "one try for each password: {:?}", s.asked());
}

const ENGLISH_PARENTAL: &str = "Authentication is required to change another user\u{2019}s app filter.";
const PARENTAL: &str = "É preciso a senha de administrador para mudar os limites de outra conta.";

#[test]
fn the_painels_own_actions_are_worded_by_their_action_id_and_every_other_keeps_polkitds_words() {
    let mut s = Session::start("palavras", "segredo", false);
    let uid = own_uid();
    // malcontent's file has `pt-BR`, polkitd looks for `pt_BR`: polkitd sends English; the id decides, not the words
    let first = s.polkitd.begin_action("com.endlessm.ParentalControls.AppFilter.ChangeAny", "um", ENGLISH_PARENTAL, "", &[uid]);
    s.until_the_entry_has_the_keyboard();
    assert!(s.says(PARENTAL) && !s.says("Authentication"), "{}", s.window().dump());
    s.koema_comp.type_key(1);
    s.answer_of("cancelled", &first).unwrap_err();
    s.wait_open("the window gone", false);
    // the same words under another id (and an id of an action we do not word) stay as polkitd sent them
    let second = s.polkitd.begin_action("org.freedesktop.NetworkManager.reload", "dois", ENGLISH_PARENTAL, "", &[uid]);
    s.until_the_entry_has_the_keyboard();
    assert!(s.says(ENGLISH_PARENTAL) && !s.says(PARENTAL), "{}", s.window().dump());
    s.koema_comp.type_key(1);
    s.answer_of("cancelled", &second).unwrap_err();
    s.wait_open("the window gone", false);
    // an action polkitd words well already (login1 has Portuguese) keeps polkitd's words
    let third = s.polkitd.begin_action("org.freedesktop.login1.power-off", "tres", "Autenticação é necessária para desligar o sistema.", "", &[uid]);
    s.until_the_entry_has_the_keyboard();
    assert!(s.says("Autenticação é necessária para desligar o sistema."), "{}", s.window().dump());
    s.koema_comp.type_key(1);
    s.answer_of("cancelled", &third).unwrap_err();
    s.wait_open("the window gone", false);
}

#[test]
fn escape_and_cancelar_give_up_and_the_next_request_is_shown() {
    let mut s = Session::start("cancelar", "segredo", false);
    let uid = own_uid();
    let first = s.polkitd.begin("cookie-1", "Primeiro pedido", "", &[uid]);
    let second = s.polkitd.begin("cookie-2", "Segundo pedido", "", &[uid]);
    s.until_the_entry_has_the_keyboard();
    assert!(
        s.says("Primeiro pedido") && !s.says("Segundo pedido"),
        "one at a time"
    );
    s.koema_comp.type_key(1); // Esc
    assert_eq!(
        s.answer_of("the first cancelled", &first),
        Err(CANCELLED.to_owned())
    );
    s.wait("the second request", |window, _| {
        window.says("Segundo pedido").then_some(())
    });
    s.until_the_entry_has_the_keyboard();
    assert_eq!(answered(&second), None);
    let cancel = s.window().find("button", "Cancelar").cloned().expect("Cancelar");
    s.seen.click(&cancel);
    assert_eq!(
        s.answer_of("the second cancelled", &second),
        Err(CANCELLED.to_owned())
    );
    s.wait_open("the window gone", false);
    // polkitd withdrawing a request closes it too
    let third = s.polkitd.begin("cookie-3", "Terceiro pedido", "", &[uid]);
    s.until_the_entry_has_the_keyboard();
    let _ = s.polkitd.cancel("cookie-3");
    assert_eq!(
        s.answer_of("the third withdrawn", &third),
        Err(CANCELLED.to_owned())
    );
    s.wait_open("the window gone", false);
}

#[test]
fn a_locked_account_is_said_in_portuguese_with_nothing_to_type() {
    let mut s = Session::start("travada", "travar", false);
    let reply = s.polkitd.begin("cookie-1", MESSAGE, "", &[own_uid()]);
    s.wait("the locked account said", |window, _| {
        let locked = (window.nodes().iter()).find(|node| node.role == "label" && node.name.contains("travada"));
        let said = locked.is_some_and(|label| {
            label.name == "A conta foi travada depois de 3 tentativas de entrada erradas.\n(10 minutos para destravar)"
        });
        said.then_some(())
    });
    let window = s.window();
    assert!(
        window
            .find("button", "Autenticar")
            .is_some_and(|button| !button.sensitive),
        "{}",
        window.dump()
    );
    assert!(
        s.entry().is_none_or(|entry| !entry.sensitive),
        "{}",
        window.dump()
    );
    assert_eq!(
        answered(&reply),
        None,
        "nothing decided: only the user can give up"
    );
    let cancel = window.find("button", "Cancelar").cloned().expect("Cancelar");
    s.seen.click(&cancel);
    assert_eq!(s.answer_of("cancelled", &reply), Err(CANCELLED.to_owned()));
}

#[test]
fn with_two_administrators_the_user_chooses_who_types() {
    let mut s = Session::start("dois", "segredo", false);
    let own = own_uid();
    let other = if own == 0 { 1 } else { 0 };
    let reply = s
        .polkitd
        .begin("cookie-1", MESSAGE, "dialog-password", &[own, other]);
    s.until_the_entry_has_the_keyboard();
    let names = [account(own).shown(), account(other).shown()];
    let combo = s.window().find("combo box", &names[0]).cloned();
    assert!(combo.is_some(), "the choice: {}", s.window().dump());
    assert_eq!(
        s.asked(),
        [own.to_string()],
        "the first asked is this session's user"
    );
    // the choice: the dropdown opens its list, a popup of the window, and Down, Enter pick the
    // other. Only the compositor is asked while it opens: the reader's tree, walked meanwhile,
    // has been seen to stall the shell then.
    let toggle = s
        .window()
        .find("toggle button", &names[0])
        .cloned()
        .expect("the dropdown's button");
    s.seen.click(&toggle);
    {
        let Session {
            koema_comp, shell, ..
        } = &mut s;
        koema_comp.run_until(shell, "the list open", |k, sh| {
            (!k.password_popups(sh).is_empty()).then_some(())
        });
    }
    s.koema_comp.type_key(108); // Down
    s.koema_comp.type_key(28); // Enter
    s.wait("the other one chosen", |window, _| {
        window.find("toggle button", &names[1]).map(|_| ())
    });
    let Session {
        koema_comp,
        shell,
        runtime_dir,
        ..
    } = &mut s;
    koema_comp.run_until(shell, "a new try for the other one", |_, _| {
        let tries = std::fs::read_to_string(runtime_dir.join("polkit-helper.tries")).unwrap_or_default();
        (tries.lines().count() == 2).then_some(())
    });
    assert_eq!(s.asked(), [own.to_string(), other.to_string()]);
    let _ = reply;
}

#[test]
fn in_window_mode_the_shell_is_no_agent_and_shows_no_window() {
    let mut s = Session::start("modo-janela", "segredo", true);
    s.koema_comp.idle(&mut s.shell);
    assert_eq!(s.polkitd.attempts(), 0, "no registration with polkitd");
    assert!(!s.polkitd.registered() && !s.open());
}

/// Pictures of the window, in both Temas: one user, the failure text, two administrators.
#[test]
#[ignore]
fn pictures_of_the_password_window() {
    let Some(mut camera) = Camera::new() else { return };
    let mut s = Session::start("fotos-senha", "segredo", false);
    let config = s.runtime_dir.join("config/koema");
    let own = own_uid();
    for (tema, name) in [("escuro", "Koema Escuro"), ("claro", "Koema Claro")] {
        std::fs::write(config.join("shell.toml"), format!("theme = \"{name}\"\n")).unwrap();
        s.koema_comp.state.load_config(&config);
        s.koema_comp.idle(&mut s.shell);
        let one = s.polkitd.begin("um", MESSAGE, "", &[own]);
        s.until_the_entry_has_the_keyboard();
        s.shoot(&mut camera, &format!("senha-um-usuario-{tema}"));
        s.koema_comp.type_text("errada");
        s.koema_comp.type_key(28);
        s.wait("the failure said", |window, _| window.says(WRONG).then_some(()));
        s.until_the_entry_has_the_keyboard();
        s.shoot(&mut camera, &format!("senha-erro-{tema}"));
        s.koema_comp.type_key(1);
        s.answer_of("cancelled", &one).unwrap_err();
        s.wait_open("the window gone", false);
        let parental = s.polkitd.begin_action("com.endlessm.ParentalControls.AppFilter.ChangeAny", "tres", ENGLISH_PARENTAL, "", &[own]);
        s.until_the_entry_has_the_keyboard();
        s.shoot(&mut camera, &format!("senha-controle-parental-{tema}"));
        s.koema_comp.type_key(1);
        s.answer_of("cancelled", &parental).unwrap_err();
        s.wait_open("the window gone", false);
        let others = [own, if own == 0 { 1 } else { 0 }];
        let two = s.polkitd.begin("dois", MESSAGE, "dialog-password", &others);
        s.until_the_entry_has_the_keyboard();
        s.shoot(&mut camera, &format!("senha-dropdown-{tema}"));
        s.koema_comp.type_key(1);
        s.answer_of("cancelled", &two).unwrap_err();
        s.wait_open("the window gone", false);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("the shell said:\n{}", self.log());
        }
    }
}
