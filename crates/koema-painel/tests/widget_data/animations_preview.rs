//! The preview of the Animações page: a Painel that grows from a Widget of the Ilha, holds and
//! goes back into it, drawn by the Painel de Configurações with the Regra de movimento. Only the
//! model here: where the shape is at each instant of the time, counted in frames of 60 Hz.

use std::time::Duration;

use koema_config::{
    appearance::{AnimationLevel, Motion},
    movement::Growth,
};
use koema_painel::animations::Demo;

use super::config_dir;

fn demo(level: AnimationLevel, speed: f64) -> Demo {
    Demo::new(Motion { level, speed })
}

/// The shape at each frame of 60 Hz of `from` to `to`.
fn frames(demo: &Demo, from: Duration, to: Duration) -> Vec<(Duration, Growth)> {
    let frame = Duration::from_secs_f64(1.0 / 60.0);
    let mut at = from;
    let mut frames = Vec::new();
    while at <= to {
        frames.push((at, demo.at(at)));
        at += frame;
    }
    frames
}

fn widest(frames: &[(Duration, Growth)]) -> f64 {
    frames
        .iter()
        .fold(0.0_f64, |most, (_, g)| most.max(g.width).max(g.height))
}

#[test]
fn the_times_are_the_regras_over_the_speed_and_none_has_none() {
    let ms = |demo: &Demo| {
        (
            demo.opening().as_micros() as f64 / 1000.0,
            demo.closing().as_micros() as f64 / 1000.0,
        )
    };
    assert_eq!(ms(&demo(AnimationLevel::All, 1.0)), (333.0, 167.0));
    assert_eq!(ms(&demo(AnimationLevel::Reduced, 1.0)), (333.0, 167.0));
    assert_eq!(ms(&demo(AnimationLevel::All, 2.0)), (166.5, 83.5));
    assert_eq!(ms(&demo(AnimationLevel::All, 0.5)), (666.0, 334.0));
    assert_eq!(ms(&demo(AnimationLevel::Off, 4.0)), (0.0, 0.0));
    // the whole run: opening, the hold, closing and the rest, and past it the shape is closed
    let usual = demo(AnimationLevel::All, 1.0);
    assert_eq!(
        usual.length(),
        usual.opening() + Demo::HOLD + usual.closing() + Demo::REST
    );
    assert_eq!(
        usual.at(usual.length()),
        Growth {
            width: 0.0,
            height: 0.0
        }
    );
    assert_eq!(
        usual.at(usual.length() * 2),
        Growth {
            width: 0.0,
            height: 0.0
        }
    );
}

#[test]
fn with_all_the_shape_passes_its_size_a_little_and_settles_and_leaves_without_a_bounce() {
    let all = demo(AnimationLevel::All, 1.0);
    let opening = frames(&all, Duration::ZERO, all.opening());
    assert!(
        (1.04..1.05).contains(&widest(&opening)),
        "about 4.5% past its size: {}",
        widest(&opening)
    );
    assert_eq!(
        all.at(Duration::ZERO),
        Growth {
            width: 0.0,
            height: 0.0
        }
    );
    assert_eq!(
        all.at(all.opening()),
        Growth {
            width: 1.0,
            height: 1.0
        }
    );
    // held at its size
    let held = frames(&all, all.opening(), all.opening() + Demo::HOLD);
    assert!(held.iter().all(|(_, g)| *g
        == Growth {
            width: 1.0,
            height: 1.0
        }));
    // it leaves: never past its size, and it is already moving in the first frame
    let closing_from = all.opening() + Demo::HOLD;
    let closing = frames(&all, closing_from, closing_from + all.closing());
    assert!(widest(&closing) <= 1.0, "no bounce on the way out");
    // the height goes first and the width after it, as they grew the other way round
    let first = closing[1].1;
    assert!(first.height < 0.97, "moving in the first frame: {first:?}");
    assert!(
        closing.windows(2).all(|pair| pair[1].1.width <= pair[0].1.width),
        "only in"
    );
}

