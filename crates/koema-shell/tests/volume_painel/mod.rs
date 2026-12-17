//! The Painel do volume's finish against Koema Comp, the real shell and a private sound server: the
//! list of outputs folding and unfolding over a time, or at once with "Menos movimento", and the
//! Painel following it; two devices of one description told apart; the slider dragged with the
//! pointer; the three titles with the same room above their first line.
use super::*;

/// The Painel's window, as the accessibility tree names it.
const PAINEL: &str = "Volume do monitor headless-1";

/// The shell with the Ilha's volume Widget, over a private sound server.
struct Session {
    // the shell goes before the server it listens to
    shell: ShellSupervisor,
    koema_comp: KoemaComp,
    seen: Seen,
    sound: private_sound::Sound,
    /// The `appearance.toml` the shell reads, which a test may save again while it runs.
    appearance: std::path::PathBuf,
}

impl Session {
    /// `None`, saying why, without PipeWire. `config` is the `appearance.toml`.
    fn start(name: &str, sinks: &[&str], sources: &[&str], config: &str) -> Option<Self> {
        let runtime_dir = runtime_dir(name);
        let sound = private_sound::Sound::start_with_microphones(&format!("runtime-{name}"), sinks, sources)?;
        pin(&runtime_dir, &[]);
        island(&runtime_dir, "[[bar]]\nname = \"main\"\nright = [\"volume\"]\n");
        let appearance = runtime_dir.join("config/koema/appearance.toml");
        std::fs::write(&appearance, config).unwrap();
        let seen = Seen::start(&format!("shell-{name}"));
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", (1280, 720));
        if let Some(sink) = sinks.first() {
            sound.set_default(sink.split('|').next().unwrap());
        }
        if let Some(source) = sources.first() {
            sound.set_default_source(source.split('|').next().unwrap());
        }
        let shell = real_shell(&runtime_dir, None, None, Some(&seen));
        Some(Self {
            shell,
            koema_comp,
            seen,
            sound,
            appearance,
        })
    }

    fn painel(&self) -> seen::Screen {
        self.seen.screen().window(PAINEL)
    }

    /// The Ilha's volume Widget, once the shell has made it.
    fn widget(&mut self) -> seen::Node {
        let Self {
            shell,
            koema_comp,
            seen,
            ..
        } = self;
        koema_comp.run_until(shell, "the volume Widget", |_, _| {
            island_window(&seen.screen(), "main", "headless-1")
                .find("button", "Volume")
                .cloned()
        })
    }

    /// Opens the Painel with a click on the Widget, once it shows its parts: its content may
    /// still follow the sound server.
    fn open(&mut self) {
        let widget = self.widget();
        let Self {
            shell,
            koema_comp,
            seen,
            ..
        } = self;
        seen.click(&widget);
        koema_comp.run_until(shell, "the Painel", |k, s| {
            k.panel_with_the_keyboard(s)?;
            seen.screen().window(PAINEL).says("Aplicativos").then_some(())
        });
    }

    /// Runs Koema Comp until `found` gives something from what the Painel shows.
    fn until<T>(&mut self, what: &str, mut found: impl FnMut(&seen::Screen) -> Option<T>) -> T {
        let Self {
            shell,
            koema_comp,
            seen,
            ..
        } = self;
        koema_comp.run_until(shell, what, |_, _| found(&seen.screen().window(PAINEL)))
    }

    /// The Painel's size on the screen now.
    fn size(&self) -> (i32, i32) {
        let size = self
            .koema_comp
            .panel_with_the_keyboard(&self.shell)
            .unwrap()
            .geometry
            .size;
        (size.w, size.h)
    }

    /// The Painel's size at every turn of Koema Comp from `act` on, until it has stood still for a
    /// whole second: each size it had, with how long after `act` began it first had it. The second
    /// is long for a transition of 167 ms on purpose: a shell that stalls on a loaded machine
    /// would have to stall that long to end this in the middle of one.
    fn sizes_after(&mut self, act: impl FnOnce(&Seen, &private_sound::Sound)) -> Vec<(Duration, (i32, i32))> {
        let rest = Duration::from_secs(1);
        let mut seen = vec![(Duration::ZERO, self.size())];
        let started = Instant::now();
        let mut changed = started;
        act(&self.seen, &self.sound);
        loop {
            self.koema_comp.turn(&mut self.shell);
            if let Some(panel) = self.koema_comp.panels(&self.shell).pop() {
                let size = (panel.geometry.size.w, panel.geometry.size.h);
                if seen.last().map(|(_, last)| *last) != Some(size) {
                    seen.push((started.elapsed(), size));
                    changed = Instant::now();
                }
            }
            if seen.len() > 1 && changed.elapsed() > rest {
                return seen;
            }
            assert!(started.elapsed() < TIMEOUT, "the Painel never changed: {seen:?}");
            thread::sleep(Duration::from_millis(5)); // pacing only
        }
    }
}

