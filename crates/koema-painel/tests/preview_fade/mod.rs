//! The preview of the Ilha, on the Ilha page, shows at rest that it scrolls: a fade at the edge
//! where its Ilha is cut, as the volume Painel of the Shell does for its list, and only at the edge
//! with something beyond it.
use super::*;

use koema_config::appearance::ColorScheme;
use smithay::utils::{Logical, Rectangle};

impl KoemaComp {
    /// The wheel's sideways `notches` notches over the preview of the Ilha: right (positive) or
    /// left.
    fn scroll_the_preview(&mut self, painel: &mut Painel, seen: &Seen, notches: i32) {
        use smithay::{
            backend::input::{Axis, AxisSource},
            input::pointer::AxisFrame,
        };
        let page = self.read(painel, seen);
        let at = self.spot(seen, &page, "group", "Prévia da Ilha", (0.5, 0.5));
        let time = self.time();
        self.state.pointer_motion(at.into(), time);
        for _ in 0..notches.abs() {
            let time = self.time();
            let frame = (AxisFrame::new(time).source(AxisSource::Wheel))
                .value(Axis::Horizontal, f64::from(notches.signum()) * 15.0)
                .v120(Axis::Horizontal, notches.signum() * 120);
            self.state.pointer_axis(frame);
            self.wait(painel, Duration::from_millis(30));
        }
        self.wait(painel, Duration::from_millis(500));
    }
}

/// A frame of the monitor, read as the preview's stage and its Ilha show in it.
struct Frame {
    rgba: Vec<u8>,
    width: usize,
    /// The stage's colour: the papel de parede of the Tema's scheme.
    stage: [u8; 3],
}

impl Frame {
    fn pixel(&self, x: i32, y: i32) -> [u8; 3] {
        let at = (y as usize * self.width + x as usize) * 4;
        [self.rgba[at], self.rgba[at + 1], self.rgba[at + 2]]
    }

    /// How far the pixel is from the stage's colour: the most any channel differs.
    fn away(&self, x: i32, y: i32) -> i32 {
        let pixel = self.pixel(x, y);
        (0..3)
            .map(|c| i32::from(pixel[c].abs_diff(self.stage[c])))
            .max()
            .unwrap()
    }

    /// The most `away` is in the columns `x - 1` to `x + 1` of the row `y`: a line's anti-aliasing
    /// is no matter.
    fn line(&self, x: i32, y: i32) -> i32 {
        (x - 1..=x + 1).map(|x| self.away(x, y)).max().unwrap()
    }
}

/// What the preview shows of the cut: the strength of the Ilha's top line (its distance from the
/// stage's colour) at 60 px from the stage's right edge, at 3 px from each edge, and at the Ilha's
/// own ends (the vertical of its line, at mid-height), where there is one in view: `None` if not.
struct Cut {
    middle: i32,
    left_edge: i32,
    right_edge: i32,
    left_end: Option<i32>,
    right_end: Option<i32>,
}

fn read_the_cut(frame: &Frame, window: Rectangle<i32, Logical>) -> Cut {
    // the stage: the box of the pixels of its own colour (a margin of it is all round the Ilha)
    let near = |x: i32, y: i32| frame.away(x, y) <= 2;
    let (mut left, mut right, mut top, mut bottom) = (i32::MAX, 0, i32::MAX, 0);
    for y in window.loc.y + 40..window.loc.y + window.size.h {
        for x in window.loc.x + 300..window.loc.x + window.size.w - 4 {
            if near(x, y) {
                (left, right) = (left.min(x), right.max(x));
                (top, bottom) = (top.min(y), bottom.max(y));
            }
        }
    }
    assert!(
        right - left > 400 && bottom - top > 40,
        "the stage: {left},{top} to {right},{bottom}"
    );
    // the Ilha's top and bottom lines: the first and the last row that is mostly a line
    let strong = |y: i32| {
        ((left + 40)..(right - 40))
            .filter(|&x| frame.away(x, y) > 40)
            .count() as i32
    };
    let width = right - left - 80;
    let rows: Vec<i32> = (top..=bottom).filter(|&y| strong(y) > width / 2).collect();
    let (top_line, bottom_line) = (*rows.first().expect("the Ilha's top line"), *rows.last().unwrap());
    assert!(bottom_line - top_line > 20, "the Ilha's lines at {rows:?}");
    let mid = (top_line + bottom_line) / 2;
    let middle = frame.line((left + right) / 2, top_line);
    // the vertical of the line at an end: the first or last strong pixel of the row at mid-height
    let end_of = |range: Vec<i32>| range.into_iter().find(|&x| frame.away(x, mid) > 40);
    let left_end =
        end_of((left..left + 40).collect()).map(|x| frame.line(x, mid).max(frame.line(x + 1, mid)));
    let right_end =
        end_of((right - 40..=right).rev().collect()).map(|x| frame.line(x, mid).max(frame.line(x - 1, mid)));
    Cut {
        middle,
        left_edge: frame.line(left + 3, top_line),
        right_edge: frame.line(right - 3, top_line),
        left_end,
        right_end,
    }
}

