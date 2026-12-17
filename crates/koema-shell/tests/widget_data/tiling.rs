//! What Koema Comp tells of the Tiling, kept for the Ilha's widgets.

use koema_shell::tiling::{self, AreaTiling, Control, Told, WindowTiling};

fn area(tiling: bool, layout: &str, monocle: bool) -> AreaTiling {
    AreaTiling {
        tiling,
        layout: layout.into(),
        monocle,
    }
}

fn window(floating: bool, stack: u32, index: u32, shown: bool) -> WindowTiling {
    WindowTiling {
        floating,
        stack,
        index,
        shown,
    }
}

#[test]
fn nothing_is_in_force_before_its_done_and_everything_told_since_the_last_one_is_at_once() {
    let mut told: Told<&str, u32> = Told::default();
    assert!(told.layouts().is_empty());

    told.tiling_layout("bsp".into());
    told.tiling_layout("grid".into());
    assert!(told.layouts().is_empty(), "not whole yet");
    told.tiling_layouts_done();
    assert_eq!(told.layouts(), ["bsp", "grid"]);

    told.workspace_tiling("um", area(true, "bsp", false));
    told.toplevel_tiling(1, window(false, 1, 0, false));
    told.toplevel_tiling(2, window(false, 1, 1, true));
    assert_eq!((told.area(&"um"), told.window(&1)), (None, None));
    told.tiling_done();
    assert_eq!(told.area(&"um"), Some(&area(true, "bsp", false)));
    assert_eq!(told.window(&1), Some(window(false, 1, 0, false)));
    assert_eq!(told.window(&2), Some(window(false, 1, 1, true)));

    // only what changed is told again; the rest stays
    told.workspace_tiling("um", area(true, "grid", true));
    told.toplevel_tiling(1, window(true, 0, 0, true));
    told.tiling_done();
    assert_eq!(told.area(&"um"), Some(&area(true, "grid", true)));
    assert_eq!(told.window(&1), Some(window(true, 0, 0, true)));
    assert_eq!(told.window(&2), Some(window(false, 1, 1, true)));
}

#[test]
fn an_area_removed_and_a_window_closed_are_forgotten_even_while_being_told() {
    let mut told: Told<&str, u32> = Told::default();
    told.workspace_tiling("um", area(false, "", false));
    told.toplevel_tiling(1, window(false, 0, 0, true));
    told.tiling_done();
    told.workspace_tiling("dois", area(true, "bsp", false));
    told.toplevel_tiling(2, window(false, 0, 0, true));
    told.forget_area(&"um");
    told.forget_area(&"dois");
    told.forget_window(&1);
    told.forget_window(&2);
    told.tiling_done();
    assert_eq!((told.area(&"um"), told.area(&"dois")), (None, None));
    assert_eq!((told.window(&1), told.window(&2)), (None, None));
}

/// The layout Widget shows the layout's name as the user reads it, the file's name
/// for one of `layouts/`, and nothing on an Área that floats.
#[test]
fn the_layout_widget_shows_the_name_in_portuguese_and_nothing_while_floating() {
    let shown = |area: &AreaTiling| tiling::layout_shown(Some(area));
    assert_eq!(shown(&area(true, "columns", false)).as_deref(), Some("Colunas"));
    assert_eq!(
        shown(&area(true, "ultrawide_vertical_stack", false)).as_deref(),
        Some("Pilha para ultrawide")
    );
    assert_eq!(shown(&area(true, "leitura", false)).as_deref(), Some("leitura"));
    assert_eq!(shown(&area(false, "columns", false)), None);
    assert_eq!(tiling::layout_shown(None), None);
}

/// A click, a right click and the wheel go round the list Koema Comp told.
#[test]
fn the_layout_after_a_step_goes_round_the_list() {
    let layouts: Vec<String> = ["bsp", "columns", "leitura"].map(String::from).into();
    let after = |current, steps| tiling::layout_after(&layouts, current, steps);
    assert_eq!(after("bsp", 1), Some("columns"));
    assert_eq!(after("leitura", 1), Some("bsp"));
    assert_eq!(after("bsp", -1), Some("leitura"));
    assert_eq!(after("columns", -2), Some("leitura"));
    // a whole turn asks for nothing, and a layout not in the list goes to the first
    assert_eq!(after("columns", 3), None);
    assert_eq!(after("gone", 0), Some("bsp"));
    assert_eq!(tiling::layout_after(&[], "bsp", 1), None);
    assert_eq!(tiling::layout_after(&layouts[..1], "bsp", 1), None);
}

/// The Pilha Widget shows the Pilha of the active window, in its order, among the
/// windows of its own Área: another Área's Pilha may have the same number.
#[test]
fn the_stack_widget_shows_the_active_windows_pilha_of_its_own_area() {
    let mut told: Told<&str, u32> = Told::default();
    told.toplevel_tiling(1, window(false, 1, 1, true));
    told.toplevel_tiling(2, window(false, 1, 0, false));
    told.toplevel_tiling(3, window(false, 0, 0, true));
    // on another Área, with the same number
    told.toplevel_tiling(4, window(false, 1, 0, true));
    told.toplevel_tiling(5, window(false, 1, 1, false));
    // alone in its Pilha, as far as the list goes
    told.toplevel_tiling(6, window(false, 2, 0, true));
    told.tiling_done();

    let here = [1, 2, 3, 6];
    assert_eq!(tiling::stack(&told, &1, &here), [(2, false), (1, true)]);
    assert_eq!(tiling::stack(&told, &2, &here), [(2, false), (1, true)]);
    assert_eq!(tiling::stack(&told, &4, &[4, 5]), [(4, true), (5, false)]);
    // in no Pilha, alone in one, and one Koema Comp told nothing of
    assert_eq!(tiling::stack(&told, &3, &here), []);
    assert_eq!(tiling::stack(&told, &6, &here), []);
    assert_eq!(tiling::stack(&told, &9, &here), []);
}

/// The control shows each state, and what does not apply is not to be pressed.
#[test]
fn the_control_shows_each_state_and_what_does_not_apply_is_not_pressed() {
    let control = |tiling, monocle, floating| Control {
        tiling,
        monocle,
        floating,
    };
    assert_eq!(tiling::control(None, Some(window(false, 0, 0, true))), None);
    let tiled = area(true, "bsp", true);
    assert_eq!(
        tiling::control(Some(&tiled), Some(window(true, 0, 0, true))),
        Some(control(true, Some(true), Some(true)))
    );
    // no active window on the monitor
    assert_eq!(
        tiling::control(Some(&tiled), None),
        Some(control(true, Some(true), None))
    );
    // an Área that floats: only the Tiling itself
    assert_eq!(
        tiling::control(Some(&area(false, "bsp", false)), Some(window(true, 0, 0, true))),
        Some(control(false, None, None))
    );
}
