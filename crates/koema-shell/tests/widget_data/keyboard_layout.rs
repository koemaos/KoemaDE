//! The Ilha's Widget of the keyboard layout, fed what Koema Comp tells as plain events: what it
//! shows for a list of layouts and the one in force, and which layout a click asks for.

use koema_shell::{
    keyboard_and_monitors::{KeyboardLayout, Told},
    keyboard_layout::{Shown, after_click, shown},
};

fn layout(layout: &str, variant: &str, name: &str) -> KeyboardLayout {
    KeyboardLayout {
        layout: layout.into(),
        variant: variant.into(),
        name: name.into(),
    }
}

/// Koema Comp told `layouts`, with the one at `active` in force.
fn told(layouts: &[KeyboardLayout], active: u32) -> Told<u32> {
    let mut told = Told::default();
    for l in layouts {
        told.keyboard_layout(l.clone());
    }
    told.keyboard_layouts_done();
    told.active_keyboard_layout(active);
    told
}

fn text(told: &Told<u32>) -> Option<String> {
    shown(told).map(|shown| shown.text)
}

#[test]
fn it_shows_the_code_of_the_layout_in_force_with_its_full_name_in_the_tooltip() {
    let br_us = [
        layout("br", "abnt2", "Portuguese (Brazil)"),
        layout("us", "", "English (US)"),
    ];
    assert_eq!(
        shown(&told(&br_us, 0)),
        Some(Shown {
            text: "br".into(),
            tooltip: "Portuguese (Brazil)".into()
        }),
        "no variant: no other layout is br"
    );
    assert_eq!(
        shown(&told(&br_us, 1)),
        Some(Shown {
            text: "us".into(),
            tooltip: "English (US)".into()
        })
    );
}

#[test]
fn two_layouts_with_the_same_code_show_the_variant_too() {
    let us_intl_br = [
        layout("us", "", "English (US)"),
        layout("us", "intl", "English (US, intl., with dead keys)"),
        layout("br", "abnt2", "Portuguese (Brazil)"),
    ];
    let all: Vec<_> = (0..3).map(|i| text(&told(&us_intl_br, i))).collect();
    assert_eq!(
        all,
        [Some("us".into()), Some("us(intl)".into()), Some("br".into())],
        "the layout's own has no variant to show; br is alone"
    );
}

#[test]
fn a_layout_whose_code_koema_comp_does_not_know_shows_its_name() {
    let unknown = [layout("", "", "Custom"), layout("us", "", "English (US)")];
    assert_eq!(text(&told(&unknown, 0)), Some("Custom".into()));
}

#[test]
fn with_one_layout_or_before_koema_comp_tells_the_widget_does_not_show() {
    assert_eq!(shown(&told(&[layout("us", "", "English (US)")], 0)), None);
    assert_eq!(shown(&Told::<u32>::default()), None, "nothing told");
    let mut list_only = Told::<u32>::default();
    list_only.keyboard_layout(layout("br", "", "Portuguese (Brazil)"));
    list_only.keyboard_layout(layout("us", "", "English (US)"));
    list_only.keyboard_layouts_done();
    assert_eq!(shown(&list_only), None, "the one in force not told yet");
}

#[test]
fn going_from_one_layout_to_two_shows_it() {
    let mut told = told(&[layout("us", "", "English (US)")], 0);
    assert_eq!(text(&told), None);
    told.keyboard_layout(layout("br", "abnt2", "Portuguese (Brazil)"));
    told.keyboard_layout(layout("us", "", "English (US)"));
    told.keyboard_layouts_done();
    told.active_keyboard_layout(0);
    assert_eq!(text(&told), Some("br".into()));
}

#[test]
fn a_switch_by_the_shortcut_changes_what_it_shows() {
    let mut told = told(
        &[
            layout("br", "abnt2", "Portuguese (Brazil)"),
            layout("us", "", "English (US)"),
        ],
        0,
    );
    told.active_keyboard_layout(1);
    assert_eq!(text(&told), Some("us".into()));
}

#[test]
fn a_click_asks_for_the_next_layout_and_after_the_last_for_the_first() {
    let three = [
        layout("us", "", "English (US)"),
        layout("us", "intl", "English (US, intl., with dead keys)"),
        layout("br", "abnt2", "Portuguese (Brazil)"),
    ];
    let asked: Vec<_> = (0..3).map(|i| after_click(&told(&three, i))).collect();
    assert_eq!(asked, [Some(1), Some(2), Some(0)]);
    assert_eq!(after_click(&Told::<u32>::default()), None, "nothing to switch to");
}