/// What the list of outputs does to the Painel's size when it unfolds and when it folds: it grows
/// and shrinks along with the list, frame by frame and never past either end, the width where it
/// was, and ends exactly where it began. How long it takes is `movement::NORMAL`, 167 ms, which the
/// code gives the transition: what the surface shows of it, a few ms after each frame, does not
/// say it to the millisecond, so it is not asserted here.
#[test]
fn the_list_of_outputs_unfolds_and_folds_over_a_time_and_the_painel_follows_it() {
    let Some(mut session) = Session::start(
        "painel-do-volume-lista-anima",
        &["a|Alto-falantes", "b|Fones de ouvido"],
        &[],
        "",
    ) else {
        return;
    };
    session.open();
    session.koema_comp.idle(&mut session.shell);
    let closed = session.size();
    let button = session
        .painel()
        .find("button", "Trocar a saída de som: Alto-falantes")
        .cloned()
        .expect("the button that opens the list");
    // the Painel is as high as its content: let a late row of the first read settle
    session.koema_comp.idle(&mut session.shell);
    assert_eq!(session.size(), closed);

    let opening = session.sizes_after(|seen, _| seen.click(&button));
    eprintln!("unfolding: {opening:?}");
    let open = opening.last().unwrap().1;
    assert!(open.1 > closed.1, "the list made the Painel higher: {opening:?}");
    let heights: Vec<i32> = opening.iter().map(|(_, (_, h))| *h).collect();
    assert!(
        heights.windows(2).all(|pair| pair[0] < pair[1]),
        "only up, and never past the end: {opening:?}"
    );
    assert!(
        heights.len() >= 3,
        "it went through some height between the two, not in one jump: {opening:?}"
    );
    assert!(
        opening.iter().all(|(_, (w, _))| *w == closed.0),
        "the width stayed: {opening:?}"
    );
    // the two rows of 32 px and the room around them: all of the list came in
    assert!(open.1 - closed.1 >= 64, "the whole list: {opening:?}");

    // and back, to the very size it began with
    let button = session
        .painel()
        .find("button", "Trocar a saída de som: Alto-falantes")
        .cloned()
        .unwrap();
    let folding = session.sizes_after(|seen, _| seen.click(&button));
    eprintln!("folding: {folding:?}");
    assert_eq!(folding.last().unwrap().1, closed, "{folding:?}");
    let heights: Vec<i32> = folding.iter().map(|(_, (_, h))| *h).collect();
    assert!(
        heights.windows(2).all(|pair| pair[0] > pair[1]) && heights.len() >= 3,
        "only down, through some height between: {folding:?}"
    );
    assert!(
        session
            .painel()
            .find("toggle button", "Fones de ouvido")
            .is_none(),
        "a folded list is not on the screen"
    );
}

/// With "Menos movimento" the list is there at once: the Painel changes its size in one step, each
/// way.
#[test]
fn with_less_motion_the_list_of_outputs_unfolds_and_folds_in_one_step() {
    let Some(mut session) = Session::start(
        "painel-do-volume-lista-sem-movimento",
        &["a|Alto-falantes", "b|Fones de ouvido"],
        &[],
        "[accessibility]\nreduce_motion = true\n",
    ) else {
        return;
    };
    session.open();
    session.koema_comp.idle(&mut session.shell);
    let closed = session.size();
    let button = session
        .painel()
        .find("button", "Trocar a saída de som: Alto-falantes")
        .cloned()
        .expect("the button that opens the list");
    let opening = session.sizes_after(|seen, _| seen.click(&button));
    assert_eq!(opening.len(), 2, "closed, then open: {opening:?}");
    assert!(opening[1].1.1 > closed.1);
    let button = session
        .painel()
        .find("button", "Trocar a saída de som: Alto-falantes")
        .cloned()
        .unwrap();
    let folding = session.sizes_after(|seen, _| seen.click(&button));
    assert_eq!(folding.len(), 2, "open, then closed: {folding:?}");
    assert_eq!(folding[1].1, closed);
}

