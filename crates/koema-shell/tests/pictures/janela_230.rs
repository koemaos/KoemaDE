//! Where the title bar of a window is against the Ilha, for each way a window gets its
//! place: a tall window that opens floating (with the Ilha there before it, and with the
//! Ilha coming after it), one the person maximises and restores, windows in each Tiling layout,
//! one dragged to the top edge, one in tela cheia, and the Ilha with two bars. Pictures are
//! `230-<case>.png`; each case prints a line `CASE` with the Ilha and the windows as Koema Comp has
//! them (`x,y,w,h` on the monitor), and `KOEMA_CASE` names the cases to take (comma between).

use super::*;
use crate::{camera::Camera, factory_ilha::Factory};

const SIZE: (i32, i32) = (1280, 800);
/// What a terminal asks for: nearly the height of the monitor.
const TALL: (i32, i32) = (760, 740);
const LAYOUTS: [&str; 7] = [
    "bsp",
    "columns",
    "rows",
    "vertical_stack",
    "horizontal_stack",
    "ultrawide_vertical_stack",
    "grid",
];
const TWO_BARS: &str = "[[bar]]\nname = \"main\"\nleft = [\"clock\"]\nright = [\"notifications\"]\n\n\
                        [[bar]]\nname = \"second\"\nleft = [\"workspaces\", \"tiling\"]\n";

fn wanted(case: &str) -> bool {
    std::env::var("KOEMA_CASE")
        .ok()
        .is_none_or(|cases| cases.split(',').any(|wanted| wanted == case))
}

fn geometry(rectangle: Rectangle<i32, Logical>) -> String {
    format!(
        "{},{},{},{}",
        rectangle.loc.x, rectangle.loc.y, rectangle.size.w, rectangle.size.h
    )
}

/// The Ilha's bars and the windows, printed, and the picture of the monitor.
fn record(f: &mut Factory, camera: &mut Camera, case: &str) {
    f.koema_comp.idle(&mut f.shell);
    let output = f.koema_comp.outputs[0].clone();
    camera.take(&mut f.koema_comp.state, &output, &format!("230-{case}"));
    let bars: Vec<String> = f
        .koema_comp
        .islands_each(&f.shell, &[f.koema_comp.bars_count(&f.shell)])
        .map(|bars| bars[0].iter().map(|bar| geometry(bar.geometry)).collect())
        .unwrap_or_default();
    let area = geometry(f.koema_comp.state.usable_area(&output));
    let windows: Vec<String> = f
        .koema_comp
        .state
        .space
        .elements()
        .filter_map(|window| f.koema_comp.state.space.element_geometry(window))
        .map(geometry)
        .collect();
    eprintln!("CASE {case} ilha={bars:?} usable={area} windows={windows:?}");
}

impl KoemaComp {
    /// How many bars of the Ilha are on the first monitor.
    fn bars_count(&self, shell: &ShellSupervisor) -> usize {
        (0..4)
            .find(|count| self.islands_each(shell, &[*count]).is_some())
            .unwrap_or(0)
    }
}

/// The windows closed: their apps are gone.
fn close_all(f: &mut Factory, windows: Vec<TestWindow>) {
    drop(windows);
    f.koema_comp.run_until(&mut f.shell, "no window", |k, _| {
        k.state.space.elements().next().is_none().then_some(())
    });
    f.koema_comp.idle(&mut f.shell);
}

fn open(f: &mut Factory, title: &str, size: (i32, i32)) -> TestWindow {
    let mut window = TestWindow::open_framed(
        &mut f.koema_comp,
        &mut f.shell,
        "org.example.Terminal",
        title,
        size,
    );
    // the app draws what Koema Comp asked, twice: the first asks for the area, the second settles
    for _ in 0..2 {
        window.fit(&mut f.koema_comp, &mut f.shell, [0x40, 0x30, 0x30, 0xff]);
    }
    window
}

/// The Ilha as the file says; the shell makes the bars anew.
fn ilha(f: &mut Factory, toml: Option<&str>, bars: usize) {
    let file = f.config.join("island.toml");
    match toml {
        Some(toml) => std::fs::write(&file, toml).unwrap(),
        None => std::fs::remove_file(&file).unwrap(),
    }
    f.koema_comp
        .run_until(&mut f.shell, "the bars of the Ilha", |k, s| {
            k.islands(s, bars).map(drop)
        });
    f.koema_comp.idle(&mut f.shell);
}

