//! The Ilha's privacy Widget, fed what the sources report as plain values: which recording streams
//! are a program using a microphone, what pw-dump's graph says of the camera, and what is said of
//! all of it. No window, sound server or PipeWire: only the models in the library.

use koema_shell::{
    privacy::{
        Kind, Uses, Who,
        graph::{Arrays, Graph},
        microphone,
    },
    volume::{FALLBACK_ICON, MAX_NAME, Recorder},
};
use serde_json::{Value, json};

/// The icon of a program on the camera that names none: the camera's own, not the sound's.
const CAMERA_ICON: &str = "camera-web-symbolic";
/// The icon of a program on the microphone that names none: the microphone's own, not the sound's,
/// which the Painel do volume keeps for itself.
const MICROPHONE_ICON: &str = "audio-input-microphone-symbolic";

fn who(name: &str, icon: &str) -> Who {
    Who {
        name: name.into(),
        icon: icon.into(),
    }
}

fn recorder(index: u32, name: &str, corked: bool, monitor: bool) -> Recorder {
    Recorder {
        index,
        name: name.into(),
        icon: FALLBACK_ICON.into(),
        corked,
        monitor,
    }
}

#[test]
fn a_recording_stream_is_a_program_using_the_microphone_unless_it_is_paused_or_a_monitor() {
    let streams = [
        recorder(1, "Zoom", false, false),
        // a program that holds the stream open without recording
        recorder(2, "Browser", true, false),
        // a recorder of the sound an output plays, and a meter of levels: the system's, or a tool's,
        // never a program listening to the microphone
        recorder(3, "Gravador de tela", false, true),
        recorder(4, "Medidor", false, true),
    ];
    assert_eq!(microphone(&streams), vec![who("Zoom", MICROPHONE_ICON)]);
    assert_eq!(microphone(&[]), vec![]);
    assert_eq!(microphone(&streams[1..]), vec![]);
}

#[test]
fn a_program_with_two_streams_is_one_and_two_programs_of_one_name_with_two_icons_are_two() {
    let mut zoom = recorder(2, "Zoom", false, false);
    zoom.icon = "zoom".into();
    let streams = [
        recorder(1, "Zoom", false, false),
        recorder(3, "Zoom", false, false),
        recorder(4, "Obs", false, false),
        zoom,
    ];
    assert_eq!(
        microphone(&streams),
        vec![
            who("Zoom", MICROPHONE_ICON),
            who("Obs", MICROPHONE_ICON),
            who("Zoom", "zoom")
        ],
        "in the order the server lists their first streams"
    );
}

/// What `pw-dump` writes for a node: its type, its id and the properties of its `info`.
fn node(id: u32, class: &str, props: Value) -> Value {
    let mut all = json!({ "media.class": class });
    all.as_object_mut()
        .unwrap()
        .extend(props.as_object().unwrap().clone());
    json!({
        "id": id,
        "type": "PipeWire:Interface:Node",
        "info": { "state": "running", "props": all },
    })
}

/// The node of a camera: a source of video its session manager marks as one.
fn camera_node(id: u32) -> Value {
    node(id, "Video/Source", json!({ "media.role": "Camera" }))
}

/// A link, as pw-dump writes it: the nodes at its ends and its state.
fn link(id: u32, from: u32, to: u32, state: &str) -> Value {
    json!({
        "id": id,
        "type": "PipeWire:Interface:Link",
        "info": {
            "output-node-id": from,
            "input-node-id": to,
            "state": state,
            "props": { "link.output.node": from, "link.input.node": to },
        },
    })
}

fn graph(objects: &[Value]) -> Graph {
    let mut graph = Graph::default();
    graph.apply(&Value::Array(objects.to_vec()));
    graph
}

#[test]
fn the_camera_is_used_by_the_program_whose_stream_an_active_link_joins_to_a_camera() {
    let graph = graph(&[
        node(
            10,
            "Video/Source",
            json!({ "node.name": "camera", "media.role": "Camera" }),
        ),
        node(
            20,
            "Stream/Input/Video",
            json!({ "application.name": "Chamada", "application.icon-name": "chamada", "media.name": "x" }),
        ),
        link(30, 10, 20, "active"),
    ]);
    assert_eq!(graph.cameras(), vec![who("Chamada", "chamada")]);
}

