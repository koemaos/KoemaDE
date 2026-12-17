//! What the weather Widget and its Painel do, in the real Shell: the Widget that invites while
//! no city is chosen and asks nothing, the search for a city and its choice, the forecast, the
//! button that asks again, and what is said when the service does not answer.

use super::*;

/// The Shell with the weather of Lisbon, whose forecast the server of the test gives.
fn with_lisbon(name: &str) -> Scene {
    Scene::start(name, "\"quick_settings\"", Some(LISBON))
}

/// The labels of the Painel that are an hour of the row: "Agora" and the "14:00"s.
fn hours(seen: &Seen) -> Vec<String> {
    (painel(seen).all("label").into_iter())
        .map(|label| label.name.clone())
        .filter(|name| {
            name == "Agora" || (name.len() == 5 && name.as_bytes()[2] == b':' && name.ends_with(":00"))
        })
        .collect()
}

/// With no city chosen the Widget only invites, and nothing is sent to anyone: not when the Shell
/// starts, not with the Painel open and a letter typed, not in a while.
#[test]
fn with_no_city_the_widget_invites_and_nothing_is_sent() {
    let mut scene = Scene::start("weather-no-city", "\"quick_settings\"", None);
    let widget = scene.until("the Widget", widget);
    assert_eq!(widget.name, "Clima");
    assert_eq!(text(&scene.seen).as_deref(), Some("Clima"));
    assert_eq!(
        scene.seen.description(&widget),
        "Escolha uma cidade para ver o clima"
    );
    scene.a_while(Duration::from_millis(800));
    assert_eq!(
        scene.server.count(),
        0,
        "a request went out before a city was chosen"
    );

    // the click opens the search, with the keyboard in its field
    scene.open();
    let field = scene.until("the field", |seen| {
        painel(seen).find("text box", "Buscar cidade").cloned()
    });
    assert!(field.focused, "{}", painel(&scene.seen).dump());
    assert!(
        painel(&scene.seen).says("Escolha uma cidade para ver o clima"),
        "{}",
        painel(&scene.seen).dump()
    );
    assert!(painel(&scene.seen).says("Digite ao menos duas letras."));
    // the credit of the data is on the Painel
    assert!(
        painel(&scene.seen)
            .find("link", koema_shell::weather::CREDIT)
            .is_some()
    );
    assert!(
        painel(&scene.seen)
            .find("link", koema_shell::weather::LICENCE)
            .is_some()
    );
    assert!(painel(&scene.seen).says("Valores arredondados e convertidos"));
    // one letter is not asked for, however long the Painel waits
    scene.type_text("l");
    scene.a_while(Duration::from_millis(1200));
    assert_eq!(scene.server.count(), 0, "one letter was sent");
    assert!(painel(&scene.seen).says("Digite ao menos duas letras."));
}

/// The cities are searched for when the typing stops, the one chosen is written to the person's
/// file and asked for with its coordinates rounded, and the Widget and the Painel show it.
#[test]
fn a_city_is_searched_for_when_the_typing_stops_chosen_and_asked_for() {
    let mut scene = Scene::start("weather-choose", "\"quick_settings\"", None);
    scene.open();
    scene.type_text("lis");
    scene.until("the cities", |seen| {
        painel(seen)
            .find("list item", "Lisboa, Distrito de Lisboa, Portugal")
            .cloned()
    });
    assert!(
        painel(&scene.seen)
            .find("list item", "Lisboa, Província de Sofala, Moçambique")
            .is_some()
    );
    // what was typed is what was searched for, last: a machine that is slow between two keys may
    // have sent the first two letters, and then it is the later search whose answer shows
    let searches = scene.requests();
    let search = searches.last().unwrap();
    assert!(
        search
            .target
            .starts_with("/v1/search?name=lis&count=10&language="),
        "{}",
        search.target
    );
    assert!(
        searches
            .iter()
            .all(|search| search.target.starts_with("/v1/search?name="))
    );
    assert_eq!(search.headers.len(), 3, "{}", search.raw);
    // the credit of the cities
    assert!(
        painel(&scene.seen)
            .find("link", koema_shell::weather::SEARCH_CREDIT)
            .is_some()
    );

    let row = painel(&scene.seen)
        .find("list item", "Lisboa, Distrito de Lisboa, Portugal")
        .cloned()
        .unwrap();
    scene.click_with_the_pointer(&row);
    // the forecast of the city: asked for with the rounded coordinates, shown by the Painel and
    // by the Widget, and the choice kept in the person's file
    scene.until("the forecast", |seen| painel(seen).says("23°C").then_some(()));
    let forecast = scene.requests().last().cloned().unwrap();
    assert!(
        forecast
            .target
            .starts_with("/v1/forecast?latitude=38.73&longitude=-9.15&current="),
        "{}",
        forecast.target
    );
    assert_eq!(scene.server.count(), searches.len() + 1);
    assert_eq!(forecast.headers.len(), 3, "{}", forecast.raw);
    scene.until("the Widget", |seen| {
        (text(seen).as_deref() == Some("23°")).then_some(())
    });
    let file = std::fs::read_to_string(scene.runtime_dir.join("config/koema/weather.toml")).unwrap();
    assert!(
        file.contains("name = \"Lisboa\"") && file.contains("latitude = 38.72509"),
        "{file}"
    );
    let painel = painel(&scene.seen);
    assert!(painel.says("Lisboa") && painel.says("Predominantemente limpo"));
    assert!(painel.says("Próximas 24 horas"));
    assert!(painel.says("Atualizado agora"));
    // the first hour is now, and there are twenty-four of them
    let hours = hours(&scene.seen);
    assert_eq!(hours.len(), 24, "{hours:?}");
    assert_eq!(hours[0], "Agora");
}

