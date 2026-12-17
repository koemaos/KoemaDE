//! The volume's real source against a private sound server that each test starts and stops
//! (`private_sound`), and against no server and a server that never answers. The source is
//! always given the private address: nothing here reads `PULSE_SERVER` or libpulse's own
//! lookup, so the sound of whoever runs the tests is never touched. Without PipeWire's programs
//! the tests that need a server are skipped, saying so.

mod private_sound;

use std::{
    cell::Cell,
    os::unix::net::UnixListener,
    rc::Rc,
    time::{Duration, Instant},
};

use koema_shell::{
    privacy::microphone,
    volume::{Mixer, Output, pulse::Source},
};
use libpulse_binding::{
    context::{Context, FlagSet as ContextFlags, State as ContextState},
    sample::{Format, Spec},
    stream::{FlagSet as StreamFlags, Stream as PaStream},
};
use libpulse_glib_binding::Mainloop;
use private_sound::Sound;

/// Runs `test` with its own GLib main context, so tests on parallel threads never share one.
fn in_own_context(test: impl FnOnce(&glib::MainContext)) {
    let context = glib::MainContext::new();
    context.with_thread_default(|| test(&context)).unwrap();
}

/// Runs the main context until `done` holds; fails after a few seconds.
fn until(context: &glib::MainContext, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        while context.iteration(false) {}
        if done() {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Runs the main context for `time`, and how many times a 10 ms timer fired meanwhile.
fn ticks_during(context: &glib::MainContext, time: Duration) -> u32 {
    let ticks = Rc::new(Cell::new(0));
    let counted = ticks.clone();
    let timer = context.spawn_local(async move {
        loop {
            glib::timeout_future(Duration::from_millis(10)).await;
            counted.set(counted.get() + 1);
        }
    });
    let end = Instant::now() + time;
    while Instant::now() < end {
        context.iteration(false);
        std::thread::sleep(Duration::from_millis(1));
    }
    timer.abort();
    ticks.get()
}

fn at(percent: u32, muted: bool) -> Option<Output> {
    Some(Output { percent, muted })
}

/// The percent of each channel `pactl get-sink-volume` prints.
fn percents(sound: &Sound, sink: &str) -> Vec<u32> {
    let printed = sound.pactl(&["get-sink-volume", sink]);
    let line = printed.lines().next().unwrap();
    (line.split('/'))
        .filter_map(|part| part.trim().strip_suffix('%')?.parse().ok())
        .collect()
}

fn muted(sound: &Sound, sink: &str) -> bool {
    sound.pactl(&["get-sink-mute", sink]).contains("yes")
}

#[test]
fn another_programs_changes_show_and_the_source_sets_the_volume_and_the_mute() {
    let Some(sound) = Sound::start("set", &["a", "b"]) else {
        return;
    };
    in_own_context(|context| {
        let source = Source::start(Some(&sound.address), |_| {});
        sound.pactl(&["set-sink-volume", "a", "40%"]);
        until(context, "40%", || source.output() == at(40, false));

        // pushed by the server: the source never asks again by itself
        sound.pactl(&["set-sink-mute", "a", "1"]);
        until(context, "muted", || source.output() == at(40, true));
        sound.pactl(&["set-sink-volume", "a", "30%", "60%"]);
        until(context, "the louder channel", || source.output() == at(60, true));
        sound.pactl(&["set-sink-volume", "a", "150%"]);
        until(context, "above 100%", || source.output() == at(150, true));

        source.set_percent(45);
        assert_eq!(source.output(), at(45, true), "at once, for the next step");
        until(context, "45% on the server", || percents(&sound, "a") == [45, 45]);
        source.set_mute(false);
        until(context, "unmuted on the server", || !muted(&sound, "a"));
        source.set_mute(true);
        until(context, "muted on the server", || muted(&sound, "a"));
        assert_eq!(percents(&sound, "b"), [100, 100], "only the default output");

        // the balance kept
        sound.pactl(&["set-sink-volume", "a", "30%", "60%"]);
        until(context, "60%", || source.output() == at(60, true));
        source.set_percent(80);
        until(context, "the balance kept", || percents(&sound, "a") == [40, 80]);
        until(context, "80% read back", || source.output() == at(80, true));
    });
}

#[test]
fn when_the_default_output_changes_the_new_one_shows() {
    let Some(sound) = Sound::start("default", &["a", "b"]) else {
        return;
    };
    in_own_context(|context| {
        let source = Source::start(Some(&sound.address), |_| {});
        sound.pactl(&["set-sink-volume", "a", "40%"]);
        sound.pactl(&["set-sink-volume", "b", "70%"]);
        until(context, "a", || source.output() == at(40, false));
        sound.set_default("b");
        until(context, "b", || source.output() == at(70, false));
        source.set_percent(75);
        until(context, "b set", || percents(&sound, "b") == [75, 75]);
        assert_eq!(percents(&sound, "a"), [40, 40]);
    });
}

#[test]
fn after_the_server_restarts_the_volume_shows_again() {
    let Some(mut sound) = Sound::start("restart", &["a"]) else {
        return;
    };
    in_own_context(|context| {
        let changes = Rc::new(Cell::new(0));
        let counted = changes.clone();
        let source = Source::start(Some(&sound.address), move |_| counted.set(counted.get() + 1));
        sound.pactl(&["set-sink-volume", "a", "40%"]);
        until(context, "40%", || source.output() == at(40, false));
        assert!(changes.get() > 0, "told of the change");
        sound.stop_pulse();
        until(context, "no output", || source.output().is_none());
        assert!(sound.start_pulse());
        until(context, "40% again", || source.output() == at(40, false));
        sound.pactl(&["set-sink-volume", "a", "50%"]);
        until(context, "followed again", || source.output() == at(50, false));
    });
}

#[test]
fn without_a_real_output_there_is_none_until_one_comes() {
    let Some(sound) = Sound::start("none", &[]) else {
        return;
    };
    in_own_context(|context| {
        let source = Source::start(Some(&sound.address), |_| {});
        ticks_during(context, Duration::from_secs(1));
        assert_eq!(source.output(), None);
        source.set_percent(50);
        source.set_mute(true);
        assert_eq!(source.output(), None, "nothing to change");
        // a sink comes, and the session manager makes it the default
        sound.pactl(&["load-module", "module-null-sink", "sink_name=late"]);
        sound.set_default("late");
        until(context, "the new output", || source.output().is_some());
    });
}

#[test]
fn with_no_server_there_is_no_output_and_the_loop_runs_on() {
    in_own_context(|context| {
        let nowhere = std::env::temp_dir().join(format!("koema-no-sound-{}", std::process::id()));
        let source = Source::start(Some(&format!("unix:{}", nowhere.display())), |_| {});
        // through the first failure and the retries after it
        let ticks = ticks_during(context, Duration::from_millis(2500));
        assert!(ticks > 150, "{ticks} ticks of 10 ms in 2.5 s");
        assert_eq!(source.output(), None);
    });
}

#[test]
fn a_server_that_never_answers_holds_up_nothing() {
    in_own_context(|context| {
        let path = std::env::temp_dir().join(format!("koema-mute-sound-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        // connections queue on it, and nothing ever reads them
        let _listener = UnixListener::bind(&path).unwrap();
        let source = Source::start(Some(&format!("unix:{}", path.display())), |_| {});
        let ticks = ticks_during(context, Duration::from_millis(1500));
        assert!(ticks > 90, "{ticks} ticks of 10 ms in 1.5 s");
        source.set_percent(50);
        assert_eq!(source.output(), None);
        drop(source);
        let _ = std::fs::remove_file(&path);
    });
}

/// A source that tells the test each time what the page lists changes.
fn watched(sound: &Sound) -> Source {
    let source = Source::start(Some(&sound.address), |_| {});
    source.watch(|_| {});
    source
}

fn names(devices: &[koema_shell::volume::Device]) -> Vec<&str> {
    devices.iter().map(|device| device.name.as_str()).collect()
}

/// The percent of each channel and the mute of the stream `index`, as `pactl` lists it.
fn stream(sound: &Sound, index: u32) -> Option<(Vec<u32>, bool)> {
    let listed = sound.pactl(&["list", "sink-inputs"]);
    let block = listed
        .split("Sink Input #")
        .find(|block| block.starts_with(&format!("{index}\n")))?;
    let line = |key: &str| {
        block
            .lines()
            .find_map(|line| line.trim().strip_prefix(key))
            .unwrap()
    };
    let percents = (line("Volume:").split('/'))
        .filter_map(|part| part.trim().strip_suffix('%')?.parse().ok())
        .collect();
    Some((percents, line("Mute:").trim() == "yes"))
}

#[test]
fn the_page_lists_outputs_and_microphones_and_sets_the_default_the_volume_and_the_mute() {
    let Some(mut sound) = Sound::start_with_microphones("mixer-devices", &["a", "b"], &["mic", "mic2"])
    else {
        return;
    };
    in_own_context(|context| {
        let source = Source::start(Some(&sound.address), |_| {});
        ticks_during(context, Duration::from_millis(300));
        assert_eq!(
            source.mixer(),
            Mixer {
                server: Some(true),
                ..Mixer::default()
            },
            "nothing is read until someone watches, but the server answers"
        );

        let changes = Rc::new(Cell::new(0));
        let counted = changes.clone();
        source.watch(move |_| counted.set(counted.get() + 1));
        until(context, "both lists", || {
            let mixer = source.mixer();
            mixer.outputs.len() == 2 && mixer.inputs.len() == 2
        });
        assert!(changes.get() > 0, "told of the change");
        let mixer = source.mixer();
        assert_eq!(names(&mixer.outputs), ["a", "b"]);
        assert_eq!(
            names(&mixer.inputs),
            ["mic", "mic2"],
            "no monitor of an output among them"
        );
        assert_eq!(mixer.outputs[0].description, "a");
        assert_eq!(
            mixer
                .outputs
                .iter()
                .map(|device| device.default)
                .collect::<Vec<_>>(),
            [true, false]
        );
        sound.set_default_source("mic");
        until(context, "mic the default", || source.mixer().inputs[0].default);
        assert!(!source.mixer().inputs[1].default);
        assert_eq!((mixer.outputs[1].percent, mixer.outputs[1].muted), (100, false));

        // another program's change comes as it is
        sound.pactl(&["set-sink-volume", "b", "35%"]);
        sound.pactl(&["set-source-mute", "mic", "1"]);
        until(context, "35% and the muted microphone", || {
            let mixer = source.mixer();
            mixer.outputs[1].percent == 35 && mixer.inputs[0].muted
        });
        sound.pactl(&["set-source-mute", "mic", "0"]);

        // the default
        source.set_default_output("b");
        assert!(source.mixer().outputs[1].default, "at once");
        // PipeWire keeps the choice for its session manager, which this server has none of
        until(context, "b the choice on the server", || {
            sound
                .configured("default.configured.audio.sink")
                .is_some_and(|v| v.contains("\"b\""))
        });
        // what the server says back agrees: it is not undone by a read
        sound.pactl(&["set-sink-volume", "a", "90%"]);
        until(context, "a at 90%", || source.mixer().outputs[0].percent == 90);
        assert!(source.mixer().outputs[1].default && !source.mixer().outputs[0].default);

        // an output's volume keeps the balance, and only that output changes
        sound.pactl(&["set-sink-volume", "b", "30%", "60%"]);
        until(context, "60%", || source.mixer().outputs[1].percent == 60);
        source.set_output_percent("b", 80);
        until(context, "the balance kept", || percents(&sound, "b") == [40, 80]);
        until(context, "80% read back", || {
            source.mixer().outputs[1].percent == 80
        });
        assert_eq!(percents(&sound, "a"), [90, 90]);
        source.set_output_mute("b", true);
        until(context, "b muted on the server", || muted(&sound, "b"));
        assert!(!muted(&sound, "a"));
        until(context, "b muted read back", || source.mixer().outputs[1].muted);

        // and a microphone's
        source.set_input_percent("mic", 50);
        until(context, "the microphone at 50%", || {
            sound.pactl(&["get-source-volume", "mic"]).contains(" 50%")
        });
        source.set_input_mute("mic", true);
        until(context, "the microphone muted", || {
            sound.pactl(&["get-source-mute", "mic"]).contains("yes")
        });
        until(context, "read back", || {
            let input = &source.mixer().inputs[0];
            input.percent == 50 && input.muted
        });
        source.set_default_input("mic2");
        assert!(source.mixer().inputs[1].default, "at once");
        until(context, "mic2 the choice on the server", || {
            sound
                .configured("default.configured.audio.source")
                .is_some_and(|v| v.contains("mic2"))
        });

        // a name the server does not list changes nothing
        let before = source.mixer();
        source.set_output_percent("nowhere", 10);
        source.set_app_percent(9999, 10);
        assert_eq!(source.mixer(), before);

        // a server that goes away lists nothing, and again when it is back
        sound.stop_pulse();
        let gone = Mixer {
            server: Some(false),
            ..Mixer::default()
        };
        until(context, "nothing listed, and no server", || {
            source.mixer() == gone
        });
        assert!(sound.start_pulse());
        until(context, "listed again", || source.mixer().outputs.len() == 2);
        assert_eq!(source.mixer().outputs[1].percent, 80);
    });
}

/// What the page says of a program comes from its own stream, and only from it: the program's
/// `application.name` (the name of its binary, when it gives none: libpulse's own default), else
/// the stream's `media.name`, else "Aplicativo"; the icon is `application.icon_name` or the
/// fallback. A stream that comes after another one ended, with that one's row still on the page,
/// gets neither its name nor its icon.
#[test]
fn a_stream_that_takes_the_place_of_another_has_its_own_name_and_icon() {
    let Some(mut sound) = Sound::start("mixer-replaced", &["a"]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        until(context, "the outputs", || source.mixer().outputs.len() == 1);
        let first = sound.play("Firefox", &["application.icon_name=firefox"]);
        until(context, "its row", || source.mixer().apps.len() == 1);
        let before = source.mixer().apps.remove(0);
        assert_eq!(
            (before.name.as_str(), before.icon.as_str()),
            ("Firefox", "firefox")
        );
        // one ends and another, that names no icon, starts: one list can hold both changes
        sound.stop_player(first);
        sound.play("paplay", &[]);
        until(
            context,
            "the other's row",
            || matches!(source.mixer().apps.as_slice(), [app] if app.name == "paplay"),
        );
        let after = source.mixer().apps.remove(0);
        assert_eq!(
            after.icon,
            koema_shell::volume::FALLBACK_ICON,
            "no icon of its own, so the fallback and not the one of {}",
            before.name
        );
    });
}

#[test]
fn the_page_lists_a_row_for_each_stream_of_sound_until_it_ends() {
    let Some(mut sound) = Sound::start("mixer-apps", &["a"]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        until(context, "the outputs", || source.mixer().outputs.len() == 1);
        assert!(source.mixer().apps.is_empty());

        let player = sound.play("Banda Larga", &["application.icon_name=banda-larga"]);
        until(context, "its row", || source.mixer().apps.len() == 1);
        let app = source.mixer().apps.remove(0);
        assert_eq!(
            (app.name.as_str(), app.icon.as_str()),
            ("Banda Larga", "banda-larga")
        );
        // PipeWire without a session manager starts a stream unlinked, at 0%
        assert_eq!((app.percent, app.muted), (0, false));
        assert!(app.adjustable, "a stream of PipeWire has a volume to write");

        // a short sound of an event (a notification's) gets no row, to not flash one
        sound.play("Aviso", &["media.role=event"]);
        let streams = || sound.pactl(&["list", "short", "sink-inputs"]).lines().count();
        until(context, "the event's stream on the server", || streams() == 2);
        // a program that names no icon, or one the page must not look up, gets the fallback
        sound.play("Sem Icone", &[]);
        sound.play("Caminho", &["application.icon_name=../../etc/passwd"]);
        let listed = |name: &str| source.mixer().apps.iter().any(|app| app.name == name);
        until(context, "their rows", || listed("Sem Icone") && listed("Caminho"));
        let apps = source.mixer().apps;
        assert_eq!(apps.len(), 3, "no row for the event: {apps:?}");
        let icon = |name: &str| apps.iter().find(|app| app.name == name).unwrap().icon.clone();
        assert_eq!(icon("Sem Icone"), koema_shell::volume::FALLBACK_ICON);
        assert_eq!(icon("Caminho"), koema_shell::volume::FALLBACK_ICON);

        // the volume keeps the balance, the mute, and another program's change shows
        sound.pactl(&["set-sink-input-volume", &app.index.to_string(), "100%"]);
        until(context, "100%", || {
            source
                .mixer()
                .apps
                .iter()
                .any(|a| a.index == app.index && a.percent == 100)
        });
        sound.pactl(&["set-sink-input-volume", &app.index.to_string(), "30%"]);
        until(context, "30%", || {
            source
                .mixer()
                .apps
                .iter()
                .any(|a| a.index == app.index && a.percent == 30)
        });
        source.set_app_percent(app.index, 70);
        until(context, "70% on the server", || {
            stream(&sound, app.index).is_some_and(|(volume, _)| volume.iter().all(|&p| p == 70))
        });
        source.set_app_mute(app.index, true);
        until(context, "muted on the server", || {
            stream(&sound, app.index).is_some_and(|(_, mute)| mute)
        });
        until(context, "read back", || {
            source
                .mixer()
                .apps
                .iter()
                .any(|a| a.index == app.index && a.muted && a.percent == 70)
        });

        // the row goes when its stream ends, and only that one
        sound.stop_player(player);
        until(context, "two rows", || source.mixer().apps.len() == 2);
        assert!(source.mixer().apps.iter().all(|a| a.index != app.index));
        source.set_app_percent(app.index, 10);
        assert_eq!(
            source.mixer().apps.len(),
            2,
            "a stream that has ended is not asked for"
        );
    });
}

/// A program of the test that records through libpulse as a real one does, with what `pacat`
/// cannot be made to do: the flag of a meter's peak detection, and a stream that starts paused. It
/// connects only to the private server's address. The private server has no session manager to
/// link a stream, so the stream never gets as far as "ready": the server lists it all the same, as
/// it lists the streams of `pacat`.
struct Recording {
    stream: PaStream,
    // the stream goes first, then the context it is in, then the loop they run on
    _context: Context,
    _mainloop: Mainloop,
}

impl Recording {
    fn start(
        context: &glib::MainContext,
        sound: &Sound,
        device: &str,
        app: &str,
        flags: StreamFlags,
    ) -> Self {
        let mainloop = Mainloop::new(Some(&mut context.clone())).expect("libpulse's GLib main loop");
        let mut connection = Context::new(&mainloop, app).expect("a libpulse context");
        (connection.connect(Some(&sound.address), ContextFlags::NOAUTOSPAWN, None)).expect("connecting");
        until(context, "the program connected", || {
            connection.get_state() == ContextState::Ready
        });
        let spec = Spec {
            format: Format::U8,
            rate: 8000,
            channels: 1,
        };
        let mut stream =
            PaStream::new(&mut connection, &format!("{app} stream"), &spec, None).expect("a stream");
        stream
            .connect_record(Some(device), None, flags)
            .expect("recording");
        Self {
            stream,
            _context: connection,
            _mainloop: mainloop,
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        let _ = self.stream.disconnect();
    }
}

fn names_of(source: &Source) -> Vec<String> {
    microphone(&source.mixer().recorders)
        .into_iter()
        .map(|who| who.name)
        .collect()
}

/// A program that records is listed with the name and the icon its stream gives, by the rule of
/// the programs that play, until its stream ends. The icon's key may be spelled as PipeWire's own
/// programs spell it, with a hyphen, or as the PulseAudio protocol does.
#[test]
fn a_program_that_records_is_listed_with_its_name_and_icon_until_it_ends() {
    let Some(mut sound) = Sound::start_with_microphones("recorders", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        until(context, "the server", || source.mixer().server == Some(true));
        assert_eq!(source.mixer().recorders, vec![]);

        let zoom = sound.record("Zoom", "mic", &["application.icon_name=zoom"]);
        until(context, "its stream", || source.mixer().recorders.len() == 1);
        let recorder = source.mixer().recorders.remove(0);
        assert_eq!(
            (
                recorder.name.as_str(),
                recorder.icon.as_str(),
                recorder.corked,
                recorder.monitor
            ),
            ("Zoom", "zoom", false, false)
        );
        // the hyphen, a program that names no icon, and one the Painel must not look up
        sound.record("Obs", "mic", &["application.icon-name=obs-studio"]);
        sound.record("Sem Icone", "mic", &[]);
        sound.record("Caminho", "mic", &["application.icon_name=../../etc/passwd"]);
        until(context, "the four", || source.mixer().recorders.len() == 4);
        let icon = |name: &str| {
            let recorders = source.mixer().recorders;
            recorders.iter().find(|r| r.name == name).unwrap().icon.clone()
        };
        assert_eq!(icon("Obs"), "obs-studio");
        assert_eq!(icon("Sem Icone"), koema_shell::volume::FALLBACK_ICON);
        assert_eq!(icon("Caminho"), koema_shell::volume::FALLBACK_ICON);

        // the stream that ends goes from the list, and only it
        sound.stop_player(zoom);
        until(context, "three", || source.mixer().recorders.len() == 3);
        assert!(source.mixer().recorders.iter().all(|r| r.name != "Zoom"));
    });
}

/// What records is not always a program using a microphone: a recorder of the sound an output
/// plays (the monitor of the output), a meter of levels (the peak detection of libpulse, which
/// the Painel's own meter, or any other, uses), a visualizer and a stream that is paused are the
/// system's or a tool's, or hold nothing. Each is told from a program by what its own stream says.
#[test]
fn a_recorder_of_an_outputs_sound_a_meter_and_a_paused_stream_are_not_a_program_using_the_microphone() {
    let Some(mut sound) = Sound::start_with_microphones("recorders-system", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        until(context, "the server", || source.mixer().server == Some(true));
        sound.record("Gravador", "mic", &[]);
        // a program that records what the output plays: PipeWire marks its stream itself
        sound.record("Captura do som", "a.monitor", &[]);
        // a visualizer of a native PipeWire program marks its own
        sound.record("Visualizador", "mic", &["stream.monitor=true"]);
        let meter = Recording::start(
            context,
            &sound,
            "mic",
            "Medidor",
            StreamFlags::PEAK_DETECT | StreamFlags::ADJUST_LATENCY,
        );
        let held = Recording::start(context, &sound, "mic", "Parado", StreamFlags::START_CORKED);
        let recorder = |name: &str| source.mixer().recorders.into_iter().find(|r| r.name == name);
        until(context, "all five", || {
            ["Gravador", "Captura do som", "Visualizador", "Medidor", "Parado"]
                .iter()
                .all(|name| recorder(name).is_some())
        });
        let marked = |name: &str| recorder(name).map(|r| (r.monitor, r.corked));
        assert_eq!(marked("Gravador"), Some((false, false)));
        assert_eq!(
            marked("Captura do som"),
            Some((true, false)),
            "{:?}",
            sound.pactl(&["list", "source-outputs"])
        );
        assert_eq!(marked("Visualizador"), Some((true, false)));
        assert_eq!(
            marked("Medidor"),
            Some((true, false)),
            "{:?}",
            sound.pactl(&["list", "source-outputs"])
        );
        assert_eq!(
            marked("Parado"),
            Some((false, true)),
            "paused, it records nothing"
        );
        assert_eq!(names_of(&source), ["Gravador"]);
        drop(held);
        drop(meter);
    });
}

/// The server going away is not "nobody records": the list is emptied and the page says the server
/// does not answer, which is `Mixer::server`.
#[test]
fn when_the_server_goes_the_recorders_go_and_the_server_is_said_not_to_answer() {
    let Some(mut sound) = Sound::start_with_microphones("recorders-gone", &["a"], &["mic"]) else {
        return;
    };
    in_own_context(|context| {
        let source = watched(&sound);
        sound.record("Zoom", "mic", &[]);
        until(context, "its stream", || names_of(&source) == ["Zoom"]);
        sound.stop_pulse();
        until(context, "no server", || {
            let mixer = source.mixer();
            mixer.server == Some(false) && mixer.recorders.is_empty()
        });
        assert!(sound.start_pulse());
        until(context, "the server again", || {
            source.mixer().server == Some(true)
        });
    });
}