/// The Painel's sizes from clicking the button of the list of outputs until it rests: how many it
/// had, so one is a list that came at once and more is a list that moved over a time.
fn list_steps(session: &mut Session) -> usize {
    let button = session
        .painel()
        .find("button", "Trocar a saída de som: Alto-falantes")
        .cloned()
        .expect("the button that opens the list");
    session.sizes_after(|seen, _| seen.click(&button)).len() - 1
}

/// The level "none" of `[motion]` is "Menos movimento" for the Shell's own animations: the list
/// is there at once; "reduced" takes only the bounce, which this list has none of, and it moves.
#[test]
fn with_the_level_none_the_list_comes_at_once_and_with_reduced_it_moves() {
    for (name, config, once) in [
        (
            "painel-do-volume-nivel-nenhuma",
            "[motion]\nlevel = \"none\"\n",
            true,
        ),
        (
            "painel-do-volume-nivel-reduzidas",
            "[motion]\nlevel = \"reduced\"\n",
            false,
        ),
    ] {
        let Some(mut session) = Session::start(name, &["a|Alto-falantes", "b|Fones de ouvido"], &[], config)
        else {
            return;
        };
        session.open();
        session.koema_comp.idle(&mut session.shell);
        let steps = [list_steps(&mut session), list_steps(&mut session)];
        match once {
            true => assert_eq!(steps, [1, 1], "{name}: unfolds and folds in one step each"),
            false => assert!(steps.iter().all(|steps| *steps >= 2), "{name}: {steps:?}"),
        }
    }
}

/// Saved while the shell runs, the level takes hold with no restart: animated, then none, then
/// animated again.
#[test]
fn the_level_saved_while_the_shell_runs_turns_its_animations_off_and_on() {
    let Some(mut session) = Session::start(
        "painel-do-volume-nivel-ao-vivo",
        &["a|Alto-falantes", "b|Fones de ouvido"],
        &[],
        "",
    ) else {
        return;
    };
    session.open();
    session.koema_comp.idle(&mut session.shell);
    assert!(list_steps(&mut session) >= 2, "animated at first");
    assert!(list_steps(&mut session) >= 2);
    // the shell reads the file when it is saved, a moment later: toggle the list until it does
    // and then three times more, so that a missed frame is not taken for a reload
    let mut in_a_row = 0;
    let started = Instant::now();
    std::fs::write(&session.appearance, "[motion]\nlevel = \"none\"\n").unwrap();
    while in_a_row < 3 {
        assert!(started.elapsed() < TIMEOUT, "the level none never took hold");
        in_a_row = match list_steps(&mut session) {
            1 => in_a_row + 1,
            _ => 0,
        };
    }
    // and back, saved again
    let started = Instant::now();
    std::fs::write(&session.appearance, "[motion]\nlevel = \"all\"\n").unwrap();
    while list_steps(&mut session) < 2 {
        assert!(started.elapsed() < TIMEOUT, "the level all never took hold");
    }
}

/// A choice in the list folds it, with the Painel following, instead of the list going at once:
/// the Painel ends as high as it began, with the output chosen in the button that opens the list.
#[test]
fn choosing_an_output_folds_the_list_and_the_painel_follows_it() {
    let Some(mut session) = Session::start(
        "painel-do-volume-lista-escolha",
        &["a|Alto-falantes", "b|Fones de ouvido"],
        &[],
        "",
    ) else {
        return;
    };
    session.open();
    session.koema_comp.idle(&mut session.shell);
    let closed = session.size();
    let button = session
        .painel()
        .find("button", "Trocar a saída de som: Alto-falantes")
        .cloned()
        .expect("the button that opens the list");
    session.sizes_after(|seen, _| seen.click(&button));
    let other = session
        .painel()
        .find("toggle button", "Fones de ouvido")
        .cloned()
        .expect("the other output in the list");
    let folding = session.sizes_after(|seen, sound| {
        seen.click(&other);
        // the session manager's part: the server's default follows the choice
        sound.set_default("b");
    });
    eprintln!("choosing: {folding:?}");
    assert_eq!(folding.last().unwrap().1, closed, "{folding:?}");
    let heights: Vec<i32> = folding.iter().map(|(_, (_, h))| *h).collect();
    assert!(
        heights.windows(2).all(|pair| pair[0] > pair[1]) && heights.len() >= 3,
        "only down, through some height between, not in one jump: {folding:?}"
    );
    assert!(
        session
            .painel()
            .find("button", "Trocar a saída de som: Fones de ouvido")
            .is_some()
    );
}