#[test]
fn a_preview_wider_than_its_frame_fades_at_the_edge_that_is_cut_and_only_there() {
    let (mut koema_comp, mut painel, config, seen) =
        open_sized("previa-esmaece", (1280, 800), |runtime_dir| {
            polish_pictures::sample_apps(runtime_dir);
            std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_MUITOS).unwrap();
        });
    let output = koema_comp.outputs[0].clone();
    let width = output.current_mode().unwrap().size.w as usize;
    for (scheme, shell) in [
        (ColorScheme::Dark, ""),
        (ColorScheme::Light, "theme = \"Koema Claro\"\n"),
    ] {
        std::fs::write(config.join("shell.toml"), shell).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        koema_comp.go(&mut painel, &seen, "ilha");
        koema_comp.rest(&mut painel, &seen);
        let window = koema_comp.state.space.elements().next().unwrap().clone();
        let window = koema_comp.state.space.element_geometry(&window).unwrap();
        let [r, g, b, _] = match scheme {
            ColorScheme::Dark => [12.0, 32.0, 56.0, 0.0],
            ColorScheme::Light => [232.0, 239.0, 248.0, 0.0],
        };
        let stage = [r, g, b].map(|c| c as u8);
        let cut = |koema_comp: &mut KoemaComp| {
            let rgba = camera::Screen::new(&output).frame(&mut koema_comp.state, true);
            read_the_cut(&Frame { rgba, width, stage }, window)
        };
        // at rest: the Ilha's left end is in view, and the right edge is cut
        let rest = cut(&mut koema_comp);
        assert!(
            rest.middle > 60,
            "{scheme:?}: the Ilha's line is strong in the middle: {}",
            rest.middle
        );
        assert!(
            rest.right_edge * 10 <= rest.middle * 7,
            "{scheme:?}: at rest the right edge fades: its line is {} of {}",
            rest.right_edge,
            rest.middle
        );
        assert!(
            rest.left_end.is_some_and(|end| end * 100 >= rest.middle * 85),
            "{scheme:?}: at rest the left end of the Ilha is as it is, not faded: {:?} of {}",
            rest.left_end,
            rest.middle
        );
        // scrolled a little: cut at both edges, both fade
        koema_comp.scroll_the_preview(&mut painel, &seen, 2);
        let both = cut(&mut koema_comp);
        assert!(
            both.left_edge * 10 <= both.middle * 7 && both.right_edge * 10 <= both.middle * 7,
            "{scheme:?}: cut at both edges, both fade: {} and {} of {}",
            both.left_edge,
            both.right_edge,
            both.middle
        );
        // to its end: the left edge fades, and the Ilha's right end is in view, not faded
        koema_comp.scroll_the_preview(&mut painel, &seen, 40);
        let end = cut(&mut koema_comp);
        assert!(
            end.left_edge * 10 <= end.middle * 7,
            "{scheme:?}: at the end the left edge fades: {} of {}",
            end.left_edge,
            end.middle
        );
        assert!(
            end.right_end
                .is_some_and(|end_of_it| end_of_it * 100 >= end.middle * 85),
            "{scheme:?}: at the end the right end of the Ilha is as it is, not faded: {:?} of {}",
            end.right_end,
            end.middle
        );
        koema_comp.scroll_the_preview(&mut painel, &seen, -80);
    }
    assert_eq!(painel.ended, None);
}

/// The preview of an Ilha wider than its frame, at rest, scrolled a little and scrolled to its
/// end, in both Temas: `previa-<tema>-<estado>.png`.
#[test]
#[ignore]
fn pictures_of_the_islands_preview_at_rest_and_scrolled() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen) =
        open_sized("previa-esmaece", (1280, 800), |runtime_dir| {
            polish_pictures::sample_apps(runtime_dir);
            std::fs::write(runtime_dir.join("config/koema/island.toml"), ILHA_MUITOS).unwrap();
        });
    for (tema, shell) in [("escuro", ""), ("claro", "theme = \"Koema Claro\"\n")] {
        std::fs::write(config.join("shell.toml"), shell).unwrap();
        koema_comp.wait(&mut painel, Duration::from_secs(2));
        koema_comp.go(&mut painel, &seen, "ilha");
        koema_comp.rest(&mut painel, &seen);
        shoot(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("previa-{tema}-repouso"),
        );
        koema_comp.scroll_the_preview(&mut painel, &seen, 2);
        shoot(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("previa-{tema}-meio"),
        );
        koema_comp.scroll_the_preview(&mut painel, &seen, 40);
        shoot(
            &mut koema_comp,
            &mut painel,
            &mut camera,
            &format!("previa-{tema}-fim"),
        );
        koema_comp.scroll_the_preview(&mut painel, &seen, -80);
    }
}