#[test]
fn a_video_stream_on_nothing_a_paused_link_and_a_screen_cast_are_not_the_camera() {
    let camera = camera_node(10);
    let app = |id, name| node(id, "Stream/Input/Video", json!({ "application.name": name }));
    // a stream with no link: it asked, nothing flows
    assert_eq!(graph(&[camera.clone(), app(20, "A")]).cameras(), vec![]);
    // a link that is not carrying pictures (it is made, not running)
    for state in ["init", "negotiating", "allocating", "paused", "error", "unlinked"] {
        let objects = [camera.clone(), app(20, "A"), link(30, 10, 20, state)];
        assert_eq!(graph(&objects).cameras(), vec![], "{state}");
    }
    // a screen cast: a producer of video that is not a camera
    let cast = node(11, "Stream/Output/Video", json!({ "application.name": "Portal" }));
    assert_eq!(
        graph(&[cast, app(20, "A"), link(30, 11, 20, "active")]).cameras(),
        vec![]
    );
    // a camera that something other than a program's stream listens to
    let filter = node(21, "Video/Sink", json!({ "application.name": "B" }));
    assert_eq!(
        graph(&[camera, filter, link(30, 10, 21, "active")]).cameras(),
        vec![]
    );
}

#[test]
fn two_programs_on_one_camera_are_two_and_one_program_on_two_links_is_one() {
    let objects = [
        camera_node(10),
        node(20, "Stream/Input/Video", json!({ "application.name": "A" })),
        node(21, "Stream/Input/Video", json!({ "application.name": "B" })),
        link(30, 10, 20, "active"),
        link(31, 10, 21, "active"),
        link(32, 10, 20, "active"),
    ];
    assert_eq!(
        graph(&objects).cameras(),
        vec![who("A", CAMERA_ICON), who("B", CAMERA_ICON)]
    );
}

#[test]
fn a_program_is_named_by_the_rule_of_the_painel_do_volume() {
    let app = |props: Value| {
        graph(&[
            camera_node(10),
            node(20, "Stream/Input/Video", props),
            link(30, 10, 20, "active"),
        ])
        .cameras()
    };
    assert_eq!(app(json!({})), vec![who("Aplicativo", CAMERA_ICON)]);
    assert_eq!(
        app(json!({ "media.name": "Meu fluxo" })),
        vec![who("Meu fluxo", CAMERA_ICON)]
    );
    // the icon is a name the theme may be asked for, and the hyphen is PipeWire's own spelling
    assert_eq!(
        app(json!({ "application.name": "A", "application.icon_name": "a-b" })),
        vec![who("A", "a-b")]
    );
    assert_eq!(
        app(json!({ "application.name": "A", "application.icon-name": "../x" })),
        vec![who("A", CAMERA_ICON)]
    );
    // as long as a name of the Painel do volume may be, then an ellipsis
    let long = "n".repeat(200);
    let cut = app(json!({ "application.name": long }))[0].name.clone();
    assert_eq!(cut, format!("{}…", "n".repeat(MAX_NAME)));
}

#[test]
fn an_update_replaces_what_it_names_and_a_removal_takes_it_out() {
    let mut graph = graph(&[
        camera_node(10),
        node(20, "Stream/Input/Video", json!({ "application.name": "A" })),
        link(30, 10, 20, "paused"),
    ]);
    assert_eq!(graph.cameras(), vec![]);
    // pw-dump -m writes a changed object whole, as it writes a new one
    graph.apply(&json!([link(30, 10, 20, "active")]));
    assert_eq!(graph.cameras(), vec![who("A", CAMERA_ICON)]);
    // the program changes its name while it runs
    graph.apply(&json!([node(
        20,
        "Stream/Input/Video",
        json!({ "application.name": "B" })
    )]));
    assert_eq!(graph.cameras(), vec![who("B", CAMERA_ICON)]);
    // an object that goes is `{"id": N, "info": null}`: the link, then it is no camera
    graph.apply(&json!([{ "id": 30, "info": null }]));
    assert_eq!(graph.cameras(), vec![]);
    // the camera goes away with its link still there, in the same update, and nothing breaks
    graph.apply(&json!([link(31, 10, 20, "active"), { "id": 10, "info": null }]));
    assert_eq!(graph.cameras(), vec![]);
    // a removal of what was never there, and what is not a node or a link, are no matter
    graph.apply(
        &json!([{ "id": 99, "info": null }, { "id": 1, "type": "PipeWire:Interface:Core", "info": {} }]),
    );
    graph.apply(&json!({ "not": "an array" }));
    graph.apply(&json!([42, { "no": "id" }, { "id": "text", "info": {} }]));
    assert_eq!(graph.cameras(), vec![]);
}

#[test]
fn an_object_that_replaces_another_of_the_same_number_leaves_nothing_of_it() {
    // the number of a link that ended can go to a node
    let mut graph = graph(&[
        camera_node(10),
        node(20, "Stream/Input/Video", json!({ "application.name": "A" })),
        link(30, 10, 20, "active"),
    ]);
    graph.apply(&json!([node(30, "Audio/Sink", json!({}))]));
    assert_eq!(graph.cameras(), vec![]);
}

