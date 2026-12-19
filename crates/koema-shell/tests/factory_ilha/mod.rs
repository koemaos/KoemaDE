//! The factory Ilha, the one a person who never saved their own gets, in every state the machine
//! can put it in: with a player and without, with a battery and without, the text larger, on the
//! small monitors. What it measures there is what must fit; what a Widget that is not there leaves
//! behind must be no hole. The machine is a fake UPower on a private system bus, a private sound
//! server and a fake player: never this computer's battery, sound or music.

use std::path::PathBuf;

use super::{
    fake_player::{FakePlayer, State, song},
    private_power::{Battery, Upower},
    private_sound::Sound,
    seen::Screen,
    *,
};

/// The title the fake player's song makes on the media Widget: 39 letters, as long as the Widget
/// lets a title be (it cuts at 40).
pub const SONG: &str = "Águas de Março – Elis Regina, Tom Jobim";

/// A battery that is discharging, as a notebook has one.
fn a_battery() -> Battery {
    Battery {
        kind: 2,
        state: 2,
        percentage: 73.0,
        time_to_empty: 9000,
        time_to_full: 0,
    }
}

/// What a bar of the Ilha measures on the screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measured {
    pub bar: Rectangle<i32, Logical>,
}

impl Measured {
    /// The room left on the monitor, at the left and at the right of the bar, the smaller.
    pub fn room(&self, monitor: i32) -> i32 {
        self.bar.loc.x.min(monitor - self.bar.loc.x - self.bar.size.w)
    }
}

/// What the weather Widget says in its text: the label that follows its button.
pub fn weather_text(ilha: &Screen) -> Option<String> {
    let nodes = ilha.nodes();
    let at = nodes
        .iter()
        .position(|node| node.role == "button" && node.name == "Clima")?;
    let next = nodes[at + 1..].iter().find(|node| !node.name.is_empty())?;
    (next.role == "label").then(|| next.name.clone())
}

/// A shell on one monitor with the factory Ilha (or the `island.toml` it is given), two layouts of
/// the keyboard and three Áreas de Trabalho, so that every Widget of the factory's can show.
pub struct Factory {
    pub seen: Seen,
    pub koema_comp: KoemaComp,
    pub shell: ShellSupervisor,
    pub config: PathBuf,
    pub size: (i32, i32),
    /// The bar the states are waited for on.
    pub main: &'static str,
    pub upower: Upower,
    pub player: Option<FakePlayer>,
    pub session: Bus,
    _system: Bus,
    /// The private sound server, with one microphone (`mic`) that a test may record from.
    pub sound: Sound,
}

impl Factory {
    /// With no `island.toml` (`island_toml` is `None`) the Ilha is the factory's.
    pub fn start(name: &str, size: (i32, i32), island_toml: Option<&str>) -> Self {
        Self::start_with(name, size, island_toml, 2)
    }

    /// [`Self::start`] with `layouts` layouts of the keyboard (the Widget of the layout shows with
    /// two or more).
    pub fn start_with(name: &str, size: (i32, i32), island_toml: Option<&str>, layouts: usize) -> Self {
        Self::start_full(name, size, island_toml, layouts, |_| {})
    }

    /// [`Self::start_with`], `before` having put in the runtime folder what the Shell reads as
    /// it starts.
    pub fn start_full(
        name: &str,
        size: (i32, i32),
        island_toml: Option<&str>,
        layouts: usize,
        before: impl FnOnce(&std::path::Path),
    ) -> Self {
        let runtime_dir = runtime_dir(name);
        pin(&runtime_dir, &[]);
        let config = runtime_dir.join("config/koema");
        before(&runtime_dir);
        match island_toml {
            None => std::fs::remove_file(config.join("island.toml")).unwrap(),
            Some(text) => island(&runtime_dir, text),
        }
        let keyboard = match layouts {
            1 => "",
            _ => "[keyboard]\nlayouts = [{ layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }]\n\n",
        };
        std::fs::write(
            config.join("koema-comp.toml"),
            format!("{keyboard}[workspaces]\ninitial = 3\n"),
        )
        .unwrap();
        let sound = Sound::start_with_microphones(&format!("runtime-{name}"), &["saida"], &["mic"])
            .expect("a private sound server");
        sound.pactl(&["set-sink-volume", "saida", "100%"]);
        let system = Bus::system(&runtime_dir);
        let upower = Upower::start(&system.address, Some(a_battery()));
        let session = Bus::start(&format!("{name}-sessao"));
        let player = FakePlayer::start(
            &session.address,
            "org.mpris.MediaPlayer2.fake",
            State {
                can_go_previous: false,
                ..song("Águas de Março", &["Elis Regina", "Tom Jobim"], "Playing")
            },
        );
        let seen = Seen::start(name);
        let mut koema_comp = KoemaComp::new();
        koema_comp.state.load_config(&config);
        koema_comp.add_monitor("1", size);
        let shell = real_shell(&runtime_dir, None, Some(&session), Some(&seen));
        Self {
            seen,
            koema_comp,
            shell,
            config,
            size,
            main: "main",
            upower,
            player: Some(player),
            session,
            _system: system,
            sound,
        }
    }

