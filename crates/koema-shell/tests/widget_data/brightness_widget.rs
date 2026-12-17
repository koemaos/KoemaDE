//! "Dados dos widgets": what the Ilha's brightness Widget and its Painel say of the screen the
//! system dims, and the luz noturna the Painel switches. No window and no D-Bus: only the models,
//! and a folder of the test's own for the file of the luz noturna.

use std::path::PathBuf;

use koema_config::koema_comp::NightLightMode;
use koema_shell::brightness::{
    self, Backlight,
    night::{self, schedule_text},
    widget,
};

fn light(value: u32, max: u32, service: bool, refused: bool) -> brightness::Shown {
    brightness::shown(
        &Backlight {
            name: "intel_backlight".into(),
            value,
            max,
        },
        service,
        refused,
    )
}

#[test]
fn the_widget_shows_the_percent_and_says_what_the_wheel_does() {
    let shown = widget::shown(Some(&light(120, 400, true, false)));
    assert_eq!(shown.text, "30%");
    assert_eq!(shown.tooltip, "Brilho: 30%. A roda do mouse muda o brilho.");
    assert!(shown.present);
}

#[test]
fn a_screen_the_system_will_not_change_still_shows_its_level_and_says_why() {
    let no_logind = widget::shown(Some(&light(120, 400, false, false)));
    assert_eq!(no_logind.text, "30%");
    assert_eq!(
        no_logind.tooltip,
        "Brilho: 30%. O serviço de sessão (logind) não está rodando"
    );
    assert!(no_logind.present);
    let refused = widget::shown(Some(&light(120, 400, true, true)));
    assert_eq!(
        refused.tooltip,
        "Brilho: 30%. O sistema não deixou mudar o brilho desta tela"
    );
}

#[test]
fn without_a_screen_the_system_dims_the_widget_has_no_number_and_says_so() {
    let shown = widget::shown(None);
    assert_eq!(shown.text, "");
    assert_eq!(shown.tooltip, "Nenhuma tela com brilho regulável pelo sistema");
    assert!(!shown.present);
}

#[test]
fn the_painel_slider_is_the_row_of_the_ajustes_rapidos_and_without_a_screen_it_says_why() {
    let slider = widget::slider(Some(&light(200, 400, true, false)));
    assert_eq!(
        (slider.percent, slider.text.as_str(), slider.enabled),
        (50, "50%", true)
    );
    assert_eq!(slider.why, "");
    let refused = widget::slider(Some(&light(200, 400, true, true)));
    assert!(!refused.enabled);
    assert_eq!(refused.why, "O sistema não deixou mudar o brilho desta tela");
    assert_eq!(refused.text, "50%");
    let none = widget::slider(None);
    assert!(!none.enabled);
    assert_eq!(none.text, "");
    assert_eq!(
        none.why,
        "Nenhuma tela com brilho regulável pelo sistema. Os monitores externos, quando respondem, \
         ficam nos Ajustes rápidos."
    );
}

fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("night-light-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_three_modes_of_the_luz_noturna_are_the_ones_of_the_page_in_its_order() {
    let names: Vec<(NightLightMode, String)> = night::modes();
    assert_eq!(
        names,
        [
            (NightLightMode::Off, "Desligada".to_owned()),
            (NightLightMode::On, "Ligada".to_owned()),
            (NightLightMode::Schedule, "Agendada".to_owned()),
        ]
    );
}

#[test]
fn the_mode_is_read_from_koema_comp_toml_and_is_off_without_the_file() {
    let dir = folder("read");
    assert_eq!(night::read(&dir).mode, NightLightMode::Off);
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[night_light]\nmode = \"schedule\"\nfrom = \"21:30\"\nto = \"07:15\"\n",
    )
    .unwrap();
    let light = night::read(&dir);
    assert_eq!(light.mode, NightLightMode::Schedule);
    assert_eq!(schedule_text(&light), "21:30 às 07:15");
    // the defaults, when the file says none
    assert_eq!(schedule_text(&Default::default()), "20:00 às 06:00");
}

#[test]
fn choosing_a_mode_writes_the_key_and_nothing_else_of_the_file() {
    let dir = folder("write");
    // no file: made
    night::set(&dir, NightLightMode::On).unwrap();
    assert_eq!(night::read(&dir).mode, NightLightMode::On);
    // a file with other things: only the key changes
    let text = "# my own\n[keyboard]\nrepeat_rate = 30\n\n[night_light]\nmode = \"schedule\"\nfrom = \"21:00\" # late\ntemperature = 3500\n";
    std::fs::write(dir.join("koema-comp.toml"), text).unwrap();
    night::set(&dir, NightLightMode::Off).unwrap();
    let now = std::fs::read_to_string(dir.join("koema-comp.toml")).unwrap();
    assert_eq!(now, text.replace("\"schedule\"", "\"off\""));
    // and the schedule is still there for the next time it is chosen
    night::set(&dir, NightLightMode::Schedule).unwrap();
    let light = night::read(&dir);
    assert_eq!(
        (light.mode, light.from, light.temperature),
        (NightLightMode::Schedule, 21 * 60, 3500)
    );
}

#[test]
fn a_file_that_is_not_toml_is_never_written_over_and_the_error_says_why() {
    let dir = folder("broken");
    std::fs::write(dir.join("koema-comp.toml"), "[night_light\nmode =").unwrap();
    let error = night::set(&dir, NightLightMode::On).unwrap_err();
    assert!(!error.is_empty());
    assert_eq!(
        std::fs::read_to_string(dir.join("koema-comp.toml")).unwrap(),
        "[night_light\nmode ="
    );
}
