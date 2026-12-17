//! What the privacy Widget and its Painel do in the real Shell: the Widget that comes when a
//! program records and goes when it stops, what is not a program using a microphone, the camera
//! that PipeWire's graph says is used, the screen that Koema Comp says is captured and the sign that
//! the Barra de Tarefas then leaves to the Widget, what is said to the screen reader, and what
//! the Painel says when a source cannot be seen.

use super::*;

/// An Ilha with the Widget on the right of one bar.
const RIGHT: &str = "[[bar]]\nname = \"main\"\nright = [\"privacy\"]\n";

/// Without a Widget on the Ilha, the Widget's description is not there to read.
fn gone(seen: &Seen) -> Option<()> {
    widget(seen).is_none().then_some(())
}

/// What a screen reader reads of the Widget, on one line.
fn said(scene: &mut Scene) -> String {
    scene.says().replace('\n', " ")
}

/// A program records: the Widget comes with its name, the Painel names it, and when the program
/// stops the Widget goes and the Painel, which stays, says that nobody uses the microphone.
#[test]
fn the_widget_comes_when_a_program_records_and_goes_when_it_stops_and_the_painel_names_it() {
    let Some(mut scene) = Scene::start("privacidade-microfone", RIGHT, true) else {
        return;
    };
    scene.a_while(Duration::from_millis(500));
    assert!(
        widget(&scene.seen).is_none(),
        "nothing is in use, so the Widget is not on the Ilha: {}",
        ilha(&scene.seen).dump()
    );

    let recorder = scene
        .sound
        .record("Gravador de aulas", "mic", &["application.icon_name=gravador"]);
    assert_eq!(said(&mut scene), "Microfone em uso por Gravador de aulas.");
    scene.open();
    scene.until("the program in the Painel", |seen| {
        painel(seen).says("Gravador de aulas").then_some(())
    });
    // the Tema, with the rules of the Widget and of its Painel, is read without an error: there is
    // no strip of configuration errors on the screen
    scene.koema_comp.idle(&mut scene.shell);
    assert!(
        scene.koema_comp.no_error_strip(),
        "an error of configuration is on the screen"
    );
    let painel_now = painel(&scene.seen);
    for title in ["Microfone", "Câmera", "Compartilhamento da tela"] {
        assert!(painel_now.says(title), "{title}: {}", painel_now.dump());
    }
    // the camera is seen, by a graph with a card in it, and nobody is on it; so is the screen
    assert!(
        painel_now.says("Nenhum aplicativo está usando a câmera."),
        "{}",
        painel_now.dump()
    );
    assert!(
        painel_now.says("A tela não está sendo compartilhada."),
        "{}",
        painel_now.dump()
    );
    assert!(painel_now.says(LIMIT), "{}", painel_now.dump());

    scene.sound.stop_player(recorder);
    scene.until("the Widget gone", gone);
    scene.until("the Painel saying nobody", |seen| {
        painel(seen)
            .says("Nenhum aplicativo está usando o microfone.")
            .then_some(())
    });
    assert!(!painel(&scene.seen).says("Gravador de aulas"));
}

/// A recorder of the sound an output plays, and a stream a meter or a visualizer marks as such,
/// are not a program using a microphone: the Widget does not come for them, and when a real
/// program records it names that one and no other.
#[test]
fn what_records_the_sound_of_an_output_or_measures_a_level_makes_no_widget_and_is_not_named() {
    let Some(mut scene) = Scene::start("privacidade-monitores", RIGHT, true) else {
        return;
    };
    let _screen = scene.sound.record("Captura do som", "a.monitor", &[]);
    let _meter = scene.sound.record("Medidor", "mic", &["stream.monitor=true"]);
    scene.a_while(Duration::from_secs(2));
    assert!(
        widget(&scene.seen).is_none(),
        "no program uses the microphone: {}",
        ilha(&scene.seen).dump()
    );

    let _real = scene.sound.record("Gravador", "mic", &[]);
    assert_eq!(said(&mut scene), "Microfone em uso por Gravador.");
    scene.open();
    let painel_now = painel(&scene.seen);
    assert!(painel_now.says("Gravador"), "{}", painel_now.dump());
    assert!(
        !painel_now.says("Captura do som") && !painel_now.says("Medidor"),
        "{}",
        painel_now.dump()
    );
}