#[test]
fn pw_dumps_output_is_cut_into_its_arrays_at_the_line_that_closes_each() {
    let first = serde_json::to_string_pretty(&json!([
        node(10, "Video/Source", json!({ "node.name": "has ] and [ in it" })),
        link(30, 10, 20, "active"),
    ]))
    .unwrap();
    let second = serde_json::to_string_pretty(&json!([{ "id": 30, "info": null }])).unwrap();
    let mut arrays = Arrays::default();
    let mut found = Vec::new();
    for line in format!("{first}\n{second}\n").lines() {
        found.extend(arrays.line(line));
    }
    assert_eq!(found.len(), 2);
    assert_eq!(found[0], serde_json::from_str::<Value>(&first).unwrap());
    assert_eq!(found[1], serde_json::from_str::<Value>(&second).unwrap());
    // a line that is not part of an array (a message of the program) is let go, and a half array
    // is not an array
    let mut arrays = Arrays::default();
    assert_eq!(arrays.line("pw-dump: something"), None);
    assert_eq!(arrays.line("["), None);
    assert_eq!(arrays.line("  { \"id\": 1,"), None);
}

#[test]
fn what_is_in_use_is_said_once_for_each_thing_and_the_name_of_each_program() {
    let uses = Uses {
        microphone: Some(vec![who("Firefox", "firefox")]),
        camera: Some(vec![who("Zoom", "zoom"), who("Obs", "obs")]),
        screen: Some(true),
    };
    assert_eq!(uses.in_use(), vec![Kind::Microphone, Kind::Camera, Kind::Screen]);
    assert_eq!(
        uses.spoken(),
        "Microfone em uso por Firefox. Câmera em uso por Zoom e Obs. A tela está sendo compartilhada."
    );
    assert_eq!(
        uses.tooltip(),
        "Microfone em uso por Firefox.\nCâmera em uso por Zoom e Obs.\nA tela está sendo compartilhada."
    );
    let three = Uses {
        camera: Some(vec![who("A", ""), who("B", ""), who("C", "")]),
        ..Uses::default()
    };
    assert_eq!(three.spoken(), "Câmera em uso por A, B e C.");
}

#[test]
fn nothing_in_use_is_not_shown_and_a_source_that_cannot_be_seen_shows_nothing_either() {
    assert!(!Uses::default().any());
    assert_eq!(Uses::default().in_use(), vec![]);
    let nobody = Uses {
        microphone: Some(vec![]),
        camera: Some(vec![]),
        screen: Some(false),
    };
    assert!(!nobody.any());
    assert_eq!(nobody.spoken(), "");
    // one of them seen, and in use
    let some = Uses {
        screen: Some(true),
        ..Uses::default()
    };
    assert!(some.any());
    assert_eq!(some.in_use(), vec![Kind::Screen]);
}

#[test]
fn only_what_begins_is_said_aloud_and_not_what_goes_on_or_ends() {
    let before = Uses {
        microphone: Some(vec![who("Firefox", "firefox")]),
        camera: Some(vec![]),
        screen: Some(false),
    };
    assert_eq!(before.started(&before), "");
    let now = Uses {
        microphone: Some(vec![who("Firefox", "firefox"), who("Zoom", "zoom")]),
        camera: Some(vec![who("Zoom", "zoom")]),
        screen: Some(true),
    };
    assert_eq!(
        now.started(&before),
        "Microfone em uso por Zoom. Câmera em uso por Zoom. A tela está sendo compartilhada."
    );
    // what ended says nothing
    assert_eq!(before.started(&now), "");
    // the first thing seen after a source was out of sight is new too
    assert_eq!(
        now.started(&Uses::default()),
        "Microfone em uso por Firefox e Zoom. Câmera em uso por Zoom. A tela está sendo compartilhada."
    );
}

#[test]
fn each_kind_has_its_own_class_and_names_for_the_theme_and_the_icon_and_the_panel() {
    let classes: Vec<_> = Kind::ALL.iter().map(|kind| kind.class()).collect();
    assert_eq!(classes, ["microphone", "camera", "screen"]);
    let titles: Vec<_> = Kind::ALL.iter().map(|kind| kind.title()).collect();
    assert_eq!(titles, ["Microfone", "Câmera", "Compartilhamento da tela"]);
    // the screen has a theme's fallback for a set of icons without the shared screen
    assert_eq!(
        Kind::Screen.icons(),
        ["screen-shared-symbolic", "video-display-symbolic"]
    );
    assert_eq!(Kind::Microphone.icons(), ["audio-input-microphone-symbolic"]);
    assert_eq!(Kind::Camera.icons(), ["camera-web-symbolic"]);
}