    /// The system bus the shell takes for the machine's, where a fake service may be put.
    pub fn system(&self) -> &Bus {
        &self._system
    }

    /// What the bar `name` shows, as the screen reader has it.
    pub fn ilha_of(&self, name: &str) -> Screen {
        island_window(&self.seen.screen(), name, "headless-1")
    }

    pub fn ilha(&self) -> Screen {
        self.ilha_of(self.main)
    }

    /// The text made `scale` times larger, as the Painel de Configurações does.
    pub fn text(&mut self, scale: f64) {
        std::fs::write(
            self.config.join("appearance.toml"),
            format!("[accessibility]\ntext_scale = {scale}\n"),
        )
        .unwrap();
        self.koema_comp.state.load_config(&self.config);
        self.koema_comp.idle(&mut self.shell);
    }

    /// `count` Notificações in the Histórico, so that the count shows.
    pub fn notices(&mut self, count: usize) {
        self.notices_for(count, 0);
    }

    /// [`Self::notices`], each Aviso going by itself after `timeout` ms (0: never).
    pub fn notices_for(&mut self, count: usize, timeout: i32) {
        let probe = self.session.connect();
        self.koema_comp
            .run_until(&mut self.shell, "the shell answering Notificações", |_, _| {
                owner(&probe, "org.freedesktop.Notifications").map(drop)
            });
        let sent: Vec<_> = (0..count)
            .map(|_| notify(&self.session, "Teste", timeout, 1))
            .collect();
        let (seen, main) = (&self.seen, self.main);
        self.koema_comp
            .run_until(&mut self.shell, "the count of the Notificações", |_, _| {
                island_window(&seen.screen(), main, "headless-1")
                    .find("button", "Notificações")
                    .map(drop)
            });
        for sent in sent {
            sent.join().unwrap();
        }
    }

    /// The player gone (it cannot come back in the same run) and the battery there or not, waited
    /// for on the bar `main`; then the bar, once it has stopped changing.
    pub fn state(&mut self, media: bool, battery: bool) -> Measured {
        if !media && let Some(player) = self.player.take() {
            player.quit();
        }
        self.upower.show(battery.then(a_battery));
        let (seen, main) = (&self.seen, self.main);
        self.koema_comp.run_until(
            &mut self.shell,
            &format!("the factory Ilha with media {media} and battery {battery}"),
            |_, _| {
                let ilha = island_window(&seen.screen(), main, "headless-1");
                (ilha.find("label", SONG).is_some() == media
                    && ilha.find("button", "Bateria").is_some() == battery
                    && ilha.find("button", "Volume").is_some())
                .then_some(())
            },
        );
        self.measured()
    }

    /// The first bar of the monitor once it has stopped changing: three turns that agree.
    pub fn measured(&mut self) -> Measured {
        let mut last = None;
        let mut agree = 0;
        for _ in 0..60 {
            self.koema_comp.idle(&mut self.shell);
            let now = self
                .koema_comp
                .run_until(&mut self.shell, "the bar", |k, s| k.islands(s, 1))[0][0]
                .geometry;
            if last == Some(now) {
                agree += 1;
                if agree == 3 {
                    return Measured { bar: now };
                }
            } else {
                agree = 0;
                last = Some(now);
            }
        }
        panic!("the bar never stopped changing: {last:?}");
    }