/// A program on the camera is a link that carries pictures from a camera to the program's stream:
/// the Widget comes with the camera's drawing and the name, goes when the link only waits, comes
/// back with it, and goes with the link.
#[test]
fn a_program_on_the_camera_makes_the_widget_and_a_link_that_waits_or_ends_unmakes_it() {
    let Some(mut scene) = Scene::start("privacidade-camera", RIGHT, true) else {
        return;
    };
    scene.camera("Videochamada", "paused");
    scene.a_while(Duration::from_secs(1));
    assert!(widget(&scene.seen).is_none(), "{}", ilha(&scene.seen).dump());

    scene.camera("Videochamada", "active");
    assert_eq!(said(&mut scene), "Câmera em uso por Videochamada.");
    scene.camera("Videochamada", "paused");
    scene.until("the Widget gone", gone);
    scene.camera("Videochamada", "active");
    scene.until("the Widget back", widget);
    // the link goes, and the camera with it
    scene.graph(&[json!({ "id": 13, "info": null })]);
    scene.until("the Widget gone", gone);
    // a screen cast that is a video stream too, and no camera
    scene.graph(&[
        node(21, "Stream/Output/Video", json!({ "application.name": "Portal" })),
        node(
            22,
            "Stream/Input/Video",
            json!({ "application.name": "Navegador" }),
        ),
        link(23, 21, 22, "active"),
    ]);
    scene.a_while(Duration::from_secs(1));
    assert!(widget(&scene.seen).is_none(), "{}", ilha(&scene.seen).dump());
}

/// Many things at once: the Widget says each, in the order of the Widget, with the Painel naming
/// each program under its title.
#[test]
fn a_microphone_a_camera_and_a_screen_at_once_are_all_said_and_named() {
    let Some(mut scene) = Scene::start("privacidade-tudo", RIGHT, true) else {
        return;
    };
    scene.camera("Zoom", "active");
    let _first = scene.sound.record("Zoom", "mic", &[]);
    // the server lists the recorders in the order it got them: the first is waited for
    scene.until("the first recorder", |seen| {
        let button = widget(seen)?;
        seen.description(&button)
            .contains("Microfone em uso por Zoom.")
            .then_some(())
    });
    let _second = scene.sound.record("Anotador de voz", "mic", &[]);
    captured(&mut scene);
    // each source answers on its own: the sentence is whole only when all three have
    const ALL: &str = "Microfone em uso por Zoom e Anotador de voz. Câmera em uso por Zoom. A tela está sendo compartilhada.";
    scene.until("all three", |seen| {
        let button = widget(seen)?;
        (seen.description(&button).replace('\n', " ") == ALL).then_some(())
    });
    assert_eq!(said(&mut scene), ALL);
    scene.open();
    let painel_now = painel(&scene.seen);
    for text in [
        "Zoom",
        "Anotador de voz",
        "A tela está sendo compartilhada.",
        "Não dá para saber qual aplicativo a recebe.",
    ] {
        assert!(painel_now.says(text), "{text}: {}", painel_now.dump());
    }
}

/// Where a source cannot be read the Painel says it cannot see, which is not the same as nobody
/// using it: no program for the graph, and the one for the graph ending.
#[test]
fn a_source_that_cannot_be_read_is_said_to_be_out_of_sight_and_not_to_be_unused() {
    // no `pw-dump`: the camera cannot be seen, and the microphone, being seen, can
    let Some(mut scene) = Scene::start("privacidade-sem-grafo", RIGHT, false) else {
        return;
    };
    let _recorder = scene.sound.record("Gravador", "mic", &[]);
    scene.until("the Widget", widget);
    scene.open();
    scene.until("the camera out of sight", |seen| {
        painel(seen)
            .says("Não dá para ver a câmera agora: o PipeWire não responde.")
            .then_some(())
    });
    assert!(!painel(&scene.seen).says("Nenhum aplicativo está usando a câmera."));
}

/// The program for the graph ends (PipeWire restarting, as far as the Shell can tell): what was
/// on the camera is no longer known, and the Painel says so; the program that comes back after
/// it is a new one, whole.
#[test]
fn when_the_graph_cannot_be_read_any_more_the_camera_is_out_of_sight() {
    let Some(mut scene) = Scene::start("privacidade-grafo-cai", RIGHT, true) else {
        return;
    };
    let _recorder = scene.sound.record("Gravador", "mic", &[]);
    scene.until("the Widget", widget);
    scene.open();
    scene.until("the camera seen", |seen| {
        painel(seen)
            .says("Nenhum aplicativo está usando a câmera.")
            .then_some(())
    });
    // the program of the graph is killed, as a crash would
    let pid = scene.shell.pid().expect("the shell runs");
    let children = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap();
    for child in children.split_whitespace() {
        // only the program that stands for pw-dump: it is `tail` after its exec
        let name = std::fs::read_to_string(format!("/proc/{child}/comm")).unwrap_or_default();
        if name.trim() == "tail" {
            let _ = std::process::Command::new("kill").args(["-9", child]).status();
        }
    }
    scene.until("the camera out of sight", |seen| {
        painel(seen)
            .says("Não dá para ver a câmera agora: o PipeWire não responde.")
            .then_some(())
    });
}

