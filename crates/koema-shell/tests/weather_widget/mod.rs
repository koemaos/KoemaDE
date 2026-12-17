//! The weather Widget of the Ilha and its Painel, in the real Shell against a headless Koema Comp.
//! The Shell asks a server of the test's own on 127.0.0.1 (the address is in the file
//! `weather-server` of the runtime folder; without it, a port nobody listens on), which answers
//! with a forecast made from the instant it is asked, so the next 24 hours are the real next 24
//! from the city's clock. Nothing here reaches the internet, and nothing reads or writes the
//! user's own files. What is asked and when is `tests/weather`; here is what the Shell draws,
//! asks and keeps.

use std::sync::{Arc, Mutex};

use serde_json::json;

use super::*;
use crate::weather_server::{Reply, Seen as Sent, Server};

mod behaviour;

pub(super) const KEY_ESC: u32 = 1;
pub(super) const KEY_TAB: u32 = 15;
pub(super) const KEY_ENTER: u32 = 28;
pub(super) const KEY_DOWN: u32 = 108;
pub(super) const KEY_LEFT: u32 = 105;
pub(super) const KEY_RIGHT: u32 = 106;

/// The Painel of the weather.
pub(super) const PAINEL: &str = "Clima do monitor headless-1";

/// A made-up sky: what the server of the test says it is like in the city.
#[derive(Clone)]
pub(super) struct Sky {
    /// The WMO code of now and of the first hours.
    pub code: u16,
    /// Whether the service says it is day now.
    pub day: bool,
    /// The temperature of now, in °C.
    pub temperature: f64,
    /// How far the city's clock is east of UTC, in seconds.
    pub offset: i32,
}

impl Default for Sky {
    fn default() -> Self {
        Self {
            code: 1,
            day: true,
            temperature: 23.4,
            offset: 3600,
        }
    }
}

impl Sky {
    /// The same sky in the city whose clock says `hour` o'clock now.
    pub fn at_local_hour(self, hour: i64) -> Self {
        let utc = (glib::real_time() / 1_000_000).rem_euclid(86_400) / 3600;
        // from -12 to +11 hours: no city's clock is more than 14 from UTC
        Self {
            offset: (((hour - utc + 12).rem_euclid(24) - 12) * 3600) as i32,
            ..self
        }
    }
}

/// What the service says of `sky`, as of `now_unix`: now, seven days and twenty-four hours from
/// the city's hour of now, in the shape it documents.
pub(super) fn forecast_json(sky: &Sky, now_unix: i64) -> String {
    let here = glib::DateTime::from_unix_utc(now_unix + i64::from(sky.offset)).expect("a date");
    let fmt = |time: &glib::DateTime, format: &str| time.format(format).expect("a format").to_string();
    let hours: Vec<glib::DateTime> = (0..24).map(|hour| here.add_hours(hour).unwrap()).collect();
    let phase = |hour: &glib::DateTime| f64::from(hour.hour()) / 24.0 * std::f64::consts::TAU;
    let codes = [sky.code, sky.code, 3, 61, 2, 0, 80, sky.code];
    // it rains in the first hours when the sky says so, and later otherwise
    let rain = match sky.code {
        51..=99 => [60, 80, 90, 70, 45, 20, 10, 0],
        _ => [0, 0, 5, 10, 20, 35, 5, 0],
    };
    let days: Vec<glib::DateTime> = (0..7).map(|day| here.add_days(day).unwrap()).collect();
    serde_json::to_string(&json!({
        "latitude": 38.72, "longitude": -9.14, "utc_offset_seconds": sky.offset,
        "timezone": "Made/Up", "timezone_abbreviation": "MU",
        "current": {
            "time": fmt(&here, "%Y-%m-%dT%H:%M"), "interval": 900,
            "temperature_2m": sky.temperature, "apparent_temperature": sky.temperature - 2.0,
            "relative_humidity_2m": 71, "wind_speed_10m": 12.4,
            "weather_code": sky.code, "is_day": u8::from(sky.day),
        },
        "hourly": {
            "time": hours.iter().map(|hour| fmt(hour, "%Y-%m-%dT%H:00")).collect::<Vec<_>>(),
            "temperature_2m": hours.iter().map(|hour| ((sky.temperature + 4.0 * ((phase(hour) - 3.8).cos() - (phase(&hours[0]) - 3.8).cos())) * 10.0).round() / 10.0).collect::<Vec<_>>(),
            "weather_code": (0..24).map(|index| codes[(index / 3) % codes.len()]).collect::<Vec<_>>(),
            "precipitation_probability": (0..24).map(|index| rain[(index / 3) % 8]).collect::<Vec<_>>(),
            "is_day": hours.iter().map(|hour| u8::from((6..19).contains(&hour.hour()))).collect::<Vec<_>>(),
        },
        "daily": {
            "time": days.iter().map(|day| fmt(day, "%Y-%m-%d")).collect::<Vec<_>>(),
            "weather_code": [sky.code, 61, 3, 0, 80, 2, 95],
            "temperature_2m_max": (0..7).map(|day| sky.temperature + 4.0 - f64::from(day)).collect::<Vec<_>>(),
            "temperature_2m_min": (0..7).map(|day| sky.temperature - 6.0 + f64::from(day) / 2.0).collect::<Vec<_>>(),
            "precipitation_probability_max": [20, 70, 30, 0, 55, 10, 90],
        },
    }))
    .unwrap()
}

