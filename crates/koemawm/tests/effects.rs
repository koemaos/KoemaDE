//! "koemaWM sem tela": the Protocolo Koema, the Desfoque asked for by the Koema Shell.

mod common;

use koema_protocol::client::{koema_effects_manager_v1, koema_surface_effects_v1};
use koemawm::{blur::Refraction, effects::Glass};
use wayland_client::{WEnum, protocol::wl_shm};

use common::*;

const KOEMA_EFFECTS: &str = "koema_effects_manager_v1";

#[test]
fn blur_asked_by_the_shell_is_recorded_for_its_surface_with_the_next_commit() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();
    let (bar, effects) = open_bar_with_effects(&mut koemawm, &mut shell);

    effects.set_blur(0, 0, 1280, 48, 12, 3);
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        blur_of(&koemawm, &shell, &bar.surface),
        None,
        "not before the commit"
    );

    bar.surface.commit();
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        blur_of(&koemawm, &shell, &bar.surface),
        blur(0, 0, 1280, 48, 12, 3)
    );
}

#[test]
fn the_shell_can_change_and_remove_the_blur() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();
    let (bar, effects) = open_bar_with_effects(&mut koemawm, &mut shell);
    let commit = |koemawm: &mut Headless, shell: &mut TestClient| {
        bar.surface.commit();
        koemawm.roundtrip(shell);
        blur_of(koemawm, shell, &bar.surface)
    };

    effects.set_blur(0, 0, 1280, 48, 0, 3);
    assert_eq!(commit(&mut koemawm, &mut shell), blur(0, 0, 1280, 48, 0, 3));
    effects.set_blur(100, 0, 200, 48, 8, 6);
    assert_eq!(
        commit(&mut koemawm, &mut shell),
        blur(100, 0, 200, 48, 8, 6),
        "replaced"
    );
    effects.unset_blur();
    assert_eq!(commit(&mut koemawm, &mut shell), None, "removed");

    effects.set_blur(0, 0, 1280, 48, 0, 3);
    assert_eq!(commit(&mut koemawm, &mut shell), blur(0, 0, 1280, 48, 0, 3));
    effects.destroy();
    assert_eq!(
        commit(&mut koemawm, &mut shell),
        None,
        "destroying the object removes it"
    );

    let manager: koema_effects_manager_v1::KoemaEffectsManagerV1 = shell.bind(1);
    let again = manager.get_surface_effects(&bar.surface, &shell.qh, ());
    again.set_blur(0, 0, 1280, 48, 0, 2);
    assert_eq!(
        commit(&mut koemawm, &mut shell),
        blur(0, 0, 1280, 48, 0, 2),
        "a new object can be made after the old one is destroyed"
    );
}

#[test]
fn the_blur_follows_the_surface_size() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();
    let (bar, effects) = open_bar_with_effects(&mut koemawm, &mut shell);
    let shm: wl_shm::WlShm = shell.bind(1);
    effects.set_blur(0, 0, 1280, 48, 0, 3);
    bar.surface.commit();
    koemawm.roundtrip(&mut shell);

    let resize = |koemawm: &mut Headless, shell: &mut TestClient, width: i32, blur_too: bool| {
        let output = koemawm.output.clone();
        koemawm.state.resize_output(&output, (width, 720).into());
        koemawm.roundtrip(shell);
        let (serial, width, height) = *shell.events.layer_configures.last().unwrap();
        bar.layer.ack_configure(serial);
        bar.surface
            .attach(Some(&shell.shm_buffer(&shm, width as i32, height as i32)), 0, 0);
        if blur_too {
            effects.set_blur(0, 0, width as i32, height as i32, 0, 3);
        }
        bar.surface.commit();
        koemawm.roundtrip(shell);
        blur_of(koemawm, shell, &bar.surface)
    };

    assert_eq!(
        resize(&mut koemawm, &mut shell, 1000, false),
        blur(0, 0, 1000, 48, 0, 3),
        "a smaller surface cuts the region, even before the client asks again"
    );
    assert_eq!(
        resize(&mut koemawm, &mut shell, 1600, true),
        blur(0, 0, 1600, 48, 0, 3),
        "a region sent with the new buffer applies together with it"
    );
}

