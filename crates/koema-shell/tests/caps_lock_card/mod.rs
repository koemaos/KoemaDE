//! The card that says Caps Lock turned on or off, against Koema Comp and the real shell: it comes
//! out under the Ilha (at the bottom of a monitor with none), takes no click, goes by itself,
//! is replaced and not piled up by the next change, and is not told when the shell starts with
//! the lock already on.
use super::*;

/// The card that says a change.
const CARD: &str = "Indicador do Caps Lock";
const KEY_CAPSLOCK: u32 = 58;

/// Where the card is on the monitor, if one is, and how many cards there are.
fn cards(koema_comp: &KoemaComp) -> Vec<smithay::utils::Rectangle<i32, smithay::utils::Logical>> {
    let map = layer_map_for_output(&koema_comp.outputs[0]);
    map.layers()
        .filter(|layer| layer.namespace() == "koema-osd")
        .filter_map(|layer| map.layer_geometry(layer))
        .collect()
}

#[test]
fn caps_lock_turning_on_or_off_is_said_by_a_card_under_the_ilha() {
    let runtime_dir = runtime_dir("aviso-caps-lock");
    pin(&runtime_dir, &[]);
    // the card stays long enough to be read from the screen, whatever the load of the machine
    std::fs::write(runtime_dir.join("tiling-card-ms"), "4000").unwrap();
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\n",
    );
    let seen = Seen::start("shell-aviso-caps-lock");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    // already on when the shell starts, as after a login with the key pressed
    koema_comp.type_key(KEY_CAPSLOCK);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.until_screen(&mut shell, &seen, "the Ilha", |_, screen| {
        (!island_window(screen, "main", "headless-1").nodes().is_empty()).then_some(())
    });
    koema_comp.idle(&mut shell);
    let screen = koema_comp.read_screen(&mut shell, &seen);
    assert!(
        screen.window(CARD).nodes().is_empty() && cards(&koema_comp).is_empty(),
        "nothing to say for what it was told at the start: {}",
        screen.window(CARD).dump()
    );

    // off, by the key: said, under the Ilha, taking no click
    koema_comp.type_key(KEY_CAPSLOCK);
    let takes_no_click = |koema_comp: &KoemaComp| {
        let map = layer_map_for_output(&koema_comp.outputs[0]);
        let layers: Vec<_> = map.layers().filter(|l| l.namespace() == "koema-osd").collect();
        layers.iter().any(|layer| {
            with_states(layer.wl_surface(), |states| {
                let mut attributes = states.cached_state.get::<SurfaceAttributes>();
                attributes.current().input_region.clone()
            })
            .is_some_and(|region| region.rects.is_empty())
        })
    };
    koema_comp.until_screen(&mut shell, &seen, "the card, off", |k, screen| {
        (screen.window(CARD).says("Caps Lock desligado") && takes_no_click(k)).then_some(())
    });
    // it is born from the Ilha, as an Aviso is: Koema Comp was told where from
    let born_from_the_ilha = {
        let map = layer_map_for_output(&koema_comp.outputs[0]);
        let layer = map
            .layers()
            .find(|l| l.namespace() == "koema-osd")
            .expect("the card");
        koema_comp.state.panel_origin(layer.wl_surface()).is_some()
    };
    assert!(born_from_the_ilha, "Koema Comp was told the card's origin");
    let at = cards(&koema_comp);
    assert_eq!(at.len(), 1, "{at:?}");
    assert!(at[0].loc.y < 200, "under the Ilha, at the top: {at:?}");
    assert!(at[0].loc.y >= 8 + 20, "and not over it: {at:?}");

    // on and off again at once: the same card says the last, none piled up
    koema_comp.type_key(KEY_CAPSLOCK);
    koema_comp.idle(&mut shell);
    koema_comp.type_key(KEY_CAPSLOCK);
    koema_comp.until_screen(&mut shell, &seen, "the card, off again", |_, screen| {
        screen.window(CARD).says("Caps Lock desligado").then_some(())
    });
    assert_eq!(cards(&koema_comp).len(), 1, "no second card");
    koema_comp.type_key(KEY_CAPSLOCK);
    koema_comp.until_screen(&mut shell, &seen, "the card, on", |_, screen| {
        screen.window(CARD).says("Caps Lock ligado").then_some(())
    });
    assert_eq!(cards(&koema_comp).len(), 1, "no second card");

    // and it goes by itself
    koema_comp.until_screen(&mut shell, &seen, "the card gone", |_, screen| {
        screen.window(CARD).nodes().is_empty().then_some(())
    });
}

#[test]
fn with_no_ilha_on_the_monitor_the_card_is_at_the_bottom_as_the_other_cards_are() {
    let runtime_dir = runtime_dir("aviso-caps-lock-sem-ilha");
    pin(&runtime_dir, &[]);
    std::fs::write(runtime_dir.join("tiling-card-ms"), "4000").unwrap();
    island(&runtime_dir, "bar = []\n");
    let seen = Seen::start("shell-aviso-caps-lock-sem-ilha");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.until_screen(&mut shell, &seen, "the Barra de Tarefas", |_, screen| {
        (!screen
            .window("Barra de Tarefas do monitor headless-1")
            .nodes()
            .is_empty())
        .then_some(())
    });
    koema_comp.idle(&mut shell);
    koema_comp.type_key(KEY_CAPSLOCK);
    koema_comp.until_screen(&mut shell, &seen, "the card", |_, screen| {
        screen.window(CARD).says("Caps Lock ligado").then_some(())
    });
    let at = cards(&koema_comp);
    assert_eq!(at.len(), 1, "{at:?}");
    assert!(at[0].loc.y > 360, "at the bottom: {at:?}");
}

/// With a window in tela cheia in front nothing is said, now or later: the change made there is
/// not told when the window goes, and the next one is.
#[test]
fn in_tela_cheia_a_change_of_caps_lock_is_not_said_and_not_said_later() {
    let runtime_dir = runtime_dir("aviso-caps-lock-tela-cheia");
    pin(&runtime_dir, &[]);
    std::fs::write(runtime_dir.join("tiling-card-ms"), "4000").unwrap();
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\n",
    );
    let seen = Seen::start("shell-aviso-caps-lock-tela-cheia");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", (1280, 720));
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.until_screen(&mut shell, &seen, "the Ilha", |_, screen| {
        (!island_window(screen, "main", "headless-1").nodes().is_empty()).then_some(())
    });
    let mut app = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.Jogo", "Jogo");
    app.toplevel.set_fullscreen(None);
    app.sync(&mut koema_comp, &mut shell);
    // the shell has the window listed as in tela cheia in front
    koema_comp.idle(&mut shell);
    koema_comp.type_key(KEY_CAPSLOCK);
    koema_comp.idle(&mut shell);
    assert!(cards(&koema_comp).is_empty(), "nothing in tela cheia");
    app.toplevel.unset_fullscreen();
    app.sync(&mut koema_comp, &mut shell);
    koema_comp.idle(&mut shell);
    assert!(
        cards(&koema_comp).is_empty(),
        "what was done in tela cheia is not said later"
    );
    koema_comp.type_key(KEY_CAPSLOCK);
    koema_comp.until_screen(&mut shell, &seen, "the next change", |_, screen| {
        screen.window(CARD).says("Caps Lock desligado").then_some(())
    });
}