/// The Barra de Tarefas leaves the sign of a captured screen to the Widget on the same monitor,
/// and takes it back when the Widget is not there: the Ilha without the Widget, the Widget on
/// another monitor, and an Ilha that is read again without it while the screen is captured.
#[test]
fn the_barra_leaves_the_sign_of_a_captured_screen_to_the_widget_on_its_monitor_and_only_there() {
    let two = "[[bar]]\nname = \"main\"\nmonitors = [{ connector = \"DP-1\" }]\nright = [\"privacy\"]\n";
    let Some(mut scene) = Scene::start_on("privacidade-sinal", two, false, &[("DP-1", 1), ("DP-2", 0)])
    else {
        return;
    };
    let has_widget = |seen: &Seen| {
        island_window(&seen.screen(), "main", "DP-1")
            .find("button", "Privacidade")
            .is_some()
    };
    scene.until("both bars", |seen| {
        ["DP-1", "DP-2"]
            .iter()
            .all(|monitor| {
                (seen.screen())
                    .window(&format!("Barra de Tarefas do monitor {monitor}"))
                    .find("button", "Ajustes rápidos")
                    .is_some()
            })
            .then_some(())
    });
    assert!(!sign(&scene.seen, "DP-1") && !sign(&scene.seen, "DP-2"));

    captured(&mut scene);
    // the Widget says it on the monitor that has it, and its bar has no sign; the other keeps it
    scene.until("the Widget and the other monitor's sign", |seen| {
        (has_widget(seen) && sign(seen, "DP-2")).then_some(())
    });
    scene.a_while(Duration::from_millis(500));
    assert!(!sign(&scene.seen, "DP-1"), "said once on this monitor");
    assert!(
        sign(&scene.seen, "DP-2"),
        "the monitor without the Widget keeps the sign"
    );

    // the Ilha is read again without the Widget, with the screen still captured: the sign is back
    island(&scene.runtime_dir, "bar = []\n");
    scene.until("the sign back, and no Widget", |seen| {
        (sign(seen, "DP-1") && !has_widget(seen)).then_some(())
    });
    // and the Widget returns with the Ilha, and takes it again
    island(&scene.runtime_dir, two);
    scene.until("the Widget again and the sign gone", |seen| {
        (has_widget(seen) && !sign(seen, "DP-1")).then_some(())
    });
}

/// With no Ilha at all, or an Ilha without the Widget, the Barra shows the sign as before.
#[test]
fn with_no_widget_on_the_ilha_the_barra_shows_the_sign_as_before() {
    let Some(mut scene) = Scene::start(
        "privacidade-sem-widget",
        "[[bar]]\nname = \"main\"\nright = [\"clock\"]\n",
        false,
    ) else {
        return;
    };
    captured(&mut scene);
    scene.until("the sign", |seen| sign(seen, "headless-1").then_some(()));
    released(&mut scene);
    scene.until("the sign gone", |seen| (!sign(seen, "headless-1")).then_some(()));
}

/// How many programs the Shell has started that stand for `pw-dump` (they are `tail` after their
/// exec): the graph is being read while there is one.
fn dumps(pid: u32) -> usize {
    let children = std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children")).unwrap_or_default();
    (children.split_whitespace())
        .filter(|child| {
            let name = std::fs::read_to_string(format!("/proc/{child}/comm")).unwrap_or_default();
            name.trim() == "tail"
        })
        .count()
}

/// The graph is read only while a Widget is on an Ilha: with none the program for it is not
/// started, it ends when the Widget is taken off (the Ilha read again without it), and it is
/// started again with the Widget.
#[test]
fn the_graph_is_read_only_while_a_widget_is_on_an_ilha() {
    let Some(mut scene) = Scene::start("privacidade-grafo-vida", RIGHT, true) else {
        return;
    };
    let pid = scene.shell.pid().expect("the shell runs");
    scene.until("the graph read", |_| (dumps(pid) == 1).then_some(()));
    island(&scene.runtime_dir, "bar = []\n");
    scene.until("the graph let go of", |_| (dumps(pid) == 0).then_some(()));
    island(&scene.runtime_dir, RIGHT);
    scene.until("the graph read again", |_| (dumps(pid) == 1).then_some(()));
}