    /// Where, on the screen, the first Widget of kind `kind` whose name starts with `name` is, on
    /// the bar `bar`: its left edge and its width.
    pub fn place(&self, bar: Rectangle<i32, Logical>, kind: &str, name: &str) -> Option<(i32, i32)> {
        let ilha = self.ilha();
        let node = ilha
            .all(kind)
            .into_iter()
            .find(|node| node.name.starts_with(name))?;
        let (x, _, width, _) = self.seen.extents(node);
        Some((bar.loc.x + x, width))
    }

    /// The Widgets of the bar whose pixels leave it, by name: what a person would have to scroll
    /// the bar to reach.
    pub fn cut(&self, bar: Measured) -> Vec<String> {
        let ilha = self.ilha();
        ilha.all("button")
            .into_iter()
            .chain(ilha.all("toggle button"))
            .chain(ilha.find("label", SONG))
            .filter(|node| {
                let (x, _, width, _) = self.seen.extents(node);
                x < 0 || x + width > bar.bar.size.w
            })
            .map(|node| node.name.clone())
            .collect()
    }

    /// One line of what is where, for whoever reads the run.
    pub fn report(&self, bar: Measured, label: &str) {
        let bar = bar.bar;
        let ilha = self.ilha();
        let first = bar.loc.x + self.seen.extents(ilha.all("toggle button")[0]).0;
        let at = |kind: &str, name: &str| self.place(bar, kind, name).map_or(-1, |(x, _)| x);
        eprintln!(
            "{label}: monitor {}, bar x={} w={} (room {}), first Área x={first}, Tiling x={}, song x={}, Clima x={}, Rede x={}, Volume x={}, Bateria x={}, Notificações x={}",
            self.size.0,
            bar.loc.x,
            bar.size.w,
            Measured { bar }.room(self.size.0),
            at("button", "Tiling"),
            at("label", SONG),
            at("button", "Clima"),
            at("button", "Rede"),
            at("button", "Volume"),
            at("button", "Bateria"),
            at("button", "Notificações"),
        );
    }
}

/// How much of the monitor the Ilha leaves free at each side, at the least, in every state that
/// is not meant to give way: the bar keeps 8 px from each edge and gives way (the song's title
/// first, then a scroll) past that, so the factory Ilha must stay clear of that edge by as much
/// again.
const ROOM: i32 = 16;