#[test]
fn the_painel_says_nobody_in_one_way_and_cannot_see_in_another() {
    let nobody = |kind: Kind, uses: &Uses| uses.says_nothing(kind);
    let seen = Uses {
        microphone: Some(vec![]),
        camera: Some(vec![]),
        screen: Some(false),
    };
    assert_eq!(
        nobody(Kind::Microphone, &seen),
        "Nenhum aplicativo está usando o microfone."
    );
    assert_eq!(
        nobody(Kind::Camera, &seen),
        "Nenhum aplicativo está usando a câmera."
    );
    assert_eq!(
        nobody(Kind::Screen, &seen),
        "A tela não está sendo compartilhada."
    );
    let blind = Uses::default();
    assert_eq!(
        nobody(Kind::Microphone, &blind),
        "Não dá para ver o microfone agora: o servidor de som não responde."
    );
    assert_eq!(
        nobody(Kind::Camera, &blind),
        "Não dá para ver a câmera agora: o PipeWire não responde."
    );
    assert_eq!(
        nobody(Kind::Screen, &blind),
        "Não dá para ver a captura da tela agora: o Koema Comp não informa."
    );
}

#[test]
fn only_a_source_of_video_marked_as_a_camera_is_one_and_a_screen_cast_that_is_a_source_is_not() {
    let app = node(
        20,
        "Stream/Input/Video",
        json!({ "application.name": "Navegador" }),
    );
    let on = |source: Value| {
        let id = source["id"].as_u64().unwrap() as u32;
        graph(&[source, app.clone(), link(30, id, 20, "active")]).cameras()
    };
    // the node of a screen cast of a portal is of the class of a camera, and says nothing else
    assert_eq!(
        on(node(10, "Video/Source", json!({ "node.name": "cast" }))),
        vec![]
    );
    assert_eq!(
        on(node(10, "Video/Source", json!({ "media.role": "Screen" }))),
        vec![]
    );
    // a camera is told by its role, or by the driver it is of
    let named = vec![who("Navegador", CAMERA_ICON)];
    assert_eq!(
        on(node(10, "Video/Source", json!({ "media.role": "Camera" }))),
        named
    );
    for api in ["v4l2", "libcamera"] {
        assert_eq!(
            on(node(10, "Video/Source", json!({ "device.api": api }))),
            named,
            "{api}"
        );
    }
    assert_eq!(
        on(node(10, "Video/Source", json!({ "device.api": "alsa" }))),
        vec![]
    );
    // and only the class of a source: a sink that says it is a camera is no camera
    assert_eq!(
        on(node(10, "Video/Sink", json!({ "media.role": "Camera" }))),
        vec![]
    );
}

#[test]
fn a_stream_that_names_no_program_is_named_for_the_program_that_made_it() {
    let client = |id: u32, name: &str| json!({ "id": id, "type": "PipeWire:Interface:Client", "info": { "props": { "application.name": name } } });
    let stream = |props: Value| {
        let mut all = json!({ "client.id": 7 });
        all.as_object_mut()
            .unwrap()
            .extend(props.as_object().unwrap().clone());
        node(20, "Stream/Input/Video", all)
    };
    let named = |objects: &[Value]| {
        let mut all = vec![camera_node(10), link(30, 10, 20, "active")];
        all.extend_from_slice(objects);
        graph(&all).cameras()
    };
    // the node's own name wins; without one, the program's; and with neither, the stream's title
    let own = named(&[
        client(7, "Navegador"),
        stream(json!({ "application.name": "Chamada" })),
    ]);
    assert_eq!(own, vec![who("Chamada", CAMERA_ICON)]);
    let made = named(&[
        client(7, "Navegador"),
        stream(json!({ "media.name": "Meu fluxo" })),
    ]);
    assert_eq!(made, vec![who("Navegador", CAMERA_ICON)]);
    let lost = named(&[client(8, "Outro"), stream(json!({ "media.name": "Meu fluxo" }))]);
    assert_eq!(lost, vec![who("Meu fluxo", CAMERA_ICON)]);
    // the program that goes takes its name with it
    let mut graph = graph(&[
        camera_node(10),
        client(7, "Navegador"),
        stream(json!({})),
        link(30, 10, 20, "active"),
    ]);
    assert_eq!(graph.cameras(), vec![who("Navegador", CAMERA_ICON)]);
    graph.apply(&json!([{ "id": 7, "info": null }]));
    assert_eq!(graph.cameras(), vec![who("Aplicativo", CAMERA_ICON)]);
}