/// With the keyboard alone: the arrow down goes from the field to the first city, Enter chooses it.
#[test]
fn the_keyboard_alone_goes_from_the_field_to_a_city_and_chooses_it() {
    let mut scene = Scene::start("weather-keys", "\"quick_settings\"", None);
    scene.open();
    scene.type_text("lis");
    scene.until("the cities", |seen| {
        painel(seen)
            .find("list item", "Lisboa, Distrito de Lisboa, Portugal")
            .cloned()
    });
    scene.type_key(KEY_DOWN);
    scene.until("the first city focused", |seen| {
        painel(seen)
            .find("list item", "Lisboa, Distrito de Lisboa, Portugal")
            .filter(|row| row.focused)
            .map(|_| ())
    });
    scene.type_key(KEY_ENTER);
    scene.until("the forecast", |seen| painel(seen).says("23°C").then_some(()));
    // and Enter in the field takes the first city by itself
    scene.press("Mudar de cidade");
    scene.until("the field", |seen| {
        painel(seen)
            .find("text box", "Buscar cidade")
            .filter(|field| field.focused)
            .cloned()
    });
    scene.type_text("lis");
    scene.until("the cities", |seen| {
        painel(seen)
            .find("list item", "Lisboa, Distrito de Lisboa, Portugal")
            .cloned()
    });
    scene.type_key(KEY_ENTER);
    scene.until("the forecast again", |seen| {
        painel(seen).find("button", "Mudar de cidade").map(|_| ())
    });
}

/// With a city the Widget shows its temperature at once, the Painel says what the service said,
/// and the button that asks again waits a minute from every request, and asks when it is let.
#[test]
fn a_city_is_shown_and_the_refresh_waits_a_minute_and_asks_when_it_is_let() {
    let mut scene = with_lisbon("weather-refresh");
    scene.until("the temperature", |seen| {
        (text(seen).as_deref() == Some("23°")).then_some(())
    });
    assert_eq!(scene.server.count(), 1);
    // the forecast is kept for the next start, in the file the test gave and for its owner only
    scene.a_while(Duration::from_millis(300));
    let kept = scene.runtime_dir.join("weather-cache.json");
    let mode = std::fs::metadata(&kept).expect("the kept forecast").permissions();
    assert_eq!(std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777, 0o600);
    scene.open();
    // opening a Painel asks for nothing: the forecast is new
    scene.a_while(Duration::from_millis(500));
    assert_eq!(scene.server.count(), 1);
    let refresh = painel(&scene.seen)
        .find("button", "Atualizar")
        .cloned()
        .expect("the button");
    assert!(!refresh.sensitive, "it is not on in the first minute");
    // a minute later it is, and it asks
    scene.skew(61_000);
    scene.until("the button on", |seen| {
        painel(seen)
            .find("button", "Atualizar")
            .filter(|button| button.sensitive)
            .map(|_| ())
    });
    assert_eq!(scene.server.count(), 1);
    scene.press("Atualizar");
    scene.until_requests(2);
    scene.until("the button off again", |seen| {
        painel(seen)
            .find("button", "Atualizar")
            .filter(|button| !button.sensitive)
            .map(|_| ())
    });
    scene.a_while(Duration::from_millis(500));
    assert_eq!(scene.server.count(), 2, "the button asked once");
}