/// The factory Ilha on the two small monitors, in every state that matters (with a player and
/// without, with a battery and without, the text at 1,0 and 1,5, with no city chosen for the weather
/// and with one): it is there whole and nothing in it scrolls. It fits with room to spare, so that
/// nothing is shortened (the title of the song is as wide as on the first monitor, and the bar as
/// wide as it is there), in every state but one: on 1024 px with the text at 1,5, a player and a
/// battery the Ilha is wider than the monitor, and the title of the song gives way, not the
/// Widgets: it keeps at least 20 of its 39 letters.
#[test]
fn the_factory_ilha_fits_the_small_monitors_and_only_the_longest_title_gives_way() {
    use crate::{
        weather_server::{Reply, Server},
        weather_widget::{LISBON, Sky, forecast_json},
    };
    // what each state measures on the first monitor, which is the natural size, to hold the
    // second to: the bar and the song's title
    let mut natural = std::collections::HashMap::new();
    for (city, weather_toml) in [("no city", None), ("a city", Some(LISBON))] {
        let server = Server::start(|request, _| {
            if request.target.starts_with("/v1/search") {
                return Reply::Json("{}".into());
            }
            Reply::Json(forecast_json(&Sky::default(), glib::real_time() / 1_000_000))
        });
        // with a city only the narrow monitor is measured, where its temperature could push the
        // bar past the edge (two sessions of 75 s each less than the whole); the width the Ilha
        // has there when nothing gives way is not measured, the song's own is the one without a city
        let sizes: &[(i32, i32)] = if weather_toml.is_some() {
            &[(1024, 768)]
        } else {
            &[(1280, 800), (1024, 768)]
        };
        for &size in sizes {
            let name = format!("factory-fits-{}-{}", size.0, weather_toml.is_some());
            let mut factory = Factory::start_full(&name, size, None, 2, |runtime_dir| {
                std::fs::write(runtime_dir.join("weather-server"), server.base()).unwrap();
                if let Some(file) = weather_toml {
                    std::fs::write(runtime_dir.join("config/koema/weather.toml"), file).unwrap();
                }
            });
            factory.notices(3);
            if weather_toml.is_some() {
                let (seen, main) = (&factory.seen, factory.main);
                factory
                    .koema_comp
                    .run_until(&mut factory.shell, "the temperature of the city", |_, _| {
                        weather_text(&island_window(&seen.screen(), main, "headless-1"))
                            .filter(|text| text.contains('°'))
                            .map(drop)
                    });
            }
            let mut widest = 0;
            for media in [true, false] {
                for scale in [1.0, 1.5] {
                    factory.text(scale);
                    for battery in [true, false] {
                        let measured = factory.state(media, battery);
                        factory.report(
                            measured,
                            &format!("{city}, media {media}, battery {battery}, text {scale}"),
                        );
                        let ilha = factory.ilha();
                        // what comes from the factory, in the Zonas it comes in
                        for name in ["Clima", "Rede", "Volume", "Notificações"] {
                            assert!(ilha.find("button", name).is_some(), "{name}\n{}", ilha.dump());
                        }
                        assert!(
                            ilha.all("button")
                                .iter()
                                .any(|button| button.name == "br" || button.name == "us"),
                            "the layout of the keyboard, with two layouts\n{}",
                            ilha.dump()
                        );
                        assert_eq!(
                            factory.cut(measured),
                            Vec::<String>::new(),
                            "the Ilha scrolls on {} px with media {media}, battery {battery} and the text at {scale}",
                            size.0
                        );
                        let song = factory.place(measured.bar, "label", SONG).map(|(_, width)| width);
                        assert_eq!(song.is_some(), media, "the song with media {media}");
                        let state = (weather_toml.is_some(), media, battery, (scale * 10.0) as i32);
                        let seen = (measured.bar.size.w, song);
                        let measured_natural = (weather_toml.is_none() && size.0 == 1280).then_some(seen);
                        if let Some(seen) = measured_natural {
                            natural.insert(state, seen);
                        }
                        let first = natural.get(&state).copied().unwrap_or_else(|| {
                            (seen.0, natural[&(false, media, battery, (scale * 10.0) as i32)].1)
                        });
                        let bar_is_known = natural.contains_key(&state);
                        if size.0 == 1024 && media && battery && scale == 1.5 {
                            // the one that does not fit: the title gives way, the bar stays within
                            // the monitor and the rest is as wide as ever
                            let (natural_song, song) = (first.1.unwrap(), song.unwrap());
                            eprintln!(
                                "the title gives way on {} px, {city}: {song} px of {natural_song}, the bar {} px of {}",
                                size.0, measured.bar.size.w, first.0
                            );
                            assert!(
                                song < natural_song && (!bar_is_known || measured.bar.size.w < first.0),
                                "the title is not shortened: {song} px of {natural_song}, the bar {} px of {}",
                                measured.bar.size.w,
                                first.0
                            );
                            assert!(
                                song * 39 >= natural_song * 20,
                                "the title keeps {song} px of its {natural_song}: fewer than 20 of 39 letters"
                            );
                            assert!(measured.room(size.0) >= 8, "the bar is out of the monitor");
                        } else {
                            assert_eq!(
                                if bar_is_known { first } else { (seen.0, first.1) },
                                seen,
                                "the Ilha on {} px is not as wide as on the first monitor, or its song is cut: {state:?}",
                                size.0
                            );
                            // the song, the larger text and no battery on 1024 px: whole, with
                            // the bar a pixel or two short of where it would give way
                            let tight = size.0 == 1024 && media && scale == 1.5;
                            assert!(
                                measured.room(size.0) >= if tight { 8 } else { ROOM },
                                "the Ilha is {} px wide on a monitor of {} px with media {media}, battery {battery} and \
                                 the text at {scale}: {} px of room",
                                measured.bar.size.w,
                                size.0,
                                measured.room(size.0)
                            );
                        }
                        widest = widest.max(measured.bar.size.w);
                    }
                }
            }
            eprintln!("the widest factory Ilha on {} px, {city}: {widest} px", size.0);
        }
        // with no city nothing was asked of the server, with the Widget in every state
        if weather_toml.is_none() {
            assert_eq!(server.count(), 0, "a request went out before a city was chosen");
        }
    }
}