/// The cities the server of the test finds: Lisbon, then three that share the name.
pub(super) fn cities_json() -> String {
    std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/weather/fixtures/geocoding_lisboa_pt.json"),
    )
    .expect("the recorded cities")
}

/// The label the Painel gives the first and the last of [`ten_cities_json`]'s cities.
pub(super) const TEN_FIRST: &str = "São Paulo, Estado de São Paulo, Brasil";
pub(super) const TEN_LAST: &str = "São Paulo da Serra, Serra Azul, Brasil";

/// Ten cities, as many as the search asks for (`count=10`), written by hand in the shape the
/// service documents: the names are made-up variations, the ninth is as long as a place's name
/// and region get.
pub(super) fn ten_cities_json() -> String {
    let places = [
        ("São Paulo", "Estado de São Paulo", "Brasil"),
        ("São Paulo", "Sal", "Cabo Verde"),
        ("São Paulo", "Coimbra", "Portugal"),
        ("São Paulo de Olivença", "Amazonas", "Brasil"),
        ("São Paulo do Potengi", "Rio Grande do Norte", "Brasil"),
        ("São Paulo das Missões", "Rio Grande do Sul", "Brasil"),
        ("São Paulo Velho", "Ilha de Exemplo", "País de Exemplo"),
        ("São Paulo de Cima", "Vale do Rio Exemplo", "Brasil"),
        (
            "São Paulo da Quinta dos Exemplos de Cima",
            "Região Administrativa do Vale do Exemplo",
            "República de Exemplo",
        ),
        ("São Paulo da Serra", "Serra Azul", "Brasil"),
    ];
    let results: Vec<_> = places
        .iter()
        .enumerate()
        .map(|(index, (name, region, country))| {
            json!({
                "id": 1000 + index, "name": name, "latitude": -20.0 + index as f64,
                "longitude": -40.0 - index as f64, "timezone": "America/Sao_Paulo",
                "country": country, "admin1": region,
            })
        })
        .collect();
    serde_json::to_string(&json!({"results": results, "generationtime_ms": 0.4})).unwrap()
}

/// What the server of the test answers.
pub(super) struct Answers {
    pub sky: Mutex<Sky>,
    /// An answer to every forecast that is not the made one: a failure, a slow one.
    pub forecast: Mutex<Option<Reply>>,
    pub search: Mutex<Reply>,
}

/// The Shell of a test, with an Ilha of the Widgets the test names. The fields are in the order
/// they go away in: the Shell first.
pub(super) struct Scene {
    pub(super) shell: ShellSupervisor,
    pub(super) koema_comp: KoemaComp,
    pub(super) seen: Seen,
    pub(super) _bus: Bus,
    pub(super) runtime_dir: PathBuf,
    pub(super) server: Server,
    pub(super) answers: Arc<Answers>,
    /// How far the clock the weather runs on was last moved from the real one, in milliseconds.
    pub(super) skewed: u64,
}

