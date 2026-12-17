//! The Efeitos de Fundo page: `shell.toml`, `koema-comp.toml` and the level Koema Comp draws at go in,
//! its cards come out; and the slider's stops are the strengths the Desfoque shows apart.

use koema_config::koema_comp::{Level, Quality};
use koema_painel::{Control, effects, query::Running, slider_stop};
use koema_shell::theme::Themes;

use super::config_dir;

#[test]
fn the_desfoque_strength_is_a_slider_of_shell_toml() {
    let dir = config_dir("effects-defaults");
    let page = effects::page(&dir, None);
    assert_eq!(page.id, "effects");
    assert_eq!(page.group, "Personalização");
    let [blur, ..] = &page.settings[..] else {
        panic!("{:?}", page.settings)
    };
    assert_eq!(
        (blur.file, blur.path, blur.name.as_str()),
        ("shell.toml", &["blur_strength"][..], "Força do Desfoque")
    );
    assert_eq!(blur.value.as_float(), Some(1.0));
    assert!(blur.dimmed.is_none() && !blur.written);

    std::fs::write(dir.join("shell.toml"), "blur_strength = 0\n").unwrap();
    let page = effects::page(&dir, None);
    assert_eq!(page.settings[0].value.as_float(), Some(0.0));
}

/// Every stop of the slider, as it is written, over the built-in Tema: each is a level of its
/// own, and only 0 has no Desfoque.
#[test]
fn each_stop_of_the_slider_is_a_desfoque_of_its_own_with_the_built_in_tema() {
    let dir = config_dir("effects-stops");
    let page = effects::page(&dir, None);
    let Control::Slider { min, max, step } = page.settings[0].control else {
        panic!("{:?}", page.settings[0].control)
    };
    let mut stops = Vec::new();
    let mut at = min;
    while at <= max + 1e-9 {
        stops.push(slider_stop(min, step, at));
        at += step;
    }
    assert_eq!(stops, [0.0, 0.33, 0.67, 1.0], "written with two digits");
    let mut themes = Themes::new(dir.clone());
    let steps: Vec<u32> = stops
        .iter()
        .map(|stop| {
            std::fs::write(dir.join("shell.toml"), format!("blur_strength = {stop:?}\n")).unwrap();
            themes.reload().unwrap();
            themes.blur("taskbar").map_or(0, |blur| blur.steps())
        })
        .collect();
    assert_eq!(steps, [0, 1, 2, 3]);
    // a drag between two stops goes to the nearer
    assert_eq!(slider_stop(min, step, 0.45), 0.33);
    assert_eq!(slider_stop(min, step, 0.55), 0.67);
    assert_eq!(slider_stop(0.0, 1.0, 7.4), 7.0, "an integer slider");
}

#[test]
fn the_quality_and_the_light_are_cards_of_koema_comp_toml_at_their_defaults() {
    let page = effects::page(&config_dir("effects-koema-comp"), None);
    let shown: Vec<_> = page.settings[1..]
        .iter()
        .map(|s| (s.path.join("."), s.name.as_str(), s.value.to_string()))
        .collect();
    assert_eq!(
        shown,
        [
            (
                "effects.quality".to_owned(),
                "Qualidade dos efeitos",
                "\"auto\"".to_owned()
            ),
            (
                "effects.light".to_owned(),
                "Direção da luz",
                "\"top_left\"".to_owned()
            ),
        ]
    );
    let quality = vec![
        ("auto", "Automático".to_owned()),
        ("high", "Alto".into()),
        ("medium", "Médio".into()),
        ("low", "Baixo".into()),
    ];
    assert_eq!(page.settings[1].control, Control::Segmented(quality));
    let Control::Choice(light) = &page.settings[2].control else {
        panic!("{:?}", page.settings[2].control)
    };
    // every direction of the file, clockwise from the top, in words
    let light: Vec<_> = light
        .iter()
        .map(|(value, label)| (*value, label.as_str()))
        .collect();
    assert_eq!(
        light,
        [
            ("top", "De cima"),
            ("top_right", "De cima, à direita"),
            ("right", "Da direita"),
            ("bottom_right", "De baixo, à direita"),
            ("bottom", "De baixo"),
            ("bottom_left", "De baixo, à esquerda"),
            ("left", "Da esquerda"),
            ("top_left", "De cima, à esquerda"),
        ]
    );
    for setting in &page.settings[1..] {
        assert_eq!(setting.file, "koema-comp.toml");
        assert!(!setting.written && setting.dimmed.is_none() && setting.error.is_none());
        assert!(!setting.description.contains('\n'), "{}", setting.name);
    }
    // what médio and baixo give up, in words
    let description = &page.settings[1].description;
    for words in ["Alto desenha todo o Vidro Líquido", "baixo poupa o computador"] {
        assert!(description.contains(words), "{description}");
    }
}