/// The factory's Zonas as two bars on one monitor: the whole, and the one without what a machine
/// with no player and no battery has nothing to show for.
fn the_whole_and_the_one_without() -> String {
    let mut whole = koema_config::island::Island::default().bars.remove(0);
    whole.name = "whole".into();
    let mut without = whole.clone();
    without.name = "without".into();
    without.center.clear();
    without.right.retain(|name| name != "battery");
    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("factory-two-bars.toml");
    let _ = std::fs::remove_file(&file);
    koema_config::island::set_bars(&file, &[whole, without]).unwrap();
    std::fs::read_to_string(file).unwrap()
}

/// A Widget that is not there (no battery, no player) leaves no hole: the bar is as wide as the
/// same bar without it, the Zonas keep the room between them, and the battery that comes widens
/// the bar by its own width and one space, no more.
#[test]
fn a_widget_with_nothing_to_show_leaves_no_hole_in_the_factory_ilha() {
    let mut factory = Factory::start(
        "factory-no-hole",
        (1280, 800),
        Some(&the_whole_and_the_one_without()),
    );
    // the player and the battery are there, and then they are not
    let shown = |factory: &mut Factory, media: bool, battery: bool| {
        let seen = &factory.seen;
        factory
            .koema_comp
            .run_until(&mut factory.shell, "the Widgets as they are", |_, _| {
                let ilha = island_window(&seen.screen(), "whole", "headless-1");
                (ilha.find("label", SONG).is_some() == media
                    && ilha.find("button", "Bateria").is_some() == battery
                    && ilha.find("button", "Volume").is_some())
                .then_some(())
            });
    };
    shown(&mut factory, true, true);
    factory.player.take().unwrap().quit();
    factory.upower.show(None);
    shown(&mut factory, false, false);
    let widths = |factory: &mut Factory| {
        factory.koema_comp.idle(&mut factory.shell);
        let bars = factory
            .koema_comp
            .run_until(&mut factory.shell, "both bars", |k, s| k.islands_each(s, &[2]));
        bars[0].iter().map(|bar| bar.geometry.size.w).collect::<Vec<_>>()
    };
    let without = widths(&mut factory);
    assert_eq!(
        without[0], without[1],
        "the Ilha with no battery and no player is as wide as the one that never had them"
    );

    // the Zonas stay apart: the Tiling and the first Widget of the right are not touching
    let whole = factory.ilha_of("whole");
    let tiling = whole
        .all("button")
        .into_iter()
        .find(|button| button.name.starts_with("Tiling"))
        .unwrap();
    let (left, right) = (
        factory.seen.extents(tiling),
        factory.seen.extents(whole.find("button", "Clima").unwrap()),
    );
    let gap = right.0 - (left.0 + left.2);
    eprintln!("no player: the Tiling and the weather are {gap} px apart");
    assert!(gap >= 24, "the Zonas are {gap} px apart: {left:?} and {right:?}");

    // the battery that comes widens the bar by that Widget and one space
    factory.upower.show(Some(a_battery()));
    let seen = &factory.seen;
    factory
        .koema_comp
        .run_until(&mut factory.shell, "the battery", |_, _| {
            island_window(&seen.screen(), "whole", "headless-1")
                .find("button", "Bateria")
                .map(drop)
        });
    let with = widths(&mut factory)[0];
    let whole = factory.ilha_of("whole");
    let volume = factory.seen.extents(whole.find("button", "Volume").unwrap());
    let battery = factory.seen.extents(whole.find("button", "Bateria").unwrap());
    let space = battery.0 - (volume.0 + volume.2);
    assert_eq!(
        with - without[0],
        battery.2 + space,
        "the battery is {} px wide and {space} px from the volume",
        battery.2
    );
}