pub(super) fn ilha(seen: &Seen) -> seen::Screen {
    island_window(&seen.screen(), "main", "headless-1")
}

pub(super) fn widget(seen: &Seen) -> Option<seen::Node> {
    ilha(seen).find("button", "Clima").cloned()
}

/// What the Widget says in its text, if it does: the label that follows its button.
pub(super) fn text(seen: &Seen) -> Option<String> {
    let ilha = ilha(seen);
    let nodes = ilha.nodes();
    let at = nodes
        .iter()
        .position(|node| node.role == "button" && node.name == "Clima")?;
    let next = nodes[at + 1..].iter().find(|node| !node.name.is_empty())?;
    (next.role == "label").then(|| next.name.clone())
}

pub(super) fn painel(seen: &Seen) -> seen::Screen {
    seen.screen().window(PAINEL)
}

/// The evdev code of a lower case letter.
pub(super) fn letter(letter: char) -> u32 {
    const ROWS: [(&str, u32); 3] = [("qwertyuiop", 16), ("asdfghjkl", 30), ("zxcvbnm", 44)];
    ROWS.iter()
        .find_map(|(row, first)| row.find(letter).map(|at| first + at as u32))
        .unwrap_or_else(|| panic!("no key for {letter:?}"))
}

/// What goes in `weather.toml` for Lisbon, as the Painel writes it.
pub(super) const LISBON: &str = "[city]\nname = \"Lisboa\"\nregion = \"Distrito de Lisboa\"\ncountry = \"Portugal\"\nlatitude = 38.72509\nlongitude = -9.1498\ntimezone = \"Europe/Lisbon\"\n";

impl Scene {
    /// The Ilha has the weather and `others`; `weather_toml` is the person's file of the city,
    /// none for no city chosen.
    pub(super) fn start(name: &str, others: &str, weather_toml: Option<&str>) -> Self {
        Self::start_with(name, others, weather_toml, Sky::default(), None, |_| {})
    }