/// With no Widget on an Ilha nothing is said to the screen reader (a person who left it out asked
/// for no such word), and with it, what begins is.
#[test]
fn without_the_widget_on_an_ilha_nothing_is_said_to_orca() {
    let Some(mut scene) = Scene::start(
        "privacidade-calado",
        "[[bar]]\nname = \"main\"\nright = [\"clock\"]\n",
        true,
    ) else {
        return;
    };
    let (heard, stop, orca) = fake_orca(scene.bus.address.clone());
    let probe = scene.bus.connect();
    scene
        .koema_comp
        .run_until(&mut scene.shell, "Orca answering", |_, _| {
            owner(&probe, ORCA_SERVICE)
        });
    let _first = scene.sound.record("Gravador", "mic", &[]);
    scene.camera("Videochamada", "active");
    captured(&mut scene);
    scene.a_while(Duration::from_secs(2));
    let silent = heard.lock().unwrap().clone();
    // the Widget comes on the Ilha, and a program that begins after it is said
    island(&scene.runtime_dir, RIGHT);
    scene.until("the Widget", widget);
    let _second = scene.sound.record("Anotador", "mic", &[]);
    scene.until("the new program said", |_| {
        (heard.lock().unwrap().iter().any(|said| said.contains("Anotador"))).then_some(())
    });
    let all = heard.lock().unwrap().clone();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    orca.join().unwrap();
    assert_eq!(silent, Vec::<String>::new(), "nothing before the Widget");
    assert!(!all.iter().any(|said| said.contains("Gravador")), "{all:?}");
}

/// The screen alone is a Widget, and gone with it.
#[test]
fn a_captured_screen_alone_makes_the_widget_and_the_painel_says_it_does_not_know_which_program() {
    let Some(mut scene) = Scene::start("privacidade-tela", RIGHT, true) else {
        return;
    };
    captured(&mut scene);
    assert_eq!(said(&mut scene), "A tela está sendo compartilhada.");
    scene.open();
    scene.until("the Painel's words", |seen| {
        painel(seen)
            .says("Não dá para saber qual aplicativo a recebe.")
            .then_some(())
    });
    released(&mut scene);
    scene.until("the Widget gone", gone);
}

/// What begins is said to the screen reader, once, and what ends or goes on is not; and not while
/// the session is locked.
#[test]
fn what_begins_is_said_to_orca_once_and_not_what_ends_and_not_while_locked() {
    let Some(mut scene) = Scene::start("privacidade-orca", RIGHT, true) else {
        return;
    };
    let (heard, stop, orca) = fake_orca(scene.bus.address.clone());
    let probe = scene.bus.connect();
    scene
        .koema_comp
        .run_until(&mut scene.shell, "Orca answering", |_, _| {
            owner(&probe, ORCA_SERVICE)
        });
    let heard_now = || heard.lock().unwrap().clone();

    let first = scene.sound.record("Gravador", "mic", &[]);
    scene.until("the first thing said", |_| {
        (!heard_now().is_empty()).then_some(())
    });
    assert_eq!(heard_now(), ["Microfone em uso por Gravador."]);
    // the same program on, and a second stream of it: nothing new
    let _again = scene.sound.record("Gravador", "mic", &[]);
    scene.a_while(Duration::from_secs(1));
    assert_eq!(heard_now().len(), 1, "{:?}", heard_now());
    // a camera begins: only it is said
    scene.camera("Videochamada", "active");
    scene.until("the camera said", |_| (heard_now().len() == 2).then_some(()));
    assert_eq!(heard_now()[1], "Câmera em uso por Videochamada.");
    // what ends says nothing
    scene.sound.stop_player(first);
    scene.camera("Videochamada", "paused");
    scene.a_while(Duration::from_secs(1));
    assert_eq!(heard_now().len(), 2, "{:?}", heard_now());

    // locked, nothing of it is said, as for an Aviso
    let mut window = TestWindow::open(
        &mut scene.koema_comp,
        &mut scene.shell,
        "org.koemaos.Tela",
        "Tela",
    );
    window.lock_session(&mut scene.koema_comp, &mut scene.shell);
    scene.koema_comp.idle(&mut scene.shell);
    captured(&mut scene);
    scene.a_while(Duration::from_secs(1));
    let all = heard_now();
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    orca.join().unwrap();
    assert_eq!(all.len(), 2, "{all:?}");
}

/// The Widget is a button with a name, reached and opened with the keyboard.
#[test]
fn the_widget_is_a_named_button_that_opens_its_painel_from_the_keyboard() {
    let Some(mut scene) = Scene::start("privacidade-teclado", RIGHT, true) else {
        return;
    };
    let _recorder = scene.sound.record("Gravador", "mic", &[]);
    let button = scene.until("the Widget", widget);
    assert_eq!(
        (button.role.as_str(), button.name.as_str()),
        ("button", "Privacidade")
    );
    // the Ilha does not take the keyboard by itself: the click opens it, as for the other Widgets;
    // Enter on the button does the same, and Esc closes it
    scene.seen.click(&button);
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the Painel", |k, s| {
            k.panel_with_the_keyboard(s)
        });
    scene.until("the Painel's words", |seen| {
        painel(seen).says("Gravador").then_some(())
    });
    scene.koema_comp.type_key(1);
    scene
        .koema_comp
        .run_until(&mut scene.shell, "the Painel closed", |k, s| {
            k.panel_with_the_keyboard(s).is_none().then_some(())
        });
}