/// The weather is on in the factory Ilha for everybody, and a person who has not chosen a city has
/// sent nothing to anyone: the Ilha shows the invitation, and a server that would answer is asked
/// for nothing, not as the Ilha comes up and not in the seconds that follow. (With a city in the
/// file the same server is asked: the Shell of the weather tests, `weather_widget`, proves that.)
#[test]
fn the_factory_ilha_has_the_weather_and_with_no_city_nothing_is_sent() {
    use crate::weather_server::{Reply, Server};
    let server = Server::start(|_, _| Reply::Json("{}".into()));
    let mut factory = Factory::start_full("factory-weather-no-city", (1280, 800), None, 2, |runtime_dir| {
        std::fs::write(runtime_dir.join("weather-server"), server.base()).unwrap();
    });
    let (seen, main) = (&factory.seen, factory.main);
    let widget = factory.koema_comp.run_until(
        &mut factory.shell,
        "the weather Widget of the factory Ilha",
        |_, _| {
            island_window(&seen.screen(), main, "headless-1")
                .find("button", "Clima")
                .cloned()
        },
    );
    assert_eq!(
        factory.seen.description(&widget),
        "Escolha uma cidade para ver o clima"
    );
    // the Widget is there with the Ilha whole, and the Shell goes on for a few seconds
    let end = std::time::Instant::now() + std::time::Duration::from_secs(4);
    while std::time::Instant::now() < end {
        factory.koema_comp.turn(&mut factory.shell);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(
        server.count(),
        0,
        "a request went out from the factory Ilha before a city was chosen: {:?}",
        server
            .seen()
            .iter()
            .map(|request| request.target.clone())
            .collect::<Vec<_>>()
    );
}

/// What the factory Ilha measures, to say how much room it has: with no city chosen for the
/// weather (the icon and the word "Clima") and with a city and a temperature of three characters
/// ("23°"), on the two small monitors and on a large one (the width the bar has when nothing gives
/// way), with the text at 1,0 and 1,5, with a player and a battery and with neither. It prints the
/// widths and asserts only that the Widget is there: whether it fits is
/// `the_factory_ilha_fits_the_small_monitors_and_only_the_longest_title_gives_way`. It takes
/// minutes, so it is `#[ignore]`d: `cargo test -p koema-shell --test with_koema_comp -- --ignored
/// --nocapture the_factory_ilha_is_measured_with_and_without_a_city`, and the lines that start with
/// `FACTORY`.
#[test]
#[ignore]
fn the_factory_ilha_is_measured_with_and_without_a_city() {
    use crate::{
        weather_server::{Reply, Server},
        weather_widget::{LISBON, Sky, forecast_json},
    };
    let server = Server::start(|request, _| {
        if request.target.starts_with("/v1/search") {
            return Reply::Json("{}".into());
        }
        Reply::Json(forecast_json(&Sky::default(), glib::real_time() / 1_000_000))
    });
    for size in [(1920, 1080), (1280, 800), (1024, 768)] {
        for (city, weather_toml) in [("no city", None), ("a city", Some(LISBON))] {
            let name = format!("factory-measured-{}-{}", size.0, weather_toml.is_some());
            let mut factory = Factory::start_full(&name, size, None, 2, |runtime_dir| {
                std::fs::write(runtime_dir.join("weather-server"), server.base()).unwrap();
                if let Some(file) = weather_toml {
                    std::fs::write(runtime_dir.join("config/koema/weather.toml"), file).unwrap();
                }
            });
            factory.notices(3);
            for media in [true, false] {
                for scale in [1.0, 1.5] {
                    factory.text(scale);
                    for battery in [true, false] {
                        let measured = factory.state(media, battery);
                        let ilha = factory.ilha();
                        ilha.find("button", "Clima").expect("the weather Widget");
                        let text = weather_text(&ilha);
                        let width = factory.place(measured.bar, "button", "Clima").map(|(_, w)| w);
                        let song = factory.place(measured.bar, "label", SONG).map(|(_, w)| w);
                        eprintln!(
                            "FACTORY monitor {} {city} ({text:?}): media {media}, battery {battery}, text {scale}: bar {} px (room {}), the weather button {width:?} px, the song {song:?} px, cut {:?}",
                            size.0,
                            measured.bar.size.w,
                            measured.room(size.0),
                            factory.cut(measured),
                        );
                    }
                }
            }
        }
    }
}