#[test]
fn with_reduced_the_same_time_and_the_same_way_but_never_past_the_size() {
    let (all, reduced) = (demo(AnimationLevel::All, 1.0), demo(AnimationLevel::Reduced, 1.0));
    assert_eq!(all.opening(), reduced.opening());
    let opening = frames(&reduced, Duration::ZERO, reduced.opening());
    assert!(widest(&opening) <= 1.0, "{}", widest(&opening));
    assert_eq!(
        reduced.at(reduced.opening()),
        Growth {
            width: 1.0,
            height: 1.0
        }
    );
    // the preview shows the difference: where the bounce is at its peak the two are apart by
    // more than a few percent of the size, in the width
    let peak = frames(&all, Duration::ZERO, all.opening())
        .into_iter()
        .max_by(|a, b| a.1.width.total_cmp(&b.1.width))
        .unwrap()
        .0;
    let apart = all.at(peak).width - reduced.at(peak).width;
    assert!(apart >= 0.03, "at the peak, {peak:?}: {apart}");
}

#[test]
fn with_none_it_is_there_and_then_gone_with_nothing_between() {
    let none = demo(AnimationLevel::Off, 1.0);
    let open = Growth {
        width: 1.0,
        height: 1.0,
    };
    let shut = Growth {
        width: 0.0,
        height: 0.0,
    };
    for (at, shape) in frames(&none, Duration::ZERO, none.length() + Duration::from_secs(1)) {
        let want = if at < Demo::HOLD { open } else { shut };
        assert_eq!(shape, want, "{at:?}");
    }
    assert_eq!(none.length(), Demo::HOLD + Demo::REST);
}

#[test]
fn the_speed_runs_the_same_way_in_less_time() {
    let (usual, fast, slow) = (
        demo(AnimationLevel::All, 1.0),
        demo(AnimationLevel::All, 2.0),
        demo(AnimationLevel::All, 0.5),
    );
    for step in 0..=100 {
        let part = f64::from(step) / 100.0;
        let at = |demo: &Demo| demo.at(demo.opening().mul_f64(part));
        let (a, b, c) = (at(&usual), at(&fast), at(&slow));
        assert!(
            (a.width - b.width).abs() < 1e-9 && (a.height - b.height).abs() < 1e-9,
            "{part}"
        );
        assert!((a.width - c.width).abs() < 1e-9, "{part}");
    }
    assert!(fast.length() < usual.length() && usual.length() < slow.length());
}

/// The Painel that grows is Koema Comp's: with the two old keys of `[animations]` in the file the
/// preview does what Koema Comp does, not what the level alone says.
#[test]
fn it_follows_the_old_keys_of_animations_as_koema_comp_does() {
    let dir = config_dir("animations-demo-old-keys");
    std::fs::write(dir.join("appearance.toml"), "[motion]\nspeed = 2\n").unwrap();
    // off: nothing animates in Koema Comp, whatever the level says
    std::fs::write(dir.join("koema-comp.toml"), "[animations]\nenabled = false\n").unwrap();
    assert_eq!(demo_level(&Demo::of(&dir)), AnimationLevel::Off);
    std::fs::write(dir.join("koema-comp.toml"), "[animations]\nduration_factor = 0\n").unwrap();
    assert_eq!(demo_level(&Demo::of(&dir)), AnimationLevel::Off);
    // a factor multiplies the duration, which the speed divides: 2 over 2 is the usual time
    std::fs::write(dir.join("koema-comp.toml"), "[animations]\nduration_factor = 2\n").unwrap();
    let both = Demo::of(&dir);
    assert_eq!(both.opening(), demo(AnimationLevel::All, 1.0).opening());
    assert_eq!(demo_level(&both), AnimationLevel::All);
    // and a factor under 1 is a faster one
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[animations]\nduration_factor = 0.5\n",
    )
    .unwrap();
    assert_eq!(Demo::of(&dir).opening(), demo(AnimationLevel::All, 4.0).opening());
}

#[test]
fn it_is_read_from_the_files_with_menos_movimento_over_the_level() {
    let dir = config_dir("animations-demo");
    assert_eq!(Demo::of(&dir), Demo::new(Motion::default()));
    std::fs::write(
        dir.join("appearance.toml"),
        "[motion]\nlevel = \"reduced\"\nspeed = 2\n",
    )
    .unwrap();
    assert_eq!(
        Demo::of(&dir),
        Demo::new(Motion {
            level: AnimationLevel::Reduced,
            speed: 2.0
        })
    );
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nreduce_motion = true\n[motion]\nspeed = 2\n",
    )
    .unwrap();
    assert_eq!(
        demo_level(&Demo::of(&dir)),
        AnimationLevel::Off,
        "the stricter wins"
    );
}

fn demo_level(demo: &Demo) -> AnimationLevel {
    demo.motion().level
}