/// Two outputs of one description are told apart in the list and in the button that opens it, by
/// the card they say they belong to; two microphones with neither a port nor a card, by the
/// server's names; devices that read differently have nothing added.
#[test]
fn devices_of_one_description_are_told_apart_and_only_those() {
    let Some(mut session) = Session::start(
        "painel-do-volume-gemeos",
        &[
            "a|Alto-falantes|Placa A",
            "b|Alto-falantes|Placa B",
            "c|Fones de ouvido",
        ],
        &["m|Microfone interno", "n|Microfone interno", "w|Webcam"],
        "",
    ) else {
        return;
    };
    session.open();
    // the buttons name the one in use and what tells it from its twin
    let outputs = session.until("the outputs' button", |painel| {
        painel
            .find("button", "Trocar a saída de som: Alto-falantes, Placa A")
            .cloned()
    });
    let inputs = session.until("the microphones' button", |painel| {
        painel
            .find("button", "Trocar o microfone: Microfone interno, m")
            .cloned()
    });
    session.seen.click(&outputs);
    session.until("the list of outputs", |painel| {
        painel.find("toggle button", "Fones de ouvido").map(|_| ())
    });
    let painel = session.painel();
    for twin in ["Alto-falantes, Placa A", "Alto-falantes, Placa B"] {
        assert!(painel.find("toggle button", twin).is_some(), "{}", painel.dump());
    }
    // each says it in a line of its own, under the description, in its row
    for detail in ["Placa A", "Placa B"] {
        assert!(painel.says(detail), "{}", painel.dump());
    }
    assert!(
        !painel.says("c"),
        "the one with a description of its own has nothing under it"
    );
    session.seen.click(&inputs);
    session.until("the list of microphones", |painel| {
        painel.find("toggle button", "Webcam").map(|_| ())
    });
    let painel = session.painel();
    for twin in ["Microfone interno, m", "Microfone interno, n"] {
        assert!(painel.find("toggle button", twin).is_some(), "{}", painel.dump());
    }
    assert!(
        painel.says("m") && painel.says("n") && !painel.says("w"),
        "{}",
        painel.dump()
    );
}

impl Session {
    /// Where on the screen a slider of the Painel is, at `part` (0 to 1) of its length, halfway
    /// down it: the Painel's padding of 16 is not in the extents.
    fn along(&self, slider: &str, part: f64) -> (f64, f64) {
        let panel = self
            .koema_comp
            .panel_with_the_keyboard(&self.shell)
            .unwrap()
            .geometry;
        let slider = self.painel().find("slider", slider).cloned().expect("the slider");
        let (x, y, width, height) = self.seen.extents(&slider);
        (
            f64::from(panel.loc.x + 16 + x) + f64::from(width) * part,
            f64::from(panel.loc.y + 16 + y + height / 2),
        )
    }

    /// Koema Comp running for `time`, the shell answering its frames.
    fn wait(&mut self, time: Duration) {
        let until = Instant::now() + time;
        while Instant::now() < until {
            self.koema_comp.turn(&mut self.shell);
            thread::sleep(Duration::from_millis(5)); // pacing only
        }
    }

    /// Moves the pointer to `from`, presses the left button there, moves it through each of
    /// `through` and lets go at the last, Koema Comp running between the moves. The pointer never
    /// rests a whole second with the button down: GTK takes that for a long press and then moves
    /// the knob a fraction of the pointer's way, to adjust it finely.
    fn drag(&mut self, from: (f64, f64), through: &[(f64, f64)]) {
        let step = Duration::from_millis(150);
        let time = self.koema_comp.time();
        self.koema_comp.state.pointer_motion(from.into(), time);
        // the shell has the pointer over the slider before the button comes down
        self.wait(Duration::from_millis(100));
        let time = self.koema_comp.time();
        self.koema_comp
            .state
            .pointer_button(BTN_LEFT, ButtonState::Pressed, time);
        self.wait(step);
        for at in through {
            let time = self.koema_comp.time();
            self.koema_comp.state.pointer_motion((*at).into(), time);
            self.wait(step);
        }
        let time = self.koema_comp.time();
        self.koema_comp
            .state
            .pointer_button(BTN_LEFT, ButtonState::Released, time);
        self.wait(Duration::from_millis(100));
    }