#[test]
#[ignore]
fn pictures_of_where_the_title_bar_of_a_window_is_against_the_ilha() {
    let Some(mut camera) = Camera::new() else { return };
    let mut f = Factory::start("fotos-janela-230", SIZE, None);
    f.koema_comp.run_until(&mut f.shell, "the wallpaper", |k, s| {
        k.wallpapers_over(s, &[SIZE])
    });
    f.koema_comp.idle(&mut f.shell);

    // a: a tall floating window opens, the Ilha there before it
    if wanted("a-abre") {
        let window = open(&mut f, "Terminal", TALL);
        record(&mut f, &mut camera, "a-abre");
        close_all(&mut f, vec![window]);
    }
    // a2: the same, but the window comes before the Ilha does (a session that starts its apps
    // as the shell comes up)
    if wanted("a-antes-da-ilha") || wanted("d-restaurada") {
        ilha(&mut f, Some("bar = []\n"), 0);
        let mut window = open(&mut f, "Terminal", TALL);
        ilha(&mut f, None, 1);
        // the app answers what Koema Comp asked of it since, if it asked anything
        for _ in 0..2 {
            window.fit(&mut f.koema_comp, &mut f.shell, [0x40, 0x30, 0x30, 0xff]);
        }
        record(&mut f, &mut camera, "a-antes-da-ilha");
        if wanted("d-restaurada") {
            // maximised, then restored: back to where it was
            asked(&mut f.koema_comp, r#"{"command":"maximize-window"}"#);
            f.koema_comp.idle(&mut f.shell);
            asked(&mut f.koema_comp, r#"{"command":"restore-window"}"#);
            f.koema_comp.idle(&mut f.shell);
            for _ in 0..2 {
                window.fit(&mut f.koema_comp, &mut f.shell, [0x40, 0x30, 0x30, 0xff]);
            }
            record(&mut f, &mut camera, "d-restaurada");
            close_all(&mut f, vec![window]);
        } else {
            close_all(&mut f, vec![window]);
        }
    }
    // b: maximised
    if wanted("b-maximizada") {
        let mut window = open(&mut f, "Terminal", TALL);
        asked(&mut f.koema_comp, r#"{"command":"maximize-window"}"#);
        window.fit(&mut f.koema_comp, &mut f.shell, [0x40, 0x30, 0x30, 0xff]);
        window.fit(&mut f.koema_comp, &mut f.shell, [0x40, 0x30, 0x30, 0xff]);
        record(&mut f, &mut camera, "b-maximizada");
        close_all(&mut f, vec![window]);
    }
    // c: the windows of each layout of the Tiling
    for layout in LAYOUTS {
        let case = format!("c-{}", layout.replace('_', "-"));
        if !wanted(&case) && !wanted("c") {
            continue;
        }
        let mut windows: Vec<TestWindow> = ["Um", "Dois", "Três"]
            .into_iter()
            .map(|title| open(&mut f, title, (400, 300)))
            .collect();
        asked(&mut f.koema_comp, r#"{"command":"set-tiling","on":true}"#);
        asked(
            &mut f.koema_comp,
            &format!(r#"{{"command":"set-tiling-layout","layout":"{layout}"}}"#),
        );
        for _ in 0..2 {
            for window in &mut windows {
                window.fit(&mut f.koema_comp, &mut f.shell, [0x40, 0x30, 0x30, 0xff]);
            }
        }
        record(&mut f, &mut camera, &case);
        asked(&mut f.koema_comp, r#"{"command":"set-tiling","on":false}"#);
        close_all(&mut f, windows);
    }
    // d: the person drags a small window by its title bar up past the top edge
    if wanted("d-arrastada") {
        // not fitted: the size it opens with is the one it keeps
        let window = TestWindow::open_framed(
            &mut f.koema_comp,
            &mut f.shell,
            "org.example.Terminal",
            "Janela",
            (500, 300),
        );
        f.koema_comp.idle(&mut f.shell);
        let at = f
            .koema_comp
            .state
            .space
            .element_geometry(f.koema_comp.state.space.elements().next().unwrap())
            .unwrap();
        let grip = (f64::from(at.loc.x + 200), f64::from(at.loc.y + 14));
        let time = f.koema_comp.time();
        f.koema_comp.state.pointer_motion(grip.into(), time);
        f.koema_comp
            .state
            .pointer_button(BTN_LEFT, ButtonState::Pressed, time);
        for step in 1..=20 {
            let time = f.koema_comp.time();
            let to = (grip.0, grip.1 - f64::from(step) * 30.0);
            f.koema_comp.state.pointer_motion(to.into(), time);
            f.koema_comp.idle(&mut f.shell);
        }
        let time = f.koema_comp.time();
        f.koema_comp
            .state
            .pointer_button(BTN_LEFT, ButtonState::Released, time);
        record(&mut f, &mut camera, "d-arrastada");
        close_all(&mut f, vec![window]);
    }
    // e: tela cheia
    if wanted("e-tela-cheia") {
        let mut window = open(&mut f, "Terminal", TALL);
        window.toplevel.set_fullscreen(None);
        window.fit(&mut f.koema_comp, &mut f.shell, [0x40, 0x30, 0x30, 0xff]);
        window.fit(&mut f.koema_comp, &mut f.shell, [0x40, 0x30, 0x30, 0xff]);
        record(&mut f, &mut camera, "e-tela-cheia");
        close_all(&mut f, vec![window]);
    }
    // f: the Ilha with two bars
    if wanted("f-duas-barras") {
        ilha(&mut f, Some(TWO_BARS), 2);
        let window = open(&mut f, "Terminal", TALL);
        record(&mut f, &mut camera, "f-duas-barras");
        close_all(&mut f, vec![window]);
    }
}
