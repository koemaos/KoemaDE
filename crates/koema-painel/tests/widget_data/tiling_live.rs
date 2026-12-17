//! The Tiling of the Área the user is on, followed from Koema Comp's channel: the state it starts
//! from and the events that change it.
use koema_painel::tiling_live::{Follow, Live};
use serde_json::json;
fn state() -> serde_json::Value {
    json!({
        "workspaces": [
            {"id": 0, "output": "DP-1", "index": 1, "shown": true, "mode": "floating", "layout": null},
            {"id": 3, "output": "DP-2", "index": 1, "shown": true, "mode": "tiling", "layout": "grid"},
        ],
        "windows": [],
        "focus": {"window": null, "workspace": 3},
    })
}
fn live(area: u64, tiling: bool, layout: Option<&str>) -> Option<Live> {
    Some(Live {
        area,
        tiling,
        layout: layout.map(str::to_owned),
    })
}
#[test]
fn the_area_in_focus_is_the_one_the_shortcuts_act_on_and_without_one_the_first_shown() {
    let mut follow = Follow::from_state(&state());
    assert_eq!(follow.live(), live(3, true, Some("grid")));
    let mut unfocused = state();
    unfocused["focus"] = json!({"window": null, "workspace": null});
    follow = Follow::from_state(&unfocused);
    assert_eq!(follow.live(), live(0, false, None));
    assert_eq!(Follow::default().live(), None);
}
#[test]
fn an_event_that_changes_the_area_in_focus_is_told_and_one_that_does_not_is_not() {
    let mut follow = Follow::from_state(&state());
    // the Tiling of the Área in focus turned off, its layout kept
    let off = json!({"version": 1, "event": "workspace",
        "workspace": {"id": 3, "output": "DP-2", "index": 1, "shown": true, "mode": "floating", "layout": "grid"}});
    assert!(follow.event(&off));
    assert_eq!(follow.live(), live(3, false, Some("grid")));
    // the same again, an Área that is not in focus, a window and a kind nobody knows: nothing
    assert!(!follow.event(&off));
    let other = json!({"version": 1, "event": "workspace",
        "workspace": {"id": 0, "output": "DP-1", "index": 1, "shown": true, "mode": "tiling", "layout": "bsp"}});
    assert!(!follow.event(&other));
    assert!(!follow.event(&json!({"version": 1, "event": "window", "window": {"id": 1}})));
    assert!(!follow.event(&json!({"version": 1, "event": "something-new"})));
    // the focus goes to the other Área: now it is the one
    assert!(follow.event(&json!({"version": 1, "event": "focus", "window": null, "workspace": 0})));
    assert_eq!(follow.live(), live(0, true, Some("bsp")));
    // a new Área, then the focus goes there, and then it is removed
    let new = json!({"version": 1, "event": "workspace",
        "workspace": {"id": 7, "output": "DP-1", "index": 2, "shown": true, "mode": "floating", "layout": null}});
    assert!(!follow.event(&new));
    assert!(follow.event(&json!({"version": 1, "event": "focus", "window": null, "workspace": 7})));
    assert_eq!(follow.live(), live(7, false, None));
    assert!(follow.event(&json!({"version": 1, "event": "workspace-removed", "id": 7})));
    // the focus names an Área that is gone: the first one shown stands in
    assert_eq!(follow.live(), live(0, true, Some("bsp")));
}