/// Everything the Painel offers is reached with Tab, in the order it is read, with the name a
/// screen reader says, and Esc closes it.
#[test]
fn the_keyboard_reaches_every_control_of_the_painel_in_reading_order_and_esc_closes_it() {
    let mut scene = with_lisbon("weather-keyboard");
    scene.skew(61_000);
    scene.open();
    scene.until("the forecast", |seen| painel(seen).says("23°C").then_some(()));
    scene.until("the refresh on", |seen| {
        painel(seen)
            .find("button", "Atualizar")
            .filter(|button| button.sensitive)
            .map(|_| ())
    });
    let focused = |seen: &Seen| {
        painel(seen)
            .nodes()
            .iter()
            .find(|node| node.focused)
            .map(|node| (node.role.clone(), node.name.clone()))
    };
    let mut order = Vec::new();
    for _ in 0..6 {
        if let Some(now) = focused(&scene.seen)
            && order.last() != Some(&now)
        {
            order.push(now);
        }
        scene.type_key(KEY_TAB);
        scene.a_while(Duration::from_millis(150));
    }
    let names: Vec<&str> = order.iter().map(|(_, name)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Mudar de cidade",
            "Atualizar",
            "Próximas 24 horas",
            "Weather data by Open-Meteo.com",
            "CC BY 4.0",
            // and round to the first: Tab stays in the Painel
            "Mudar de cidade",
        ],
        "{order:?}\n{}",
        painel(&scene.seen).dump()
    );
    scene.type_key(KEY_ESC);
    scene.until("the Painel closed", |seen| {
        painel(seen).nodes().is_empty().then_some(())
    });
}

/// A Painel closed before the typing stopped asks nothing: the search that was waiting for the
/// typing to stop does not go out afterwards.
#[test]
fn closing_the_painel_in_the_middle_of_the_typing_asks_nothing() {
    let mut scene = Scene::start("weather-typing", "\"quick_settings\"", None);
    scene.open();
    scene.until("the field", |seen| {
        painel(seen)
            .find("text box", "Buscar cidade")
            .filter(|field| field.focused)
            .map(|_| ())
    });
    // the keys and the Esc go in together, long before the typing has stopped for long enough
    for key in ['l', 'i', 's'] {
        scene.koema_comp.type_key(letter(key));
    }
    scene.koema_comp.type_key(KEY_ESC);
    scene.until("the Painel closed", |seen| {
        painel(seen).nodes().is_empty().then_some(())
    });
    scene.a_while(Duration::from_millis(1500));
    assert_eq!(
        scene.server.count(),
        0,
        "a search went out from a Painel that was closed"
    );
}

/// The most cities the search asks for, ten, do not make the Painel as high as ten rows: the list
/// scrolls inside it, and the arrow down walks it to the last, which is then on the Painel.
#[test]
fn ten_cities_scroll_inside_the_painel_and_the_arrow_reaches_the_last() {
    let mut scene = Scene::start("weather-ten", "\"quick_settings\"", None);
    *scene.answers.search.lock().unwrap() = Reply::Json(ten_cities_json());
    scene.open();
    scene.type_text("sao");
    scene.until("the cities", |seen| {
        painel(seen).find("list item", TEN_FIRST).map(|_| ())
    });
    // ten rows are 480 px and more: the Painel is not that high, the list is
    let panel = scene
        .koema_comp
        .panel_with_the_keyboard(&scene.shell)
        .expect("the Painel")
        .geometry;
    assert!(panel.size.h < 520, "{} px for ten cities", panel.size.h);
    // the arrow down goes into the list and along it, to the tenth
    for _ in 0..10 {
        scene.type_key(KEY_DOWN);
    }
    scene.until("the last city focused", |seen| {
        painel(seen)
            .find("list item", TEN_LAST)
            .filter(|row| row.focused)
            .cloned()
    });
    // and it is on the Painel, the list having scrolled to it
    scene.a_while(Duration::from_millis(400));
    let last = painel(&scene.seen).find("list item", TEN_LAST).cloned().unwrap();
    let (_, y, _, height) = scene.seen.place(&last).expect("a place");
    assert!(
        y >= 0 && y + height <= panel.size.h,
        "the last city is at {y} of a Painel {} high",
        panel.size.h
    );
}