#[test]
fn a_second_effects_object_for_one_surface_is_a_protocol_error() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();
    let (bar, _effects) = open_bar_with_effects(&mut koemawm, &mut shell);
    let manager: koema_effects_manager_v1::KoemaEffectsManagerV1 = shell.bind(1);

    manager.get_surface_effects(&bar.surface, &shell.qh, ());
    shell.conn.flush().unwrap();
    koemawm.dispatch();
    let _ = shell.queue.prepare_read().map(|guard| guard.read());

    let error = shell.conn.protocol_error().expect("a protocol error");
    assert_eq!(
        (error.object_interface.as_str(), error.code),
        (
            KOEMA_EFFECTS,
            koema_effects_manager_v1::Error::EffectsExist as u32
        )
    );
}

#[test]
fn an_empty_blur_region_is_a_protocol_error() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();
    let (_bar, effects) = open_bar_with_effects(&mut koemawm, &mut shell);

    effects.set_blur(0, 0, 0, 48, 0, 3);
    shell.conn.flush().unwrap();
    koemawm.dispatch();
    let _ = shell.queue.prepare_read().map(|guard| guard.read());

    let error = shell.conn.protocol_error().expect("a protocol error");
    assert_eq!(
        (error.object_interface.as_str(), error.code),
        (
            "koema_surface_effects_v1",
            koema_surface_effects_v1::Error::InvalidRegion as u32
        )
    );
}

#[test]
fn a_restarted_shell_can_ask_for_the_blur_again() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();
    let (bar, effects) = open_bar_with_effects(&mut koemawm, &mut shell);
    effects.set_blur(0, 0, 1280, 48, 0, 3);
    bar.surface.commit();
    koemawm.roundtrip(&mut shell);

    drop(shell); // the shell dies: its socket closes
    koemawm.dispatch();
    let mut restarted = koemawm.connect_shell();
    let (bar, effects) = open_bar_with_effects(&mut koemawm, &mut restarted);
    effects.set_blur(0, 0, 1280, 48, 0, 3);
    bar.surface.commit();
    koemawm.roundtrip(&mut restarted);

    assert_eq!(
        blur_of(&koemawm, &restarted, &bar.surface),
        blur(0, 0, 1280, 48, 0, 3)
    );
}

#[test]
fn the_koema_shell_is_offered_the_koema_protocol_with_blur_supported() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();

    assert!(shell.global_names().contains(&KOEMA_EFFECTS));
    let _effects: koema_effects_manager_v1::KoemaEffectsManagerV1 = shell.bind(1);
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        shell.events.supported_effects,
        vec![WEnum::Value(koema_effects_manager_v1::Effect::Blur)]
    );
}

#[test]
fn liquid_glass_is_announced_only_at_version_2_and_a_version_1_client_keeps_the_blur() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();
    let _effects: koema_effects_manager_v1::KoemaEffectsManagerV1 = shell.bind(2);
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        shell.events.supported_effects,
        vec![
            WEnum::Value(koema_effects_manager_v1::Effect::Blur),
            WEnum::Value(koema_effects_manager_v1::Effect::LiquidGlass)
        ]
    );

    let mut old = koemawm.connect_shell();
    let bar = open_bar(&mut koemawm, &mut old);
    let manager: koema_effects_manager_v1::KoemaEffectsManagerV1 = old.bind(1);
    let effects = manager.get_surface_effects(&bar.surface, &old.qh, ());
    koemawm.roundtrip(&mut old);
    assert_eq!(
        old.events.supported_effects,
        vec![WEnum::Value(koema_effects_manager_v1::Effect::Blur)]
    );
    effects.set_blur(0, 0, 1280, 48, 12, 3);
    bar.surface.commit();
    koemawm.roundtrip(&mut old);
    assert_eq!(blur_of(&koemawm, &old, &bar.surface), blur(0, 0, 1280, 48, 12, 3));
    assert_eq!(glass_of(&koemawm, &old, &bar.surface), None);
}

/// Every parameter different, so a swapped pair shows.
fn ask_for_glass(effects: &koema_surface_effects_v1::KoemaSurfaceEffectsV1) {
    effects.set_liquid_glass(
        10, 4, 600, 40, 16, 2, 750, 12, 400, 3, 0xffffffc0, 300, 18, 0x00000080,
    );
}

fn the_glass_asked() -> Glass {
    Glass {
        refraction: Refraction {
            width: 12,
            intensity: 750,
        },
        rim: 400,
        rim_width: 3,
        rim_color: 0xffffffc0,
        shadow: 300,
        shadow_size: 18,
        shadow_color: 0x00000080,
    }
}