/// Under Automático the card says the level Koema Comp draws at, and why when it knows
/// the renderer; outside Koema Comp, or before Koema Comp read the change, it says it does not know.
#[test]
fn with_automatico_the_card_says_the_level_in_force_or_that_it_is_not_known() {
    let dir = config_dir("effects-in-force");
    let says = |running: Option<&Running>| effects::page(&dir, running).settings[1].description.clone();
    let answered = |quality, level, renderer: Option<&str>| Running {
        quality: Some(quality),
        in_force: Some(level),
        renderer: renderer.map(str::to_owned),
        ..Running::default()
    };
    let cases = [
        (
            None,
            "Fora do Koema Comp não dá para saber qual nível o automático escolheu.",
        ),
        (
            Some(Running::default()),
            "O Koema Comp não disse qual nível o automático escolheu.",
        ),
        (
            Some(answered(Quality::Auto, Level::Low, Some("llvmpipe (LLVM 21)"))),
            "Agora o automático está no nível baixo: a tela é desenhada sem placa de vídeo, pelo programa llvmpipe (LLVM 21).",
        ),
        (
            Some(answered(Quality::Auto, Level::High, Some("AMD Radeon RX 7600"))),
            "Agora o automático está no nível alto: a tela é desenhada pela placa de vídeo AMD Radeon RX 7600.",
        ),
        (
            Some(answered(Quality::Auto, Level::High, None)),
            "Agora o automático está no nível alto.",
        ),
        // Koema Comp reads the file a moment after the Painel writes it
        (
            Some(answered(Quality::Fixed(Level::Low), Level::Low, None)),
            "O Koema Comp ainda está no nível da escolha anterior: baixo.",
        ),
    ];
    for (running, line) in cases {
        let description = says(running.as_ref());
        assert!(description.ends_with(line), "{running:?}: {description}");
    }
    // a level of its own chosen: nothing to say of the automático
    std::fs::write(dir.join("koema-comp.toml"), "[effects]\nquality = \"medium\"\n").unwrap();
    let alone = says(None);
    let auto = answered(Quality::Auto, Level::High, None);
    assert_eq!(says(Some(&auto)), alone);
    assert!(
        !alone.contains("Koema Comp não") && !alone.contains("Agora"),
        "{alone}"
    );
}

#[test]
fn a_value_written_by_hand_that_is_not_valid_shows_the_default_with_why() {
    let dir = config_dir("effects-invalid");
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[effects]\nquality = \"ultra\"\nlight = \"up\"\n",
    )
    .unwrap();
    let page = effects::page(&dir, None);
    let [_, quality, light] = &page.settings[..] else {
        panic!("{:?}", page.settings)
    };
    assert_eq!(quality.value.as_str(), Some("auto"));
    assert!(quality.error.as_ref().unwrap().contains("\"medium\""));
    assert_eq!(light.value.as_str(), Some("top_left"));
    assert!(light.error.as_ref().unwrap().contains("\"bottom_left\""));
    assert!(quality.written && light.written && quality.dimmed.is_none());
}