/// The arrows scroll the row of the hours when it has the keyboard: the hours past the sixth are
/// reached without the pointer, and the row comes back.
#[test]
fn the_arrows_scroll_the_row_of_the_hours_when_it_has_the_keyboard() {
    let mut scene = with_lisbon("weather-row");
    scene.open();
    scene.until("the forecast", |seen| painel(seen).says("23°C").then_some(()));
    scene.tab_to("Próximas 24 horas");
    // where the first hour is, from the window's left: it moves left when the row scrolls on
    let x_of = |seen: &Seen| -> Option<i32> {
        let now = painel(seen).find("label", "Agora").cloned()?;
        seen.place(&now).map(|place| place.0)
    };
    let before = x_of(&scene.seen).expect("the first hour");
    scene.type_key(KEY_RIGHT);
    scene.until("the row scrolled on", |seen| {
        x_of(seen).filter(|x| *x < before).map(|_| ())
    });
    let moved = x_of(&scene.seen).unwrap();
    scene.type_key(KEY_LEFT);
    scene.until("the row scrolled back", |seen| {
        x_of(seen).filter(|x| *x > moved).map(|_| ())
    });
}

/// A change of city, from the Painel with a city: the page of the search with a way back.
#[test]
fn the_painel_with_a_city_goes_to_the_search_and_back() {
    let mut scene = with_lisbon("weather-change");
    scene.open();
    scene.until("the forecast", |seen| painel(seen).says("23°C").then_some(()));
    // every rule of the Temas for the Painel is read: no faixa de erros
    assert!(
        scene.koema_comp.no_error_strip(),
        "a rule of the Temas is not read"
    );
    scene.press("Mudar de cidade");
    scene.until("the search", |seen| {
        painel(seen).says("Mudar de cidade").then_some(())
    });
    assert!(
        scene.koema_comp.no_error_strip(),
        "a rule of the Temas is not read"
    );
    assert!(painel(&scene.seen).find("button", "Voltar").is_some());
    assert!(painel(&scene.seen).find("button", "Atualizar").is_none());
    scene.press("Voltar");
    scene.until("the forecast again", |seen| {
        painel(seen).says("23°C").then_some(())
    });
    assert!(painel(&scene.seen).find("button", "Atualizar").is_some());
}

/// The service that does not answer is told, with the reason and when it will be asked again, and
/// the Ilha goes on: its other Widgets work, the Widget opens its Painel, and it comes back when
/// the service does.
#[test]
fn a_service_that_fails_is_told_and_the_ilha_goes_on() {
    let mut scene = Scene::start_with(
        "weather-fails",
        "\"quick_settings\"",
        Some(LISBON),
        Sky::default(),
        Some(Reply::Status(500, None)),
        |_| {},
    );
    scene.until("the failure", |seen| {
        widget(seen)
            .filter(|widget| seen.description(widget).contains("fora do ar"))
            .map(|_| ())
    });
    assert_eq!(text(&scene.seen).as_deref(), Some("--°"));
    // the Ilha is not held: the other Widget answers, and the Painel of the weather opens
    let quick = scene.until("the other Widget", |seen| {
        ilha(seen).find("button", "Ajustes rápidos").cloned()
    });
    assert!(quick.sensitive);
    scene.open();
    assert!(
        painel(&scene.seen).says("O serviço de clima está fora do ar. Nova tentativa em 1 min"),
        "{}",
        painel(&scene.seen).dump()
    );
    // the service comes back, and the next try, a minute on, shows it
    *scene.answers.forecast.lock().unwrap() = None;
    scene.skew(61_000);
    scene.until("the forecast", |seen| painel(seen).says("23°C").then_some(()));
    assert!(scene.server.count() >= 2);
}

/// A service that is slow does not hold the Ilha: the Widget is there, the Painel opens and says it
/// is looking, and the other Widgets answer.
#[test]
fn a_service_that_is_slow_holds_nothing() {
    let mut scene = Scene::start_with(
        "weather-slow",
        "\"quick_settings\"",
        Some(LISBON),
        Sky::default(),
        Some(Reply::Slow(Duration::from_secs(25), "{}".into())),
        |_| {},
    );
    let widget = scene.until("the Widget", widget);
    assert_eq!(text(&scene.seen).as_deref(), Some("--°"));
    assert!(widget.sensitive);
    scene.a_while(Duration::from_millis(500));
    scene.open();
    assert!(
        painel(&scene.seen).says("Buscando o clima…"),
        "{}",
        painel(&scene.seen).dump()
    );
    // a click on the other Widget closes this Painel and opens its own: the Shell answers
    let quick = scene.until("the other Widget", |seen| {
        ilha(seen).find("button", "Ajustes rápidos").cloned()
    });
    scene.seen.click(&quick);
    scene.until("the weather Painel gone", |seen| {
        painel(seen).nodes().is_empty().then_some(())
    });
}

