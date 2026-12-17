//! The Mouse e touchpad page: `koema-comp.toml` and what Koema Comp answers go in, its cards come out,
//! dimmed where the Koema Comp running cannot use them.

use koema_painel::{Control, Page, change, mouse, query::Running};

use super::config_dir;

fn real(touchpads: Option<u64>) -> Running {
    Running {
        window_mode: false,
        modifier: None,
        touchpads,
        ..Running::default()
    }
}

/// The reason each card is dimmed, `None` when it is not, in the page's order.
fn why(page: &Page) -> Vec<Option<String>> {
    page.settings
        .iter()
        .map(|s| s.dimmed.as_ref().map(|d| d.why.clone()))
        .collect()
}

#[test]
fn every_option_of_mouse_and_touchpad_is_a_card_of_its_key_at_its_default() {
    let page = mouse::page(&config_dir("mouse-defaults"), Some(&real(Some(1))));
    assert_eq!(
        (page.id, page.group.as_str(), page.name.as_str()),
        ("mouse", "Dispositivos", "Mouse e touchpad")
    );
    let shown: Vec<_> = page
        .settings
        .iter()
        .map(|s| (s.path.join("."), s.name.as_str(), s.value.to_string()))
        .collect();
    // review, item 3: "" is a key the device has its own default for, which the card says
    let expected = [
        ("mouse.speed", "Velocidade do mouse", ""),
        ("mouse.acceleration", "Aceleração do mouse", ""),
        ("mouse.natural_scroll", "Rolagem natural do mouse", "false"),
        ("mouse.left_handed", "Botões trocados", ""),
        ("touchpad.speed", "Velocidade do touchpad", ""),
        ("touchpad.acceleration", "Aceleração do touchpad", ""),
        ("touchpad.natural_scroll", "Rolagem natural do touchpad", "false"),
        ("touchpad.tap_to_click", "Toque para clicar", "true"),
        ("touchpad.two_finger_click", "Clique com dois dedos", ""),
        ("touchpad.disable_while_typing", "Desativar ao digitar", ""),
    ];
    assert_eq!(
        shown,
        expected.map(|(path, name, value)| (path.to_owned(), name, value.to_owned()))
    );
    for setting in &page.settings {
        assert_eq!(setting.file, "koema-comp.toml");
        assert!(setting.dimmed.is_none(), "{}", setting.name);
        assert!(!setting.description.contains('\n'), "{}", setting.name);
        assert_eq!(
            setting.description.contains("vale o padrão do aparelho"),
            setting.value.is_none(),
            "{}",
            setting.name
        );
        let speed = setting.path[1] == "speed";
        assert_eq!(
            setting.control,
            match speed {
                true => Control::Slider {
                    min: -1.0,
                    max: 1.0,
                    step: 0.1
                },
                false => Control::Switch,
            },
            "{}",
            setting.name
        );
    }
}

#[test]
fn without_a_touchpad_its_options_are_dimmed_with_why_and_outside_koema_comp_why_is_another() {
    let dir = config_dir("mouse-no-touchpad");
    let none = why(&mouse::page(&dir, Some(&real(Some(0)))));
    let outside = why(&mouse::page(&dir, None));
    for whys in [&none, &outside] {
        assert!(whys[..4].iter().all(Option::is_none), "the mouse's: {whys:?}");
        assert!(whys[4..].iter().all(|w| w == &whys[4] && w.is_some()), "{whys:?}");
    }
    let (none, outside) = (none[4].clone().unwrap(), outside[4].clone().unwrap());
    assert!(none.contains("Não há touchpad"), "{none}");
    assert!(outside.contains("Fora do Koema Comp"), "{outside}");
}

#[test]
fn in_window_mode_not_knowing_the_touchpads_is_not_none_and_nothing_applies() {
    let window = Running {
        window_mode: true,
        modifier: None,
        touchpads: None,
        ..Running::default()
    };
    let whys = why(&mouse::page(&config_dir("mouse-window"), Some(&window)));
    for why in &whys {
        let why = why.as_ref().expect("every option");
        assert!(
            why.contains("modo janela") && !why.contains("Não há touchpad"),
            "{why}"
        );
    }
}

#[test]
fn the_file_values_show() {
    let dir = config_dir("mouse-file");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[mouse]\nspeed = -0.5\nleft_handed = true\n[touchpad]\ntap_to_click = false\n",
    )
    .unwrap();
    let page = mouse::page(&dir, Some(&real(Some(2))));
    let written: Vec<_> = page
        .settings
        .iter()
        .filter(|s| s.written)
        .map(|s| (s.name.as_str(), s.value.to_string()))
        .collect();
    assert_eq!(
        written,
        [
            ("Velocidade do mouse", "-0.5".into()),
            ("Botões trocados", "true".into()),
            ("Toque para clicar", "false".into()),
        ]
    );
}

/// Review, item 15 (story 8): an option dimmed for a reason other than its file, as the
/// touchpad's in window mode, still goes back to its default, which takes its key out.
#[test]
fn a_dimmed_option_written_in_the_file_can_go_back_to_its_default() {
    let window = Running {
        window_mode: true,
        modifier: None,
        touchpads: None,
        ..Running::default()
    };
    let dir = config_dir("mouse-reset-dimmed");
    std::fs::write(dir.join("koema-comp.toml"), "[touchpad]\nspeed = 0.5\n").unwrap();
    let page = mouse::page(&dir, Some(&window));
    let speed = (page.settings.iter())
        .find(|setting| setting.path == ["touchpad", "speed"])
        .unwrap();
    assert!(speed.dimmed.is_some() && speed.resettable(), "{:?}", speed.dimmed);
    change(&dir, speed, None).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.join("koema-comp.toml")).unwrap(),
        "[touchpad]\n"
    );
    // anything else stays refused while it is dimmed
    let speed = koema_config::toml_edit::value(0.7);
    let page = mouse::page(&dir, Some(&window));
    let setting = (page.settings.iter())
        .find(|setting| setting.path == ["touchpad", "speed"])
        .unwrap();
    assert!(change(&dir, setting, Some(speed)).is_err());
}
