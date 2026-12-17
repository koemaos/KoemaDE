//! The privacy Widget of the Ilha and its Painel, in the real Shell against a headless Koema Comp, a
//! private sound server (the microphone's recorders), a program of the test's own standing for
//! `pw-dump -m` (the camera: PipeWire's graph, as the test writes it) and Koema Comp's own word on
//! the screen. No test reads the sound, the camera or the screen of the machine it runs on: the
//! Shell is given only those, and the real `pw-dump` is never started (`KOEMA_PW_DUMP`). What is
//! counted as a program using what is `tests/widget_data/privacy.rs`; this is the Shell drawing,
//! saying and following it.

use super::*;
use serde_json::{Value, json};

mod behaviour;

/// The Painel of the Widget.
pub(super) const PAINEL: &str = "Privacidade do monitor headless-1";

/// What the Painel says of what the Widget cannot see, as it says it: the franqueza the manual
/// repeats.
pub(super) const LIMIT: &str = "Só aparece o que passa pelo PipeWire: um aplicativo que abre a câmera direto no aparelho (/dev/video) ou o microfone direto na placa de som não é visto.";

/// The Shell of a test, with an Ilha of its own, a private sound server with a microphone, and
/// the feed that stands for PipeWire's graph. The fields are in the order they go away in: the
/// Shell first, then the server it listens to.
pub(super) struct Scene {
    pub(super) shell: ShellSupervisor,
    pub(super) koema_comp: KoemaComp,
    pub(super) seen: Seen,
    pub(super) bus: Bus,
    pub(super) sound: private_sound::Sound,
    pub(super) runtime_dir: PathBuf,
}

pub(super) fn ilha(seen: &Seen) -> seen::Screen {
    island_window(&seen.screen(), "main", "headless-1")
}

pub(super) fn widget(seen: &Seen) -> Option<seen::Node> {
    ilha(seen).find("button", "Privacidade").cloned()
}

pub(super) fn painel(seen: &Seen) -> seen::Screen {
    seen.screen().window(PAINEL)
}

/// The sign of a captured screen in the Barra de Tarefas of `monitor`, if it is there.
pub(super) fn sign(seen: &Seen, monitor: &str) -> bool {
    (seen.screen())
        .window(&format!("Barra de Tarefas do monitor {monitor}"))
        .find("image", "A tela está sendo compartilhada")
        .is_some()
}

/// The screen is captured, and stays so until [`released`]: a picture was given at a moment that
/// has not come yet, so that Koema Comp, which tells it for a few seconds after the last picture,
/// does not stop telling it while a test waits for the Shell.
pub(super) fn captured(scene: &mut Scene) {
    scene.koema_comp.state.last_capture = Some(Instant::now() + Duration::from_secs(600));
}

/// The last picture was given long ago: the screen is not captured.
pub(super) fn released(scene: &mut Scene) {
    scene.koema_comp.state.last_capture = Some(Instant::now() - Duration::from_secs(10));
}

/// A node of PipeWire's graph, as `pw-dump` writes it.
pub(super) fn node(id: u32, class: &str, props: Value) -> Value {
    let mut all = json!({ "media.class": class });
    all.as_object_mut()
        .unwrap()
        .extend(props.as_object().unwrap().clone());
    json!({ "id": id, "type": "PipeWire:Interface:Node", "info": { "state": "running", "props": all } })
}

/// A link of the graph, as `pw-dump` writes it.
pub(super) fn link(id: u32, from: u32, to: u32, state: &str) -> Value {
    json!({
        "id": id,
        "type": "PipeWire:Interface:Link",
        "info": { "output-node-id": from, "input-node-id": to, "state": state, "props": {} },
    })
}

/// The program `pw-dump -m` stands for: it writes what the test appends to the feed file, which is
/// all the real one does with a graph, and goes when the Shell does.
const DUMP: &str =
    "#!/bin/sh\nexec tail -n +1 -F -s 0.05 --pid=$PPID \"$(dirname \"$0\")/feed\" 2>/dev/null\n";

impl Scene {
    /// A Shell with the Ilha `island_toml` says, with a program for the graph when `camera`.
    /// `None`, saying why, without PipeWire.
    pub(super) fn start(name: &str, island_toml: &str, camera: bool) -> Option<Self> {
        Self::start_on(name, island_toml, camera, &[])
    }