    pub(super) fn start_with(
        name: &str,
        others: &str,
        weather_toml: Option<&str>,
        sky: Sky,
        forecast: Option<Reply>,
        before: impl FnOnce(&std::path::Path),
    ) -> Self {
        let answers = Arc::new(Answers {
            sky: Mutex::new(sky),
            forecast: Mutex::new(forecast),
            search: Mutex::new(Reply::Json(cities_json())),
        });
        let served = answers.clone();
        let server = Server::start(move |request, _| {
            if request.target.starts_with("/v1/search") {
                return served.search.lock().unwrap().clone();
            }
            if let Some(reply) = served.forecast.lock().unwrap().clone() {
                return reply;
            }
            Reply::Json(forecast_json(
                &served.sky.lock().unwrap(),
                glib::real_time() / 1_000_000,
            ))
        });
        let runtime_dir = runtime_dir(name);
        pin(&runtime_dir, &[]);
        std::fs::write(runtime_dir.join("weather-server"), server.base()).unwrap();
        if let Some(file) = weather_toml {
            std::fs::write(runtime_dir.join("config/koema/weather.toml"), file).unwrap();
        }
        let widgets = [r#""weather""#, others]
            .iter()
            .filter(|w| !w.is_empty())
            .copied()
            .collect::<Vec<_>>();
        island(
            &runtime_dir,
            &format!("[[bar]]\nname = \"main\"\ncenter = [{}]\n", widgets.join(", ")),
        );
        before(&runtime_dir);
        let bus = Bus::start(&format!("with-koema-comp-{name}"));
        let probe = bus.connect();
        let seen = Seen::start(&format!("shell-{name}"));
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", (1280, 720));
        let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
        koema_comp.run_until(&mut shell, "the shell answering, and its Ilha", |k, s| {
            k.islands(s, 1)
                .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
        });
        let mut scene = Self {
            shell,
            koema_comp,
            seen,
            _bus: bus,
            runtime_dir,
            server,
            answers,
            skewed: 0,
        };
        scene.skew(0);
        scene
    }

    /// Moves the clock the weather runs on to `milliseconds` past the real one, in one step.
    pub(super) fn skew(&mut self, milliseconds: u64) {
        self.skewed = milliseconds;
        let file = self.runtime_dir.join("boottime-skew");
        let new = self.runtime_dir.join("boottime-skew.new");
        std::fs::write(&new, milliseconds.to_string()).unwrap();
        std::fs::rename(new, file).unwrap();
    }

    /// The requests the server got.
    pub(super) fn requests(&self) -> Vec<Sent> {
        self.server.seen()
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

    /// Runs Koema Comp until the server has had `count` requests.
    pub(super) fn until_requests(&mut self, count: usize) {
        let Scene {
            shell,
            koema_comp,
            server,
            ..
        } = self;
        koema_comp.run_until(shell, "the requests", |_, _| {
            (server.count() >= count).then_some(())
        });
    }

    /// Runs Koema Comp for `time`, for what must not happen.
    pub(super) fn a_while(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.koema_comp.turn(&mut self.shell);
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Opens the Painel with a click on the Widget, and waits for it.
    pub(super) fn open(&mut self) {
        let button = self.until("the Widget", widget);
        self.seen.click(&button);
        self.koema_comp
            .run_until(&mut self.shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        self.until("its content", |seen| {
            painel(seen)
                .find("link", koema_shell::weather::CREDIT)
                .map(|_| ())
        });
    }

    /// Clicks what `find` gives once it has an action to click with: GTK tells the tree a node
    /// before its actions, for a moment after the Painel is drawn or changed.
    pub(super) fn click_when_ready(&mut self, what: &str, mut find: impl FnMut(&Seen) -> Option<seen::Node>) {
        for _ in 0..40 {
            let node = self.until(what, &mut find);
            let clicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.seen.click(&node)));
            if clicked.is_ok() {
                return;
            }
            self.a_while(Duration::from_millis(100));
        }
        panic!("{what} never offered an action");
    }

    /// Clicks the button `name` of the Painel, as a person with the pointer does.
    pub(super) fn press(&mut self, name: &str) {
        self.click_when_ready(name, |seen| painel(seen).find("button", name).cloned());
        self.koema_comp.idle(&mut self.shell);
    }

    /// Clicks `node` with the pointer, at its middle: a row of a list has no action to click with.
    /// Its place is in the window without the paddings above it, which are half of what the node
    /// does not fill of the Painel's width (a row is as wide as what is inside the paddings).
    pub(super) fn click_with_the_pointer(&mut self, node: &seen::Node) {
        let panel = self
            .koema_comp
            .panel_with_the_keyboard(&self.shell)
            .expect("the Painel is open")
            .geometry;
        let (x, y, width, height) = self.seen.place(node).expect("it is on the screen");
        let padding = (panel.size.w - width) / 2;
        let middle = (
            f64::from(panel.loc.x + padding + x + width / 2),
            f64::from(panel.loc.y + padding + y + height / 2),
        );
        self.koema_comp.click(&mut self.shell, middle);
        self.koema_comp.idle(&mut self.shell);
    }

    pub(super) fn type_key(&mut self, key: u32) {
        self.koema_comp.type_key(key);
        self.koema_comp.idle(&mut self.shell);
    }

    /// Takes the keyboard with Tab to the control of the Painel that is named `name`.
    pub(super) fn tab_to(&mut self, name: &str) {
        for _ in 0..10 {
            let focused = painel(&self.seen)
                .nodes()
                .iter()
                .any(|node| node.focused && node.name == name);
            if focused {
                return;
            }
            self.type_key(KEY_TAB);
            self.a_while(Duration::from_millis(120));
        }
        panic!("Tab never reached {name}: {}", painel(&self.seen).dump());
    }

    /// Types `text` (lower case letters) as a person does, a key at a time.
    pub(super) fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.type_key(letter(c));
        }
    }
}