#[test]
fn liquid_glass_is_recorded_with_all_its_parameters_with_the_next_commit() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();
    let (bar, effects) = open_bar_with_effects(&mut koemawm, &mut shell);

    ask_for_glass(&effects);
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        glass_of(&koemawm, &shell, &bar.surface),
        None,
        "not before the commit"
    );

    bar.surface.commit();
    koemawm.roundtrip(&mut shell);
    assert_eq!(glass_of(&koemawm, &shell, &bar.surface), Some(the_glass_asked()));
    assert_eq!(
        blur_of(&koemawm, &shell, &bar.surface),
        blur(10, 4, 600, 40, 16, 2),
        "the region, its corners and the Desfoque under the glass"
    );
}

#[test]
fn a_surface_has_one_effect_and_the_last_request_wins() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();
    let (bar, effects) = open_bar_with_effects(&mut koemawm, &mut shell);
    let commit = |koemawm: &mut Headless, shell: &mut TestClient| {
        bar.surface.commit();
        koemawm.roundtrip(shell);
        (
            blur_of(koemawm, shell, &bar.surface),
            glass_of(koemawm, shell, &bar.surface),
        )
    };

    effects.set_blur(0, 0, 1280, 48, 0, 3);
    ask_for_glass(&effects);
    assert_eq!(
        commit(&mut koemawm, &mut shell),
        (blur(10, 4, 600, 40, 16, 2), Some(the_glass_asked())),
        "the glass replaces the blur"
    );
    effects.set_blur(0, 0, 1280, 48, 0, 3);
    assert_eq!(
        commit(&mut koemawm, &mut shell),
        (blur(0, 0, 1280, 48, 0, 3), None),
        "the blur replaces the glass"
    );
    effects.unset_liquid_glass();
    assert_eq!(
        commit(&mut koemawm, &mut shell),
        (blur(0, 0, 1280, 48, 0, 3), None),
        "unset_liquid_glass leaves a blur alone"
    );
    ask_for_glass(&effects);
    effects.unset_blur();
    assert_eq!(
        commit(&mut koemawm, &mut shell),
        (blur(10, 4, 600, 40, 16, 2), Some(the_glass_asked())),
        "unset_blur leaves the glass alone"
    );
    effects.unset_liquid_glass();
    assert_eq!(commit(&mut koemawm, &mut shell), (None, None), "removed");
    ask_for_glass(&effects);
    effects.destroy();
    assert_eq!(
        commit(&mut koemawm, &mut shell),
        (None, None),
        "destroying the object removes it"
    );
}

#[test]
fn an_empty_glass_region_is_a_protocol_error() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();
    let (_bar, effects) = open_bar_with_effects(&mut koemawm, &mut shell);

    effects.set_liquid_glass(0, 0, 600, -1, 16, 2, 750, 12, 0, 0, 0, 0, 0, 0);
    shell.conn.flush().unwrap();
    koemawm.dispatch();
    let _ = shell.queue.prepare_read().map(|guard| guard.read());

    let error = shell.conn.protocol_error().expect("a protocol error");
    assert_eq!(
        (error.object_interface.as_str(), error.code),
        (
            "koema_surface_effects_v1",
            koema_surface_effects_v1::Error::InvalidRegion as u32
        )
    );
}

#[test]
fn another_client_is_not_offered_the_koema_protocol_and_keeps_working() {
    let mut koemawm = Headless::new();
    let mut app = koemawm.open_app(200, 100);

    assert!(!app.client.global_names().contains(&KOEMA_EFFECTS));
    koemawm.type_key(KEY_A);
    koemawm.sync(&mut [&mut app]);
    assert_eq!(app.client.events.keys, vec![KEY_A], "the app works as before");
}

#[test]
fn a_client_binding_the_hidden_global_blindly_is_disconnected_alone() {
    let mut koemawm = Headless::new();
    let mut shell = koemawm.connect_shell();
    let app = koemawm.open_app(200, 100);
    let name = shell
        .events
        .globals
        .iter()
        .find(|g| g.1 == KOEMA_EFFECTS)
        .unwrap()
        .0;

    app.client
        .registry
        .bind::<koema_effects_manager_v1::KoemaEffectsManagerV1, _, _>(name, 1, &app.client.qh, ());
    app.client.conn.flush().unwrap();
    koemawm.dispatch();
    // wl_display.error invalid_object, which libwayland reports as EINVAL, not as a protocol error
    let read = app.client.queue.prepare_read().map(|guard| guard.read());
    assert!(
        matches!(read, Some(Err(_))),
        "the bind is refused and the connection ends: {read:?}"
    );
    let _effects: koema_effects_manager_v1::KoemaEffectsManagerV1 = shell.bind(1);
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        shell.events.supported_effects.len(),
        1,
        "koemaWM goes on serving others"
    );
}