    /// The output `sink`'s volume on the private server, in percent.
    fn output_percent(&self, sink: &str) -> u32 {
        let said = self.sound.pactl(&["get-sink-volume", sink]);
        let end = said.find('%').expect("a volume in percent");
        said[..end].rsplit(' ').next().unwrap().parse().unwrap()
    }

    /// Runs Koema Comp until the output `sink` is at a volume in `range` on the server.
    fn until_output_in(&mut self, what: &str, sink: &str, range: std::ops::RangeInclusive<u32>) {
        let Self {
            shell,
            koema_comp,
            sound,
            ..
        } = self;
        koema_comp.run_until(shell, what, |_, _| {
            let said = sound.pactl(&["get-sink-volume", sink]);
            let end = said.find('%')?;
            let percent: u32 = said[..end].rsplit(' ').next()?.parse().ok()?;
            range.contains(&percent).then_some(())
        });
    }
}

/// Six programs playing at 100% and the Painel open on them, the output at `output`%.
fn with_six_programs(name: &str, output: u32) -> Option<(Session, [&'static str; 6])> {
    let mut session = Session::start(name, &["a|Alto-falantes"], &["m|Microfone interno"], "")?;
    let apps = ["Um", "Dois", "Tres", "Quatro", "Cinco", "Seis"];
    session
        .sound
        .pactl(&["set-sink-volume", "a", &format!("{output}%")]);
    // the programs start only now: the players of this server end half a minute after they start
    session.widget();
    for app in apps {
        session.sound.play(app, &[]);
    }
    for app in apps {
        let Session {
            shell,
            koema_comp,
            sound,
            ..
        } = &mut session;
        let (index, ..) = koema_comp.run_until(shell, app, |_, _| sink_input(sound, app));
        sound.pactl(&["set-sink-input-volume", &index, "100%"]);
    }
    session.open();
    session.until("the first program", |painel| {
        painel.find("slider", "Volume de Um").map(|_| ())
    });
    session.wait(Duration::from_millis(500));
    Some((session, apps))
}

/// The slider dragged with the pointer: a press puts the volume where it lands, the drag takes it
/// along, going past either end stops at that end, and a drag that wanders up and down moves
/// nothing but its own slider's volume and does not scroll the list of programs under it.
#[test]
fn dragging_a_slider_with_the_pointer_sets_the_volume_of_what_it_belongs_to() {
    let Some((mut session, apps)) = with_six_programs("painel-do-volume-arrasto", 80) else {
        return;
    };
    // the programs' volumes on the server, in order; `None` for one that is gone
    let volumes = |session: &Session| -> Vec<Option<u32>> {
        apps.iter()
            .map(|app| sink_input(&session.sound, app).map(|(_, percent, _)| percent))
            .collect()
    };
    let place = |session: &Session| {
        let node = session
            .painel()
            .find("slider", "Volume de Dois")
            .cloned()
            .unwrap();
        session.seen.place(&node)
    };

    // a program's, first, while its players are young (they end half a minute after they start):
    // pressed at the end and dragged to four tenths, the pointer up and down on the way, which
    // would scroll the list if the slider did not keep the drag
    let before = place(&session);
    assert!(before.is_some());
    let end = session.along("Volume de Um", 1.0);
    let wandering: Vec<_> = [(0.8, -40.0), (0.7, 40.0), (0.5, -60.0), (0.4, 30.0)]
        .iter()
        .map(|(part, up)| {
            let at = session.along("Volume de Um", *part);
            (at.0, at.1 + up)
        })
        .collect();
    session.drag(end, &wandering);
    {
        let Session {
            shell,
            koema_comp,
            sound,
            ..
        } = &mut session;
        koema_comp.run_until(shell, "Um dragged to four tenths", |_, _| {
            let (_, percent, _) = sink_input(sound, "Um")?;
            (35..=45).contains(&percent).then_some(())
        });
    }
    let said = format!("{}%", volumes(&session)[0].expect("Um plays"));
    session.until("the Painel says what the server has", |painel| {
        painel.says(&said).then_some(())
    });
    assert_eq!(volumes(&session)[1..], [Some(100); 5], "no other program moved");
    assert_eq!(place(&session), before, "the list did not scroll");

    // the output: pressed at three tenths and dragged to the middle
    let slider = "Volume de Alto-falantes";
    let from = session.along(slider, 0.3);
    let through: Vec<_> = [0.35, 0.4, 0.45, 0.5]
        .iter()
        .map(|part| session.along(slider, *part))
        .collect();
    session.drag(from, &through);
    session.until_output_in("the output dragged to the middle", "a", 45..=55);
    let said = format!("{}%", session.output_percent("a"));
    session.until("the Painel says what the server has", |painel| {
        painel.says(&said).then_some(())
    });

    // past either end, the pointer far out of the slider's row: the end, not further
    let (start, end) = (session.along(slider, 0.0), session.along(slider, 1.0));
    session.drag(session.along(slider, 0.5), &[(end.0 + 80.0, end.1 + 60.0)]);
    session.until_output_in("the output at the right end", "a", 100..=100);
    session.drag(session.along(slider, 0.5), &[(start.0 - 80.0, start.1 - 60.0)]);
    session.until_output_in("the output at the left end", "a", 0..=0);
    assert_eq!(place(&session), before, "the list did not scroll");
}

/// The title of each part has the same room above its first line: from the middle of the title to
/// the middle of the line under it is one distance in the three parts, whatever the line is (a
/// device in a row of 32 px, a program in one with an icon of 24).
#[test]
fn the_three_titles_have_the_same_room_above_their_first_line() {
    let Some((mut session, _)) = with_six_programs("painel-do-volume-respiro", 65) else {
        return;
    };
    let painel = session.painel();
    let middle = |name: &str| {
        let label = painel
            .find("label", name)
            .unwrap_or_else(|| panic!("{name}: {}", painel.dump()));
        let (_, y, _, height) = session.seen.extents(label);
        f64::from(y) + f64::from(height) / 2.0
    };
    // the output's and the microphone's rows say the device, the programs' the first program's name
    let room: Vec<f64> = [
        ("Saída", "Alto-falantes"),
        ("Entrada", "Microfone interno"),
        ("Aplicativos", "Um"),
    ]
    .iter()
    .map(|(title, first)| middle(first) - middle(title))
    .collect();
    assert!(
        room.iter().all(|one| (one - room[0]).abs() <= 0.5),
        "Saída, Entrada and Aplicativos: {room:?}"
    );
    session.wait(Duration::from_millis(10));
}

/// The tallest the Painel is over `ms` of Koema Comp's turns.
fn tallest_over(session: &mut Session, ms: u64) -> i32 {
    let until = Instant::now() + Duration::from_millis(ms);
    let mut tallest = 0;
    while Instant::now() < until {
        session.koema_comp.turn(&mut session.shell);
        if let Some(panel) = session.koema_comp.panels(&session.shell).pop() {
            tallest = tallest.max(panel.geometry.size.h);
        }
        thread::sleep(Duration::from_millis(5)); // pacing only
    }
    tallest
}

/// With the text 1,5 times larger, two devices alike in each list, both lists open and no program
/// playing (the list of programs has nothing to give), the Painel is still not taller than what is
/// left of the monitor between the Ilha and the Barra de Tarefas, and the footer is in it.
#[test]
fn with_both_lists_open_and_no_program_the_painel_still_stays_above_the_barra_de_tarefas() {
    let Some(mut session) = Session::start(
        "painel-do-volume-cabe-listas",
        &[
            "a|Alto-falantes|Placa A",
            "b|Alto-falantes|Placa B",
            "c|Fones de ouvido",
        ],
        &["m|Microfone interno|Placa A", "n|Microfone interno|Placa B"],
        "[accessibility]\ntext_scale = 1.5\n",
    ) else {
        return;
    };
    session.open();
    session.koema_comp.idle(&mut session.shell);
    let usable = session
        .koema_comp
        .state
        .usable_area(&session.koema_comp.outputs[0]);
    let top = session
        .koema_comp
        .panel_with_the_keyboard(&session.shell)
        .unwrap()
        .geometry
        .loc
        .y;
    let room = usable.loc.y + usable.size.h - top;
    for (button, listed) in [
        ("Trocar a saída de som: Alto-falantes, Placa A", "Fones de ouvido"),
        (
            "Trocar o microfone: Microfone interno, Placa A",
            "Microfone interno, Placa B",
        ),
    ] {
        let node = session
            .painel()
            .find("button", button)
            .cloned()
            .unwrap_or_else(|| panic!("{button}: {}", session.painel().dump()));
        session.seen.click(&node);
        session.until(listed, |painel| painel.find("toggle button", listed).map(|_| ()));
        let tallest = tallest_over(&mut session, 800);
        eprintln!("after the list of {listed}: {tallest} px of {room}");
        assert!(tallest <= room, "{tallest} px tall, and {room} is the room");
    }
    let painel = session.painel();
    let footer = painel
        .find("button", "Configurações de som")
        .unwrap_or_else(|| panic!("{}", painel.dump()));
    let (_, y, _, height) = session.seen.extents(footer);
    let (_, size_h) = session.size();
    assert!(
        y + height <= size_h,
        "the footer ends at {} of {size_h}",
        y + height
    );
}

/// With the text 1,5 times larger, two devices alike in each list, six programs playing and the
/// list of outputs open, the Painel is not taller than what is left of the monitor between the
/// Ilha and the Barra de Tarefas, at any frame of the list opening: the list of programs gives the
/// room, and the footer is on the screen.
#[test]
fn with_the_text_larger_and_the_list_open_the_painel_stays_above_the_barra_de_tarefas() {
    let Some(mut session) = Session::start(
        "painel-do-volume-cabe",
        &[
            "a|Alto-falantes|Placa A",
            "b|Alto-falantes|Placa B",
            "c|Fones de ouvido",
        ],
        &["m|Microfone interno|Placa A", "n|Microfone interno|Placa B"],
        "[accessibility]\ntext_scale = 1.5\n",
    ) else {
        return;
    };
    let apps = ["Um", "Dois", "Tres", "Quatro", "Cinco", "Seis"];
    session.widget();
    for app in apps {
        session.sound.play(app, &[]);
    }
    for app in apps {
        let Session {
            shell,
            koema_comp,
            sound,
            ..
        } = &mut session;
        let (index, ..) = koema_comp.run_until(shell, app, |_, _| sink_input(sound, app));
        sound.pactl(&["set-sink-input-volume", &index, "100%"]);
    }
    session.open();
    session.until("the first program", |painel| {
        painel.find("slider", "Volume de Um").map(|_| ())
    });
    session.koema_comp.idle(&mut session.shell);
    let usable = session
        .koema_comp
        .state
        .usable_area(&session.koema_comp.outputs[0]);
    let bottom = usable.loc.y + usable.size.h;
    let top = session
        .koema_comp
        .panel_with_the_keyboard(&session.shell)
        .unwrap()
        .geometry
        .loc
        .y;
    let room = bottom - top;
    let closed = session.size();
    eprintln!("the list closed: {closed:?}; the room: {room} (to {bottom})");

    let button = session
        .painel()
        .find("button", "Trocar a saída de som: Alto-falantes, Placa A")
        .cloned()
        .expect("the button that opens the list");
    session.seen.click(&button);
    // the Painel's size at every turn while the list opens, and a while after: the Painel does not
    // change size once the room is taken, so there is no change to wait for
    let tallest = {
        let until = Instant::now() + Duration::from_millis(1500);
        let mut tallest = 0;
        while Instant::now() < until {
            session.koema_comp.turn(&mut session.shell);
            if let Some(panel) = session.koema_comp.panels(&session.shell).pop() {
                tallest = tallest.max(panel.geometry.size.h);
            }
            thread::sleep(Duration::from_millis(5)); // pacing only
        }
        tallest
    };
    eprintln!("the tallest the Painel got with the list opening: {tallest}");
    assert!(
        tallest <= room,
        "the Painel got {tallest} px tall, and {room} is what is between the Ilha and the Barra de Tarefas"
    );
    // all of the list came in, and the footer is inside the Painel
    let painel = session.painel();
    assert!(
        painel.find("toggle button", "Fones de ouvido").is_some(),
        "{}",
        painel.dump()
    );
    let footer = painel
        .find("button", "Configurações de som")
        .unwrap_or_else(|| panic!("{}", painel.dump()));
    let (_, y, _, height) = session.seen.extents(footer);
    let (_, size_h) = session.size();
    assert!(
        y + height <= size_h,
        "the footer ends at {} of {size_h}",
        y + height
    );
}