    /// [`Scene::start`] with a monitor for each connector in `connectors`, by that name, each with
    /// the number of bars of the Ilha it is to have; the default monitor, `headless-1` with one
    /// bar, for none.
    pub(super) fn start_on(
        name: &str,
        island_toml: &str,
        camera: bool,
        connectors: &[(&str, usize)],
    ) -> Option<Self> {
        let runtime_dir = runtime_dir(name);
        let sound =
            private_sound::Sound::start_with_microphones(&format!("runtime-{name}"), &["a"], &["mic"])?;
        sound.set_default("a");
        sound.set_default_source("mic");
        pin(&runtime_dir, &[]);
        island(&runtime_dir, island_toml);
        let dump = runtime_dir.join("pw-dump");
        std::fs::create_dir_all(&dump).unwrap();
        std::fs::write(dump.join("feed"), "").unwrap();
        if camera {
            executable_file::write_executable(dump.join("pw-dump"), DUMP);
        }
        let bus = Bus::start(&format!("with-koema-comp-{name}"));
        let probe = bus.connect();
        let seen = Seen::start(&format!("shell-{name}"));
        let mut koema_comp = KoemaComp::new();
        match connectors {
            [] => drop(koema_comp.add_monitor("1", (1280, 720))),
            _ => connectors.iter().for_each(|(connector, _)| {
                drop(koema_comp.add_monitor_as(connector, ["Koema", "Headless", ""], (1280, 720)))
            }),
        }
        let bars: Vec<usize> = connectors.iter().map(|(_, bars)| *bars).collect();
        let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
        koema_comp.run_until(&mut shell, "the shell answering, and its Ilha", |k, s| {
            let islands = match bars.is_empty() {
                true => k.islands(s, 1),
                false => k.islands_each(s, &bars),
            };
            islands.filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
        });
        let mut scene = Self {
            shell,
            koema_comp,
            seen,
            bus,
            sound,
            runtime_dir,
        };
        if camera {
            // a graph with a sound card and nothing else: nobody is on a camera
            scene.graph(&[node(10, "Audio/Sink", json!({ "node.name": "a" }))]);
        }
        Some(scene)
    }

    /// `pw-dump` writes `objects` as one array.
    pub(super) fn graph(&mut self, objects: &[Value]) {
        use std::io::Write;
        let text = serde_json::to_string_pretty(&Value::Array(objects.to_vec())).unwrap();
        let mut feed = std::fs::OpenOptions::new()
            .append(true)
            .open(self.runtime_dir.join("pw-dump/feed"))
            .unwrap();
        writeln!(feed, "{text}").unwrap();
    }

    /// A program on the camera, with a link in `state`.
    pub(super) fn camera(&mut self, app: &str, state: &str) {
        self.graph(&[
            node(
                11,
                "Video/Source",
                json!({ "node.name": "camera", "media.role": "Camera" }),
            ),
            node(
                12,
                "Stream/Input/Video",
                json!({ "application.name": app, "application.icon-name": "camera-web" }),
            ),
            link(13, 11, 12, state),
        ]);
    }

    /// Runs Koema Comp until `found` gives something from what the accessibility tree shows.
    pub(super) fn until<T>(&mut self, what: &str, mut found: impl FnMut(&Seen) -> Option<T>) -> T {
        let Scene {
            shell,
            koema_comp,
            seen,
            ..
        } = self;
        koema_comp.run_until(shell, what, |_, _| found(seen))
    }

    /// Runs Koema Comp for `time`, for what must not happen.
    pub(super) fn a_while(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.koema_comp.turn(&mut self.shell);
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// What a screen reader is told the Widget holds, once the Widget is there.
    pub(super) fn says(&mut self) -> String {
        let button = self.until("the Widget", widget);
        self.seen.description(&button)
    }

    /// Opens the Painel with a click on the Widget, and waits for it.
    pub(super) fn open(&mut self) {
        let button = self.until("the Widget", widget);
        self.seen.click(&button);
        self.koema_comp
            .run_until(&mut self.shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        // the last thing the Painel draws is what it cannot see
        self.until("its content", |seen| painel(seen).says(LIMIT).then_some(()));
    }
}
