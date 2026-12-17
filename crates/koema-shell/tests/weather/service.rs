//! The service as a whole: the real client against a server of the test's own, real files in a
//! folder of the test's, and the clock moved by the test where time has to pass. The service's
//! alarm is on the default main context, which one thread can run at a time: the tests take turns.

use std::{
    cell::{Cell, RefCell},
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use glib::MainContext;
use koema_config::weather::City;
use koema_shell::{
    boottime,
    weather::{
        Endpoints, cache,
        state::{Problem, State},
        system::{Service, Settings, soup::Client},
        units::System,
    },
};

use crate::{
    fixture,
    server::{Reply, Server},
};

static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

const MINUTE: Duration = Duration::from_secs(60);

/// What the test's clock says the date is: seconds since 1970.
const DATE: i64 = 1_797_000_000;

fn lisbon() -> City {
    City {
        name: "Lisboa".into(),
        region: Some("Distrito de Lisboa".into()),
        country: Some("Portugal".into()),
        latitude: 38.72509,
        longitude: -9.1498,
        timezone: Some("Europe/Lisbon".into()),
    }
}

fn tokyo() -> City {
    City {
        name: "Tokyo".into(),
        region: None,
        country: Some("Japan".into()),
        latitude: 35.6895,
        longitude: 139.69171,
        timezone: None,
    }
}

struct Rig {
    // the service goes first: it is gone before the server and the files
    service: Service,
    server: Server,
    /// What the server says to a forecast request.
    forecast: Arc<Mutex<Reply>>,
    config: PathBuf,
    cache: PathBuf,
    /// How far the clock the service runs on is moved from the machine's.
    shift: Rc<Cell<Duration>>,
    /// The date the cache file is stamped with.
    date: Rc<Cell<i64>>,
    changes: Rc<Cell<u32>>,
    locale: Option<String>,
    context: MainContext,
}

/// The service of the test: the real client, the server's address, the test's folders and clock.
#[allow(clippy::too_many_arguments)]
fn make_service(
    config: &Path,
    cache: &Path,
    base: &str,
    shift: &Rc<Cell<Duration>>,
    date: &Rc<Cell<i64>>,
    changes: &Rc<Cell<u32>>,
    locale: Option<&str>,
) -> Service {
    let (shift, date, changes) = (shift.clone(), date.clone(), changes.clone());
    Service::start(
        Settings {
            config_dir: config.to_path_buf(),
            cache_file: Some(cache.to_path_buf()),
            endpoints: Endpoints {
                forecast: format!("{base}/v1/forecast"),
                search: format!("{base}/v1/search"),
            },
            client: Rc::new(Client::new().with_proxy(None)),
            clock: Rc::new(move || boottime::now() + shift.get()),
            wall: Rc::new(move || date.get()),
            locale: locale.map(str::to_owned),
            measurement: locale.map(str::to_owned),
        },
        move |_| changes.set(changes.get() + 1),
    )
}

impl Rig {
    fn make(&self) -> Service {
        make_service(
            &self.config,
            &self.cache,
            &self.server.base(),
            &self.shift,
            &self.date,
            &self.changes,
            self.locale.as_deref(),
        )
    }

    /// The service gone and a new one in its place: the Shell started again.
    fn restart(&mut self) {
        let new = self.make();
        drop(std::mem::replace(&mut self.service, new));
    }

    /// A moment passes on the clock the service runs on, and the alarm (which the test cannot
    /// wait for) is rung.
    fn pass(&self, time: Duration) {
        self.shift.set(self.shift.get() + time);
        self.date.set(self.date.get() + time.as_secs() as i64);
        self.service.check();
    }

    fn until(&self, what: &str, done: impl FnMut() -> bool) {
        crate::soup::until(&self.context, what, done);
    }

    /// Runs the loop for `time`, for what must not happen.
    fn a_while(&self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            while self.context.iteration(false) {}
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn ready(&self) -> bool {
        matches!(self.service.state(), State::Ready { .. })
    }
}

/// Runs `test` with the default main context as the thread's, a server that answers forecasts
/// with the recorded one, a folder for the files, and nothing in them. `seed` runs before the
/// service starts.
fn with_rig(
    name: &str,
    locale: Option<&str>,
    seed: impl FnOnce(&PathBuf, &PathBuf),
    test: impl FnOnce(&mut Rig),
) {
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
    let context = MainContext::default();
    context
        .with_thread_default(|| {
            let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("weather-service-{name}"));
            let _ = fs::remove_dir_all(&folder);
            let (config, cache) = (folder.join("config"), folder.join("cache/koema/weather.json"));
            fs::create_dir_all(&config).unwrap();
            seed(&config, &cache);
            let forecast = Arc::new(Mutex::new(Reply::Json(
                String::from_utf8(fixture("forecast_sao_paulo.json")).unwrap(),
            )));
            let (reply, search) = (
                forecast.clone(),
                String::from_utf8(fixture("geocoding_lisboa_pt.json")).unwrap(),
            );
            let server = Server::start(move |request, _| {
                if request.target.starts_with("/v1/search") {
                    Reply::Json(search.clone())
                } else {
                    reply.lock().unwrap().clone()
                }
            });
            let (shift, date, changes) = (Rc::default(), Rc::new(Cell::new(DATE)), Rc::default());
            let service = make_service(&config, &cache, &server.base(), &shift, &date, &changes, locale);
            let mut rig = Rig {
                service,
                server,
                forecast,
                config,
                cache,
                shift,
                date,
                changes,
                locale: locale.map(str::to_owned),
                context: context.clone(),
            };
            test(&mut rig);
            drop(rig);
            drain(&context);
        })
        .expect("the default context is ours");
}

/// What a test left on the default context (an ended request's last word, a task) runs now,
/// on its own thread: the next test, on another, must not find it.
fn drain(context: &MainContext) {
    let end = Instant::now() + Duration::from_millis(150);
    while Instant::now() < end {
        while context.iteration(false) {}
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn nothing(_: &PathBuf, _: &PathBuf) {}

/// A failure with this problem and a wait of `wait`: counted from the failure, so a moment under.
fn assert_failed(state: &State, problem: Problem, wait: Duration) {
    match state {
        State::Failed {
            problem: said,
            retry_in: Some(left),
        } => {
            assert_eq!(*said, problem);
            assert!(
                *left <= wait && *left + Duration::from_secs(5) > wait,
                "{left:?} of {wait:?}"
            );
        }
        other => panic!("{other:?}"),
    }
}

fn write_config(config: &Path, text: &str) {
    fs::write(config.join("weather.toml"), text).unwrap();
}

const LISBON_FILE: &str = "[city]\nname = \"Lisboa\"\nregion = \"Distrito de Lisboa\"\ncountry = \"Portugal\"\nlatitude = 38.72509\nlongitude = -9.1498\ntimezone = \"Europe/Lisbon\"\n";

#[test]
fn with_no_city_nothing_is_asked_whoever_looks_and_for_as_long() {
    with_rig("no-city", Some("pt_BR.UTF-8"), nothing, |rig| {
        assert_eq!(rig.service.state(), State::NoCity);
        assert_eq!(rig.service.city(), None);
        let _widget = rig.service.watch();
        let _panel = rig.service.watch();
        rig.a_while(Duration::from_millis(400));
        assert_eq!(
            rig.server.count(),
            0,
            "a request went out before a city was chosen"
        );
        // a long time on the clock, and the network and the screen coming and going
        rig.pass(24 * 3600 * Duration::from_secs(1));
        rig.service.network_changed(true);
        rig.service.check();
        rig.a_while(Duration::from_millis(200));
        assert_eq!(rig.server.count(), 0);
        assert_eq!(rig.service.state(), State::NoCity);
        // no file was made either: the person has not chosen anything
        assert!(!rig.config.join("weather.toml").exists());
        assert!(!rig.cache.exists());
    });
}

#[test]
fn with_a_city_and_nobody_looking_nothing_is_asked() {
    with_rig(
        "nobody",
        Some("pt_BR.UTF-8"),
        |config, _| write_config(config, LISBON_FILE),
        |rig| {
            assert_eq!(rig.service.city(), Some(lisbon()));
            assert_eq!(rig.service.state(), State::Loading);
            rig.a_while(Duration::from_millis(300));
            rig.pass(2 * 3600 * Duration::from_secs(1));
            rig.a_while(Duration::from_millis(100));
            assert_eq!(rig.server.count(), 0);
            // somebody looks, and then the one request goes
            let watch = rig.service.watch();
            rig.until("the forecast", || rig.ready());
            assert_eq!(rig.server.count(), 1);
            // and lets go: an old forecast later is asked for only when somebody looks again
            drop(watch);
            rig.pass(2 * 3600 * Duration::from_secs(1));
            rig.a_while(Duration::from_millis(200));
            assert_eq!(rig.server.count(), 1);
            assert!(rig.service.state().is_old());
            let _again = rig.service.watch();
            rig.until("the new forecast", || rig.ready());
            assert_eq!(rig.server.count(), 2);
        },
    );
}

#[test]
fn a_city_chosen_is_written_asked_for_with_rounded_coordinates_and_kept() {
    with_rig("choose", Some("pt_BR.UTF-8"), nothing, |rig| {
        let _widget = rig.service.watch();
        rig.service.choose_city(&lisbon()).unwrap();
        assert_eq!(rig.service.city(), Some(lisbon()));
        rig.until("the forecast", || rig.ready());

        // one request, and what is in it
        assert_eq!(rig.server.count(), 1);
        let request = &rig.server.seen()[0];
        assert_eq!(request.method, "GET");
        assert!(
            request
                .target
                .starts_with("/v1/forecast?latitude=38.73&longitude=-9.15&current="),
            "{}",
            request.target
        );
        assert_eq!(request.param("timezone").as_deref(), Some("auto"));
        assert_eq!(request.param("forecast_days").as_deref(), Some("2"));
        assert_eq!(request.param("forecast_hours").as_deref(), Some("24"));
        assert_eq!(
            request.param("hourly").as_deref(),
            Some("temperature_2m,weather_code,precipitation_probability,is_day")
        );
        let program = concat!("user-ag", "ent");
        assert_eq!(
            request.header(program),
            Some(concat!("koema-shell/", env!("CARGO_PKG_VERSION")))
        );
        assert_eq!(request.headers.len(), 3, "{}", request.raw);
        for private in ["Lisboa", "Portugal", "Europe", "pt_BR", "38.72509", "-9.1498"] {
            assert!(
                !request.raw.contains(private),
                "{private} went out:\n{}",
                request.raw
            );
        }

        // the city is in the person's file, and the forecast in the cache
        let text = fs::read_to_string(rig.config.join("weather.toml")).unwrap();
        assert!(
            text.contains("name = \"Lisboa\"") && text.contains("latitude = 38.72509"),
            "{text}"
        );
        let cached = cache::decode(&fs::read(&rig.cache).unwrap(), DATE).expect("a cache file");
        assert_eq!(cached.forecast.now.temperature, 20.2);
        assert_eq!(
            fs::metadata(&rig.cache).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert!(rig.changes.get() >= 1, "the interface was not told");
        // the Widget's words
        let state = rig.service.state();
        assert_eq!(state.short_text(rig.service.units()), "20°");
    });
}

#[test]
fn a_test_server_is_taken_only_on_this_machine() {
    use koema_shell::weather::local_server;
    assert_eq!(local_server("http://127.0.0.1:9"), Some("http://127.0.0.1:9"));
    assert_eq!(
        local_server("http://127.0.0.1:40123"),
        Some("http://127.0.0.1:40123")
    );
    for elsewhere in [
        "",
        "https://api.example.org",
        "http://127.0.0.1.example.org:80",
        "http://localhost:80",
        "http://10.0.0.1:80",
        "http://[::1]:80",
        "https://127.0.0.1:80",
        " http://127.0.0.1:80",
        "http://127.0.0.1:",
        "http://127.0.0.1:80/",
        "http://127.0.0.1:80@elsewhere",
        "http://127.0.0.1:x@elsewhere:80",
    ] {
        assert_eq!(local_server(elsewhere), None, "{elsewhere:?}");
    }
}

#[test]
fn a_refresh_asks_now_once_and_not_again_within_a_minute() {
    with_rig(
        "refresh",
        None,
        |config, _| write_config(config, LISBON_FILE),
        |rig| {
            // nobody looks: nothing to refresh, and nothing is asked
            assert_eq!(rig.service.refresh_in(), None);
            assert!(!rig.service.refresh());
            rig.a_while(Duration::from_millis(100));
            assert_eq!(rig.server.count(), 0);
            let _panel = rig.service.watch();
            rig.until("the forecast", || rig.ready());
            assert_eq!(rig.server.count(), 1);
            assert!(!rig.service.asking());
            // the forecast is new, and a refresh is not allowed in the first minute
            assert!(rig.service.refresh_in().unwrap() > Duration::from_secs(50));
            assert!(!rig.service.refresh());
            rig.a_while(Duration::from_millis(100));
            assert_eq!(rig.server.count(), 1);
            // a minute later it is, the request goes at once, and nothing can be pressed meanwhile
            rig.pass(MINUTE);
            assert_eq!(rig.service.refresh_in(), Some(Duration::ZERO));
            assert!(rig.service.refresh());
            assert!(rig.service.asking());
            assert_eq!(rig.service.refresh_in(), None);
            assert!(!rig.service.refresh());
            rig.until("the new forecast", || {
                rig.server.count() == 2 && !rig.service.asking()
            });
            rig.until("the interface told", || rig.changes.get() >= 2);
            assert!(rig.ready());
            // the minute starts again from this request
            assert!(rig.service.refresh_in().unwrap() > Duration::from_secs(50));
            assert!(!rig.service.refresh());
            rig.a_while(Duration::from_millis(100));
            assert_eq!(rig.server.count(), 2);
        },
    );
}

#[test]
fn the_interface_is_told_later_and_never_inside_a_call() {
    with_rig(
        "told",
        None,
        |config, _| write_config(config, LISBON_FILE),
        |rig| {
            let _widget = rig.service.watch();
            // watching started the request; nobody has been told yet
            assert_eq!(rig.changes.get(), 0);
            rig.until("the forecast", || rig.ready());
            rig.until("the interface told", || rig.changes.get() >= 1);
            // many things at once are one telling
            let before = rig.changes.get();
            rig.service.check();
            rig.service.check();
            rig.service.network_changed(true);
            rig.a_while(Duration::from_millis(50));
            assert_eq!(rig.changes.get(), before + 1);
        },
    );
}

#[test]
fn a_restart_shows_the_kept_forecast_at_once_and_asks_only_when_it_is_old() {
    with_rig(
        "restart",
        Some("pt_BR.UTF-8"),
        |config, _| write_config(config, LISBON_FILE),
        |rig| {
            {
                let _widget = rig.service.watch();
                rig.until("the forecast", || rig.ready());
            }
            assert_eq!(rig.server.count(), 1);

            // ten minutes later the Shell starts again: the forecast is there before anything runs
            rig.date.set(DATE + 600);
            rig.restart();
            match rig.service.state() {
                State::Ready { age, .. } => {
                    // the age the file says, and the few microseconds since
                    assert!(
                        age >= Duration::from_secs(600) && age < Duration::from_secs(660),
                        "{age:?}"
                    )
                }
                other => panic!("{other:?}"),
            }
            let _widget = rig.service.watch();
            rig.a_while(Duration::from_millis(300));
            assert_eq!(
                rig.server.count(),
                1,
                "a forecast ten minutes old was asked for again"
            );

            // two hours later: shown, marked old, and asked for
            drop(_widget);
            rig.date.set(DATE + 2 * 3600);
            rig.restart();
            assert!(
                matches!(rig.service.state(), State::Old { .. }),
                "{:?}",
                rig.service.state()
            );
            let _widget = rig.service.watch();
            rig.until("the new forecast", || rig.ready());
            assert_eq!(rig.server.count(), 2);
        },
    );
}

#[test]
fn opening_and_closing_the_panel_fifty_times_is_one_request() {
    with_rig(
        "fifty",
        None,
        |config, _| write_config(config, LISBON_FILE),
        |rig| {
            let _widget = rig.service.watch();
            for _ in 0..50 {
                let panel = rig.service.watch();
                rig.a_while(Duration::from_millis(5));
                drop(panel);
            }
            rig.until("the forecast", || rig.ready());
            for _ in 0..50 {
                let panel = rig.service.watch();
                rig.pass(Duration::from_secs(10));
                drop(panel);
            }
            rig.a_while(Duration::from_millis(200));
            assert_eq!(rig.server.count(), 1);
        },
    );
}

#[test]
fn a_kept_forecast_of_another_city_or_that_is_not_one_is_not_used_and_goes() {
    // the cache says Tokyo, the file says Lisbon
    let tokyo_cache = |_: &PathBuf, cache_file: &PathBuf| {
        let forecast =
            koema_shell::weather::forecast::Forecast::parse(&fixture("forecast_tokyo_night.json")).unwrap();
        let place = koema_shell::weather::place::Place::of(&tokyo()).unwrap();
        fs::create_dir_all(cache_file.parent().unwrap()).unwrap();
        fs::write(cache_file, cache::encode(place, &forecast, DATE - 60)).unwrap();
    };
    with_rig(
        "other-city",
        None,
        |config, cache_file| {
            write_config(config, LISBON_FILE);
            tokyo_cache(config, cache_file);
        },
        |rig| {
            assert_eq!(rig.service.state(), State::Loading);
            assert!(!rig.cache.exists(), "the forecast of another city was left");
        },
    );
    // garbage
    with_rig(
        "garbage-cache",
        None,
        |config, cache_file| {
            write_config(config, LISBON_FILE);
            fs::create_dir_all(cache_file.parent().unwrap()).unwrap();
            fs::write(cache_file, b"{\"version\":1,\"oops").unwrap();
        },
        |rig| {
            assert_eq!(rig.service.state(), State::Loading);
            let _widget = rig.service.watch();
            rig.until("the forecast", || rig.ready());
            // and the next answer is kept, over it
            assert!(cache::decode(&fs::read(&rig.cache).unwrap(), DATE).is_some());
        },
    );
    // no city: no reason to keep where the last one was
    with_rig("no-city-cache", None, tokyo_cache, |rig| {
        assert_eq!(rig.service.state(), State::NoCity);
        assert!(!rig.cache.exists());
    });
}

#[test]
fn choosing_another_city_drops_the_kept_forecast_and_asks_for_the_new_one() {
    with_rig(
        "another",
        Some("pt_BR.UTF-8"),
        |config, _| write_config(config, LISBON_FILE),
        |rig| {
            let _widget = rig.service.watch();
            rig.until("the forecast", || rig.ready());
            assert!(rig.cache.exists());
            *rig.forecast.lock().unwrap() =
                Reply::Json(String::from_utf8(fixture("forecast_tokyo_night.json")).unwrap());
            rig.service.choose_city(&tokyo()).unwrap();
            // at once: the old city's forecast is not shown for the new one, and its file is gone
            assert_eq!(rig.service.state(), State::Loading);
            assert!(!rig.cache.exists());
            rig.until("the other forecast", || rig.ready());
            assert_eq!(rig.server.count(), 2);
            assert!(
                rig.server.seen()[1]
                    .target
                    .contains("latitude=35.69&longitude=139.69&"),
                "{}",
                rig.server.seen()[1].target
            );
            assert_eq!(rig.service.state().forecast().unwrap().now.code, Some(51));
            // the file has the new city whole: nothing of the other's region
            let text = fs::read_to_string(rig.config.join("weather.toml")).unwrap();
            assert!(
                text.contains("Tokyo") && !text.contains("Lisboa") && !text.contains("Distrito"),
                "{text}"
            );
        },
    );
}

#[test]
fn an_answer_that_comes_late_for_the_city_before_is_dropped() {
    with_rig(
        "late",
        None,
        |config, _| write_config(config, LISBON_FILE),
        |rig| {
            // the first city's answer takes its time; the second's is quick
            let lisbon_slow = String::from_utf8(fixture("forecast_sao_paulo.json")).unwrap();
            let tokyo_fast = String::from_utf8(fixture("forecast_tokyo_night.json")).unwrap();
            let (slow, fast) = (lisbon_slow, tokyo_fast);
            *rig.forecast.lock().unwrap() = Reply::Slow(Duration::from_millis(600), slow);
            let _widget = rig.service.watch();
            rig.until("the first request at the server", || rig.server.count() == 1);
            *rig.forecast.lock().unwrap() = Reply::Json(fast);
            rig.service.choose_city(&tokyo()).unwrap();
            rig.until("the other forecast", || rig.ready());
            // wait past the time the slow one would have come
            rig.a_while(Duration::from_millis(800));
            assert_eq!(
                rig.service.state().forecast().unwrap().now.code,
                Some(51),
                "the late answer won"
            );
            assert_eq!(rig.server.count(), 2);
        },
    );
}

#[test]
fn a_server_that_fails_is_asked_again_by_the_backoff_and_the_forecast_never_goes_away() {
    with_rig(
        "backoff",
        None,
        |config, _| write_config(config, LISBON_FILE),
        |rig| {
            *rig.forecast.lock().unwrap() = Reply::Status(500, None);
            let _widget = rig.service.watch();
            rig.until("the failure", || {
                matches!(rig.service.state(), State::Failed { .. })
            });
            assert_failed(&rig.service.state(), Problem::ServiceDown, MINUTE);
            assert_eq!(rig.service.state().short_text(System::Metric), "--°");
            // not a second early
            rig.pass(Duration::from_secs(55));
            rig.a_while(Duration::from_millis(150));
            assert_eq!(rig.server.count(), 1);
            // the second try, and the wait grows
            rig.pass(Duration::from_secs(5));
            rig.until("the second request", || rig.server.count() == 2);
            rig.until(
                "the second failure",
                || matches!(rig.service.state(), State::Failed { retry_in: Some(wait), .. } if wait > MINUTE),
            );
            assert_failed(&rig.service.state(), Problem::ServiceDown, 2 * MINUTE);
            // the service is back
            *rig.forecast.lock().unwrap() =
                Reply::Json(String::from_utf8(fixture("forecast_sao_paulo.json")).unwrap());
            rig.pass(2 * MINUTE);
            rig.until("the forecast", || rig.ready());
            assert_eq!(rig.server.count(), 3);
            // and fails again, with the forecast held: shown, with the reason once it is old
            *rig.forecast.lock().unwrap() = Reply::Status(503, None);
            rig.pass(31 * MINUTE);
            rig.until("the failure", || rig.server.count() == 4);
            rig.pass(Duration::from_secs(1));
            assert!(rig.service.state().forecast().is_some());
        },
    );
}

#[test]
fn too_many_requests_is_waited_out_for_a_long_time() {
    with_rig(
        "limited",
        None,
        |config, _| write_config(config, LISBON_FILE),
        |rig| {
            *rig.forecast.lock().unwrap() = Reply::Status(429, Some(90));
            let _widget = rig.service.watch();
            rig.until("the failure", || {
                matches!(rig.service.state(), State::Failed { .. })
            });
            match rig.service.state() {
                State::Failed {
                    problem: Problem::RateLimited,
                    retry_in: Some(wait),
                } => {
                    assert!(wait > 29 * MINUTE && wait <= 30 * MINUTE, "{wait:?}")
                }
                other => panic!("{other:?}"),
            }
            // nothing before the wait is over, whatever happens
            for _ in 0..28 {
                rig.pass(MINUTE);
                rig.service.network_changed(true);
            }
            rig.a_while(Duration::from_millis(200));
            assert_eq!(rig.server.count(), 1);
            *rig.forecast.lock().unwrap() =
                Reply::Json(String::from_utf8(fixture("forecast_sao_paulo.json")).unwrap());
            rig.pass(3 * MINUTE);
            rig.until("the forecast", || rig.ready());
            assert_eq!(rig.server.count(), 2);
        },
    );
}

#[test]
fn an_answer_that_is_not_a_forecast_is_a_bad_response_and_is_not_kept() {
    for (name, reply) in [
        ("html", Reply::Json("<html>captive portal</html>".into())),
        (
            "a list of cities",
            Reply::Json(String::from_utf8(fixture("geocoding_lisboa_pt.json")).unwrap()),
        ),
        ("cut", Reply::Cut),
        ("huge", Reply::Huge(3 << 20)),
    ] {
        with_rig(
            &format!("bad-{}", name.replace(' ', "-")),
            None,
            |config, _| write_config(config, LISBON_FILE),
            |rig| {
                *rig.forecast.lock().unwrap() = reply;
                let _widget = rig.service.watch();
                rig.until("the failure", || {
                    matches!(rig.service.state(), State::Failed { .. })
                });
                let problem = rig.service.state().problem().unwrap();
                let expected = match name {
                    "cut" => Problem::Unreachable,
                    _ => Problem::BadResponse,
                };
                assert_eq!(problem, expected, "{name}");
                assert!(!rig.cache.exists(), "{name}");
            },
        );
    }
}

#[test]
fn a_server_that_hangs_does_not_hold_the_loop() {
    with_rig(
        "hang",
        None,
        |config, _| write_config(config, LISBON_FILE),
        |rig| {
            *rig.forecast.lock().unwrap() = Reply::Slow(Duration::from_secs(5), "{}".into());
            let ticks = Rc::new(Cell::new(0u32));
            let counted = ticks.clone();
            let ticker = rig.context.spawn_local(async move {
                loop {
                    glib::timeout_future(Duration::from_millis(10)).await;
                    counted.set(counted.get() + 1);
                }
            });
            let watch = rig.service.watch();
            rig.a_while(Duration::from_millis(400));
            ticker.abort();
            assert!(ticks.get() >= 5, "the loop ran {} times of ~40", ticks.get());
            assert_eq!(rig.service.state(), State::Loading);
            drop(watch);
        },
    );
}

#[test]
fn the_file_followed_by_hand_edits_the_city_and_the_error_is_shown_and_the_city_stays() {
    with_rig("edits", None, nothing, |rig| {
        let _widget = rig.service.watch();
        assert_eq!(rig.service.state(), State::NoCity);
        // the person writes the file
        write_config(&rig.config, LISBON_FILE);
        rig.until("the city", || rig.service.city().is_some());
        rig.until("the forecast", || rig.ready());
        assert_eq!(rig.server.count(), 1);

        // and breaks it: the city stays, the error is there, nothing more is asked
        write_config(&rig.config, "[city\nname = ");
        rig.until("the error", || !rig.service.config_errors().is_empty());
        assert_eq!(rig.service.city(), Some(lisbon()));
        assert!(rig.service.config_errors()[0].file.ends_with("weather.toml"));
        assert!(rig.ready());
        rig.a_while(Duration::from_millis(300));
        assert_eq!(rig.server.count(), 1);

        // mends it, with another city
        write_config(
            &rig.config,
            "[city]\nname = \"Tokyo\"\nlatitude = 35.6895\nlongitude = 139.69171\n",
        );
        rig.until("the error gone", || rig.service.config_errors().is_empty());
        assert_eq!(rig.service.city().map(|city| city.name), Some("Tokyo".to_owned()));
        rig.until("the second request", || rig.server.count() == 2);

        // and takes the city away: nothing to show, nothing kept
        write_config(&rig.config, "units = \"metric\"\n");
        rig.until("no city", || rig.service.city().is_none());
        assert_eq!(rig.service.state(), State::NoCity);
        assert!(!rig.cache.exists());
        rig.a_while(Duration::from_millis(200));
        assert_eq!(rig.server.count(), 2);
    });
}

#[test]
fn coordinates_with_many_decimals_in_the_file_still_go_out_with_two() {
    with_rig(
        "decimals",
        None,
        |config, _| {
            write_config(
                config,
                "[city]\nname = \"X\"\nlatitude = -23.5489123456\nlongitude = -46.6388111999\n",
            )
        },
        |rig| {
            let _widget = rig.service.watch();
            rig.until("the forecast", || rig.ready());
            let target = rig.server.seen()[0].target.clone();
            assert!(
                target.starts_with("/v1/forecast?latitude=-23.55&longitude=-46.64&"),
                "{target}"
            );
        },
    );
}

#[test]
fn a_city_that_cannot_be_written_is_an_error_and_a_file_to_mend_is_left_alone() {
    with_rig(
        "unwritable",
        None,
        |config, _| write_config(config, "[city\n"),
        |rig| {
            let error = rig.service.choose_city(&lisbon()).unwrap_err();
            assert!(error.file.ends_with("weather.toml"));
            assert_eq!(
                fs::read_to_string(rig.config.join("weather.toml")).unwrap(),
                "[city\n"
            );
            assert_eq!(rig.service.city(), None);
            // a file that does not read, at the start, is no city and the reason to show
            assert_eq!(rig.service.config_errors().len(), 1);
            assert_eq!(rig.service.state(), State::NoCity);
            let _widget = rig.service.watch();
            rig.a_while(Duration::from_millis(200));
            assert_eq!(rig.server.count(), 0);
            // a city that is not one
            assert!(
                rig.service
                    .choose_city(&City {
                        latitude: 95.0,
                        ..lisbon()
                    })
                    .is_err()
            );
        },
    );
}

#[test]
fn the_units_are_the_files_or_the_sessions() {
    with_rig("units-auto-us", Some("en_US.UTF-8"), nothing, |rig| {
        assert_eq!(rig.service.units(), System::Imperial);
    });
    with_rig("units-auto-br", Some("pt_BR.UTF-8"), nothing, |rig| {
        assert_eq!(rig.service.units(), System::Metric);
    });
    with_rig(
        "units-file",
        Some("en_US.UTF-8"),
        |config, _| write_config(config, "units = \"metric\"\n"),
        |rig| {
            assert_eq!(rig.service.units(), System::Metric);
            write_config(&rig.config, "units = \"imperial\"\n");
            rig.until("the units", || rig.service.units() == System::Imperial);
        },
    );
}

#[test]
fn the_alarm_rings_at_the_instant_the_next_request_is_due() {
    // a kept forecast 29 minutes and 56 seconds old is due in four seconds, by the machine's clock
    with_rig(
        "alarm",
        None,
        |config, cache_file| {
            write_config(config, LISBON_FILE);
            let forecast =
                koema_shell::weather::forecast::Forecast::parse(&fixture("forecast_sao_paulo.json")).unwrap();
            let place = koema_shell::weather::place::Place::of(&lisbon()).unwrap();
            fs::create_dir_all(cache_file.parent().unwrap()).unwrap();
            fs::write(cache_file, cache::encode(place, &forecast, DATE - 29 * 60 - 56)).unwrap();
        },
        |rig| {
            assert!(rig.ready());
            let _widget = rig.service.watch();
            let start = Instant::now();
            rig.a_while(Duration::from_millis(1000));
            assert_eq!(rig.server.count(), 0, "asked before it was due");
            rig.until("the request at its time", || rig.server.count() == 1);
            assert!(start.elapsed() > Duration::from_secs(3), "{:?}", start.elapsed());
            assert!(start.elapsed() < Duration::from_secs(15), "{:?}", start.elapsed());
        },
    );
}

#[test]
fn the_search_sends_the_text_and_the_language_and_nothing_else_and_only_when_asked() {
    with_rig("search", Some("pt_BR.UTF-8"), nothing, |rig| {
        let _widget = rig.service.watch();
        let found = Rc::new(RefCell::new(None));
        let put = found.clone();
        // a name too short is not asked, and is answered with the empty list later
        let _short = rig
            .service
            .search("L", move |result| *put.borrow_mut() = Some(result));
        assert!(found.borrow().is_none(), "answered inside the call");
        rig.until("the empty list", || found.borrow().is_some());
        assert_eq!(found.take(), Some(Ok(vec![])));
        assert_eq!(rig.server.count(), 0);

        let put = found.clone();
        let _search = rig
            .service
            .search("  Lisboa ", move |result| *put.borrow_mut() = Some(result));
        rig.until("the list", || found.borrow().is_some());
        let list = found.take().unwrap().unwrap();
        assert_eq!(list.len(), 3);
        assert_eq!(list[0], lisbon());
        assert_eq!(rig.server.count(), 1);
        let request = &rig.server.seen()[0];
        assert_eq!(
            request.target,
            "/v1/search?name=Lisboa&count=10&language=pt&format=json"
        );
        assert_eq!(request.headers.len(), 3, "{}", request.raw);
        // no forecast was asked: searching is not choosing
        assert_eq!(rig.service.state(), State::NoCity);
    });
}

#[test]
fn a_new_search_ends_the_one_before_and_a_dropped_search_is_not_answered() {
    with_rig("overlap", None, nothing, |rig| {
        let answers = Rc::new(RefCell::new(Vec::new()));
        let first = answers.clone();
        let second = answers.clone();
        let third = answers.clone();
        let _first = rig
            .service
            .search("Lis", move |result| first.borrow_mut().push(("first", result)));
        let _second = rig.service.search("Lisboa", move |result| {
            second.borrow_mut().push(("second", result))
        });
        // a search that is let go of before it is answered
        let dropped = rig
            .service
            .search("Lisb", move |result| third.borrow_mut().push(("third", result)));
        drop(dropped);
        rig.a_while(Duration::from_millis(500));
        // the first was ended by the second; the third by its drop (and ended the second: a new
        // search ends the one before)
        assert!(answers.borrow().is_empty(), "{:?}", answers.borrow());
        let fourth = answers.clone();
        let _fourth = rig.service.search("Lisboa", move |result| {
            fourth.borrow_mut().push(("fourth", result))
        });
        rig.until("the last one", || !answers.borrow().is_empty());
        assert_eq!(answers.borrow().len(), 1);
        assert_eq!(answers.borrow()[0].0, "fourth");
    });
}

#[test]
fn a_search_that_fails_says_why() {
    for (name, reply, problem) in [
        ("500", Reply::Status(500, None), Problem::ServiceDown),
        ("429", Reply::Status(429, Some(60)), Problem::RateLimited),
        ("garbage", Reply::Json("<html>".into()), Problem::BadResponse),
        ("cut", Reply::Cut, Problem::Unreachable),
    ] {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        let server = Server::start(move |_, _| reply.clone());
        let base = server.base();
        let folder =
            PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("weather-service-search-{name}"));
        let _ = fs::remove_dir_all(&folder);
        MainContext::default()
            .with_thread_default(|| {
                let service = Service::start(
                    Settings {
                        config_dir: folder.clone(),
                        cache_file: None,
                        endpoints: Endpoints {
                            forecast: format!("{base}/f"),
                            search: format!("{base}/s"),
                        },
                        client: Rc::new(Client::new().with_proxy(None)),
                        clock: Rc::new(boottime::now),
                        wall: Rc::new(|| DATE),
                        locale: None,
                        measurement: None,
                    },
                    |_| {},
                );
                let found = Rc::new(RefCell::new(None));
                let put = found.clone();
                let _search = service.search("Lisboa", move |result| *put.borrow_mut() = Some(result));
                crate::soup::until(&MainContext::default(), "the answer", || found.borrow().is_some());
                assert_eq!(found.take(), Some(Err(problem)), "{name}");
                // the language of a session with none is English
                assert!(
                    server.seen()[0].target.contains("language=en"),
                    "{}",
                    server.seen()[0].target
                );
                drop(_search);
                drop(service);
                drain(&MainContext::default());
            })
            .unwrap();
    }
}
