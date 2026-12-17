//! What is said of the Tiling in words: its state, its shortcut and the feedback on the screen.
use koema_config::shortcuts::Modifier;
use koema_shell::{
    layout_picker,
    tiling::AreaTiling,
    tiling_words::{self, Feedback},
};
fn area(tiling: bool, layout: &str) -> AreaTiling {
    AreaTiling {
        tiling,
        layout: layout.into(),
        monocle: false,
    }
}
#[test]
fn the_state_is_said_with_the_layout_in_portuguese_and_off_without_one() {
    assert_eq!(tiling_words::state(true, "columns"), "Tiling ligado: Colunas");
    assert_eq!(tiling_words::state(true, "grid"), "Tiling ligado: Grade");
    // a layout of `layouts/` is read as its file's name
    assert_eq!(tiling_words::state(true, "leitura"), "Tiling ligado: leitura");
    assert_eq!(tiling_words::state(false, "columns"), "Tiling desligado");
    assert_eq!(tiling_words::state_of(None), "Tiling desligado");
    assert_eq!(
        tiling_words::state_of(Some(&area(true, "bsp"))),
        "Tiling ligado: BSP"
    );
}
#[test]
fn the_tip_has_the_shortcut_when_there_is_one() {
    let on = tiling_words::state(true, "bsp");
    assert_eq!(
        tiling_words::tip(&on, Some("Super+T")),
        "Tiling ligado: BSP\nAtalho: Super+T"
    );
    assert_eq!(tiling_words::tip(&on, None), on);
    assert!(tiling_words::shortcut_line(Some("Super+T")).contains("Super+T"));
    assert!(!tiling_words::shortcut_line(None).contains("Mod"));
}
#[test]
fn the_shortcut_is_read_from_the_configuration_as_the_run_mode_reads_it() {
    let dir = std::env::temp_dir().join(format!("koema-tiling-words-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // none written: the default, Mod+T
    assert_eq!(
        tiling_words::toggle_keys(&dir, Some(Modifier::Super)).as_deref(),
        Some("Super+T")
    );
    assert_eq!(
        tiling_words::toggle_keys(&dir, Some(Modifier::Alt)).as_deref(),
        Some("Alt+T")
    );
    assert_eq!(tiling_words::toggle_keys(&dir, None).as_deref(), Some("Mod+T"));
    // the user's own
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[shortcuts]\ntoggle_tiling = \"Mod+Shift+G\"\n",
    )
    .unwrap();
    assert_eq!(
        tiling_words::toggle_keys(&dir, Some(Modifier::Super)).as_deref(),
        Some("Super+Shift+G")
    );
    std::fs::remove_dir_all(&dir).ok();
}
#[test]
fn the_screen_says_what_changed_only_when_the_tiling_turned_on_or_off_or_changed_layout() {
    let feedback =
        |before: Option<AreaTiling>, after: AreaTiling| tiling_words::feedback(before.as_ref(), &after);
    // never heard of before: Koema Comp's first telling is no change
    assert_eq!(feedback(None, area(true, "bsp")), None);
    assert_eq!(
        feedback(Some(area(false, "")), area(true, "bsp")),
        Some(Feedback {
            text: "Tiling ligado: BSP".into(),
            layout: Some("bsp".into())
        })
    );
    assert_eq!(
        feedback(Some(area(true, "bsp")), area(false, "bsp")),
        Some(Feedback {
            text: "Tiling desligado".into(),
            layout: None
        })
    );
    assert_eq!(
        feedback(Some(area(true, "bsp")), area(true, "grid")),
        Some(Feedback {
            text: "Layout: Grade".into(),
            layout: Some("grid".into())
        })
    );
    // the monóculo and the same state say nothing, and a layout chosen while it floats neither
    assert_eq!(feedback(Some(area(true, "bsp")), area(true, "bsp")), None);
    let mut monocle = area(true, "bsp");
    monocle.monocle = true;
    assert_eq!(feedback(Some(area(true, "bsp")), monocle), None);
    assert_eq!(feedback(Some(area(false, "bsp")), area(false, "grid")), None);
}
#[test]
fn the_picker_offers_the_seven_layouts_koema_comp_has_and_those_of_the_folder() {
    let names = layout_picker::names_with(&[]);
    assert_eq!(
        names,
        [
            "bsp",
            "columns",
            "rows",
            "vertical_stack",
            "horizontal_stack",
            "ultrawide_vertical_stack",
            "grid"
        ]
    );
    let all = layout_picker::choices(&names, &[]);
    assert!(all.iter().all(|choice| choice.tiles.len() == 4), "{all:?}");
    assert_eq!(all[0].label, "BSP");
    assert_eq!(all[3].label, "Pilha vertical");
}