/// With no network (nothing listens where the service is) the failure is told as that.
#[test]
fn with_no_connection_the_widget_says_so() {
    let mut scene = Scene::start_with(
        "weather-offline",
        "\"quick_settings\"",
        Some(LISBON),
        Sky::default(),
        None,
        |runtime| std::fs::write(runtime.join("weather-server"), "http://127.0.0.1:9").unwrap(),
    );
    scene.until("the failure", |seen| {
        widget(seen)
            .filter(|widget| {
                seen.description(widget)
                    .contains("Sem conexão com o serviço de clima")
            })
            .map(|_| ())
    });
    scene.open();
    assert!(
        painel(&scene.seen).says("Sem conexão com o serviço de clima. Nova tentativa em 1 min"),
        "{}",
        painel(&scene.seen).dump()
    );
}

/// A `weather.toml` that is not read is told on the faixa de erros, with the Widget on the Ilha or
/// not; no city is then in force, so nothing is asked, and the file is not written over.
#[test]
fn a_weather_file_with_an_error_is_told_and_nothing_is_asked() {
    const BROKEN: &str = "[city\nname = \"Lisboa\"\n";
    let mut scene = Scene::start("weather-file-error", "\"quick_settings\"", Some(BROKEN));
    scene.until("the faixa de erros says which file", |seen| {
        seen.screen()
            .names("label")
            .into_iter()
            .any(|text| text.contains("weather.toml"))
            .then_some(())
    });
    assert_eq!(text(&scene.seen).as_deref(), Some("Clima"));
    scene.a_while(Duration::from_millis(600));
    assert_eq!(scene.server.count(), 0);
    let file = scene.runtime_dir.join("config/koema/weather.toml");
    assert_eq!(std::fs::read_to_string(file).unwrap(), BROKEN);
}

/// An answer that is not a forecast is told as such, and nothing of it is kept or shown.
#[test]
fn an_answer_that_is_not_a_forecast_is_told_as_invalid() {
    let mut scene = Scene::start_with(
        "weather-broken",
        "\"quick_settings\"",
        Some(LISBON),
        Sky::default(),
        Some(Reply::Json(r#"{"current": {"temperature_2m": "warm""#.to_owned())),
        |_| {},
    );
    scene.until("the failure", |seen| {
        widget(seen)
            .filter(|widget| seen.description(widget).contains("Resposta inválida"))
            .map(|_| ())
    });
    assert_eq!(text(&scene.seen).as_deref(), Some("--°"));
    // nothing is kept in the cache file for the next start
    assert!(!scene.runtime_dir.join("weather-cache.json").exists());
}

/// "Too many questions" is heard: the button does not ask while the service said to wait.
#[test]
fn the_service_saying_to_wait_is_heard_by_the_button() {
    let mut scene = Scene::start_with(
        "weather-429",
        "\"quick_settings\"",
        Some(LISBON),
        Sky::default(),
        Some(Reply::Status(429, None)),
        |_| {},
    );
    scene.until("the failure", |seen| {
        widget(seen)
            .filter(|widget| seen.description(widget).contains("Limite de consultas"))
            .map(|_| ())
    });
    scene.open();
    scene.skew(120_000);
    scene.a_while(Duration::from_millis(600));
    let refresh = painel(&scene.seen).find("button", "Atualizar").cloned().unwrap();
    assert!(!refresh.sensitive, "two minutes into a wait of half an hour");
    assert_eq!(scene.server.count(), 1);
}

/// A forecast that ages with nothing new to put in its place is shown old, with how old and why.
#[test]
fn a_forecast_that_is_old_says_how_old_and_why() {
    let mut scene = with_lisbon("weather-old");
    scene.until("the temperature", |seen| {
        (text(seen).as_deref() == Some("23°")).then_some(())
    });
    // the service goes down, and two hours go by with somebody looking
    *scene.answers.forecast.lock().unwrap() = Some(Reply::Status(500, None));
    scene.skew(2 * 3600 * 1000);
    scene.until("the old forecast", |seen| {
        widget(seen)
            .filter(|widget| {
                let said = seen.description(widget);
                said.contains("Atualizado há 2 h") && said.contains("fora do ar")
            })
            .map(|_| ())
    });
    // the temperature is still the last one there was
    assert_eq!(text(&scene.seen).as_deref(), Some("23°"));
    scene.open();
    scene.until("the Painel old", |seen| {
        (painel(seen).says("Atualizado há 2 h") && painel(seen).says("O serviço de clima está fora do ar"))
            .then_some(())
    });
}
