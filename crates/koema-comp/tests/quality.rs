//! "Vidro Líquido e animações": the quality levels of the effects, the
//! automatic choice by the renderer, `[effects] quality` read again on save, the Desfoque at
//! each level and the `effects` query.
//!
//! The reference image lives in `tests/images/`; see `common/reference.rs`.

mod common;

use koema_comp::{query::answer, render::BackgroundEffects, render::automatic_level};
use koema_config::koema_comp::Level;
use serde_json::{Value, json};

use common::{reference::assert_matches_reference, *};

fn effects(koema_comp: &mut Headless) -> Value {
    let reply = answer(&mut koema_comp.state, br#"{"query":"effects"}"#);
    let reply: Value = serde_json::from_slice(&reply).unwrap();
    assert_eq!(reply["error"], Value::Null, "{reply}");
    reply["ok"].clone()
}

#[test]
fn the_automatic_level_is_low_on_a_software_renderer_and_high_on_a_video_card() {
    for software in [
        "llvmpipe (LLVM 21.1.8, 256 bits)",
        "softpipe",
        "Software Rasterizer",
    ] {
        assert_eq!(automatic_level(software), Level::Low, "{software}");
    }
    for card in [
        "NVIDIA GeForce RTX 4060/PCIe/SSE2",
        // Mesa's own drivers name LLVM too
        "AMD Radeon RX 7800 XT (radeonsi, navi32, LLVM 19.1.7, DRM 3.61, 6.14.0)",
        "Mesa Intel(R) UHD Graphics 620 (KBL GT2)",
        // a virtual machine drawing on the host's card
        "virgl (NVIDIA GeForce RTX 4060/PCIe/SSE2)",
        "",
    ] {
        assert_eq!(automatic_level(card), Level::High, "{card}");
    }
}

#[test]
fn before_a_renderer_is_told_the_level_is_high_as_the_drawing_tests_expect() {
    let mut koema_comp = Headless::new();
    assert_eq!(koema_comp.state.quality, Level::High);
    assert_eq!(
        effects(&mut koema_comp),
        json!({"quality": "auto", "in_force": "high", "renderer": null})
    );
}

#[test]
fn on_the_software_renderer_auto_is_low_and_the_query_says_which_renderer() {
    let mut koema_comp = Headless::new();
    koema_comp.state.set_renderer(&mut software_renderer());
    assert_eq!(koema_comp.state.quality, Level::Low);
    let answer = effects(&mut koema_comp);
    assert_eq!(
        (&answer["quality"], &answer["in_force"]),
        (&json!("auto"), &json!("low"))
    );
    let renderer = answer["renderer"].as_str().unwrap();
    assert_eq!(automatic_level(renderer), Level::Low, "{renderer}");
}

#[test]
fn changing_the_key_while_running_changes_the_level_and_draws_again() {
    let mut koema_comp = Headless::new();
    koema_comp.state.set_renderer(&mut software_renderer());
    for (name, text, level) in [
        ("quality-high", "[effects]\nquality = \"high\"\n", "high"),
        ("quality-medium", "[effects]\nquality = \"medium\"\n", "medium"),
        // without the key, auto again: the renderer's level
        ("quality-none", "", "low"),
    ] {
        koema_comp.state.redraw_queued = false;
        koema_comp.configure(name, text);
        assert_eq!(koema_comp.state.config_errors, vec![], "{name}");
        assert_eq!(effects(&mut koema_comp)["in_force"], level, "{name}");
        assert!(
            koema_comp.state.redraw_queued,
            "{name}: the effects are drawn again"
        );
    }
    // a save that leaves the key as it was draws nothing again for it
    koema_comp.state.redraw_queued = false;
    koema_comp.configure("quality-none-again", "");
    assert!(!koema_comp.state.redraw_queued);
}

#[test]
fn a_level_a_test_sets_stays_through_a_save_that_leaves_the_key_as_it_was() {
    let mut koema_comp = Headless::new();
    koema_comp.state.quality = Level::Low;
    koema_comp.configure("quality-pinned", "[frame]\nshadow = false\n");
    assert_eq!(koema_comp.state.quality, Level::Low);
    // a save that changes the key wins over it
    koema_comp.configure("quality-pinned-then-medium", "[effects]\nquality = \"medium\"\n");
    assert_eq!(koema_comp.state.quality, Level::Medium);
}

/// 16-pixel black and white squares, large enough that one pass of the Desfoque leaves them
/// visible and more passes smooth them out.
fn squares(x: i32, y: i32) -> [u8; 4] {
    if (x / 16 + y / 16) % 2 == 0 {
        [255; 4]
    } else {
        [0, 0, 0, 255]
    }
}

/// The bottom 80 rows of the monitor: the bar's 48, blurred at `level` with strength 6, over a
/// window of squares, and 32 sharp ones above it.
fn bar_at(level: Option<Level>) -> Vec<u8> {
    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(1280, 720);
    koema_comp.place(&app, 0, 0);
    app.surface.attach(
        Some(&app.client.painted_buffer(&app.shm, 1280, 720, Some(squares))),
        0,
        0,
    );
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    let mut shell = koema_comp.connect_shell();
    let (bar, bar_effects) = open_bar_with_effects(&mut koema_comp, &mut shell);
    if let Some(level) = level {
        bar_effects.set_blur(0, 0, 1280, 48, 0, 6);
        koema_comp.state.quality = level;
    }
    bar.surface.commit();
    koema_comp.roundtrip(&mut shell);
    let image = render(&mut koema_comp, &mut BackgroundEffects::default(), &mut renderer);
    let row = OUTPUT_SIZE.0 as usize * 4;
    image[row * (OUTPUT_SIZE.1 as usize - 80)..].to_vec()
}

#[test]
fn at_the_low_level_the_desfoque_is_still_drawn_with_fewer_passes() {
    let sharp = bar_at(None);
    let [high, medium, low] = [Level::High, Level::Medium, Level::Low].map(|level| bar_at(Some(level)));
    assert_ne!(low, sharp, "at low the Desfoque is still drawn");
    assert_ne!(low, medium, "low blurs less than medium");
    assert_ne!(medium, high, "medium blurs less than high");
    // above the bar the window is the same at every level
    let above = OUTPUT_SIZE.0 as usize * 4 * 32;
    assert_eq!(low[..above], sharp[..above]);
    assert_matches_reference("blur-low", (OUTPUT_SIZE.0 as u32, 80), &low);
}
