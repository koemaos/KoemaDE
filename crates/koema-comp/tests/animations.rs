//! "Vidro Líquido e animações": the first animation, a new window opening
//! in place. The clock is set by hand, so no test waits for the real time; the frames are drawn
//! by Mesa's software EGL device, like tests/drawing.rs.

mod common;

use std::time::{Duration, Instant};

use koema_comp::{
    BTN_LEFT, State,
    animation::{self, Clock, Curve, Genie, Picture, Progress},
    render::BackgroundEffects,
};
use koema_protocol::client::koema_shell_v1::KoemaShellV1;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, ImportDma, Offscreen,
            damage::OutputDamageTracker,
            gles::{GlesRenderer, GlesTexture},
        },
    },
    input::keyboard::Keycode,
    output::Output,
    reexports::calloop::EventLoop,
    utils::{Logical, Physical, Point, Rectangle, Transform},
};
use wayland_client::protocol::{wl_compositor, wl_subcompositor, wl_surface::WlSurface};
use wayland_protocols::{
    wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1,
    xdg::{
        activation::v1::client::xdg_activation_v1,
        decoration::zv1::client::zxdg_decoration_manager_v1,
        shell::client::{
            xdg_positioner::{Anchor, Gravity},
            xdg_wm_base,
        },
    },
};

use common::{reference::assert_matches_reference, *};
use koema_config::koema_comp::Level;

fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

/// The durations of the Regra de movimento, in ms.
const OPEN: u64 = animation::OPENING.as_millis() as u64;
const CLOSE_MS: u64 = animation::CLOSING.as_millis() as u64;
const PANEL_MS: u64 = animation::PANEL.as_millis() as u64;
const GLIDE: u64 = animation::MOVING.as_millis() as u64;

fn rect(x: f64, y: f64, w: f64, h: f64) -> Rectangle<f64, Logical> {
    Rectangle::new((x, y).into(), (w, h).into())
}

// The pure parts.

#[test]
fn the_curves_start_at_0_end_at_1_rise_and_never_overshoot() {
    let curves = [
        Curve::MOVEMENT,
        // CSS ease-out and ease-in-out, Material's standard and emphasized decelerate
        Curve {
            x1: 0.0,
            y1: 0.0,
            x2: 0.58,
            y2: 1.0,
        },
        Curve {
            x1: 0.42,
            y1: 0.0,
            x2: 0.58,
            y2: 1.0,
        },
        Curve {
            x1: 0.2,
            y1: 0.0,
            x2: 0.0,
            y2: 1.0,
        },
        Curve {
            x1: 0.05,
            y1: 0.7,
            x2: 0.1,
            y2: 1.0,
        },
    ];
    for curve in curves {
        assert_eq!((curve.at(0.0), curve.at(1.0)), (0.0, 1.0), "{curve:?}");
        assert_eq!(
            (curve.at(-0.5), curve.at(1.5), curve.at(f64::NAN)),
            (0.0, 1.0, 0.0)
        );
        let mut last = 0.0;
        for step in 0..=10_000 {
            let y = curve.at(f64::from(step) / 10_000.0);
            assert!((0.0..=1.0).contains(&y), "{curve:?} at step {step}: {y}");
            assert!(y >= last, "{curve:?} goes back at step {step}");
            last = y;
        }
        // against the curve's own formula, at the parameter t
        for t in [0.1_f64, 0.25, 0.5, 0.75, 0.9] {
            let bezier = |p1: f64, p2: f64| {
                3.0 * p1 * (1.0 - t).powi(2) * t + 3.0 * p2 * (1.0 - t) * t * t + t.powi(3)
            };
            let (x, y) = (bezier(curve.x1, curve.x2), bezier(curve.y1, curve.y2));
            assert!((curve.at(x) - y).abs() < 1e-9, "{curve:?} at t {t}");
        }
    }
    // the Regra de movimento's: 69% of the way at a quarter of the time, 89% at half of it
    assert!(
        (Curve::MOVEMENT.at(0.25) - 0.6906).abs() < 1e-4,
        "{}",
        Curve::MOVEMENT.at(0.25)
    );
    assert!(
        (Curve::MOVEMENT.at(0.5) - 0.8899).abs() < 1e-4,
        "{}",
        Curve::MOVEMENT.at(0.5)
    );
}

#[test]
fn between_two_pictures_is_exact_at_the_ends_halfway_at_half_and_never_outside() {
    let from = Picture {
        rect: rect(0.1, 10.0, 100.0, 50.0),
        alpha: 0.0,
    };
    let to = Picture {
        rect: rect(0.3, 110.0, 300.0, 30.0),
        alpha: 1.0,
    };
    assert_eq!(Picture::between(from, to, 0.0), from);
    assert_eq!(
        Picture::between(from, to, 1.0),
        to,
        "0.1 + (0.3 - 0.1) is not 0.3"
    );
    assert_eq!(Picture::between(from, to, -1.0), from);
    assert_eq!(Picture::between(from, to, 2.0), to);
    let half = Picture::between(from, to, 0.5);
    assert!((half.rect.loc.x - 0.2).abs() < 1e-12);
    assert_eq!(
        (half.rect.loc.y, half.rect.size.w, half.rect.size.h, half.alpha),
        (60.0, 200.0, 40.0, 0.5)
    );
    for step in 0..=1000 {
        let p = Picture::between(from, to, f64::from(step) / 1000.0);
        assert!((0.1..=0.3).contains(&p.rect.loc.x) && (10.0..=110.0).contains(&p.rect.loc.y));
        assert!((100.0..=300.0).contains(&p.rect.size.w) && (30.0..=50.0).contains(&p.rect.size.h));
        assert!((0.0..=1.0).contains(&p.alpha));
    }
}

#[test]
fn the_time_elapsed_is_clamped_and_an_animation_of_no_duration_is_over_at_once() {
    let elapsed = |now| animation::elapsed(ms(100), ms(200), ms(now));
    assert_eq!(
        [
            elapsed(0),
            elapsed(100),
            elapsed(200),
            elapsed(300),
            elapsed(10_000)
        ],
        [0.0, 0.0, 0.5, 1.0, 1.0]
    );
    assert_eq!(animation::elapsed(ms(100), Duration::ZERO, ms(100)), 1.0);
    assert_eq!(animation::elapsed(ms(100), Duration::ZERO, ms(0)), 1.0);
}

#[test]
fn a_window_opens_from_transparent_and_a_little_smaller_around_its_centre() {
    let live = rect(100.0, 100.0, 400.0, 332.0);
    let start = animation::opening(live, 0.0);
    assert_eq!(start.alpha, 0.0);
    assert_eq!(start.rect.size, (360.0, 298.8).into());
    let centre = |r: Rectangle<f64, Logical>| (r.loc.x + r.size.w / 2.0, r.loc.y + r.size.h / 2.0);
    assert_eq!(centre(start.rect), centre(live));
    let middle = animation::opening(live, 0.25);
    assert!((middle.alpha - Curve::MOVEMENT.at(0.25)).abs() < 1e-12);
    assert!((centre(middle.rect).0 - 300.0).abs() < 1e-9 && (centre(middle.rect).1 - 266.0).abs() < 1e-9);
    assert_eq!(
        animation::opening(live, 1.0),
        Picture {
            rect: live,
            alpha: 1.0
        }
    );
}

#[test]
fn a_progress_along_a_fixed_path_moves_at_a_steady_pace_from_where_it_was_and_stops_at_its_end() {
    let closing = Progress {
        from: 1.0,
        to: 0.0,
        start: ms(1000),
    };
    let at = |p: Progress, now| p.at(ms(150), ms(now));
    assert_eq!(
        [
            at(closing, 900),
            at(closing, 1000),
            at(closing, 1075),
            at(closing, 1150),
            at(closing, 5000)
        ],
        [1.0, 1.0, 0.5, 0.0, 0.0]
    );
    // from a quarter of the way, back in a quarter of the time
    let from_opening = Progress {
        from: 0.25,
        ..closing
    };
    assert!((at(from_opening, 1030) - 0.05).abs() < 1e-9);
    assert_eq!(at(from_opening, 1038), 0.0);
    // and the other way, as restoring a window will
    let back = Progress {
        from: 0.5,
        to: 1.0,
        start: ms(0),
    };
    assert_eq!((at(back, 75), at(back, 100)), (1.0, 1.0));
    assert_eq!(closing.at(Duration::ZERO, ms(1000)), 0.0, "no duration");
    // the closing has the opening's shapes, along its own curve
    let live = rect(100.0, 100.0, 400.0, 332.0);
    assert_eq!(animation::closing(live, 1.0).rect, live);
    assert_eq!(animation::closing(live, 0.0).alpha, 0.0);
    assert_ne!(animation::closing(live, 0.4), animation::opening(live, 0.4));
}

#[test]
fn a_frame_is_shown_at_the_first_retrace_after_it_is_drawn_however_long_the_monitor_was_idle() {
    let refresh = Duration::from_micros(16_667);
    let last = ms(1000);
    let next = |now| animation::next_presentation(now, Some(last), refresh);
    assert_eq!(
        next(last + ms(1)),
        last + refresh,
        "right after a retrace, the next one"
    );
    assert_eq!(
        next(last + refresh),
        last + refresh * 2,
        "on a retrace, the one after it"
    );
    assert_eq!(
        next(last + refresh * 10 + ms(8)),
        last + refresh * 11,
        "after an idle stretch"
    );
    assert_eq!(next(last - ms(5)), last + refresh, "a time before the retrace");
    assert_eq!(
        animation::next_presentation(ms(1234), None, refresh),
        ms(1234),
        "before any retrace"
    );
    assert_eq!(
        animation::next_presentation(ms(1234), Some(last), Duration::ZERO),
        ms(1234)
    );
}

// The card's retrace times came up to 5 ms off, and each frame drawn one refresh after
// the last one's took that unevenness into the motion; the first frame, shown a retrace late,
// made the second step double.
#[test]
fn while_an_animation_runs_its_frames_are_drawn_one_refresh_apart_whatever_the_retrace_times() {
    let refresh = Duration::from_micros(16_680);
    let retrace = |n: u32| ms(1000) + refresh * n;
    // idle since the retrace 0: the first frame is drawn for the next retrace, from the times
    let now = retrace(3) + ms(2);
    let first = animation::frame_instant(now, Some(retrace(0)), refresh, None);
    assert_eq!(first, retrace(4));
    // it is shown a retrace late, and each time the card gives is up to 5 ms off
    let noise = [5i64, -4, 3, 0, -5, 2, 4, -3, 1, -1, 5, -2, 0, 3];
    let mut animated = first;
    for (n, off) in (5..).zip(noise) {
        let stamp = retrace(n).saturating_add_signed_millis(off);
        let instant = animation::frame_instant(stamp + ms(1), Some(stamp), refresh, Some(animated));
        assert_eq!(instant, animated + refresh, "frame after the retrace {n}");
        animated = instant;
    }
    // with nothing animating, from the retraces alone
    assert_eq!(
        animation::frame_instant(retrace(30) + ms(1), Some(retrace(30)), refresh, None),
        retrace(31)
    );
    // a motion more than 50 ms behind the retraces, three refreshes at 60 Hz, catches up with them
    assert_eq!(
        animation::frame_instant(retrace(30) + ms(1), Some(retrace(30)), refresh, Some(retrace(27))),
        retrace(31)
    );
    assert_eq!(
        animation::frame_instant(retrace(30) + ms(1), Some(retrace(30)), refresh, Some(retrace(28))),
        retrace(29),
        "two behind: a retrace missed, the motion waits for it"
    );
}

// At 200 Hz the first frame, long to draw, was shown two or three retraces late, and
// the card's few ms of error were a whole refresh; falling two refreshes behind made the motion
// catch up at once, a step of three or four.
#[test]
fn at_200_hz_a_late_first_frame_and_a_missed_retrace_only_delay_the_motion() {
    let refresh = Duration::from_nanos(4_999_992);
    let retrace = |n: u32| ms(1000) + refresh * n;
    let first = animation::frame_instant(retrace(3) + ms(1), Some(retrace(0)), refresh, None);
    assert_eq!(first, retrace(4));
    // shown at the retrace 6, its time 5 ms late; then one a retrace, but for the 10th, missed
    let shown = [6u32, 7, 8, 9, 11, 12, 13, 14, 15];
    let noise = [5i64, -2, 4, 0, 5, -3, 2, 5, -1];
    let mut animated = first;
    for (n, off) in shown.into_iter().zip(noise) {
        let stamp = retrace(n).saturating_add_signed_millis(off);
        let instant = animation::frame_instant(stamp + ms(1), Some(stamp), refresh, Some(animated));
        assert_eq!(instant, animated + refresh, "frame after the retrace {n}");
        animated = instant;
    }
}

trait SignedMillis {
    fn saturating_add_signed_millis(self, millis: i64) -> Self;
}

impl SignedMillis for Duration {
    fn saturating_add_signed_millis(self, millis: i64) -> Self {
        let delta = Duration::from_millis(millis.unsigned_abs());
        if millis < 0 { self - delta } else { self + delta }
    }
}

// The seam: Koema Comp's own drawing at instants the test sets.

/// The monitor as the winit loop draws it, with one buffer kept across frames (age 1), its
/// damage tracker, its Efeitos de Fundo and a loop for the timers Koema Comp sets after a check.
struct Screen {
    renderer: GlesRenderer,
    buffer: GlesTexture,
    drawn_once: bool,
    damage_tracker: OutputDamageTracker,
    effects: BackgroundEffects,
    output: Output,
    event_loop: EventLoop<'static, State>,
    /// What the last frame drawn redrew.
    damage: Vec<Rectangle<i32, Physical>>,
}

impl Screen {
    fn new(koema_comp: &Headless) -> Self {
        Self::on(koema_comp, &koema_comp.output)
    }

    fn on(_: &Headless, output: &Output) -> Self {
        let mut renderer = software_renderer();
        let buffer = renderer
            .create_buffer(Fourcc::Abgr8888, OUTPUT_SIZE.into())
            .unwrap();
        Self {
            renderer,
            buffer,
            drawn_once: false,
            damage_tracker: OutputDamageTracker::from_output(output),
            effects: BackgroundEffects::default(),
            output: output.clone(),
            event_loop: EventLoop::try_new().unwrap(),
            damage: Vec::new(),
        }
    }

    /// One redraw check at `at` on the animations' clock, as the winit loop runs it, and what
    /// Koema Comp does after it; true when a frame was drawn. A change drawn with no redraw
    /// queued would be one the real loop never asks for.
    fn redraw_at(&mut self, koema_comp: &mut Headless, at: Duration) -> bool {
        self.redraw_with(koema_comp, Clock::Fixed(at))
    }

    /// [`redraw_at`](Self::redraw_at) on `clock`.
    fn redraw_with(&mut self, koema_comp: &mut Headless, clock: Clock) -> bool {
        koema_comp.state.clock = clock;
        let queued = koema_comp.state.redraw_queued_on(&self.output);
        let before = (!queued && self.drawn_once).then(|| self.pixels());
        let age = usize::from(self.drawn_once);
        let mut framebuffer = self.renderer.bind(&mut self.buffer).unwrap();
        let damage = self
            .effects
            .draw(
                &mut koema_comp.state,
                &self.output,
                &mut self.renderer,
                &mut framebuffer,
                &mut self.damage_tracker,
                age,
            )
            .unwrap();
        drop(framebuffer);
        let drawn = damage.is_some();
        if let Some(damage) = damage {
            self.damage = damage;
        }
        self.drawn_once |= drawn;
        koema_comp
            .state
            .after_redraw_check(&self.event_loop.handle(), &self.output, drawn, Instant::now());
        if let Some(before) = before {
            assert!(
                self.pixels() == before,
                "a change was drawn with no redraw queued"
            );
        }
        drawn
    }

    fn pixels(&mut self) -> Vec<u8> {
        let framebuffer = self.renderer.bind(&mut self.buffer).unwrap();
        pixels(&mut self.renderer, &framebuffer)
    }
}

/// A framed 400x300 window at (100, 100), its content blue with a white square at its top left
/// corner, opened at 0 ms on the animations' clock; or with the animations off.
fn opening_window(koema_comp: &mut Headless, animated: bool) -> App {
    if animated {
        koema_comp.state.clock = Clock::Fixed(Duration::ZERO);
    }
    let mut app = koema_comp.open_decorated_app(400, 300, None);
    koema_comp.place(&app, 100, 100);
    paint(koema_comp, &mut app, 400, 300);
    app
}

fn paint(koema_comp: &mut Headless, app: &mut App, width: i32, height: i32) {
    let content = |x: i32, y: i32| {
        if x < 40 && y < 40 {
            [255; 4]
        } else {
            [255, 80, 0, 255]
        }
    };
    let buffer = app.client.painted_buffer(&app.shm, width, height, Some(content));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
}

/// The screen after checks at each of `times` (ms) of a window opening.
fn opening_frames(times: &[u64]) -> Vec<u8> {
    let mut koema_comp = Headless::new();
    let _app = opening_window(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    for &time in times {
        screen.redraw_at(&mut koema_comp, ms(time));
    }
    screen.pixels()
}

/// The same scene with nothing animating, drawn from scratch.
fn still_scene(build: impl FnOnce(&mut Headless)) -> Vec<u8> {
    let mut koema_comp = Headless::new();
    build(&mut koema_comp);
    render(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    )
}

#[test]
fn the_frame_at_an_instant_is_the_same_bytes_reached_in_one_step_or_several() {
    let one_step = opening_frames(&[100]);
    assert!(one_step == opening_frames(&[100]), "the same twice");
    assert!(one_step == opening_frames(&[50, 100]), "through 50 ms");
    assert!(
        one_step == opening_frames(&[17, 33, 50, 67, 83, 100]),
        "through every frame at 60 Hz"
    );
    let still = still_scene(|k| drop(opening_window(k, false)));
    assert!(one_step != still, "at 100 ms the window is still opening");
}

#[test]
fn the_last_frame_is_the_scene_with_no_animation_and_after_it_nothing_is_drawn() {
    let mut koema_comp = Headless::new();
    let _app = opening_window(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    for frame in 1..OPEN / 17 {
        let at = ms(frame * 17);
        assert!(
            screen.redraw_at(&mut koema_comp, at),
            "{at:?}: a frame of the opening"
        );
        assert!(
            koema_comp.state.redraw_queued_on(&screen.output),
            "{at:?}: the next one queued"
        );
    }
    assert!(screen.redraw_at(&mut koema_comp, ms(OPEN)), "the last frame");
    let still = still_scene(|k| drop(opening_window(k, false)));
    assert!(screen.pixels() == still, "the last frame is the window at rest");
    for at in [OPEN + 17, OPEN + 33, 1000] {
        assert!(
            !koema_comp.state.redraw_queued_on(&screen.output),
            "{at} ms: nothing queued"
        );
        koema_comp.dispatch();
        assert!(
            !screen.redraw_at(&mut koema_comp, ms(at)),
            "{at} ms: nothing drawn"
        );
    }
}

#[test]
fn a_check_that_draws_nothing_while_a_window_opens_checks_again_one_refresh_later() {
    let mut koema_comp = Headless::new();
    let _app = opening_window(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(50)));
    // a client's request queues a check at the same instant: nothing to draw
    koema_comp.dispatch();
    let output = screen.output.clone();
    koema_comp.state.clock = Clock::Fixed(ms(50));
    let mut framebuffer = screen.renderer.bind(&mut screen.buffer).unwrap();
    let damage = screen
        .effects
        .draw(
            &mut koema_comp.state,
            &output,
            &mut screen.renderer,
            &mut framebuffer,
            &mut screen.damage_tracker,
            1,
        )
        .unwrap();
    drop(framebuffer);
    assert_eq!(damage, None);
    // the check ran one refresh ago, so the timer it sets is due at once
    let checked = Instant::now() - Duration::from_micros(16_667);
    let handle = screen.event_loop.handle();
    koema_comp
        .state
        .after_redraw_check(&handle, &output, false, checked);
    assert!(
        !koema_comp.state.redraw_queued_on(&output),
        "not checked again at once, which spins the window mode"
    );
    screen
        .event_loop
        .dispatch(Some(Duration::ZERO), &mut koema_comp.state)
        .unwrap();
    assert!(
        koema_comp.state.redraw_queued_on(&output),
        "checked again one refresh later, or the real session would stall"
    );
    assert!(
        screen.redraw_at(&mut koema_comp, ms(67)),
        "and the opening goes on"
    );
}

#[test]
fn with_two_monitors_only_the_one_where_the_window_opens_is_redrawn() {
    let mut koema_comp = Headless::new();
    let second = koema_comp.add_output(OUTPUT_SIZE);
    let mut first = Screen::new(&koema_comp);
    let mut other = Screen::on(&koema_comp, &second);
    let _app = opening_window(&mut koema_comp, true);
    assert!(first.redraw_at(&mut koema_comp, ms(17)));
    assert!(
        other.redraw_at(&mut koema_comp, ms(17)),
        "everything, the first time"
    );
    for frame in 2..12 {
        let at = ms(frame * 17);
        assert!(!koema_comp.state.redraw_queued_on(&second), "{at:?}");
        assert!(
            !other.redraw_at(&mut koema_comp, at),
            "{at:?}: the other monitor is not drawn"
        );
        assert!(first.redraw_at(&mut koema_comp, at), "{at:?}");
    }
}

#[test]
fn halfway_through_its_opening_a_window_is_drawn_whole_moldura_shadow_and_content() {
    let mut koema_comp = Headless::new();
    let _app = opening_window(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    let mut strip = Vec::new();
    for at in [17, 25, 50, 83, 133, OPEN] {
        screen.redraw_at(&mut koema_comp, ms(at));
        strip.push(screen.pixels());
    }
    // 25 ms, a tenth of the time: 44% of the way, at 94.4% of its size
    let middle = &strip[1];
    // the window at rest is at (100, 100) to (500, 432); its shadow 16 px around
    let part = (76, 76, 448, 380);
    assert_matches_reference("opening-middle", (448, 380), &crop(middle, part));
    let at_rest = &strip[5];
    // the content's centre: blended with the background behind
    let centre = pixel(middle, 300, 282);
    // the app's [255, 80, 0] in its buffer's BGRA is blue on screen
    assert_eq!(pixel(at_rest, 300, 282), [0, 80, 255, 255]);
    assert!(
        centre[2] < 160 && centre[2] > 100,
        "less than half opaque, not {centre:?}"
    );
    // the picture is smaller than the window: inside its final edge, no content yet
    assert_eq!(pixel(at_rest, 106, 300), [0, 80, 255, 255]);
    assert!(
        pixel(middle, 106, 300)[2] < 30,
        "outside the picture: {:?}",
        pixel(middle, 106, 300)
    );
    if let Some(dir) = std::env::var_os("KOEMA_KEY_FRAMES") {
        let rows: Vec<u8> = (0..part.3)
            .flat_map(|row| {
                strip
                    .iter()
                    .flat_map(move |frame| crop(frame, (part.0, part.1 + row, part.2, 1)))
            })
            .collect();
        let path = std::path::Path::new(&dir).join("opening-key-frames.png");
        common::reference::write_png(&path, ((part.2 * 6) as u32, part.3 as u32), &rows);
    }
}

fn crop(image: &[u8], (x, y, width, height): (i32, i32, i32, i32)) -> Vec<u8> {
    (y..y + height)
        .flat_map(|row| {
            let start = ((row * OUTPUT_SIZE.0 + x) * 4) as usize;
            image[start..start + (width * 4) as usize].to_vec()
        })
        .collect()
}

fn pixel(image: &[u8], x: i32, y: i32) -> [u8; 4] {
    crop(image, (x, y, 1, 1)).try_into().unwrap()
}

#[test]
fn halfway_through_its_opening_a_window_has_the_focus_and_a_click_at_its_final_place() {
    let mut koema_comp = Headless::new();
    let mut app = opening_window(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    screen.redraw_at(&mut koema_comp, ms(33));
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.keyboard_focus.as_ref(), Some(&app.surface));
    // inside the window at rest, outside its picture at 33 ms
    koema_comp.click(106.0, 300.0);
    koema_comp.sync(&mut [&mut app]);
    assert_eq!(app.client.events.pointer_focus.as_ref(), Some(&app.surface));
    assert_eq!(
        app.client.events.button_presses.len(),
        1,
        "the click reached the app"
    );
}

#[test]
fn a_window_moved_and_resized_while_it_opens_ends_where_it_is() {
    let mut koema_comp = Headless::new();
    let mut app = opening_window(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    for at in [17, 33] {
        screen.redraw_at(&mut koema_comp, ms(at));
    }
    koema_comp.place(&app, 300, 150);
    screen.redraw_at(&mut koema_comp, ms(50));
    paint(&mut koema_comp, &mut app, 500, 250);
    for at in (67..OPEN).step_by(17).chain([OPEN]) {
        screen.redraw_at(&mut koema_comp, ms(at));
    }
    let still = still_scene(|k| {
        let mut app = opening_window(k, false);
        k.place(&app, 300, 150);
        paint(k, &mut app, 500, 250);
    });
    assert!(screen.pixels() == still, "at rest at its new place and size");
}

#[test]
fn with_animations_off_or_of_no_duration_a_window_opens_at_rest_at_the_first_frame() {
    for (name, text) in [
        ("animations-off", "[animations]\nenabled = false\n"),
        ("animations-of-no-duration", "[animations]\nduration_factor = 0\n"),
    ] {
        let mut koema_comp = Headless::new();
        koema_comp.configure(name, text);
        assert_eq!(koema_comp.state.config_errors, vec![], "{name}");
        let _app = opening_window(&mut koema_comp, true);
        let mut screen = Screen::new(&koema_comp);
        assert!(screen.redraw_at(&mut koema_comp, Duration::ZERO));
        let still = still_scene(|k| drop(opening_window(k, false)));
        assert!(screen.pixels() == still, "{name}: at rest at once");
        assert!(
            !koema_comp.state.redraw_queued_on(&screen.output),
            "{name}: nothing more to draw"
        );

        // saved again with the animations on, the next window opens animated
        koema_comp.configure(name, "[animations]\nenabled = true\nduration_factor = 0.5\n");
        let mut other = koema_comp.open_decorated_app(200, 100, None);
        koema_comp.place(&other, 700, 100);
        paint(&mut koema_comp, &mut other, 200, 100);
        assert!(screen.redraw_at(&mut koema_comp, ms(17)));
        assert!(
            koema_comp.state.redraw_queued_on(&screen.output),
            "{name}: animating again"
        );
        assert!(
            screen.redraw_at(&mut koema_comp, ms(OPEN / 2)),
            "{name}: half of the opening's time, the end"
        );
        assert!(
            !koema_comp.state.redraw_queued_on(&screen.output),
            "{name}: over at half the opening's time"
        );
    }
}

/// Menos movimento: `[accessibility] reduce_motion` in `appearance.toml` turns every
/// animation off without touching `[animations]`; off again, they run as before.
#[test]
fn reduce_motion_opens_a_window_at_rest_and_leaves_the_stored_animations_alone() {
    let mut koema_comp = Headless::new();
    let dir = config_dir("reduce-motion");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("koema-comp.toml"),
        "[animations]\nenabled = true\nduration_factor = 1\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nreduce_motion = true\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    assert_eq!(koema_comp.state.config_errors, vec![]);

    let _app = opening_window(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, Duration::ZERO));
    let still = still_scene(|k| drop(opening_window(k, false)));
    assert!(screen.pixels() == still, "at rest at once");
    assert!(
        !koema_comp.state.redraw_queued_on(&screen.output),
        "nothing more to draw"
    );

    std::fs::write(
        dir.join("appearance.toml"),
        "[accessibility]\nreduce_motion = false\n",
    )
    .unwrap();
    koema_comp.state.load_config(&dir);
    let mut other = koema_comp.open_decorated_app(200, 100, None);
    koema_comp.place(&other, 700, 100);
    paint(&mut koema_comp, &mut other, 200, 100);
    assert!(screen.redraw_at(&mut koema_comp, ms(17)));
    assert!(
        koema_comp.state.redraw_queued_on(&screen.output),
        "animating again"
    );
}

#[test]
fn a_wrong_animations_key_is_an_error_and_keeps_the_value_in_force() {
    let mut koema_comp = Headless::new();
    koema_comp.configure("animations-wrong", "[animations]\nenabled = false\n");
    koema_comp.configure("animations-wrong", "[animations]\nenabled = \"no\"\n");
    assert_eq!(koema_comp.state.config_errors.len(), 1);
    let _app = opening_window(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    screen.redraw_at(&mut koema_comp, Duration::ZERO);
    assert!(!koema_comp.state.redraw_queued_on(&screen.output), "still off");
}

#[test]
fn an_x11_window_opens_animated_too() {
    let mut koema_comp = common::x11::XHeadless::new();
    koema_comp.state.clock = Clock::Fixed(Duration::ZERO);
    let app = koema_comp.open_x11_app("Janela X11", false);
    let window = koema_comp.x11_window(&app).expect("the X11 window");
    let geometry = koema_comp.state.space.element_geometry(&window).unwrap();
    // in the content, below the title bar
    let centre = (
        geometry.loc.x + geometry.size.w / 2,
        geometry.loc.y + geometry.size.h / 2 + 16,
    );
    let mut screen = Screen::new(&koema_comp);

    assert!(screen.redraw_at(&mut koema_comp, ms(33)));
    assert!(koema_comp.state.redraw_queued_on(&screen.output), "opening");
    let middle = pixel(&screen.pixels(), centre.0, centre.1);
    assert!(middle[0] < 200, "the app's red, faded: {middle:?}");
    assert!(screen.redraw_at(&mut koema_comp, ms(OPEN)));
    assert!(!koema_comp.state.redraw_queued_on(&screen.output), "at rest");
    assert_eq!(pixel(&screen.pixels(), centre.0, centre.1), [255, 0, 0, 255]);
}

// Closing: the window leaves at once, its picture stays where it was until its
// closing ends.

/// The close button of `opening_window`'s window.
const CLOSE: (f64, f64) = (100.0 + 400.0 - 23.0, 116.0);

/// When the tests close a window, on the animations' clock: long after it opened.
const CLOSED_AT: u64 = 1000;

/// `opening_window` with nothing animating, then drawn once at `CLOSED_AT` with the animations
/// on: what the screen showed when it closes.
fn window_at_rest(koema_comp: &mut Headless, screen: &mut Screen) -> App {
    let app = opening_window(koema_comp, false);
    assert!(screen.redraw_at(koema_comp, ms(CLOSED_AT)));
    app
}

/// What an app asked to close does: destroys its window's objects, the decoration first.
fn destroy_window(koema_comp: &mut Headless, app: &mut App) {
    if let Some(decoration) = &app.decoration {
        decoration.destroy();
    }
    app.toplevel.destroy();
    app.xdg_surface.destroy();
    app.surface.destroy();
    koema_comp.roundtrip(&mut app.client);
}

/// The screen at each of `after` (ms after `CLOSED_AT`), each a frame the closing draws with
/// the next check queued.
fn closing_frames(koema_comp: &mut Headless, screen: &mut Screen, after: &[u64]) -> Vec<Vec<u8>> {
    after
        .iter()
        .map(|&at| {
            assert!(
                screen.redraw_at(koema_comp, ms(CLOSED_AT + at)),
                "{at} ms: a frame of the closing"
            );
            assert!(
                koema_comp.state.redraw_queued_on(&screen.output),
                "{at} ms: the next one queued"
            );
            screen.pixels()
        })
        .collect()
}

/// After the closing's last frame, at `CLOSED_AT + CLOSE_MS` ms: nothing kept, nothing queued, and
/// nothing drawn again. The picture's texture is freed on the check after the last frame, not
/// on it: freeing it there took the card's driver up to 6 ms of that frame.
fn assert_closing_over(koema_comp: &mut Headless, screen: &mut Screen) {
    assert!(
        screen.redraw_at(koema_comp, ms(CLOSED_AT + CLOSE_MS)),
        "the last frame"
    );
    assert_eq!(
        screen.effects.kept_pictures(),
        0,
        "the picture is no longer drawn"
    );
    assert_eq!(
        screen.effects.textures_let_go(),
        1,
        "its texture is freed on the next check"
    );
    for at in [CLOSE_MS + 17, CLOSE_MS + 33, 1000] {
        assert!(
            !koema_comp.state.redraw_queued_on(&screen.output),
            "{at} ms: nothing queued"
        );
        koema_comp.dispatch();
        assert_eq!(koema_comp.state.closing_windows(), 0);
        assert!(
            !screen.redraw_at(koema_comp, ms(CLOSED_AT + at)),
            "{at} ms: nothing drawn"
        );
        assert_eq!(screen.effects.textures_let_go(), 0, "{at} ms: the texture freed");
    }
}

/// Of a screen, the window of `opening_window` and its shadow.
const WINDOW_PART: (i32, i32, i32, i32) = (76, 76, 448, 380);

fn save_strip(name: &str, frames: &[Vec<u8>], part: (i32, i32, i32, i32)) {
    if let Some(dir) = std::env::var_os("KOEMA_KEY_FRAMES") {
        let rows: Vec<u8> = (0..part.3)
            .flat_map(|row| {
                frames
                    .iter()
                    .flat_map(move |frame| crop(frame, (part.0, part.1 + row, part.2, 1)))
            })
            .collect();
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        let width = (part.2 as usize * frames.len()) as u32;
        common::reference::write_png(&path, (width, part.3 as u32), &rows);
    }
}

/// The pointer goes to the close button and presses it, and that is drawn: the screen then.
fn press_close(koema_comp: &mut Headless, screen: &mut Screen) -> Vec<u8> {
    koema_comp.motion(CLOSE.0, CLOSE.1);
    koema_comp.press(BTN_LEFT);
    assert!(screen.redraw_at(koema_comp, ms(CLOSED_AT)));
    screen.pixels()
}

#[test]
fn a_window_closed_by_its_close_button_shrinks_a_little_and_fades_out_where_it_was() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let mut app = window_at_rest(&mut koema_comp, &mut screen);
    let pressed = press_close(&mut koema_comp, &mut screen);
    koema_comp.release(BTN_LEFT);
    koema_comp.sync(&mut [&mut app]);
    assert!(app.client.events.close_requested);
    destroy_window(&mut koema_comp, &mut app);
    assert_eq!(koema_comp.state.space.elements().count(), 0, "it left at once");

    let times = [0, 17, 33, 50, 67, 83, 100, 117, 133, 150];
    let frames = closing_frames(&mut koema_comp, &mut screen, &times);
    let difference = frames[0].iter().zip(&pressed).map(|(a, b)| a.abs_diff(*b)).max();
    assert!(
        difference <= Some(1),
        "the first frame is the window as last drawn, its close button pressed: {difference:?}"
    );
    for pair in frames.windows(2) {
        assert!(pair[0] != pair[1], "each frame of the closing changes");
    }
    // 83 ms, half the time: 68% of the way from gone, at 96.8% of its size
    let middle = &frames[5];
    assert_matches_reference("closing-middle", (448, 380), &crop(middle, WINDOW_PART));
    let centre = pixel(middle, 300, 282);
    assert!(centre[2] > 150 && centre[2] < 215, "a little faded: {centre:?}");
    // inside its edge at rest, the app's blue; outside the picture by then
    assert_eq!(pixel(&frames[0], 101, 300), [0, 80, 255, 255]);
    assert!(pixel(middle, 100, 300)[2] < 100, "{:?}", pixel(middle, 100, 300));
    let late = pixel(&frames[9], 300, 282);
    assert!(late[2] < 140, "almost gone at 150 ms: {late:?}");
    let strip: Vec<_> = [0, 2, 4, 5, 7, 9].map(|i| frames[i].clone()).into();
    save_strip("closing-key-frames", &strip, WINDOW_PART);

    assert_closing_over(&mut koema_comp, &mut screen);
    assert_eq!(screen.effects.kept_snapshots(), 0, "nothing kept of it");
    let empty = still_scene(|k| k.motion(CLOSE.0, CLOSE.1));
    assert!(
        screen.pixels() == empty,
        "the last frame shows what was behind it"
    );
}

#[test]
fn a_window_whose_app_disconnects_without_a_word_closes_the_same_way() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let app = window_at_rest(&mut koema_comp, &mut screen);
    press_close(&mut koema_comp, &mut screen);
    drop(app);
    koema_comp.dispatch(); // the server sees the disconnection
    assert_eq!(koema_comp.state.space.elements().count(), 0, "it left at once");
    let middle = closing_frames(&mut koema_comp, &mut screen, &[83]);
    assert_matches_reference("closing-middle", (448, 380), &crop(&middle[0], WINDOW_PART));
    assert_closing_over(&mut koema_comp, &mut screen);
}

/// Paints `app`'s window a plain `bgra`, `width` by `height`.
fn paint_plain(koema_comp: &mut Headless, app: &mut App, width: i32, height: i32, bgra: [u8; 4]) {
    let buffer = app
        .client
        .painted_buffer(&app.shm, width, height, Some(move |_, _| bgra));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
}

const GREEN: [u8; 4] = [0, 255, 0, 255];

#[test]
fn the_focus_and_a_click_where_a_closed_window_was_go_to_the_window_behind_it_at_once() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let mut behind = koema_comp.open_app(600, 500);
    koema_comp.place(&behind, 50, 50);
    paint_plain(&mut koema_comp, &mut behind, 600, 500, GREEN);
    let mut app = window_at_rest(&mut koema_comp, &mut screen);
    koema_comp.sync(&mut [&mut behind]);
    assert_eq!(
        behind.client.events.keyboard_focus, None,
        "the closing one had it"
    );

    destroy_window(&mut koema_comp, &mut app);
    koema_comp.sync(&mut [&mut behind]);
    assert_eq!(
        behind.client.events.keyboard_focus.as_ref(),
        Some(&behind.surface),
        "before any frame of the closing"
    );
    let middle = closing_frames(&mut koema_comp, &mut screen, &[75]);
    // the picture over the window behind it, which shows through
    let centre = pixel(&middle[0], 300, 282);
    assert!(
        centre[2] > 150 && centre[1] > 90,
        "faded blue over green: {centre:?}"
    );
    koema_comp.click(300.0, 282.0);
    koema_comp.sync(&mut [&mut behind]);
    assert_eq!(behind.client.events.pointer_focus.as_ref(), Some(&behind.surface));
    assert_eq!(
        behind.client.events.button_presses.len(),
        1,
        "the click reached it"
    );
}

#[test]
fn a_closing_window_that_was_behind_another_stays_behind_it() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let mut app = opening_window(&mut koema_comp, false);
    let mut front = koema_comp.open_app(400, 300);
    koema_comp.place(&front, 300, 250);
    paint_plain(&mut koema_comp, &mut front, 400, 300, GREEN);
    assert!(screen.redraw_at(&mut koema_comp, ms(CLOSED_AT)));
    destroy_window(&mut koema_comp, &mut app);
    let middle = closing_frames(&mut koema_comp, &mut screen, &[75]);
    assert_eq!(
        pixel(&middle[0], 400, 350),
        [0, 255, 0, 255],
        "the front window, whole"
    );
    let faded = pixel(&middle[0], 200, 200);
    assert!(faded[2] > 150 && faded[2] < 215, "{faded:?}");
}

#[test]
fn the_window_list_loses_a_closed_window_at_once_not_when_its_closing_ends() {
    let mut koema_comp = Headless::new();
    let mut list = koema_comp.connect_toplevel_list();
    let mut screen = Screen::new(&koema_comp);
    let mut app = window_at_rest(&mut koema_comp, &mut screen);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.events.toplevels.len(), 1);
    assert!(!list.events.toplevels[0].closed);

    destroy_window(&mut koema_comp, &mut app);
    koema_comp.roundtrip(&mut list);
    assert!(list.events.toplevels[0].closed);
    assert_eq!(
        koema_comp.state.closing_windows(),
        1,
        "while its closing is still to be drawn"
    );
}

#[test]
fn a_window_closed_while_it_opens_closes_from_where_its_opening_got_to() {
    let opening = opening_frames(&[17, 33, 50]);
    let mut koema_comp = Headless::new();
    let mut app = opening_window(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    for at in [17, 33] {
        assert!(screen.redraw_at(&mut koema_comp, ms(at)));
    }
    koema_comp.state.clock = Clock::Fixed(ms(50));
    destroy_window(&mut koema_comp, &mut app);
    assert!(screen.redraw_at(&mut koema_comp, ms(50)));
    assert!(
        screen.pixels() == opening,
        "at 50 ms, where its opening would have been"
    );
    // a quarter of the way: gone in a quarter of 150 ms
    assert!(screen.redraw_at(&mut koema_comp, ms(70)));
    assert!(koema_comp.state.redraw_queued_on(&screen.output));
    assert!(screen.redraw_at(&mut koema_comp, ms(88)), "the last frame");
    assert!(screen.pixels() == still_scene(|_| {}), "gone");
    assert!(!koema_comp.state.redraw_queued_on(&screen.output));
    koema_comp.dispatch();
    assert_eq!(koema_comp.state.closing_windows(), 0);
    assert_eq!(screen.effects.kept_pictures(), 0);
}

#[test]
fn with_animations_off_or_of_no_duration_a_closed_window_is_gone_at_the_first_frame() {
    for (name, text) in [
        ("no-clock", None),
        ("animations-off", Some("[animations]\nenabled = false\n")),
        (
            "animations-of-no-duration",
            Some("[animations]\nduration_factor = 0\n"),
        ),
    ] {
        let mut koema_comp = Headless::new();
        let clock = match text {
            Some(text) => {
                koema_comp.configure(name, text);
                assert_eq!(koema_comp.state.config_errors, vec![], "{name}");
                Clock::Fixed(ms(CLOSED_AT))
            }
            None => Clock::Off,
        };
        let mut screen = Screen::new(&koema_comp);
        let mut app = opening_window(&mut koema_comp, false);
        assert!(screen.redraw_with(&mut koema_comp, clock), "{name}");
        destroy_window(&mut koema_comp, &mut app);
        assert_eq!(
            koema_comp.state.closing_windows(),
            0,
            "{name}: no picture to draw"
        );
        assert!(screen.redraw_with(&mut koema_comp, clock), "{name}");
        assert!(screen.pixels() == still_scene(|_| {}), "{name}: gone at once");
        assert!(
            !koema_comp.state.redraw_queued_on(&screen.output),
            "{name}: nothing more to draw"
        );
        assert_eq!(screen.effects.kept_pictures(), 0, "{name}");
        koema_comp.dispatch();
        assert_eq!(koema_comp.state.closing_windows(), 0, "{name}");
    }
}

#[test]
fn a_window_with_a_subsurface_and_an_open_popup_closes_whole_even_if_they_go_first() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let mut app = opening_window(&mut koema_comp, false);
    let qh = app.client.qh.clone();
    let compositor: wl_compositor::WlCompositor = app.client.bind(6);
    let subcompositor: wl_subcompositor::WlSubcompositor = app.client.bind(1);
    let wm_base: xdg_wm_base::XdgWmBase = app.client.bind(6);
    // green, inside the content
    let child = compositor.create_surface(&qh, ());
    let subsurface = subcompositor.get_subsurface(&child, &app.surface, &qh, ());
    subsurface.set_position(200, 150);
    subsurface.set_desync();
    let green = app.client.painted_buffer(&app.shm, 100, 80, Some(|_, _| GREEN));
    child.attach(Some(&green), 0, 0);
    child.commit();
    app.surface.commit();
    // red, past the window's right edge
    let positioner = wm_base.create_positioner(&qh, ());
    positioner.set_size(150, 100);
    positioner.set_anchor_rect(380, 20, 20, 20);
    positioner.set_anchor(Anchor::TopRight);
    positioner.set_gravity(Gravity::BottomRight);
    let menu = compositor.create_surface(&qh, ());
    let menu_xdg = wm_base.get_xdg_surface(&menu, &qh, ());
    let popup = menu_xdg.get_popup(Some(&app.xdg_surface), &positioner, &qh, ());
    menu.commit();
    koema_comp.roundtrip(&mut app.client);
    menu_xdg.ack_configure(*app.client.events.xdg_configures.last().unwrap());
    let red = app
        .client
        .painted_buffer(&app.shm, 150, 100, Some(|_, _| [0, 0, 255, 255]));
    menu.attach(Some(&red), 0, 0);
    menu.commit();
    koema_comp.roundtrip(&mut app.client);
    assert!(screen.redraw_at(&mut koema_comp, ms(CLOSED_AT)));
    // the content's top left corner is at (100, 132), below the title bar
    let (in_child, in_popup) = ((350, 320), (575, 200));
    let rest = screen.pixels();
    assert_eq!(pixel(&rest, in_child.0, in_child.1), [0, 255, 0, 255]);
    assert_eq!(pixel(&rest, in_popup.0, in_popup.1), [255, 0, 0, 255]);

    // the popup and the subsurface go first, as a client may destroy them
    popup.destroy();
    menu_xdg.destroy();
    menu.destroy();
    subsurface.destroy();
    child.destroy();
    destroy_window(&mut koema_comp, &mut app);
    let strip = closing_frames(&mut koema_comp, &mut screen, &[0, 50, 75, 100]);
    assert_eq!(pixel(&strip[0], in_child.0, in_child.1), [0, 255, 0, 255]);
    assert_eq!(pixel(&strip[0], in_popup.0, in_popup.1), [255, 0, 0, 255]);
    let (child_middle, popup_middle) = (
        pixel(&strip[2], in_child.0, in_child.1),
        pixel(&strip[2], in_popup.0, in_popup.1),
    );
    assert!(child_middle[1] > 150 && child_middle[1] < 215, "{child_middle:?}");
    assert!(popup_middle[0] > 150 && popup_middle[0] < 215, "{popup_middle:?}");
    save_strip("closing-with-subsurface-and-popup", &strip, (76, 76, 600, 380));
    assert_closing_over(&mut koema_comp, &mut screen);
}

#[test]
fn an_x11_window_closes_the_same_way_destroyed_unmapped_or_with_its_app_gone() {
    use smithay::{reexports::wayland_server::Resource, wayland::seat::WaylandFocus};
    use x11rb::{connection::Connection, protocol::xproto::ConnectionExt};
    for how in ["destroyed", "unmapped", "disconnected"] {
        let mut koema_comp = common::x11::XHeadless::new();
        let app = koema_comp.open_x11_app("Janela X11", false);
        let window = koema_comp.x11_window(&app).expect("the X11 window");
        let surface = window.wl_surface().unwrap().into_owned();
        let geometry = koema_comp.state.space.element_geometry(&window).unwrap();
        // in the content, below the title bar
        let centre = (
            geometry.loc.x + geometry.size.w / 2,
            geometry.loc.y + geometry.size.h / 2 + 16,
        );
        let mut screen = Screen::new(&koema_comp);
        assert!(screen.redraw_at(&mut koema_comp, ms(CLOSED_AT)), "{how}");
        match how {
            "destroyed" => {
                app.conn.destroy_window(app.window).unwrap();
                app.conn.flush().unwrap();
            }
            "unmapped" => {
                app.conn.unmap_window(app.window).unwrap();
                app.conn.flush().unwrap();
            }
            _ => drop(app),
        }
        koema_comp.pump_until("the X11 window to go", |k| k.state.space.elements().count() == 0);
        // XWayland destroys its surface right after, in each case: the picture outlives it
        koema_comp.pump_until("its surface to go", |_| !surface.is_alive());
        let middle = closing_frames(&mut koema_comp, &mut screen, &[75]);
        let faded = pixel(&middle[0], centre.0, centre.1);
        assert!(
            faded[0] > 150 && faded[0] < 215 && faded[1] < 40,
            "{how}: the app's red, a little faded: {faded:?}"
        );
        assert_closing_over(&mut koema_comp, &mut screen);
    }
}

#[test]
fn a_window_drawn_by_the_video_card_closes_with_its_last_picture_after_its_app_is_gone() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let mut importer = software_renderer();
    koema_comp
        .state
        .create_dmabuf_global(&screen.renderer, move |dmabuf| {
            importer.import_dmabuf(dmabuf, None).is_ok()
        });
    let mut app = opening_window(&mut koema_comp, false);
    let dmabuf: zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1 = app.client.bind(3);
    let buffer = app.client.dmabuf_buffer(&dmabuf, 400, 300, |_, _| GREEN);
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.damage_buffer(0, 0, 400, 300);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    assert!(screen.redraw_at(&mut koema_comp, ms(CLOSED_AT)));
    assert_eq!(pixel(&screen.pixels(), 300, 282), [0, 255, 0, 255]);

    drop(app);
    koema_comp.dispatch();
    let middle = closing_frames(&mut koema_comp, &mut screen, &[75]);
    let centre = pixel(&middle[0], 300, 282);
    assert!(
        centre[1] > 150 && centre[1] < 215 && centre[2] < 40,
        "the dmabuf's green, a little faded: {centre:?}"
    );
    assert_closing_over(&mut koema_comp, &mut screen);
}

// Minimising: the window leaves at once, its picture shrinks into its icon on the
// Barra de Tarefas; restored, it grows from there back to its place. Both are a progress along
// one fixed path, which turns around from where it is.

#[test]
fn a_window_minimises_into_its_icon_its_shape_kept_fading_over_the_last_part_of_the_way() {
    let live = rect(100.0, 300.0, 400.0, 332.0);
    let icon = rect(616.0, 676.0, 48.0, 40.0);
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
    assert_eq!(
        animation::minimizing(live, Some(icon), 1.0),
        Picture {
            rect: live,
            alpha: 1.0
        },
        "at rest"
    );
    let there = animation::minimizing(live, Some(icon), 0.0);
    assert_eq!(there.alpha, 0.0);
    // 400x332 into 48x40: 48x39.84, centred in the icon
    let r = there.rect;
    assert!(
        close(r.loc.x, 616.0) && close(r.loc.y, 676.08) && close(r.size.w, 48.0) && close(r.size.h, 39.84),
        "{r:?}"
    );
    // halfway in time is halfway along: the curve runs the same either way
    let half = animation::minimizing(live, Some(icon), 0.5);
    assert!(
        close(half.rect.loc.x, 358.0) && close(half.rect.size.w, 224.0),
        "{half:?}"
    );
    assert_eq!(half.alpha, 1.0);
    for x in [0.1, 0.25, 0.4] {
        let (a, b) = (Curve::EASE_IN_OUT.at(x), Curve::EASE_IN_OUT.at(1.0 - x));
        assert!(close(a + b, 1.0), "{x}: {a} + {b}");
    }
    let mut last = animation::minimizing(live, Some(icon), 1.0);
    for step in (0..100).rev() {
        let shown = f64::from(step) / 100.0;
        let p = animation::minimizing(live, Some(icon), shown);
        assert!(
            p.rect.loc.x >= last.rect.loc.x && p.rect.size.w <= last.rect.size.w,
            "{step}"
        );
        assert!(p.alpha <= last.alpha, "{step}");
        // opaque for the first 70% of the way
        let way = Curve::EASE_IN_OUT.at(1.0 - shown);
        assert_eq!(p.alpha == 1.0, way <= 0.7, "{step}");
        last = p;
    }
    // with no icon to go to: in place, as it closes
    assert_eq!(
        animation::minimizing(live, None, 0.4),
        animation::closing(live, 0.4)
    );
}

#[test]
fn a_progress_turned_around_goes_back_from_where_it_is() {
    let going = Progress {
        from: 1.0,
        to: 0.0,
        start: ms(1000),
    };
    let back = going.toward(1.0, ms(250), ms(1100));
    assert!((back.from - 0.6).abs() < 1e-9 && back.to == 1.0 && back.start == ms(1100));
    assert!((back.at(ms(250), ms(1150)) - going.at(ms(250), ms(1050))).abs() < 1e-9);
    assert_eq!(back.at(ms(250), ms(1200)), 1.0, "back in the time it took");
}

/// When the tests minimise a window, on the animations' clock: long after it opened.
const MINIMIZED_AT: u64 = 1000;

/// A window's button on the bar, relative to the bar's surface, as the Koema Shell sends it.
const ICON_ON_BAR: (i32, i32, i32, i32) = (616, 4, 48, 40);

/// The bar's colour, opaque, so what passes behind it is hidden.
const BAR_GREY: [u8; 4] = [60, 60, 60, 255];

/// A launcher's icon on the bar.
const ICON_GREY: [u8; 4] = [200, 200, 200, 255];

/// The Koema Shell's bar, grey, on the bottom 48 px of the `output`th monitor (the one Koema Comp
/// picks if `None`), and its window list, on one connection as in the shell.
fn bar_and_list(koema_comp: &mut Headless, output: Option<usize>) -> (TestClient, Bar) {
    let mut list = koema_comp.connect_toplevel_list();
    let wl_output = output.map(|index| list.bind_output(index));
    koema_comp.roundtrip(&mut list);
    let bar = open_bar_on(koema_comp, &mut list, wl_output.as_ref());
    paint_bar(koema_comp, &mut list, &bar, false);
    (list, bar)
}

/// The bar grey, with a light square at `ICON_ON_BAR` if `icon`.
fn paint_bar(koema_comp: &mut Headless, c: &mut TestClient, bar: &Bar, icon: bool) {
    let shm: wayland_client::protocol::wl_shm::WlShm = c.bind(1);
    let width = OUTPUT_SIZE.0;
    let (x, y, w, h) = ICON_ON_BAR;
    let colour = |px: i32, py: i32| match icon && (x..x + w).contains(&px) && (y..y + h).contains(&py) {
        true => ICON_GREY,
        false => BAR_GREY,
    };
    let buffer = c.painted_buffer(&shm, width, BAR_HEIGHT as i32, Some(colour));
    bar.surface.attach(Some(&buffer), 0, 0);
    bar.surface.damage_buffer(0, 0, width, BAR_HEIGHT as i32);
    bar.surface.commit();
    koema_comp.roundtrip(c);
}

/// Tells Koema Comp, as the shell does, that the window list's `index`th window has its button at
/// `at` on `bar`.
fn tell_icon(
    koema_comp: &mut Headless,
    list: &mut TestClient,
    index: usize,
    bar: &Bar,
    at: (i32, i32, i32, i32),
) {
    koema_comp.roundtrip(list);
    let handle = list.events.toplevels[index].handle.clone();
    handle.set_rectangle(&bar.surface, at.0, at.1, at.2, at.3);
    koema_comp.roundtrip(list);
}

/// A framed 400x300 window at (`x`, 300), blue with a white corner, at rest.
fn window_at(koema_comp: &mut Headless, x: i32) -> App {
    let mut app = koema_comp.open_decorated_app(400, 300, None);
    koema_comp.place(&app, x, 300);
    paint(koema_comp, &mut app, 400, 300);
    app
}

/// The bar and, if `window`, the window of [`window_at`] at rest, drawn from scratch.
fn bar_scene(window: bool) -> Vec<u8> {
    let mut koema_comp = Headless::new();
    let _bar = bar_and_list(&mut koema_comp, None);
    let _app = window.then(|| window_at(&mut koema_comp, 100));
    render(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    )
}

/// The bar, a window, with its icon on the bar if `icon`, drawn at rest at `MINIMIZED_AT`.
fn minimizable(koema_comp: &mut Headless, screen: &mut Screen, icon: bool) -> (TestClient, Bar, App) {
    let (mut list, bar) = bar_and_list(koema_comp, None);
    let app = window_at(koema_comp, 100);
    if icon {
        tell_icon(koema_comp, &mut list, 0, &bar, ICON_ON_BAR);
    }
    assert!(screen.redraw_at(koema_comp, ms(MINIMIZED_AT)));
    (list, bar, app)
}

/// Asks, through the window list, to minimise (or restore) its `index`th window.
fn set_minimized(koema_comp: &mut Headless, list: &mut TestClient, index: usize, minimized: bool) {
    koema_comp.roundtrip(list);
    let handle = &list.events.toplevels[index].handle;
    if minimized {
        handle.set_minimized();
    } else {
        handle.unset_minimized();
    }
    koema_comp.roundtrip(list);
}

/// The screen at each of `times` (ms on the animations' clock), each a frame drawn with the
/// next check queued.
fn frames_at(koema_comp: &mut Headless, screen: &mut Screen, times: &[u64]) -> Vec<Vec<u8>> {
    times
        .iter()
        .map(|&at| {
            assert!(screen.redraw_at(koema_comp, ms(at)), "{at} ms: a frame");
            assert!(
                koema_comp.state.redraw_queued_on(&screen.output),
                "{at} ms: the next one queued"
            );
            screen.pixels()
        })
        .collect()
}

/// The last frame at `at`, then nothing kept, nothing queued and nothing drawn again.
fn assert_over_at(koema_comp: &mut Headless, screen: &mut Screen, at: u64) {
    assert!(screen.redraw_at(koema_comp, ms(at)), "the last frame");
    assert_eq!(screen.effects.kept_pictures(), 0, "no picture drawn");
    // freed on the last frame, the card's driver took up to 6 ms of it
    assert_eq!(
        screen.effects.textures_let_go(),
        1,
        "its texture freed on the next check"
    );
    assert!(
        !koema_comp.state.redraw_queued_on(&screen.output),
        "nothing queued"
    );
    koema_comp.dispatch();
    assert_eq!(koema_comp.state.minimizing_windows(), 0);
    assert!(!screen.redraw_at(koema_comp, ms(at + 17)), "nothing drawn");
    assert_eq!(screen.effects.textures_let_go(), 0, "the texture freed");
}

/// Of a screen, from the window at (100, 300) and its shadow down to the bar's bottom.
const PATH_PART: (i32, i32, i32, i32) = (76, 276, 600, 444);

fn max_difference(a: &[u8], b: &[u8]) -> u8 {
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
}

#[test]
fn a_minimised_window_shrinks_into_its_icon_in_front_of_the_bar_and_grows_back_from_it() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut list, _bar, app) = minimizable(&mut koema_comp, &mut screen, true);
    let at_rest = screen.pixels();
    let window = koema_comp.window(&app);
    assert_eq!(
        koema_comp.state.minimize_target(&window),
        Some(Rectangle::new((616, 676).into(), (48, 40).into()))
    );

    set_minimized(&mut koema_comp, &mut list, 0, true);
    assert!(koema_comp.state.is_minimized(&window), "minimised at once");
    let times = [0, 33, 67, 100, 150, 183, 200, 233].map(|t| MINIMIZED_AT + t);
    let frames = frames_at(&mut koema_comp, &mut screen, &times);
    let first = max_difference(&frames[0], &at_rest);
    assert!(first <= 1, "the first frame is the window at rest: {first}");
    for pair in frames.windows(2) {
        assert!(pair[0] != pair[1], "each frame changes");
    }
    // 150 ms: 66% of the way, 167x138 at (442, 549), its bottom 16 px in front of the bar
    let middle = frames[4].clone();
    assert_matches_reference("minimizing-middle", (600, 444), &crop(&middle, PATH_PART));
    assert_eq!(pixel(&middle, 520, 640), [0, 80, 255, 255], "the app's blue");
    assert_eq!(pixel(&middle, 520, 680), [0, 80, 255, 255], "in front of the bar");
    assert!(pixel(&middle, 300, 450)[2] < 30, "no longer where it was");
    save_strip("minimizing-key-frames", &frames, PATH_PART);
    assert_over_at(&mut koema_comp, &mut screen, MINIMIZED_AT + 250);
    assert!(
        screen.pixels() == bar_scene(false),
        "the last frame shows the bar alone"
    );

    const RESTORED_AT: u64 = MINIMIZED_AT + 2000;
    koema_comp.state.clock = Clock::Fixed(ms(RESTORED_AT));
    set_minimized(&mut koema_comp, &mut list, 0, false);
    assert!(!koema_comp.state.is_minimized(&window), "back at once");
    let times = [0, 17, 50, 100, 150, 200, 233].map(|t| RESTORED_AT + t);
    let frames = frames_at(&mut koema_comp, &mut screen, &times);
    for pair in frames[1..].windows(2) {
        assert!(pair[0] != pair[1], "each frame changes");
    }
    // the same path backwards: 100 ms from the icon is 150 ms toward it
    let back = max_difference(&frames[3], &middle);
    assert!(back <= 1, "the same picture coming back: {back}");
    save_strip("restoring-key-frames", &frames, PATH_PART);
    assert_over_at(&mut koema_comp, &mut screen, RESTORED_AT + 250);
    assert!(
        screen.pixels() == at_rest,
        "it ends exactly at its place, the live window"
    );
}

#[test]
fn restored_while_it_minimises_a_window_goes_back_from_where_it_was_and_ends_at_its_place() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut list, _bar, app) = minimizable(&mut koema_comp, &mut screen, true);
    let at_rest = screen.pixels();
    set_minimized(&mut koema_comp, &mut list, 0, true);
    let early = frames_at(&mut koema_comp, &mut screen, &[MINIMIZED_AT + 50]).remove(0);
    let turned = frames_at(&mut koema_comp, &mut screen, &[MINIMIZED_AT + 100]).remove(0);

    set_minimized(&mut koema_comp, &mut list, 0, false);
    assert!(!koema_comp.state.is_minimized(&koema_comp.window(&app)));
    let after = frames_at(
        &mut koema_comp,
        &mut screen,
        &[MINIMIZED_AT + 100, MINIMIZED_AT + 150],
    );
    assert!(max_difference(&after[0], &turned) <= 1, "from where it was");
    assert!(max_difference(&after[1], &early) <= 1, "back along the same path");
    assert_over_at(&mut koema_comp, &mut screen, MINIMIZED_AT + 200);
    assert!(
        screen.pixels() == at_rest,
        "at its place, in the time it took to get there"
    );

    // and minimised while it comes back: from where it got to, gone in as long
    const AGAIN: u64 = MINIMIZED_AT + 1000;
    koema_comp.state.clock = Clock::Fixed(ms(AGAIN));
    set_minimized(&mut koema_comp, &mut list, 0, true);
    koema_comp.state.clock = Clock::Fixed(ms(AGAIN + 2000));
    set_minimized(&mut koema_comp, &mut list, 0, false);
    let early = frames_at(&mut koema_comp, &mut screen, &[AGAIN + 2050]).remove(0);
    let turned = frames_at(&mut koema_comp, &mut screen, &[AGAIN + 2100]).remove(0);
    set_minimized(&mut koema_comp, &mut list, 0, true);
    let after = frames_at(&mut koema_comp, &mut screen, &[AGAIN + 2100, AGAIN + 2150]);
    assert!(max_difference(&after[0], &turned) <= 1, "from where it was");
    assert!(max_difference(&after[1], &early) <= 1, "back along the same path");
    assert_over_at(&mut koema_comp, &mut screen, AGAIN + 2200);
    assert!(screen.pixels() == bar_scene(false), "gone");
}

#[test]
fn a_window_with_no_icon_minimises_in_place_as_it_closes() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut list, _bar, app) = minimizable(&mut koema_comp, &mut screen, false);
    assert_eq!(koema_comp.state.minimize_target(&koema_comp.window(&app)), None);
    set_minimized(&mut koema_comp, &mut list, 0, true);
    // halfway, 125 of 250 ms, is where a closing is halfway, 83 of 167 ms
    let minimizing = frames_at(&mut koema_comp, &mut screen, &[MINIMIZED_AT + 125]).remove(0);

    let mut other = Headless::new();
    let mut other_screen = Screen::new(&other);
    let (_list, _bar, mut closed) = minimizable(&mut other, &mut other_screen, false);
    destroy_window(&mut other, &mut closed);
    let closing = frames_at(&mut other, &mut other_screen, &[MINIMIZED_AT + 83]).remove(0);
    let difference = max_difference(&minimizing, &closing);
    assert!(difference <= 1, "{difference}");
    assert_over_at(&mut koema_comp, &mut screen, MINIMIZED_AT + 250);
}

#[test]
fn a_window_with_no_icon_comes_back_in_place_as_one_opens_and_not_by_the_exit_curve() {
    use animation::Curve;
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut list, _bar, app) = minimizable(&mut koema_comp, &mut screen, false);
    let geometry = koema_comp.geometry(&app);
    let (x, y) = (
        geometry.loc.x + geometry.size.w / 2,
        geometry.loc.y + geometry.size.h / 2,
    );
    set_minimized(&mut koema_comp, &mut list, 0, true);
    assert_over_at(&mut koema_comp, &mut screen, MINIMIZED_AT + 250);
    let behind = pixel(&screen.pixels(), x, y)[2];
    const RESTORED_AT: u64 = MINIMIZED_AT + 2000;
    koema_comp.state.clock = Clock::Fixed(ms(RESTORED_AT));
    set_minimized(&mut koema_comp, &mut list, 0, false);
    let frames = frames_at(&mut koema_comp, &mut screen, &[RESTORED_AT + 17]);
    // the window's blue is 255 at rest: how much of it shows is its opacity
    let seen = f64::from(pixel(&frames[0], x, y)[2].saturating_sub(behind)) / f64::from(255 - behind);
    let shown = 17.0 / animation::MINIMIZING.as_millis() as f64;
    let (entry, exit) = (Curve::MOVEMENT.at(shown), Curve::EXIT.at_leaving(shown));
    assert!(
        (seen - entry).abs() < 0.08,
        "17 ms back: {seen:.2} seen, an opening's {entry:.2}"
    );
    assert!((seen - exit).abs() > 0.15, "and not the exit curve's {exit:.2}");
}

#[test]
fn koema_comp_keeps_a_windows_icon_in_screen_coordinates_on_its_monitors_bar_only() {
    let mut koema_comp = Headless::new();
    let right = koema_comp.add_output(OUTPUT_SIZE);
    let (mut list, left_bar) = bar_and_list(&mut koema_comp, Some(0));
    let (mut right_list, right_bar) = bar_and_list(&mut koema_comp, Some(1));
    let app = window_at(&mut koema_comp, 1280 + 100);
    let window = koema_comp.window(&app);
    assert_eq!(koema_comp.state.output_of(&window), Some(right.clone()));
    assert_eq!(koema_comp.state.minimize_target(&window), None, "none told yet");

    // the other monitor's bar is not the window's
    tell_icon(&mut koema_comp, &mut list, 0, &left_bar, ICON_ON_BAR);
    assert_eq!(koema_comp.state.minimize_target(&window), None);
    tell_icon(&mut koema_comp, &mut right_list, 0, &right_bar, ICON_ON_BAR);
    let on_right = Rectangle::new((1280 + 616, 676).into(), (48, 40).into());
    assert_eq!(koema_comp.state.minimize_target(&window), Some(on_right));

    // its picture goes there, on the right monitor
    let mut screen = Screen::on(&koema_comp, &right);
    assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT)));
    set_minimized(&mut koema_comp, &mut right_list, 0, true);
    let middle = frames_at(&mut koema_comp, &mut screen, &[MINIMIZED_AT + 150]).remove(0);
    assert_eq!(
        pixel(&middle, 520, 640),
        [0, 80, 255, 255],
        "on its way to the icon"
    );

    // 0x0 forgets it; so does the bar going
    tell_icon(&mut koema_comp, &mut right_list, 0, &right_bar, (0, 0, 0, 0));
    set_minimized(&mut koema_comp, &mut right_list, 0, false);
    assert_eq!(koema_comp.state.minimize_target(&window), None);
    tell_icon(&mut koema_comp, &mut right_list, 0, &right_bar, ICON_ON_BAR);
    assert_eq!(koema_comp.state.minimize_target(&window), Some(on_right));
    right_bar.layer.destroy();
    right_bar.surface.destroy();
    koema_comp.roundtrip(&mut right_list);
    assert_eq!(koema_comp.state.minimize_target(&window), None, "the bar is gone");
}

#[test]
fn the_focus_the_clicks_and_the_window_list_change_when_it_starts_minimising_or_restoring() {
    use foreign_toplevel::State as Listed;
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut list, bar) = bar_and_list(&mut koema_comp, None);
    let mut behind = koema_comp.open_app(600, 500);
    koema_comp.place(&behind, 50, 50);
    paint_plain(&mut koema_comp, &mut behind, 600, 500, GREEN);
    let mut app = window_at(&mut koema_comp, 100);
    tell_icon(&mut koema_comp, &mut list, 1, &bar, ICON_ON_BAR);
    assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT)));
    koema_comp.sync(&mut [&mut behind, &mut app]);
    assert_eq!(app.client.events.keyboard_focus.as_ref(), Some(&app.surface));

    set_minimized(&mut koema_comp, &mut list, 1, true);
    koema_comp.sync(&mut [&mut behind, &mut app]);
    assert_eq!(
        behind.client.events.keyboard_focus.as_ref(),
        Some(&behind.surface),
        "before any frame"
    );
    let listed = |list: &TestClient, state| list.events.toplevels[1].is(state);
    assert!(listed(&list, Listed::Minimized) && !listed(&list, Listed::Activated));
    frames_at(&mut koema_comp, &mut screen, &[MINIMIZED_AT + 100]);
    // on its picture, which is on its way: the window behind gets it
    koema_comp.click(300.0, 450.0);
    koema_comp.sync(&mut [&mut behind, &mut app]);
    assert_eq!(
        behind.client.events.button_presses.len(),
        1,
        "the click reached it"
    );

    set_minimized(&mut koema_comp, &mut list, 1, false);
    koema_comp.sync(&mut [&mut behind, &mut app]);
    assert_eq!(app.client.events.keyboard_focus.as_ref(), Some(&app.surface));
    assert!(listed(&list, Listed::Activated) && !listed(&list, Listed::Minimized));
    let frames = frames_at(&mut koema_comp, &mut screen, &[MINIMIZED_AT + 150]);
    let left = pixel(&frames[0], 110, 400);
    assert_eq!(
        left,
        [0, 255, 0, 255],
        "its picture is still small: the window behind"
    );
    // at its final place, not on its picture
    koema_comp.click(110.0, 400.0);
    koema_comp.sync(&mut [&mut behind, &mut app]);
    assert_eq!(app.client.events.button_presses.len(), 1, "the click reached it");
    assert_eq!(behind.client.events.button_presses.len(), 1);
}

#[test]
fn an_x11_window_minimises_and_comes_back_the_same_way() {
    let mut koema_comp = common::x11::XHeadless::new();
    let (mut list, bar) = bar_and_list(&mut koema_comp, None);
    let app = koema_comp.open_x11_app("Janela X11", false);
    let window = koema_comp.x11_window(&app).expect("the X11 window");
    let geometry = koema_comp.state.space.element_geometry(&window).unwrap();
    let centre = (
        geometry.loc.x + geometry.size.w / 2,
        geometry.loc.y + geometry.size.h / 2 + 16,
    );
    tell_icon(&mut koema_comp, &mut list, 0, &bar, ICON_ON_BAR);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT)));
    let red = [255, 0, 0, 255];
    assert_eq!(pixel(&screen.pixels(), centre.0, centre.1), red);

    set_minimized(&mut koema_comp, &mut list, 0, true);
    assert!(koema_comp.state.is_minimized(&window));
    let frames = frames_at(&mut koema_comp, &mut screen, &[MINIMIZED_AT, MINIMIZED_AT + 150]);
    assert_eq!(pixel(&frames[0], centre.0, centre.1), red, "at rest at first");
    assert_ne!(pixel(&frames[1], centre.0, centre.1), red, "on its way");
    // its picture's middle, between the window's and the icon's
    let way = Curve::EASE_IN_OUT.at(150.0 / 250.0);
    let toward = |from: i32, to: i32| (f64::from(from) + f64::from(to - from) * way) as i32;
    let on_its_way = pixel(&frames[1], toward(centre.0, 640), toward(centre.1, 696));
    assert_eq!(on_its_way, red);
    assert_over_at(&mut koema_comp, &mut screen, MINIMIZED_AT + 250);

    koema_comp.state.clock = Clock::Fixed(ms(MINIMIZED_AT + 1000));
    set_minimized(&mut koema_comp, &mut list, 0, false);
    frames_at(&mut koema_comp, &mut screen, &[MINIMIZED_AT + 1100]);
    assert_over_at(&mut koema_comp, &mut screen, MINIMIZED_AT + 1250);
    assert_eq!(pixel(&screen.pixels(), centre.0, centre.1), red, "back");
}

#[test]
fn with_animations_off_or_of_no_duration_a_window_minimises_and_comes_back_at_the_first_frame() {
    for (name, text) in [
        ("no-clock", None),
        ("animations-off", Some("[animations]\nenabled = false\n")),
        (
            "animations-of-no-duration",
            Some("[animations]\nduration_factor = 0\n"),
        ),
    ] {
        let mut koema_comp = Headless::new();
        let clock = match text {
            Some(text) => {
                koema_comp.configure(name, text);
                assert_eq!(koema_comp.state.config_errors, vec![], "{name}");
                Clock::Fixed(ms(MINIMIZED_AT))
            }
            None => Clock::Off,
        };
        let mut screen = Screen::new(&koema_comp);
        let (mut list, bar) = bar_and_list(&mut koema_comp, None);
        let _app = window_at(&mut koema_comp, 100);
        tell_icon(&mut koema_comp, &mut list, 0, &bar, ICON_ON_BAR);
        assert!(screen.redraw_with(&mut koema_comp, clock), "{name}");
        let at_rest = screen.pixels();
        for (minimized, shown) in [(true, bar_scene(false)), (false, at_rest)] {
            set_minimized(&mut koema_comp, &mut list, 0, minimized);
            assert_eq!(
                koema_comp.state.minimizing_windows(),
                0,
                "{name}: nothing animates"
            );
            assert!(screen.redraw_with(&mut koema_comp, clock), "{name}");
            assert!(screen.pixels() == shown, "{name}, minimised {minimized}: at once");
            assert!(!koema_comp.state.redraw_queued_on(&screen.output), "{name}");
            assert_eq!(screen.effects.kept_pictures(), 0, "{name}");
        }
    }
}

// The Gênio: with `[animations] minimize = "genie"`, the picture funnels into its
// icon instead of shrinking, one shader on one rectangle finding, for each pixel of the screen,
// the point of the picture drawn there.

/// The whole picture of the window of [`window_at`] at (100, 300), its shadow included.
const WHOLE: (f64, f64, f64, f64) = (84.0, 284.0, 432.0, 364.0);

fn genie(icon: Rectangle<f64, Logical>, way: f64) -> Genie<Logical> {
    let (x, y, w, h) = WHOLE;
    Genie::new(rect(x, y, w, h), icon, way).expect("the icon is below the window's top")
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-9
}

#[test]
fn the_genies_rows_start_at_the_windows_edges_and_end_at_the_icons() {
    let icon = rect(616.0, 676.0, 48.0, 40.0);
    let start = genie(icon, 0.0);
    assert_eq!((start.top(), start.bottom()), (284.0, 648.0));
    for y in [284.0, 400.0, 647.0] {
        assert_eq!((start.left(y), start.right(y)), (84.0, 516.0), "{y}");
    }
    let end = genie(icon, 1.0);
    assert_eq!((end.top(), end.bottom()), (676.0, 716.0));
    for y in [676.0, 690.0, 716.0] {
        assert_eq!((end.left(y), end.right(y)), (616.0, 664.0), "{y}");
    }
    // halfway through the bend: the bottom halfway down, the sides half bent
    let bending = genie(icon, 0.2);
    assert_eq!((bending.top(), bending.bottom()), (284.0, 682.0));
    assert_eq!(bending.left(284.0), 84.0, "the top row stays the window's");
    // halfway from the window's top to the icon's the funnel is halfway: 0.5 of 0.5 bent
    assert!(
        near(bending.left(480.0), 84.0 + 532.0 * 0.25),
        "{}",
        bending.left(480.0)
    );
    // the bend done: the bottom in the icon, the top row still the window's
    let bent = genie(icon, 0.4);
    assert_eq!((bent.top(), bent.bottom()), (284.0, 716.0));
    assert_eq!((bent.left(284.0), bent.right(284.0)), (84.0, 516.0));
    assert_eq!((bent.left(700.0), bent.right(700.0)), (616.0, 664.0));
    // halfway down the funnel
    let sliding = genie(icon, 0.7);
    let top = sliding.top();
    assert!(near(top, 480.0) && sliding.bottom() == 716.0, "{top}");
    assert!(near(sliding.left(top), 350.0) && near(sliding.right(top), 590.0));
    // its box holds the soft edge, one pixel around the window at rest
    assert_eq!(start.bounds(), rect(83.0, 283.0, 434.0, 366.0));
}

#[test]
fn with_the_icon_left_under_the_centre_or_right_of_the_window_the_shape_never_crosses_itself() {
    for x in [20.0, 276.0, 1100.0] {
        let icon = rect(x, 676.0, 48.0, 40.0);
        let mut last = genie(icon, 0.0);
        for step in 0..=100 {
            let g = genie(icon, f64::from(step) / 100.0);
            let (top, bottom) = (g.top(), g.bottom());
            assert!(top < bottom, "{x} {step}: {top} {bottom}");
            assert!(
                top >= last.top() && bottom >= last.bottom(),
                "{x} {step}: down only"
            );
            let bounds = g.bounds();
            let mut row = top;
            let mut previous = (g.left(top), g.right(top));
            while row <= bottom {
                let (left, right) = (g.left(row), g.right(row));
                assert!(left < right, "{x} {step} {row}: {left} {right}");
                // each side leans one way only, toward the icon
                let toward = |moved: f64, from: f64, to: f64| moved * (to - from) >= 0.0;
                assert!(
                    toward(left - previous.0, WHOLE.0, icon.loc.x)
                        && toward(right - previous.1, WHOLE.0 + WHOLE.2, icon.loc.x + icon.size.w),
                    "{x} {step} {row}"
                );
                assert!(
                    bounds.loc.x < left && right < bounds.loc.x + bounds.size.w,
                    "{x} {step} {row}: {bounds:?}"
                );
                previous = (left, right);
                row += 1.0;
            }
            assert!(bounds.loc.y < top && bottom < bounds.loc.y + bounds.size.h);
            last = g;
        }
    }
}

/// A rectangle as x, y, width and height, in pixels.
type Part = (i32, i32, i32, i32);

/// The window's button on the bar left of the window of [`window_at`], under its centre and
/// right of it.
const ICONS: [(&str, Part); 3] = [
    ("left", (20, 4, 48, 40)),
    ("centre", (276, 4, 48, 40)),
    ("right", ICON_ON_BAR),
];

/// [`minimizable`] with `[animations] minimize` as given, at the high quality level, and the
/// window's icon at `icon` on the bar, if any.
fn minimizable_by(
    koema_comp: &mut Headless,
    screen: &mut Screen,
    minimize: &str,
    icon: Option<Part>,
) -> (TestClient, Bar, App) {
    // one file per test: the tests run side by side
    let name = format!("{minimize}-{:?}", std::thread::current().id());
    koema_comp.configure(&name, &format!("[animations]\nminimize = \"{minimize}\"\n"));
    assert_eq!(koema_comp.state.config_errors, vec![]);
    koema_comp.state.quality = Level::High;
    let (mut list, bar) = bar_and_list(koema_comp, None);
    let app = window_at(koema_comp, 100);
    if let Some(icon) = icon {
        tell_icon(koema_comp, &mut list, 0, &bar, icon);
    }
    assert!(screen.redraw_at(koema_comp, ms(MINIMIZED_AT)));
    (list, bar, app)
}

/// The Gênio of the window of [`window_at`] to the icon at `icon` on the bar, `way` of the way.
fn genie_to(icon: Part, way: f64) -> Genie<Logical> {
    let bar_top = f64::from(OUTPUT_SIZE.1) - f64::from(BAR_HEIGHT);
    let (x, y, w, h) = icon;
    let icon = rect(f64::from(x), bar_top + f64::from(y), f64::from(w), f64::from(h));
    genie(icon, way)
}

/// In `frame`, the app's blue spans each row the Gênio `g` says, above the bar: the shader
/// follows the functions.
fn assert_rows_follow(frame: &[u8], g: Genie<Logical>, what: &str) {
    // fading out, too, past 70% of the way
    let blue = |x: f64, y: i32| {
        let p = pixel(frame, x as i32, y);
        p[2] > 150 && p[0] < 50
    };
    let (top, bottom) = (g.top(), g.bottom());
    let mut rows = 0;
    // rows of the content below its white corner, of the whole picture's 364
    for v in [130.0, 200.0, 270.0, 330.0] {
        let y = (top + v / WHOLE.3 * (bottom - top)).floor();
        if y > 660.0 {
            continue;
        }
        let centre = y + 0.5;
        let (left, right) = (g.left(centre), g.right(centre));
        // the content is 400 of the whole picture's 432 px, 16 px in
        let scale = (right - left) / WHOLE.2;
        let (from, to) = (left + 16.0 * scale, left + 416.0 * scale);
        let y = y as i32;
        assert!(
            blue(from + 3.0, y) && blue(to - 3.0, y) && !blue(from - 3.0, y) && !blue(to + 3.0, y),
            "{what}, row {y}: the content from {from} to {to}"
        );
        rows += 1;
    }
    assert!(rows >= 2, "{what}: {rows} rows checked");
}

#[test]
fn with_the_genie_a_minimised_window_funnels_into_its_icon_and_comes_back_out_of_it() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut list, _bar, _app) = minimizable_by(&mut koema_comp, &mut screen, "genie", Some(ICON_ON_BAR));
    let at_rest = screen.pixels();
    set_minimized(&mut koema_comp, &mut list, 0, true);
    let times = [0, 33, 67, 100, 133, 167, 200, 233];
    let frames = frames_at(&mut koema_comp, &mut screen, &times.map(|t| MINIMIZED_AT + t));
    let first = max_difference(&frames[0], &at_rest);
    assert!(first <= 1, "the first frame is the window at rest: {first}");
    for pair in frames.windows(2) {
        assert!(pair[0] != pair[1], "each frame changes");
    }
    for (frame, t) in frames.iter().zip(times).filter(|(_, t)| (33..=167).contains(t)) {
        assert_rows_follow(frame, genie_to(ICON_ON_BAR, t as f64 / 250.0), &format!("{t} ms"));
    }
    // bending, the bottom in the bar, and sliding down the funnel
    assert_matches_reference("genie-bending", (600, 444), &crop(&frames[2], PATH_PART));
    assert_matches_reference("genie-sliding", (600, 444), &crop(&frames[5], PATH_PART));
    assert_over_at(&mut koema_comp, &mut screen, MINIMIZED_AT + 250);
    assert!(
        screen.pixels() == bar_scene(false),
        "the last frame shows the bar alone"
    );

    const RESTORED_AT: u64 = MINIMIZED_AT + 2000;
    koema_comp.state.clock = Clock::Fixed(ms(RESTORED_AT));
    set_minimized(&mut koema_comp, &mut list, 0, false);
    let back = frames_at(
        &mut koema_comp,
        &mut screen,
        &[0, 83, 150, 233].map(|t| RESTORED_AT + t),
    );
    // the same path backwards: the live window through the same shader
    assert!(
        max_difference(&back[1], &frames[5]) <= 1,
        "83 ms back is 167 ms there"
    );
    assert!(
        max_difference(&back[2], &frames[3]) <= 1,
        "150 ms back is 100 ms there"
    );
    assert_over_at(&mut koema_comp, &mut screen, RESTORED_AT + 250);
    assert!(screen.pixels() == at_rest, "it ends exactly at its place");
}

/// The frame just drawn at `at` against the same instant drawn again from scratch.
fn assert_as_drawn_from_scratch(koema_comp: &mut Headless, screen: &mut Screen, at: u64, what: &str) {
    assert_near_drawn_from_scratch(koema_comp, screen, at, what, 0);
}

/// [`assert_as_drawn_from_scratch`], each channel within `tolerance`.
fn assert_near_drawn_from_scratch(
    koema_comp: &mut Headless,
    screen: &mut Screen,
    at: u64,
    what: &str,
    tolerance: u8,
) {
    assert_near_drawn_from_scratch_at(koema_comp, screen, ms(at), what, tolerance);
}

fn assert_near_drawn_from_scratch_at(
    koema_comp: &mut Headless,
    screen: &mut Screen,
    at: Duration,
    what: &str,
    tolerance: u8,
) {
    let drawn = screen.pixels();
    screen.drawn_once = false;
    assert!(screen.redraw_at(koema_comp, at), "{what}");
    let scratch = screen.pixels();
    let differ = drawn
        .chunks(4)
        .zip(scratch.chunks(4))
        .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > tolerance))
        .count();
    assert_eq!(differ, 0, "{what}: pixels unlike the scene drawn from scratch");
}

#[test]
fn each_frame_of_the_genie_is_the_scene_drawn_from_scratch_and_the_shape_follows_the_icon() {
    let width = 700;
    for (name, icon) in ICONS {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let (mut list, _bar, _app) = minimizable_by(&mut koema_comp, &mut screen, "genie", Some(icon));
        let times: Vec<u64> = (0..15).map(|i| i * 17).chain([250]).collect();
        set_minimized(&mut koema_comp, &mut list, 0, true);
        let mut going = Vec::new();
        for &t in &times {
            assert!(
                screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT + t)),
                "{name} {t}"
            );
            assert_as_drawn_from_scratch(
                &mut koema_comp,
                &mut screen,
                MINIMIZED_AT + t,
                &format!("{name}, going, {t} ms"),
            );
            if (34..=170).contains(&t) {
                let g = genie_to(icon, t as f64 / 250.0);
                assert_rows_follow(&screen.pixels(), g, &format!("{name}, going, {t} ms"));
            }
            going.push(screen.pixels());
        }
        assert!(screen.pixels() == bar_scene(false), "{name}: nothing left");
        const RESTORED_AT: u64 = MINIMIZED_AT + 2000;
        koema_comp.state.clock = Clock::Fixed(ms(RESTORED_AT));
        set_minimized(&mut koema_comp, &mut list, 0, false);
        for &t in &times {
            assert!(
                screen.redraw_at(&mut koema_comp, ms(RESTORED_AT + t)),
                "{name} {t}"
            );
            assert_as_drawn_from_scratch(
                &mut koema_comp,
                &mut screen,
                RESTORED_AT + t,
                &format!("{name}, back, {t} ms"),
            );
        }
        // the icon outlined on the copies, so the strips show where the funnel ends
        let outline = |mut frame: Vec<u8>| {
            let (x, y, w, h) = icon;
            let top = OUTPUT_SIZE.1 - BAR_HEIGHT as i32 + y;
            for (px, py) in (x..x + w)
                .flat_map(|px| [(px, top), (px, top + h - 1)])
                .chain((top..top + h).flat_map(|py| [(x, py), (x + w - 1, py)]))
            {
                let at = ((py * OUTPUT_SIZE.0 + px) * 4) as usize;
                frame[at..at + 4].copy_from_slice(&[255, 200, 0, 255]);
            }
            frame
        };
        let key: Vec<_> = [0, 2, 4, 6, 8, 10, 12, 14]
            .map(|i| outline(going[i].clone()))
            .into();
        save_strip(&format!("genie-{name}-minimizing"), &key, (0, 276, width, 444));
    }
}

/// A 200x100 Painel of the shell's in the monitor's top right corner, far from any Gênio of
/// [`window_at`], with a Desfoque on all of it; clear but for an 8x8 translucent square at
/// (`x`, 40), in front of its Desfoque, with the old square at `old_x` and the new one damaged.
fn paint_far_painel(koema_comp: &mut Headless, c: &mut TestClient, painel: &Bar, old_x: i32, x: i32) {
    let shm: wayland_client::protocol::wl_shm::WlShm = c.bind(1);
    let square = move |px: i32, py: i32| match (x..x + 8).contains(&px) && (40..48).contains(&py) {
        true => [255, 255, 255, 128],
        false => [0; 4],
    };
    painel
        .surface
        .attach(Some(&c.painted_buffer(&shm, 200, 100, Some(square))), 0, 0);
    painel.surface.damage_buffer(old_x, 40, 8, 8);
    painel.surface.damage_buffer(x, 40, 8, 8);
    painel.surface.commit();
    koema_comp.roundtrip(c);
}

fn open_far_painel(koema_comp: &mut Headless, c: &mut TestClient) -> Bar {
    use koema_protocol::client::koema_effects_manager_v1::KoemaEffectsManagerV1;
    use wayland_protocols_wlr::layer_shell::v1::client::{
        zwlr_layer_shell_v1, zwlr_layer_surface_v1::Anchor,
    };
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = c.bind(4);
    let surface = compositor.create_surface(&c.qh, ());
    let top = zwlr_layer_shell_v1::Layer::Top;
    let layer = layer_shell.get_layer_surface(&surface, None, top, "painel".into(), &c.qh, ());
    layer.set_anchor(Anchor::Top | Anchor::Right);
    layer.set_size(200, 100);
    surface.commit();
    koema_comp.roundtrip(c);
    let (serial, _, _) = *c.events.layer_configures.last().expect("layer configure");
    layer.ack_configure(serial);
    let manager: KoemaEffectsManagerV1 = c.bind(2);
    let effects = manager.get_surface_effects(&surface, &c.qh, ());
    effects.set_blur(0, 0, 200, 100, 0, 3);
    let painel = Bar { surface, layer };
    paint_far_painel(koema_comp, c, &painel, 0, 0);
    painel
}

/// The Gênio's element keeps its `Id` from one frame to the next.
/// A new one at every frame was an element gone for Smithay's damage tracker, which then counts
/// even what changes in front of a Desfoque as behind it (`force_effect_redraw`, see the
/// Tests in tests/drawing.rs), so a Desfoque far from the Gênio was captured again at
/// every frame.
#[test]
fn a_desfoque_the_genie_never_reaches_is_not_captured_again_while_it_funnels() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let mut shell = koema_comp.connect_shell();
    let painel = open_far_painel(&mut koema_comp, &mut shell);
    let (mut list, _bar, _app) = minimizable_by(&mut koema_comp, &mut screen, "genie", Some(ICON_ON_BAR));
    let region = Rectangle::<i32, Physical>::new((OUTPUT_SIZE.0 - 200, 0).into(), (200, 100).into());
    set_minimized(&mut koema_comp, &mut list, 0, true);
    // the first frame: the live window is gone from the list, which re-captures by right
    assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT)));
    let recaptured: Vec<bool> = (1..=13)
        .map(|frame| {
            let x = 10 * frame;
            paint_far_painel(&mut koema_comp, &mut shell, &painel, x - 10, x);
            let at = MINIMIZED_AT + 17 * frame as u64;
            assert!(screen.redraw_at(&mut koema_comp, ms(at)), "{at} ms: a frame");
            screen.damage.iter().any(|d| d.contains_rect(region))
        })
        .collect();
    assert_eq!(recaptured, [false; 13], "the Painel's Desfoque captured again");
}

#[test]
fn at_the_low_level_or_with_no_icon_the_genie_is_the_shrink() {
    for (what, icon, quality) in [
        ("low", Some(ICON_ON_BAR), Level::Low),
        ("no icon", None, Level::High),
    ] {
        let frames = |minimize: &str| {
            let mut koema_comp = Headless::new();
            let mut screen = Screen::new(&koema_comp);
            let (mut list, _bar, _app) = minimizable_by(&mut koema_comp, &mut screen, minimize, icon);
            koema_comp.state.quality = quality;
            set_minimized(&mut koema_comp, &mut list, 0, true);
            let mut frames = frames_at(
                &mut koema_comp,
                &mut screen,
                &[50, 125, 200].map(|t| MINIMIZED_AT + t),
            );
            assert_over_at(&mut koema_comp, &mut screen, MINIMIZED_AT + 250);
            koema_comp.state.clock = Clock::Fixed(ms(MINIMIZED_AT + 1000));
            set_minimized(&mut koema_comp, &mut list, 0, false);
            frames.extend(frames_at(
                &mut koema_comp,
                &mut screen,
                &[50, 125].map(|t| MINIMIZED_AT + 1000 + t),
            ));
            frames
        };
        assert!(frames("genie") == frames("shrink"), "{what}");
    }
}

#[test]
fn the_minimize_key_is_read_again_when_the_file_is_saved() {
    let at_150 = |minimize: &str| {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let (mut list, _bar, _app) =
            minimizable_by(&mut koema_comp, &mut screen, minimize, Some(ICON_ON_BAR));
        set_minimized(&mut koema_comp, &mut list, 0, true);
        frames_at(&mut koema_comp, &mut screen, &[MINIMIZED_AT + 150]).remove(0)
    };
    let (genie, shrink) = (at_150("genie"), at_150("shrink"));
    assert!(genie != shrink);

    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut list, _bar, _app) = minimizable_by(&mut koema_comp, &mut screen, "genie", Some(ICON_ON_BAR));
    for (start, minimize, expected) in [
        (MINIMIZED_AT, "genie", &genie),
        (MINIMIZED_AT + 2000, "shrink", &shrink),
    ] {
        koema_comp.configure("saved", &format!("[animations]\nminimize = \"{minimize}\"\n"));
        koema_comp.state.clock = Clock::Fixed(ms(start));
        set_minimized(&mut koema_comp, &mut list, 0, true);
        let frame = frames_at(&mut koema_comp, &mut screen, &[start + 150]).remove(0);
        assert!(max_difference(&frame, expected) == 0, "{minimize}");
        assert_over_at(&mut koema_comp, &mut screen, start + 250);
        koema_comp.state.clock = Clock::Fixed(ms(start + 1000));
        set_minimized(&mut koema_comp, &mut list, 0, false);
        assert!(screen.redraw_at(&mut koema_comp, ms(start + 1250)));
    }
}

#[test]
fn restored_while_it_funnels_a_window_goes_back_from_where_it_was() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut list, _bar, _app) = minimizable_by(&mut koema_comp, &mut screen, "genie", Some(ICON_ON_BAR));
    let at_rest = screen.pixels();
    set_minimized(&mut koema_comp, &mut list, 0, true);
    let early = frames_at(&mut koema_comp, &mut screen, &[MINIMIZED_AT + 50]).remove(0);
    let turned = frames_at(&mut koema_comp, &mut screen, &[MINIMIZED_AT + 150]).remove(0);
    set_minimized(&mut koema_comp, &mut list, 0, false);
    let after = frames_at(
        &mut koema_comp,
        &mut screen,
        &[MINIMIZED_AT + 150, MINIMIZED_AT + 250],
    );
    assert!(max_difference(&after[0], &turned) <= 1, "from where it was");
    assert!(max_difference(&after[1], &early) <= 1, "back along the same path");
    assert_over_at(&mut koema_comp, &mut screen, MINIMIZED_AT + 300);
    assert!(screen.pixels() == at_rest, "at its place, in the time it took");

    // and minimised while it comes back: the live window handed over to its frozen picture
    const AGAIN: u64 = MINIMIZED_AT + 1000;
    koema_comp.state.clock = Clock::Fixed(ms(AGAIN));
    set_minimized(&mut koema_comp, &mut list, 0, true);
    koema_comp.state.clock = Clock::Fixed(ms(AGAIN + 2000));
    set_minimized(&mut koema_comp, &mut list, 0, false);
    let early = frames_at(&mut koema_comp, &mut screen, &[AGAIN + 2050]).remove(0);
    let turned = frames_at(&mut koema_comp, &mut screen, &[AGAIN + 2150]).remove(0);
    set_minimized(&mut koema_comp, &mut list, 0, true);
    let after = frames_at(&mut koema_comp, &mut screen, &[AGAIN + 2150, AGAIN + 2250]);
    assert!(max_difference(&after[0], &turned) <= 1, "from where it was");
    assert!(max_difference(&after[1], &early) <= 1, "back along the same path");
    assert_over_at(&mut koema_comp, &mut screen, AGAIN + 2300);
    assert!(screen.pixels() == bar_scene(false), "gone");
}

#[test]
fn the_genie_only_funnels_down_into_an_icon_below_the_windows_top() {
    let (x, y, w, h) = WHOLE;
    let window = rect(x, y, w, h);
    assert!(Genie::new(window, rect(616.0, 200.0, 48.0, 40.0), 0.5).is_none());
    assert!(Genie::new(window, rect(616.0, 284.0, 48.0, 40.0), 0.5).is_none());
    assert!(Genie::new(window, rect(616.0, 285.0, 48.0, 40.0), 0.5).is_some());
}

// The Áreas de Trabalho slide.

// xkb keycodes are evdev codes + 8
const KEY_LEFTCTRL: Keycode = Keycode::new(29 + 8);
const NEW: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, Keycode::new(32 + 8)];
const NEXT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_RIGHT];
const PREVIOUS: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFT];
const MOVE_NEXT: [Keycode; 4] = [KEY_LEFTALT, KEY_LEFTCTRL, KEY_LEFTSHIFT, KEY_RIGHT];
// in the window mode
const REMOVE: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTCTRL, Keycode::new(17 + 8)];

/// When the tests switch Áreas, on the animations' clock.
const SWITCHED_AT: u64 = 1000;

const RED: [u8; 4] = [0, 0, 255, 255];
/// The windows' colours on screen, RGBA.
const BLUE_SEEN: [u8; 4] = [0, 80, 255, 255];
const GREEN_SEEN: [u8; 4] = [0, 255, 0, 255];
const RED_SEEN: [u8; 4] = [255, 0, 0, 255];

/// What the slide tests keep open: the shell's bar, list and wallpaper, and a window on each
/// Área: Área 1's blue with a white corner at (760, 100), Área 2's green at (120, 200) and
/// Área 3's, if any, red at (440, 150), each 400x300 with a Moldura.
struct Areas {
    _shell: (TestClient, Bar, TestClient),
    first: App,
    second: App,
    _third: Option<App>,
}

/// The slide tests' Áreas, set up with nothing animating, Área 1 shown and drawn at rest at
/// `SWITCHED_AT`.
fn slide_scene(koema_comp: &mut Headless, screen: &mut Screen, third: bool) -> Areas {
    let (list, bar) = bar_and_list(koema_comp, None);
    let mut wallpaper = koema_comp.connect_shell();
    open_wallpaper(koema_comp, &mut wallpaper);
    let mut first = koema_comp.open_decorated_app(400, 300, None);
    koema_comp.place(&first, 760, 100);
    paint(koema_comp, &mut first, 400, 300);
    let plain = |koema_comp: &mut Headless, (x, y), bgra| {
        koema_comp.chord(&NEW);
        let mut app = koema_comp.open_decorated_app(400, 300, None);
        koema_comp.place(&app, x, y);
        paint_plain(koema_comp, &mut app, 400, 300, bgra);
        app
    };
    let second = plain(koema_comp, (120, 200), GREEN);
    let third = third.then(|| plain(koema_comp, (440, 150), RED));
    while workspaces(koema_comp, &koema_comp.output).1 > 0 {
        koema_comp.chord(&PREVIOUS);
    }
    assert!(screen.redraw_at(koema_comp, ms(SWITCHED_AT)));
    Areas {
        _shell: (list, bar, wallpaper),
        first,
        second,
        _third: third,
    }
}

/// The shell's papel de parede, in vertical stripes, so that one moving would show.
fn open_wallpaper(koema_comp: &mut Headless, c: &mut TestClient) {
    use wayland_protocols_wlr::layer_shell::v1::client::{
        zwlr_layer_shell_v1, zwlr_layer_surface_v1::Anchor,
    };
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let shm: wayland_client::protocol::wl_shm::WlShm = c.bind(1);
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = c.bind(4);
    let surface = compositor.create_surface(&c.qh, ());
    let layer = zwlr_layer_shell_v1::Layer::Background;
    let layer_surface = layer_shell.get_layer_surface(&surface, None, layer, "wallpaper".into(), &c.qh, ());
    layer_surface.set_anchor(Anchor::Top | Anchor::Bottom | Anchor::Left | Anchor::Right);
    surface.commit();
    koema_comp.roundtrip(c);
    let (serial, width, height) = *c.events.layer_configures.last().expect("layer configure");
    layer_surface.ack_configure(serial);
    let stripes = |x: i32, _| {
        if x / 20 % 2 == 0 {
            [140, 110, 90, 255]
        } else {
            [70, 50, 40, 255]
        }
    };
    let buffer = c.painted_buffer(&shm, width as i32, height as i32, Some(stripes));
    surface.attach(Some(&buffer), 0, 0);
    surface.commit();
    koema_comp.roundtrip(c);
}

/// What no window of the slide tests reaches: the wallpaper above them, and the bar.
fn still_parts(frame: &[u8]) -> Vec<u8> {
    [crop(frame, (0, 0, 1280, 80)), crop(frame, (0, 672, 1280, 48))].concat()
}

/// How far right of its place the Área switched to is drawn, `t` ms into the slide.
fn entering(t: u64) -> i32 {
    entering_at(t as f64)
}

/// [`entering`] at a fraction of a ms.
fn entering_at(t: f64) -> i32 {
    (1280.0 * (1.0 - Curve::MOVEMENT.at(t / 250.0))).round() as i32
}

/// When the Regra de movimento's curve is at half the way: an eighth of the time.
const HALFWAY_MS: f64 = 31.25;

/// Asserts `frame` shows `colour` at (`x`, `y`) when that is well inside the screen.
fn assert_seen(frame: &[u8], (x, y): (i32, i32), colour: [u8; 4], what: &str) {
    if (8..1272).contains(&x) {
        assert_eq!(pixel(frame, x, y), colour, "{what} at ({x}, {y})");
    }
}

/// Saves `frames`, whole screens `width` wide, one under the other, as `name`.png under
/// `KOEMA_KEY_FRAMES`.
fn save_column(name: &str, frames: &[Vec<u8>], width: u32) {
    if let Some(dir) = std::env::var_os("KOEMA_KEY_FRAMES") {
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        let height = (frames.iter().map(Vec::len).sum::<usize>() / 4) as u32 / width;
        common::reference::write_png(&path, (width, height), &frames.concat());
    }
}

/// The last frame at `at`, as drawn from scratch, then nothing queued or drawn again.
fn assert_slide_over_at(koema_comp: &mut Headless, screen: &mut Screen, at: u64) {
    assert!(screen.redraw_at(koema_comp, ms(at)), "the last frame");
    assert_as_drawn_from_scratch(koema_comp, screen, at, "the last frame");
    assert!(
        !koema_comp.state.redraw_queued_on(&screen.output),
        "nothing queued"
    );
    koema_comp.dispatch();
    assert!(!screen.redraw_at(koema_comp, ms(at + 17)), "nothing drawn");
}

#[test]
fn switching_slides_both_areas_left_going_up_and_right_going_down_the_bar_and_wallpaper_still() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let _areas = slide_scene(&mut koema_comp, &mut screen, false);
    let first_at_rest = screen.pixels();
    let still = still_parts(&first_at_rest);
    let mut middles = Vec::new();
    for (going, chord, start, to) in [
        ("up", NEXT, SWITCHED_AT, 1),
        ("down", PREVIOUS, SWITCHED_AT + 1000, 0),
    ] {
        koema_comp.state.clock = Clock::Fixed(ms(start));
        koema_comp.chord(&chord);
        assert_eq!(workspaces(&koema_comp, &screen.output).1, to, "{going}: at once");
        let mut frames = Vec::new();
        for t in [0.0, 17.0, HALFWAY_MS, 50.0, 83.0, 133.0, 200.0] {
            let what = format!("{going}, {t} ms");
            let at = Duration::from_micros(((start as f64 + t) * 1000.0) as u64);
            assert!(screen.redraw_at(&mut koema_comp, at), "{what}: a frame");
            assert!(
                koema_comp.state.redraw_queued_on(&screen.output),
                "{what}: the next queued"
            );
            assert_near_drawn_from_scratch_at(&mut koema_comp, &mut screen, at, &what, 0);
            let frame = screen.pixels();
            assert!(still_parts(&frame) == still, "{what}: the bar and wallpaper move");
            let second = if to == 1 {
                entering_at(t)
            } else {
                1280 - entering_at(t)
            };
            assert_seen(&frame, (960 + second - 1280, 282), BLUE_SEEN, &what);
            assert_seen(&frame, (320 + second, 382), GREEN_SEEN, &what);
            frames.push(frame);
        }
        // an eighth of the time: half the way for each Área, the windows whole
        let middle = frames[2].clone();
        if going == "up" {
            assert_matches_reference("sliding-middle", (1280, 720), &middle);
        }
        assert_seen(&middle, (125, 140), [255; 4], "Área 1's window's white corner");
        save_column(&format!("sliding-{going}"), &frames, 1280);
        middles.push(middle);
        assert_slide_over_at(&mut koema_comp, &mut screen, start + 250);
        if to == 0 {
            assert!(screen.pixels() == first_at_rest, "back exactly as it was");
        } else {
            assert_seen(&screen.pixels(), (320, 382), GREEN_SEEN, "Área 2 at rest");
        }
    }
    // the same place going either way; only the Molduras' activation differs, and the shadow
    // under the content's rounded bottom corners with it
    for part in [(120, 132, 400, 280), (760, 232, 400, 280)] {
        assert!(crop(&middles[0], part) == crop(&middles[1], part), "{part:?}");
    }
}

#[test]
fn a_window_that_changes_while_the_areas_slide_is_drawn_changed() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let mut areas = slide_scene(&mut koema_comp, &mut screen, false);
    koema_comp.chord(&NEXT);
    assert!(screen.redraw_at(&mut koema_comp, ms(SWITCHED_AT + 33)));
    // the one leaving gets no frame callbacks, but what it commits shows too
    for app in [&mut areas.first, &mut areas.second] {
        let buffer = app.client.painted_buffer(&app.shm, 400, 300, Some(|_, _| RED));
        app.surface.attach(Some(&buffer), 0, 0);
        app.surface.damage_buffer(0, 0, 400, 300);
        app.surface.commit();
        koema_comp.roundtrip(&mut app.client);
    }
    assert!(screen.redraw_at(&mut koema_comp, ms(SWITCHED_AT + 50)));
    let frame = screen.pixels();
    assert_eq!(pixel(&frame, 960, 382), RED_SEEN, "the one coming in");
    assert_eq!(pixel(&frame, 320, 282), RED_SEEN, "the one leaving");
    assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, SWITCHED_AT + 50, "changed");
}

#[test]
fn with_two_monitors_the_slide_stays_on_its_own_and_the_other_is_not_redrawn() {
    let mut koema_comp = Headless::new();
    let second = koema_comp.add_output(OUTPUT_SIZE);
    let mut first = Screen::new(&koema_comp);
    let mut other = Screen::on(&koema_comp, &second);
    // a window of the other monitor's own Área
    let mut beside = koema_comp.open_decorated_app(400, 300, None);
    koema_comp.place(&beside, 1280 + 200, 150);
    paint_plain(&mut koema_comp, &mut beside, 400, 300, RED);
    let _areas = slide_scene(&mut koema_comp, &mut first, false);
    assert!(other.redraw_at(&mut koema_comp, ms(SWITCHED_AT)));
    let other_at_rest = other.pixels();
    koema_comp.chord(&NEXT);
    let mut frames = Vec::new();
    for t in [0, 17, 33, 50, 83, 133, 200, 250] {
        let at = ms(SWITCHED_AT + t);
        if t > 0 {
            assert!(!koema_comp.state.redraw_queued_on(&second), "{t} ms");
            assert!(
                !other.redraw_at(&mut koema_comp, at),
                "{t} ms: the other is drawn"
            );
        } else {
            other.redraw_at(&mut koema_comp, at);
        }
        assert!(first.redraw_at(&mut koema_comp, at), "{t} ms");
        let (left, right) = (first.pixels(), other.pixels());
        assert!(
            right == other_at_rest,
            "{t} ms: something of the slide on the other"
        );
        frames.push(
            left.chunks(1280 * 4)
                .zip(right.chunks(1280 * 4))
                .flat_map(|(a, b)| [a, b].concat())
                .collect(),
        );
    }
    save_column("sliding-two-monitors", &frames, 2560);
}

#[test]
fn switching_again_while_the_areas_slide_goes_on_from_where_they_are() {
    for (what, chord, ends_on) in [("on", NEXT, 2), ("back", PREVIOUS, 0)] {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let _areas = slide_scene(&mut koema_comp, &mut screen, true);
        let first_at_rest = screen.pixels();
        koema_comp.chord(&NEXT);
        frames_at(&mut koema_comp, &mut screen, &[10, 17].map(|t| SWITCHED_AT + t));
        let half = Duration::from_micros(SWITCHED_AT * 1000 + (HALFWAY_MS * 1000.0) as u64);
        assert!(screen.redraw_at(&mut koema_comp, half));
        let before = screen.pixels();
        koema_comp.chord(&chord);
        assert_eq!(workspaces(&koema_comp, &screen.output).1, ends_on, "{what}");
        assert!(screen.redraw_at(&mut koema_comp, half));
        let after = screen.pixels();
        // the windows' content where it was; only the Molduras' activation changed, and the
        // shadow under the content's rounded bottom corners with it
        for part in [(120, 132, 400, 280), (760, 232, 400, 280)] {
            let (c1, c2) = (crop(&before, part), crop(&after, part));
            let bad: Vec<usize> = (0..c1.len() / 4)
                .filter(|i| c1[i * 4..i * 4 + 4] != c2[i * 4..i * 4 + 4])
                .collect();
            assert!(
                c1 == c2,
                "{what}: {part:?} moved {} px, first at {:?} {:?} {:?}",
                bad.len(),
                bad.first().map(|i| (i % part.2 as usize, i / part.2 as usize)),
                bad.first().map(|i| &c1[i * 4..i * 4 + 4]),
                bad.first().map(|i| &c2[i * 4..i * 4 + 4])
            );
        }
        assert_eq!(
            pixel(&after, 320, 282),
            BLUE_SEEN,
            "{what}: Área 1 still in sight"
        );
        let mut frames = vec![before, after];
        for t in [67, 100, 150, 250] {
            frames.extend(frames_at(&mut koema_comp, &mut screen, &[SWITCHED_AT + t]));
            let at = SWITCHED_AT + t;
            assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, at, &format!("{what} {t}"));
        }
        save_column(&format!("sliding-again-{what}"), &frames, 1280);
        assert_slide_over_at(&mut koema_comp, &mut screen, SWITCHED_AT + 300);
        if ends_on == 0 {
            assert!(screen.pixels() == first_at_rest, "back exactly as it was");
        } else {
            assert_eq!(pixel(&screen.pixels(), 640, 332), RED_SEEN, "Área 3 at rest");
        }
    }
}

#[test]
fn the_focus_the_active_area_told_and_the_clicks_change_when_the_slide_starts() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let mut areas = slide_scene(&mut koema_comp, &mut screen, false);
    let (mut list, _) = koema_comp.connect_workspace_list();
    let output = list.bind_output(0);
    koema_comp.roundtrip(&mut list);
    assert_eq!(list.areas(&output), (2, 0));
    koema_comp.chord(&NEXT);
    koema_comp.roundtrip(&mut list);
    koema_comp.sync(&mut [&mut areas.first, &mut areas.second]);
    assert_eq!(list.areas(&output), (2, 1), "told before any frame");
    let second = &areas.second;
    assert_eq!(
        second.client.events.keyboard_focus.as_ref(),
        Some(&second.surface)
    );
    frames_at(&mut koema_comp, &mut screen, &[SWITCHED_AT + 50]);
    assert_eq!(
        pixel(&screen.pixels(), 320, 382),
        BLUE_SEEN,
        "Área 1's picture there"
    );
    // at Área 2's window's final place
    koema_comp.click(320.0, 382.0);
    koema_comp.sync(&mut [&mut areas.first, &mut areas.second]);
    assert_eq!(
        areas.second.client.events.button_presses.len(),
        1,
        "it got the click"
    );
    assert_eq!(areas.first.client.events.button_presses.len(), 0);
}

#[test]
fn a_window_carried_to_the_next_area_stays_where_it_is_and_is_drawn_once() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let mut areas = slide_scene(&mut koema_comp, &mut screen, false);
    let (mut shell, _) = koema_comp.connect_shell_with_lists();
    let output = shell.bind_output(0);
    areas.first.toplevel.set_title("Azul".into());
    areas.first.surface.commit();
    koema_comp.roundtrip(&mut areas.first.client);
    koema_comp.roundtrip(&mut shell);
    let blue = |frame: &[u8]| frame.chunks(4).filter(|p| *p == BLUE_SEEN).count();
    let once = blue(&screen.pixels());
    koema_comp.chord(&MOVE_NEXT);
    assert_eq!(workspaces(&koema_comp, &screen.output).1, 1);
    koema_comp.roundtrip(&mut shell);
    let second = Some(shell.area_handle(&output, 1));
    assert_eq!(shell.area_of_window("Azul"), second, "told before any frame");
    // nothing changes on screen at the start: Área 2 is beyond the monitor's right edge
    let mut frames = vec![screen.pixels()];
    for t in [17, 33, 50, 83, 133, 200] {
        frames.extend(frames_at(&mut koema_comp, &mut screen, &[SWITCHED_AT + t]));
        let what = format!("{t} ms");
        assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, SWITCHED_AT + t, &what);
        let frame = screen.pixels();
        assert_eq!(blue(&frame), once, "{what}: drawn once, whole");
        assert_eq!(pixel(&frame, 960, 282), BLUE_SEEN, "{what}: where it was");
        // below the carried one, which Área 2's passes behind
        assert_seen(&frame, (320 + entering(t), 500), GREEN_SEEN, &what);
    }
    save_column("sliding-carried", &frames, 1280);
    assert_slide_over_at(&mut koema_comp, &mut screen, SWITCHED_AT + 250);
}

#[test]
fn a_fullscreen_window_slides_whole_in_front_of_the_bar() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let mut areas = slide_scene(&mut koema_comp, &mut screen, false);
    // made fullscreen with nothing animating
    koema_comp.state.clock = Clock::Off;
    koema_comp.chord(&NEXT);
    let app = &mut areas.second;
    app.toplevel.set_fullscreen(None);
    koema_comp.sync(&mut [&mut *app]);
    koema_comp.redraw_at_configured_size(app);
    paint_plain(&mut koema_comp, app, 1280, 720, GREEN);
    koema_comp.chord(&PREVIOUS);
    let mut frames = Vec::new();
    for (going, chord, start) in [("up", NEXT, SWITCHED_AT), ("down", PREVIOUS, SWITCHED_AT + 1000)] {
        koema_comp.state.clock = Clock::Fixed(ms(start));
        koema_comp.chord(&chord);
        frames.extend(frames_at(&mut koema_comp, &mut screen, &[start + 31]));
        assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, start + 31, going);
        let middle = screen.pixels();
        assert_eq!(
            pixel(&middle, 1000, 700),
            GREEN_SEEN,
            "{going}: in front of the bar"
        );
        assert_eq!(
            pixel(&middle, 645, 10),
            GREEN_SEEN,
            "{going}: whole, from its left edge"
        );
        assert_eq!(pixel(&middle, 300, 700), BAR_GREY_SEEN, "{going}: the bar");
        assert_eq!(pixel(&middle, 320, 282), BLUE_SEEN, "{going}: Área 1's window");
        assert_slide_over_at(&mut koema_comp, &mut screen, start + 250);
    }
    save_column("sliding-fullscreen", &frames, 1280);
}

const BAR_GREY_SEEN: [u8; 4] = [60, 60, 60, 255];

#[test]
fn with_animations_off_or_of_no_duration_switching_is_a_cut() {
    for (name, text) in [
        ("animations-off", "[animations]\nenabled = false\n"),
        ("animations-of-no-duration", "[animations]\nduration_factor = 0\n"),
    ] {
        let mut koema_comp = Headless::new();
        koema_comp.configure(name, text);
        let mut screen = Screen::new(&koema_comp);
        let _areas = slide_scene(&mut koema_comp, &mut screen, false);
        koema_comp.chord(&NEXT);
        assert!(screen.redraw_at(&mut koema_comp, ms(SWITCHED_AT + 17)));
        assert!(!koema_comp.state.redraw_queued_on(&screen.output), "{name}: over");
        assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, SWITCHED_AT + 17, name);
        let frame = screen.pixels();
        assert_eq!(pixel(&frame, 320, 382), GREEN_SEEN, "{name}: Área 2 at once");
        assert_ne!(pixel(&frame, 960, 282), BLUE_SEEN, "{name}: Área 1 gone");
    }
}

#[test]
fn a_new_area_slides_in_empty_and_removing_one_while_sliding_ends_the_slide() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let _areas = slide_scene(&mut koema_comp, &mut screen, false);
    let first_at_rest = screen.pixels();
    koema_comp.chord(&NEW);
    assert_eq!(workspaces(&koema_comp, &screen.output), (3, 1));
    frames_at(&mut koema_comp, &mut screen, &[SWITCHED_AT + 50]);
    assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, SWITCHED_AT + 50, "new");
    let frame = screen.pixels();
    assert_eq!(pixel(&frame, 320, 282), BLUE_SEEN, "Área 1 leaving");
    assert!(
        !frame.chunks(4).any(|p| p == GREEN_SEEN),
        "nothing of the next one"
    );
    koema_comp.chord(&REMOVE);
    assert_eq!(workspaces(&koema_comp, &screen.output), (2, 0));
    assert!(screen.redraw_at(&mut koema_comp, ms(SWITCHED_AT + 67)));
    assert!(screen.pixels() == first_at_rest, "at rest at once");
    assert!(!koema_comp.state.redraw_queued_on(&screen.output));
}

#[test]
fn on_a_monitor_away_from_the_origin_the_areas_slide_the_same() {
    let mut koema_comp = Headless::new();
    let second = koema_comp.add_output(OUTPUT_SIZE);
    let mut screen = Screen::on(&koema_comp, &second);
    let mut blue = koema_comp.open_decorated_app(400, 300, None);
    koema_comp.place(&blue, 1280 + 760, 100);
    paint(&mut koema_comp, &mut blue, 400, 300);
    koema_comp.chord(&NEW);
    let mut green = koema_comp.open_decorated_app(400, 300, None);
    koema_comp.place(&green, 1280 + 120, 200);
    paint_plain(&mut koema_comp, &mut green, 400, 300, GREEN);
    koema_comp.chord(&PREVIOUS);
    assert!(screen.redraw_at(&mut koema_comp, ms(SWITCHED_AT)));
    koema_comp.chord(&NEXT);
    assert_eq!(workspaces(&koema_comp, &second), (2, 1));
    frames_at(&mut koema_comp, &mut screen, &[SWITCHED_AT + 50]);
    assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, SWITCHED_AT + 50, "middle");
    let middle = screen.pixels();
    assert_eq!(pixel(&middle, 320, 282), BLUE_SEEN, "Área 1's right half");
    assert_eq!(pixel(&middle, 960, 382), GREEN_SEEN, "Área 2's left half");
    assert_slide_over_at(&mut koema_comp, &mut screen, SWITCHED_AT + 250);
    assert_eq!(pixel(&screen.pixels(), 320, 382), GREEN_SEEN, "at rest");
}

// The Painéis: a Painel the Koema Shell told the button of grows from it and closes
// back into it, as its picture, its Vidro Líquido scaled and faded with it.

#[test]
fn a_painel_grows_from_its_buttons_rectangle_its_shape_kept_and_fades_in() {
    let place = rect(100.0, 272.0, 300.0, 400.0);
    let button = rect(110.0, 676.0, 48.0, 40.0);
    let start = animation::panel(place, button, 0.0);
    // as big as fits in the button: 40 high, so 30 wide, centred on it
    assert_eq!(start.rect, rect(119.0, 676.0, 30.0, 40.0));
    assert_eq!(start.alpha, 0.0);
    assert_eq!(
        animation::panel(place, button, 1.0),
        Picture {
            rect: place,
            alpha: 1.0
        }
    );
    let mut last = start;
    for step in 1..20 {
        let p = animation::panel(place, button, f64::from(step) / 20.0);
        let ratio = p.rect.size.w / p.rect.size.h;
        assert!((ratio - 0.75).abs() < 1e-9, "its shape kept: {p:?}");
        assert!(
            p.rect.size.w > last.rect.size.w && p.alpha > last.alpha,
            "grows and shows"
        );
        assert!(p.rect.loc.y < last.rect.loc.y, "rises from the bar");
        last = p;
    }
}

/// A Painel opened from the Ilha has its button above it, and grows down
/// from it the same way.
#[test]
fn a_painel_below_its_button_grows_down_from_it() {
    let place = rect(400.0, 56.0, 336.0, 120.0);
    let button = rect(600.0, 14.0, 40.0, 28.0);
    let start = animation::panel(place, button, 0.0);
    // as big as fits in the button: 40 wide, so 100/7 high, centred on it
    assert_eq!(start.rect.loc.x, 600.0);
    assert!((start.rect.size.h - 40.0 * 120.0 / 336.0).abs() < 1e-9);
    assert!(button.contains_rect(start.rect), "{start:?}");
    assert_eq!(start.alpha, 0.0);
    assert_eq!(animation::panel(place, button, 1.0).rect, place);
    let mut last = start;
    for step in 1..=20 {
        let p = animation::panel(place, button, f64::from(step) / 20.0);
        let bottom = |r: Rectangle<f64, Logical>| r.loc.y + r.size.h;
        assert!(
            bottom(p.rect) > bottom(last.rect) && p.alpha > last.alpha,
            "comes down and shows"
        );
        last = p;
    }
}

/// The Painel's place at rest: 300x400, 100 px from the left, right above the bar.
const PLACE: (i32, i32, i32, i32) = (100, 720 - 48 - 400, 300, 400);

/// Its button on the bar, relative to the bar's surface, as the Koema Shell tells it.
const BUTTON_ON_BAR: (i32, i32, i32, i32) = (110, 4, 48, 40);

/// The Painel's corner radius, as the built-in Temas give it.
const PANEL_RADIUS: i32 = 12;

/// When the Painéis of these tests show, on the animations' clock.
const SHOWN_AT: u64 = 1000;

/// The Koema Shell as the tests need it: a full screen of 16 px black and white squares behind,
/// whose straight edges show the Desfoque, and the bar, grey.
struct Shell {
    c: TestClient,
    shell: koema_protocol::client::koema_shell_v1::KoemaShellV1,
    bar: Bar,
    _squares: Option<App>,
}

fn shell(koema_comp: &mut Headless, squares: bool) -> Shell {
    let squares = squares.then(|| {
        let size = koema_comp.usable_area().size;
        let mut app = koema_comp.open_app(size.w, size.h);
        koema_comp.place(&app, 0, 0);
        let pattern = |x: i32, y: i32| {
            if (x / 16 + y / 16) % 2 == 0 {
                [255; 4]
            } else {
                [0, 0, 0, 255]
            }
        };
        let buffer = app.client.painted_buffer(&app.shm, size.w, size.h, Some(pattern));
        app.surface.attach(Some(&buffer), 0, 0);
        app.surface.commit();
        koema_comp.roundtrip(&mut app.client);
        app
    });
    let (mut c, shell) = koema_comp.connect_shell_at(5);
    let seat: wayland_client::protocol::wl_seat::WlSeat = c.bind(9);
    seat.get_keyboard(&c.qh, ());
    seat.get_pointer(&c.qh, ());
    let bar = open_bar(koema_comp, &mut c);
    let shm: wayland_client::protocol::wl_shm::WlShm = c.bind(1);
    let width = OUTPUT_SIZE.0;
    let buffer = c.painted_buffer(&shm, width, BAR_HEIGHT as i32, Some(|_, _| BAR_GREY));
    bar.surface.attach(Some(&buffer), 0, 0);
    bar.surface.damage_buffer(0, 0, width, BAR_HEIGHT as i32);
    bar.surface.commit();
    koema_comp.roundtrip(&mut c);
    Shell {
        c,
        shell,
        bar,
        _squares: squares,
    }
}

/// What the Koema Shell does for a Painel: the layer surface, its button told and its Vidro
/// Líquido asked for (as the built-in Temas ask, if `glass`) before its first buffer, which
/// paints the Temas' 72% background in its rounded corners with white lines of "text".
fn show_panel(
    koema_comp: &mut Headless,
    s: &mut Shell,
    button: Option<(i32, i32, i32, i32)>,
    glass: bool,
) -> Bar {
    show_panel_on(koema_comp, s, None, button, glass)
}

/// [`show_panel`] on `output`, or on the monitor Koema Comp picks.
fn show_panel_on(
    koema_comp: &mut Headless,
    s: &mut Shell,
    output: Option<&wayland_client::protocol::wl_output::WlOutput>,
    button: Option<(i32, i32, i32, i32)>,
    glass: bool,
) -> Bar {
    use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};
    use zwlr_layer_surface_v1::Anchor;
    let c = &mut s.c;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let shm: wayland_client::protocol::wl_shm::WlShm = c.bind(1);
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = c.bind(4);
    let surface = compositor.create_surface(&c.qh, ());
    let layer = layer_shell.get_layer_surface(
        &surface,
        output,
        zwlr_layer_shell_v1::Layer::Top,
        "koema-panel".into(),
        &c.qh,
        (),
    );
    let (x, _, width, height) = PLACE;
    layer.set_anchor(Anchor::Bottom | Anchor::Left);
    layer.set_size(width as u32, height as u32);
    layer.set_margin(0, 0, 0, x);
    layer.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::OnDemand);
    surface.commit();
    koema_comp.roundtrip(c);
    let (serial, _, _) = *c.events.layer_configures.last().expect("layer configure");
    layer.ack_configure(serial);
    if let Some((x, y, w, h)) = button {
        s.shell.set_panel_origin(&surface, &s.bar.surface, x, y, w, h);
    }
    if glass {
        let manager: koema_protocol::client::koema_effects_manager_v1::KoemaEffectsManagerV1 = c.bind(2);
        let effects = manager.get_surface_effects(&surface, &c.qh, ());
        let radius = PANEL_RADIUS as u32;
        effects.set_liquid_glass(
            0, 0, width, height, radius, 3, 1000, 12, 600, 3, 0xffffffff, 350, 16, 0x000000ff,
        );
    }
    let paint = |px: i32, py: i32| {
        let r = PANEL_RADIUS;
        let (cx, cy) = (px.clamp(r, width - r - 1), py.clamp(r, height - r - 1));
        let inside = (px - cx).pow(2) + (py - cy).pow(2) <= r * r;
        let text = (30..230).contains(&px) && py % 40 >= 20 && py % 40 < 28 && py > 30;
        match (inside, text) {
            (false, _) => [0; 4],
            (true, true) => [255; 4],
            // rgba(26, 31, 39, 0.72), premultiplied, [B, G, R, A]
            (true, false) => [28, 22, 19, 184],
        }
    };
    surface.attach(Some(&c.painted_buffer(&shm, width, height, Some(paint))), 0, 0);
    surface.commit();
    koema_comp.roundtrip(c);
    Bar { surface, layer }
}

/// As GTK closes a Painel: a commit with no buffer, then the layer surface and its surface
/// destroyed; or, if not `unmapped_first`, destroyed while it still shows.
fn hide_panel(koema_comp: &mut Headless, s: &mut Shell, panel: &Bar, unmapped_first: bool) {
    if unmapped_first {
        panel.surface.attach(None, 0, 0);
        panel.surface.commit();
    }
    panel.layer.destroy();
    panel.surface.destroy();
    koema_comp.roundtrip(&mut s.c);
}

/// The button on the screen, and the Painel's place at rest.
fn button_and_place() -> (Rectangle<f64, Logical>, Rectangle<f64, Logical>) {
    let (x, y, w, h) = BUTTON_ON_BAR;
    let bar_top = (OUTPUT_SIZE.1 - BAR_HEIGHT as i32) as f64;
    let (px, py, pw, ph) = PLACE;
    (
        rect(x as f64, bar_top + y as f64, w as f64, h as f64),
        rect(px as f64, py as f64, pw as f64, ph as f64),
    )
}

/// The Painel's picture `shown` of the way, opening or closing, on the monitor's pixels.
fn panel_picture(shown: f64, opening: bool) -> (Rectangle<i32, Logical>, f64) {
    let (button, place) = button_and_place();
    let picture = if opening {
        animation::panel(place, button, shown)
    } else {
        animation::panel_closing(place, button, shown)
    };
    (picture.rect.to_i32_round(), picture.alpha)
}

/// Of a screen, the Painel at rest and its shadow, down to the bar's bottom.
const PANEL_PART: (i32, i32, i32, i32) = (80, 252, 340, 468);

/// The frames at `times` (ms after `SHOWN_AT`) of a Painel opening, with or without its glass,
/// each checked to be the same instant drawn from scratch; and the screen before it showed.
fn panel_opening(glass: bool, times: &[u64]) -> (Vec<Vec<u8>>, Vec<u8>) {
    let mut koema_comp = Headless::new();
    let mut s = shell(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT - 100)));
    let before = screen.pixels();
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
    let _panel = show_panel(&mut koema_comp, &mut s, Some(BUTTON_ON_BAR), glass);
    let frames = times
        .iter()
        .map(|&t| {
            let at = SHOWN_AT + t;
            assert!(screen.redraw_at(&mut koema_comp, ms(at)), "{t} ms: a frame");
            assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, at, &format!("opening, {t} ms"));
            screen.pixels()
        })
        .collect();
    (frames, before)
}

/// The scene with the Painel at rest, never animated, drawn from scratch.
fn panel_at_rest(glass: bool) -> Vec<u8> {
    let mut koema_comp = Headless::new();
    let mut s = shell(&mut koema_comp, true);
    let _panel = show_panel(&mut koema_comp, &mut s, Some(BUTTON_ON_BAR), glass);
    render(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    )
}

/// `r` grown by `by` on each side.
fn grown(r: Rectangle<i32, Logical>, by: i32) -> Rectangle<i32, Logical> {
    Rectangle::new(
        (r.loc.x - by, r.loc.y - by).into(),
        (r.size.w + 2 * by, r.size.h + 2 * by).into(),
    )
}

/// How many pixels of `part` differ between two screens.
fn differing(a: &[u8], b: &[u8], part: Rectangle<i32, Logical>) -> (usize, usize) {
    let part = part
        .intersection(Rectangle::from_size(OUTPUT_SIZE.into()))
        .unwrap_or_default();
    let (mut differ, mut all) = (0, 0);
    for y in part.loc.y..part.loc.y + part.size.h {
        for x in part.loc.x..part.loc.x + part.size.w {
            all += 1;
            differ += usize::from(pixel(a, x, y) != pixel(b, x, y));
        }
    }
    (differ, all)
}

/// How many pixels of `part` differ between two screens by more than `by` in some channel, which
/// a picture moved a fraction of a pixel does not, and one that jumped does.
fn differing_by(a: &[u8], b: &[u8], part: Rectangle<i32, Logical>, by: u8) -> (usize, usize) {
    let (mut far, mut all) = (0, 0);
    for y in part.loc.y..part.loc.y + part.size.h {
        for x in part.loc.x..part.loc.x + part.size.w {
            all += 1;
            let (p, q) = (pixel(a, x, y), pixel(b, x, y));
            far += usize::from((0..4).any(|c| p[c].abs_diff(q[c]) > by));
        }
    }
    (far, all)
}

/// Outside `inner`, inside `outer`: the pixels of a frame around a rectangle.
fn differing_between(
    a: &[u8],
    b: &[u8],
    inner: Rectangle<i32, Logical>,
    outer: Rectangle<i32, Logical>,
) -> usize {
    let (whole, _) = differing(a, b, outer);
    let (inside, _) = differing(a, b, inner.intersection(outer).unwrap_or_default());
    whole - inside
}

const OPENING_TIMES: [u64; 12] = [0, 17, 33, 50, 67, 83, 125, 150, 167, 200, 217, 233];

#[test]
fn a_painel_grows_from_its_button_with_its_glass_scaled_and_faded_with_it_at_every_frame() {
    let (frames, before) = panel_opening(true, &OPENING_TIMES);
    let (plain, _) = panel_opening(false, &OPENING_TIMES);
    let first = max_difference(&frames[0], &before);
    assert!(
        first <= 1,
        "at the first frame it is still transparent in its button: {first}"
    );
    for pair in frames.windows(2) {
        assert!(pair[0] != pair[1], "each frame changes");
    }
    let whole = Rectangle::from_size(OUTPUT_SIZE.into());
    for ((t, with), without) in OPENING_TIMES.iter().zip(&frames).zip(&plain).skip(1) {
        let (picture, alpha) = panel_picture(*t as f64 / PANEL_MS as f64, true);
        // the glass is under the whole picture, at its opacity: under it nearly every pixel
        // differs from the same frame without glass, and nothing does beyond its shadow
        let inner = grown(picture, -3);
        let (differ, all) = differing(with, without, inner);
        assert!(
            differ * 10 >= all * 8,
            "{t} ms: the glass under {picture:?} at {alpha:.2}: {differ} of {all} pixels"
        );
        let shadow = grown(picture, 17);
        let beyond = differing_between(with, without, shadow, whole);
        assert_eq!(beyond, 0, "{t} ms: no glass beyond {picture:?} and its shadow");
        // and nothing at all beyond the picture and its shadow
        let beyond = differing_between(with, &before, shadow, whole);
        assert_eq!(
            beyond, 0,
            "{t} ms: nothing drawn beyond {picture:?} and its shadow"
        );
    }
    let middle = &frames[6];
    assert_matches_reference("panel-opening-middle", (340, 468), &crop(middle, PANEL_PART));
    save_strip("painel-abrindo", &frames[..10], PANEL_PART);
    save_strip("painel-abrindo-sem-vidro", &plain[..10], PANEL_PART);
}

#[test]
fn the_last_frame_of_a_painels_opening_is_it_at_rest_and_then_nothing_is_kept_or_drawn() {
    let mut koema_comp = Headless::new();
    let mut s = shell(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
    let _panel = show_panel(&mut koema_comp, &mut s, Some(BUTTON_ON_BAR), true);
    frames_at(&mut koema_comp, &mut screen, &[SHOWN_AT + 33, SHOWN_AT + 150]);
    assert!(
        screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + PANEL_MS)),
        "the last frame"
    );
    assert!(
        screen.pixels() == panel_at_rest(true),
        "the last frame is the Painel at rest"
    );
    assert_eq!(screen.effects.kept_pictures(), 0, "no picture kept");
    assert!(
        !koema_comp.state.redraw_queued_on(&screen.output),
        "nothing queued"
    );
    koema_comp.dispatch();
    assert_eq!(koema_comp.state.animating_panels(), 0);
    assert!(
        !screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + PANEL_MS + 17)),
        "nothing drawn"
    );
}

/// When the Painéis of these tests close.
const HIDDEN_AT: u64 = SHOWN_AT + 1000;

/// A Painel opened at `SHOWN_AT` and at rest, drawn.
fn panel_shown(koema_comp: &mut Headless, screen: &mut Screen) -> (Shell, Bar) {
    let mut s = shell(koema_comp, true);
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
    let panel = show_panel(koema_comp, &mut s, Some(BUTTON_ON_BAR), true);
    assert!(screen.redraw_at(koema_comp, ms(SHOWN_AT + 500)));
    (s, panel)
}

#[test]
fn a_painel_closes_back_into_its_button_from_its_last_picture_and_is_then_released() {
    let times = [0, 17, 50, 100, 150, PANEL_MS - 17];
    let (_, before) = panel_opening(true, &[]);
    let whole = Rectangle::from_size(OUTPUT_SIZE.into());
    let mut strips = Vec::new();
    for unmapped_first in [true, false] {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let (mut s, panel) = panel_shown(&mut koema_comp, &mut screen);
        let at_rest = screen.pixels();
        koema_comp.state.clock = Clock::Fixed(ms(HIDDEN_AT));
        hide_panel(&mut koema_comp, &mut s, &panel, unmapped_first);
        assert_eq!(s.c.events.keyboard_focus, None, "the keyboard left it at once");
        let mut frames = Vec::new();
        for t in times {
            let at = HIDDEN_AT + t;
            assert!(screen.redraw_at(&mut koema_comp, ms(at)), "{t} ms: a frame");
            assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, at, &format!("closing, {t} ms"));
            frames.push(screen.pixels());
        }
        let first = max_difference(&frames[0], &at_rest);
        assert!(first <= 1, "the first frame is the Painel at rest: {first}");
        // it goes by its own curve, not its opening backwards: it has moved by the first frame
        // after the start, and nothing is drawn beyond its picture then and its shadow
        let (x, y, w, h) = PANEL_PART;
        let part = Rectangle::new((x, y).into(), (w, h).into());
        let (moved, _) = differing(&frames[1], &at_rest, part);
        assert!(
            moved > 1000,
            "17 ms in, the Painel has moved: {moved} pixels differ"
        );
        for (t, frame) in times.iter().zip(&frames).skip(1) {
            let (picture, _) = panel_picture(1.0 - *t as f64 / PANEL_MS as f64, false);
            let beyond = differing_between(frame, &before, grown(picture, 17), whole);
            assert_eq!(
                beyond, 0,
                "{t} ms: nothing drawn beyond {picture:?} and its shadow"
            );
        }
        assert!(
            screen.redraw_at(&mut koema_comp, ms(HIDDEN_AT + PANEL_MS)),
            "the last frame"
        );
        assert!(
            screen.pixels() == before,
            "the last frame is the screen without it"
        );
        assert_eq!(screen.effects.kept_pictures(), 0, "no picture kept");
        assert!(
            !koema_comp.state.redraw_queued_on(&screen.output),
            "nothing queued"
        );
        koema_comp.dispatch();
        assert_eq!(koema_comp.state.animating_panels(), 0);
        assert!(
            !screen.redraw_at(&mut koema_comp, ms(HIDDEN_AT + PANEL_MS + 17)),
            "nothing drawn"
        );
        strips.push(frames);
    }
    assert!(strips[0] == strips[1], "destroyed while showing, the same frames");
    save_strip("painel-fechando", &strips[0], PANEL_PART);
}

#[test]
fn opened_again_while_it_closes_a_painel_grows_back_from_where_it_was() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut s, panel) = panel_shown(&mut koema_comp, &mut screen);
    let at_rest = screen.pixels();
    koema_comp.state.clock = Clock::Fixed(ms(HIDDEN_AT));
    hide_panel(&mut koema_comp, &mut s, &panel, true);
    assert!(screen.redraw_at(&mut koema_comp, ms(HIDDEN_AT + 17)));
    assert!(screen.redraw_at(&mut koema_comp, ms(HIDDEN_AT + 50)));
    let closing = screen.pixels();
    // the shell makes a new surface for it, from the same button
    let _again = show_panel(&mut koema_comp, &mut s, Some(BUTTON_ON_BAR), true);
    assert_eq!(
        koema_comp.state.animating_panels(),
        1,
        "the closing one taken over"
    );
    assert!(screen.redraw_at(&mut koema_comp, ms(HIDDEN_AT + 50)));
    assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, HIDDEN_AT + 50, "turned around");
    let diff = max_difference(&screen.pixels(), &closing);
    assert!(diff <= 1, "it goes on from where it was: {diff}");
    // 75% of the way: the 25% left in a quarter of the time
    assert!(screen.redraw_at(&mut koema_comp, ms(HIDDEN_AT + 83)));
    assert!(koema_comp.state.redraw_queued_on(&screen.output), "still growing");
    assert!(
        screen.redraw_at(&mut koema_comp, ms(HIDDEN_AT + 100)),
        "the last frame"
    );
    assert!(screen.pixels() == at_rest, "at rest, live");
    assert_eq!(screen.effects.kept_pictures(), 0);
    koema_comp.dispatch();
    assert_eq!(koema_comp.state.animating_panels(), 0);
}

#[test]
fn closed_while_it_opens_a_painel_goes_on_from_where_its_opening_got_to_and_then_goes() {
    let mut koema_comp = Headless::new();
    let mut s = shell(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT - 100)));
    let before = screen.pixels();
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
    let panel = show_panel(&mut koema_comp, &mut s, Some(BUTTON_ON_BAR), true);
    // 20% of the way in: the opening and the closing go along different curves, so the same
    // 20% is a different picture, and the closing must not start from its own
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 50)));
    let opening = screen.pixels();
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT + 50));
    hide_panel(&mut koema_comp, &mut s, &panel, true);
    // a millisecond on, it has barely moved from the opening's picture (the same instant would
    // draw nothing new: nothing differs)
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 51)));
    let (x, y, w, h) = PANEL_PART;
    let part = Rectangle::new((x, y).into(), (w, h).into());
    let (far, all) = differing_by(&screen.pixels(), &opening, part, 24);
    assert!(
        far * 100 < all * 5,
        "it closes from where it was: {far} of {all} pixels differ much (a jump is 25%)"
    );
    // the 20% left in a fifth of the time
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 75)));
    assert!(koema_comp.state.redraw_queued_on(&screen.output), "still closing");
    assert!(
        screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 100)),
        "the last frame"
    );
    assert!(screen.pixels() == before, "then the screen without it");
    koema_comp.dispatch();
    assert_eq!(koema_comp.state.animating_panels(), 0);
}

#[test]
fn a_painel_turned_around_twice_in_one_run_goes_on_from_the_picture_it_had_each_time() {
    let mut koema_comp = Headless::new();
    let mut s = shell(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT - 100)));
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
    let panel = show_panel(&mut koema_comp, &mut s, Some(BUTTON_ON_BAR), true);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 50)));
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT + 50));
    hide_panel(&mut koema_comp, &mut s, &panel, true);
    // 20 ms into the 50 it has to close, it is opened again: the picture it has is the blend
    // of the first turn, which the second must start from
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 70)));
    let closing = screen.pixels();
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT + 70));
    let _again = show_panel(&mut koema_comp, &mut s, Some(BUTTON_ON_BAR), true);
    assert_eq!(
        koema_comp.state.animating_panels(),
        1,
        "the closing one taken over"
    );
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 71)));
    let (x, y, w, h) = PANEL_PART;
    let part = Rectangle::new((x, y).into(), (w, h).into());
    let (far, all) = differing_by(&screen.pixels(), &closing, part, 24);
    assert!(
        far * 100 < all * 5,
        "it opens again from where it was: {far} of {all} pixels differ much (a jump is 25%)"
    );
}

#[test]
fn a_growing_painel_has_the_keyboard_and_the_clicks_at_its_place_from_the_start() {
    let mut koema_comp = Headless::new();
    let mut s = shell(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
    let panel = show_panel(&mut koema_comp, &mut s, Some(BUTTON_ON_BAR), true);
    assert_eq!(
        s.c.events.keyboard_focus.as_ref(),
        Some(&panel.surface),
        "before its first frame"
    );
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 17)));
    assert!(koema_comp.state.redraw_queued_on(&screen.output), "growing");
    // its top right corner at rest, outside its picture at 17 ms
    koema_comp.click(390.0, 280.0);
    koema_comp.roundtrip(&mut s.c);
    assert_eq!(s.c.events.pointer_focus.as_ref(), Some(&panel.surface));
    assert_eq!(s.c.events.button_presses.len(), 1, "the click reached it");
}

#[test]
fn a_layer_surface_with_no_button_told_and_a_bar_menu_show_and_go_at_once() {
    let mut koema_comp = Headless::new();
    let mut s = shell(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT - 100)));
    let before = screen.pixels();
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
    let panel = show_panel(&mut koema_comp, &mut s, None, true);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT)));
    assert!(screen.pixels() == panel_at_rest(true), "at rest at once");
    assert!(
        !koema_comp.state.redraw_queued_on(&screen.output),
        "nothing animates"
    );
    hide_panel(&mut koema_comp, &mut s, &panel, true);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 17)));
    assert!(screen.pixels() == before, "gone at once");
    assert!(!koema_comp.state.redraw_queued_on(&screen.output));

    // a menu of the bar, as the tray's and the icons' are
    koema_comp.click(300.0, 700.0);
    koema_comp.roundtrip(&mut s.c);
    let (serial, _) = *s.c.events.button_presses.last().expect("the press on the bar");
    let seat: wayland_client::protocol::wl_seat::WlSeat = s.c.bind(9);
    let menu = open_menu(
        &mut koema_comp,
        &mut s.c,
        &s.bar,
        &seat,
        serial,
        (280, 0, 40, 1),
        (120, 80),
    );
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 33)));
    assert_eq!(koema_comp.state.animating_panels(), 0);
    assert!(
        !koema_comp.state.redraw_queued_on(&screen.output),
        "shown at once"
    );
    assert_eq!(
        pixel(&screen.pixels(), 300, 640),
        [255, 0, 0, 255],
        "the menu's red, whole"
    );
    menu.destroy();
    koema_comp.roundtrip(&mut s.c);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 50)));
    assert_ne!(
        pixel(&screen.pixels(), 300, 640),
        [255, 0, 0, 255],
        "gone at once"
    );
    assert!(!koema_comp.state.redraw_queued_on(&screen.output));
}

#[test]
fn with_animations_off_or_of_no_duration_a_painel_shows_and_goes_at_once() {
    for (name, text) in [
        ("panel-animations-off", "[animations]\nenabled = false\n"),
        (
            "panel-animations-of-no-duration",
            "[animations]\nduration_factor = 0\n",
        ),
        ("panel-no-clock", ""),
    ] {
        let mut koema_comp = Headless::new();
        koema_comp.configure(name, text);
        let mut s = shell(&mut koema_comp, true);
        let mut screen = Screen::new(&koema_comp);
        assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT - 100)));
        let before = screen.pixels();
        let clock = if text.is_empty() {
            Clock::Off
        } else {
            Clock::Fixed(ms(SHOWN_AT))
        };
        koema_comp.state.clock = clock;
        let panel = show_panel(&mut koema_comp, &mut s, Some(BUTTON_ON_BAR), true);
        assert!(screen.redraw_with(&mut koema_comp, clock));
        assert!(screen.pixels() == panel_at_rest(true), "{name}: at rest at once");
        assert!(
            !koema_comp.state.redraw_queued_on(&screen.output),
            "{name}: nothing animates"
        );
        hide_panel(&mut koema_comp, &mut s, &panel, true);
        assert!(screen.redraw_with(&mut koema_comp, clock));
        assert!(screen.pixels() == before, "{name}: gone at once");
        assert_eq!(koema_comp.state.animating_panels(), 0, "{name}");
        assert_eq!(screen.effects.kept_pictures(), 0, "{name}");
    }
}

#[test]
fn with_two_monitors_a_painel_grows_from_its_own_monitors_button_and_the_other_is_not_redrawn() {
    let mut koema_comp = Headless::new();
    let right = koema_comp.add_output(OUTPUT_SIZE);
    let mut left_screen = Screen::new(&koema_comp);
    let mut right_screen = Screen::on(&koema_comp, &right);
    let (mut c, shell) = koema_comp.connect_shell_at(5);
    let wl_right = c.bind_output(1);
    koema_comp.roundtrip(&mut c);
    let _left_bar = open_bar(&mut koema_comp, &mut c);
    let bar = open_bar_on(&mut koema_comp, &mut c, Some(&wl_right));
    let mut s = Shell {
        c,
        shell,
        bar,
        _squares: None,
    };
    assert!(left_screen.redraw_at(&mut koema_comp, ms(SHOWN_AT - 100)));
    assert!(right_screen.redraw_at(&mut koema_comp, ms(SHOWN_AT - 100)));
    let before = right_screen.pixels();
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
    let panel = show_panel_on(
        &mut koema_comp,
        &mut s,
        Some(&wl_right),
        Some(BUTTON_ON_BAR),
        true,
    );
    let on_right = smithay::desktop::layer_map_for_output(&right)
        .layers()
        .any(|l| l.namespace() == "koema-panel");
    assert!(on_right, "on the right monitor");
    assert_eq!(
        koema_comp
            .state
            .panel_origin(&koema_comp.server_surface(&s.c, &panel.surface)),
        Some(Rectangle::new((1280 + 110, 720 - 48 + 4).into(), (48, 40).into())),
        "its button on the right monitor's bar"
    );
    assert!(
        !left_screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 50)),
        "the left one: nothing"
    );
    assert!(right_screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 50)));
    let (picture, _) = panel_picture(0.25, true);
    let frame = right_screen.pixels();
    let shadow = grown(picture, 17);
    let whole = Rectangle::from_size(OUTPUT_SIZE.into());
    assert_eq!(
        differing_between(&frame, &before, shadow, whole),
        0,
        "only around {picture:?}"
    );
    let (differ, all) = differing(&frame, &before, picture);
    assert!(differ * 2 > all, "the picture at {picture:?}: {differ} of {all}");
}

// A window launched from an icon of the bar or from the Menu Iniciar grows from what
// was clicked, when its app activates with the launch token before its first buffer, as GTK 4
// and Qt 6 apps do; any other window opens in place, at once.

/// When the window of a launch first draws, on the animations' clock.
const LAUNCHED_AT: u64 = 1000;

/// The Koema Shell with its grey bar.
struct Launcher {
    shell: TestClient,
    protocol: KoemaShellV1,
    bar: Bar,
}

impl Launcher {
    fn new(koema_comp: &mut Headless) -> Self {
        Self::on(koema_comp, None)
    }

    /// With its bar on the `output`th monitor, or on the one Koema Comp picks if `None`.
    fn on(koema_comp: &mut Headless, output: Option<usize>) -> Self {
        let (mut shell, protocol) = koema_comp.connect_shell_at(5);
        let wl_output = output.map(|index| shell.bind_output(index));
        koema_comp.roundtrip(&mut shell);
        let bar = open_bar_on(koema_comp, &mut shell, wl_output.as_ref());
        paint_bar(koema_comp, &mut shell, &bar, true);
        Self { shell, protocol, bar }
    }

    /// A launch token the shell asks for, told to come from a click on the icon at
    /// `ICON_ON_BAR`.
    fn launch(&mut self, koema_comp: &mut Headless) -> String {
        let token = own_token(koema_comp, &mut self.shell, None);
        let (x, y, w, h) = ICON_ON_BAR;
        let surface = &self.bar.surface;
        self.protocol
            .set_launch_origin(token.clone(), surface, x, y, w, h);
        koema_comp.roundtrip(&mut self.shell);
        token
    }
}

/// The [`Launcher`] and its first launch's token.
fn launch_from_icon(koema_comp: &mut Headless) -> (Launcher, String) {
    koema_comp.state.clock = Clock::Fixed(ms(LAUNCHED_AT - 500));
    let mut launcher = Launcher::new(koema_comp);
    let token = launcher.launch(koema_comp);
    (launcher, token)
}

/// The launcher's bar and, if `window`, the window of [`window_at`] at rest, drawn from scratch.
fn launcher_scene(window: bool) -> Vec<u8> {
    let mut koema_comp = Headless::new();
    let _launcher = Launcher::new(&mut koema_comp);
    let _app = window.then(|| window_at(&mut koema_comp, 100));
    render(
        &mut koema_comp,
        &mut BackgroundEffects::default(),
        &mut software_renderer(),
    )
}

/// A token `c` asks Koema Comp for, naming `surface` as GTK does for a window of its own.
fn own_token(koema_comp: &mut Headless, c: &mut TestClient, surface: Option<&WlSurface>) -> String {
    let activation: xdg_activation_v1::XdgActivationV1 = c.bind(1);
    let token = activation.get_activation_token(&c.qh, ());
    if let Some(surface) = surface {
        token.set_surface(surface);
    }
    token.commit();
    koema_comp.roundtrip(c);
    c.events.activation_token.take().expect("a token")
}

/// A framed 400x300 window at (`x`, 300), blue with a white corner, from an app that, as GTK 4
/// and Qt 6 do, activates with `token` once its toplevel is made and before its first buffer,
/// which it draws at `at` ms.
fn launched_window(koema_comp: &mut Headless, token: Option<&str>, at: u64, x: i32) -> App {
    koema_comp.state.clock = Clock::Fixed(ms(at));
    let client = koema_comp.connect();
    let mut decoration = None;
    let mut app = koema_comp.open_app_on(client, 400, 300, |c, surface, toplevel| {
        let manager: zxdg_decoration_manager_v1::ZxdgDecorationManagerV1 = c.bind(1);
        decoration = Some(manager.get_toplevel_decoration(toplevel, &c.qh, ()));
        if let Some(token) = token {
            let activation: xdg_activation_v1::XdgActivationV1 = c.bind(1);
            activation.activate(token.to_owned(), surface);
        }
    });
    app.decoration = decoration;
    koema_comp.place(&app, x, 300);
    paint(koema_comp, &mut app, 400, 300);
    app
}

#[test]
fn a_window_launched_from_an_icon_grows_from_it_to_its_place() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (_launcher, token) = launch_from_icon(&mut koema_comp);
    let _app = launched_window(&mut koema_comp, Some(&token), LAUNCHED_AT, 100);
    assert_eq!(
        koema_comp.state.launch_origin(&token),
        None,
        "one window opens from it"
    );

    let times = [0, 17, 33, 42, 83, 133, 183].map(|t| LAUNCHED_AT + t);
    let frames = frames_at(&mut koema_comp, &mut screen, &times);
    let first = max_difference(&frames[0], &launcher_scene(false));
    assert!(first <= 1, "the first frame is transparent on the icon: {first}");
    for pair in frames.windows(2) {
        assert!(pair[0] != pair[1], "each frame changes");
    }
    // 42 ms: 58% of the way from the icon, between it and the window's place, in front of the bar
    let middle = frames[3].clone();
    save_strip("launching-key-frames", &frames, PATH_PART);
    assert_matches_reference("launching-middle", (600, 444), &crop(&middle, PATH_PART));
    assert!(pixel(&middle, 440, 560)[2] > 150, "the app's blue, on the way");
    assert!(pixel(&middle, 200, 450)[2] < 30, "not yet at its place");
    assert_eq!(pixel(&middle, 640, 696), ICON_GREY, "the icon left behind");
    assert_over_at(&mut koema_comp, &mut screen, LAUNCHED_AT + OPEN);
    assert!(
        screen.pixels() == launcher_scene(true),
        "it ends exactly at its place, the live window"
    );
}

/// The screen at each of `times` ms after a launched window first draws, with `activates` its
/// app activating with the launch token, or with no launch at all.
fn launch_frames(launch: bool, activates: bool, times: &[u64]) -> Vec<Vec<u8>> {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let token = launch.then(|| launch_from_icon(&mut koema_comp));
    let _bar = (!launch).then(|| Launcher::new(&mut koema_comp));
    let used = token.as_ref().filter(|_| activates).map(|(_, t)| t.as_str());
    let _app = launched_window(&mut koema_comp, used, LAUNCHED_AT, 100);
    if let Some((_, token)) = &token
        && !activates
    {
        assert!(
            koema_comp.state.launch_origin(token).is_some(),
            "no window took it"
        );
    }
    let times = times.iter().map(|t| LAUNCHED_AT + t).collect::<Vec<_>>();
    frames_at(&mut koema_comp, &mut screen, &times)
}

#[test]
fn a_window_whose_app_does_not_use_the_token_opens_in_place_at_once() {
    let times = [17, 50, 133];
    let ignored = launch_frames(true, false, &times);
    assert!(
        ignored == launch_frames(false, false, &times),
        "what a window with no launch draws: in place, from its first buffer"
    );
    assert!(ignored != launch_frames(true, true, &times));
    // 17 ms after its first buffer it shows at its place, a little smaller and faint
    assert!(pixel(&ignored[0], 300, 450)[2] > 30, "already at its place");
}

#[test]
fn a_single_instance_app_launched_again_brings_its_window_with_no_opening() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut launcher, first) = launch_from_icon(&mut koema_comp);
    let mut app = launched_window(&mut koema_comp, Some(&first), LAUNCHED_AT, 100);
    let window = koema_comp.window(&app);
    let _other = launched_window(&mut koema_comp, None, LAUNCHED_AT, 700);
    assert!(screen.redraw_at(&mut koema_comp, ms(LAUNCHED_AT + 500)));
    assert_ne!(koema_comp.state.focused_window(), Some(window.clone()));

    // launched again, its running process activates the window it has with the new token
    let again = launcher.launch(&mut koema_comp);
    let activation: xdg_activation_v1::XdgActivationV1 = app.client.bind(1);
    activation.activate(again.clone(), &app.surface);
    koema_comp.roundtrip(&mut app.client);

    assert_eq!(
        koema_comp.state.focused_window(),
        Some(window),
        "it comes to the user"
    );
    assert!(
        koema_comp.state.launch_origin(&again).is_some(),
        "nothing opens from the icon"
    );
    assert!(screen.redraw_at(&mut koema_comp, ms(LAUNCHED_AT + 517)));
    assert!(
        !koema_comp.state.redraw_queued_on(&screen.output),
        "nothing animates"
    );
}

#[test]
fn a_window_already_drawn_and_opening_in_place_stays_in_place_when_launched_again() {
    let frames = |activates_again: bool| {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let (mut launcher, _) = launch_from_icon(&mut koema_comp);
        let mut app = launched_window(&mut koema_comp, None, LAUNCHED_AT, 100);
        assert!(screen.redraw_at(&mut koema_comp, ms(LAUNCHED_AT + 50)));
        let again = launcher.launch(&mut koema_comp);
        if activates_again {
            let activation: xdg_activation_v1::XdgActivationV1 = app.client.bind(1);
            activation.activate(again.clone(), &app.surface);
            koema_comp.roundtrip(&mut app.client);
            assert!(koema_comp.state.launch_origin(&again).is_some(), "not used");
        }
        let times = [67, 100, 133].map(|t| LAUNCHED_AT + t);
        frames_at(&mut koema_comp, &mut screen, &times)
    };
    assert!(frames(true) == frames(false), "no jump to the icon's path");
}

#[test]
fn a_second_window_the_app_opens_itself_opens_in_place() {
    // its first window launched from the icon, then a second one activating, as GTK does, with a
    // token the app asks for itself naming its first window, or with none
    let second_frames = |own_token_used: bool| {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let (mut launcher, token) = launch_from_icon(&mut koema_comp);
        let mut first = launched_window(&mut koema_comp, Some(&token), LAUNCHED_AT, 100);
        // another launch told and not yet used: no window of this app takes it
        let _pending = launcher.launch(&mut koema_comp);
        let own = own_token_used.then(|| own_token(&mut koema_comp, &mut first.client, Some(&first.surface)));
        let _second = launched_window(&mut koema_comp, own.as_deref(), LAUNCHED_AT + 1000, 700);
        let times = [1017, 1050, 1133].map(|t| LAUNCHED_AT + t);
        frames_at(&mut koema_comp, &mut screen, &times)
    };
    let frames = second_frames(true);
    assert!(
        frames == second_frames(false),
        "as a window with no token, in place"
    );
    assert!(pixel(&frames[0], 900, 450)[2] > 30, "already at its place");
}

// As minimising does, a new window grows only from an icon on its own monitor.

/// With a second monitor right of the first, the right one's screen at each of `times` ms after a
/// window launched from the icon of the bar on the `bar_on`th monitor first draws, opening on the
/// right one under the pointer, at 1280 + 100; with `activates` its app activates with the
/// launch token. Also whether the left monitor was drawn again meanwhile.
fn launch_frames_across(bar_on: usize, activates: bool, times: &[u64]) -> (Vec<Vec<u8>>, bool) {
    let mut koema_comp = Headless::new();
    let right = koema_comp.add_output(OUTPUT_SIZE);
    let mut left_screen = Screen::new(&koema_comp);
    let mut screen = Screen::on(&koema_comp, &right);
    koema_comp.state.clock = Clock::Fixed(ms(LAUNCHED_AT - 500));
    let mut launcher = Launcher::on(&mut koema_comp, Some(bar_on));
    let token = launcher.launch(&mut koema_comp);
    koema_comp.motion(1280.0 + 640.0, 360.0);
    assert!(left_screen.redraw_at(&mut koema_comp, ms(LAUNCHED_AT - 500)));
    let used = activates.then_some(token.as_str());
    let _app = launched_window(&mut koema_comp, used, LAUNCHED_AT, 1280 + 100);
    assert_eq!(
        koema_comp.state.launch_origin(&token).is_some(),
        !activates,
        "taken by the window that activated with it, whichever monitor its icon is on"
    );
    let mut left_redrawn = false;
    let frames = times
        .iter()
        .map(|t| {
            left_redrawn |= left_screen.redraw_at(&mut koema_comp, ms(LAUNCHED_AT + t));
            assert!(
                screen.redraw_at(&mut koema_comp, ms(LAUNCHED_AT + t)),
                "{t} ms: a frame"
            );
            screen.pixels()
        })
        .collect();
    (frames, left_redrawn)
}

#[test]
fn with_two_monitors_a_window_launched_from_an_icon_on_its_monitor_grows_from_it() {
    let times = [17, 50, 133];
    let (frames, left_redrawn) = launch_frames_across(1, true, &times);
    assert!(
        frames == launch_frames(true, true, &times),
        "as with one monitor, from the icon"
    );
    assert!(!left_redrawn, "the left monitor: nothing");
}

#[test]
fn with_two_monitors_a_window_launched_from_an_icon_on_the_other_monitor_opens_in_place() {
    let times = [17, 50, 133];
    let (frames, left_redrawn) = launch_frames_across(0, true, &times);
    assert!(
        !left_redrawn,
        "it does not cross the screen from the left monitor's icon"
    );
    assert!(
        frames == launch_frames_across(0, false, &times).0,
        "as a window whose app does not use the token: in place"
    );
}

/// An X11 window funnels into its icon and comes
/// back the same way as a Wayland one, each frame as drawn from scratch.
#[test]
fn an_x11_window_funnels_into_its_icon_and_back_too() {
    let mut koema_comp = common::x11::XHeadless::new();
    let mut screen = Screen::new(&koema_comp);
    let name = format!("x11-genie-{:?}", std::thread::current().id());
    koema_comp.configure(&name, "[animations]\nminimize = \"genie\"\n");
    koema_comp.state.quality = Level::High;
    let (mut list, bar) = bar_and_list(&mut koema_comp, None);
    let app = koema_comp.open_x11_app("Janela X11", false);
    assert!(koema_comp.x11_window(&app).is_some(), "the X11 window");
    tell_icon(&mut koema_comp, &mut list, 0, &bar, ICON_ON_BAR);
    assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT)));
    let at_rest = screen.pixels();
    set_minimized(&mut koema_comp, &mut list, 0, true);
    assert_eq!(koema_comp.state.minimizing_windows(), 1, "minimising");
    let times = [17, 67, 133, 200];
    let going = (MINIMIZED_AT, &times[..], 250);
    let going = frames_as_from_scratch(&mut koema_comp, &mut screen, going, 0, "X11 going");
    assert!(going.iter().all(|f| *f != at_rest), "each frame moves");
    const RESTORED_AT: u64 = MINIMIZED_AT + 2000;
    koema_comp.state.clock = Clock::Fixed(ms(RESTORED_AT));
    set_minimized(&mut koema_comp, &mut list, 0, false);
    let back = (RESTORED_AT, &times[..], 250);
    frames_as_from_scratch(&mut koema_comp, &mut screen, back, 0, "X11 back");
    assert!(screen.pixels() == at_rest, "it ends exactly at its place");
    save_strip("genie-x11", &going, (0, 0, 1280, 720));
}

/// With two monitors only the closing one is redrawn,
/// and when the closing is over neither is.
#[test]
fn with_two_monitors_only_the_one_where_the_window_closes_is_redrawn() {
    let mut koema_comp = Headless::new();
    let second = koema_comp.add_output(OUTPUT_SIZE);
    let mut screen = Screen::new(&koema_comp);
    let mut other = Screen::on(&koema_comp, &second);
    let mut app = window_at_rest(&mut koema_comp, &mut screen);
    assert!(other.redraw_at(&mut koema_comp, ms(CLOSED_AT)), "the first time");
    press_close(&mut koema_comp, &mut screen);
    koema_comp.release(BTN_LEFT);
    destroy_window(&mut koema_comp, &mut app);
    // a window gone queues a check of every monitor once; the other's finds nothing to draw
    assert!(
        !other.redraw_at(&mut koema_comp, ms(CLOSED_AT)),
        "the other, checked"
    );
    for at in [0, 17, 50, 100, 133] {
        assert!(screen.redraw_at(&mut koema_comp, ms(CLOSED_AT + at)), "{at} ms");
        assert!(!koema_comp.state.redraw_queued_on(&second), "{at} ms");
        assert!(
            !other.redraw_at(&mut koema_comp, ms(CLOSED_AT + at)),
            "{at} ms: the other monitor is not drawn"
        );
    }
    assert_closing_over(&mut koema_comp, &mut screen);
    assert!(!other.redraw_at(&mut koema_comp, ms(CLOSED_AT + 1000)));
}

/// With a glass on screen over the animated window, each frame of its opening and
/// closing is the instant drawn from scratch, and after each the screen is still.
#[test]
fn with_a_glass_over_it_a_window_opens_and_closes_and_then_nothing_is_drawn() {
    let mut koema_comp = Headless::new();
    let mut s = shell(&mut koema_comp, false);
    let mut screen = Screen::new(&koema_comp);
    let mut app = opening_window(&mut koema_comp, true);
    let _panel = show_panel(&mut koema_comp, &mut s, None, true);
    let times: Vec<u64> = (1..12).map(|i| i * 17).collect();
    // within 1: with the glass on screen, not without it, 8 pixels of the opening's title bar
    // at 68 ms differ in the last bit from the frame drawn whole; the cause is not confirmed
    let opening = (0, &times[..], 400);
    frames_as_from_scratch(&mut koema_comp, &mut screen, opening, 1, "opening");
    press_close(&mut koema_comp, &mut screen);
    koema_comp.release(BTN_LEFT);
    destroy_window(&mut koema_comp, &mut app);
    let closing = (CLOSED_AT, &times[..8], CLOSE_MS);
    let frames = frames_as_from_scratch(&mut koema_comp, &mut screen, closing, 1, "closing");
    save_strip("closing-under-glass", &[frames[4].clone()], (0, 0, 1280, 720));
}

/// A fractional scale and one turned 90°.
const ODD_MONITORS: [(&str, f64, Transform); 2] = [
    ("scale-1.25", 1.25, Transform::Normal),
    ("turned-90", 1.0, Transform::_90),
];

fn odd_monitor(scale: f64, transform: Transform) -> (Headless, Screen) {
    let koema_comp = Headless::new();
    let output = koema_comp.output.clone();
    output.change_current_state(None, Some(transform), None, None);
    let mut koema_comp = koema_comp;
    koema_comp.state.resize_output(&output, OUTPUT_SIZE.into());
    koema_comp.state.set_output_scale(&output, scale);
    let screen = Screen::new(&koema_comp);
    (koema_comp, screen)
}

/// Draws each of `times` after `start`, each frame the same instant drawn from scratch (each
/// channel within `tolerance`), then the last at `end`: the scene at rest exactly, and nothing
/// drawn after it. The frames drawn.
fn frames_as_from_scratch(
    koema_comp: &mut Headless,
    screen: &mut Screen,
    (start, times, end): (u64, &[u64], u64),
    tolerance: u8,
    what: &str,
) -> Vec<Vec<u8>> {
    let frames = times
        .iter()
        .map(|&t| {
            let what = format!("{what}, {t} ms");
            assert!(screen.redraw_at(koema_comp, ms(start + t)), "{what}: a frame");
            assert_near_drawn_from_scratch(koema_comp, screen, start + t, &what, tolerance);
            screen.pixels()
        })
        .collect();
    assert_slide_over_at(koema_comp, screen, start + end);
    frames
}

#[test]
fn at_scale_1_25_and_on_a_turned_monitor_each_animations_frame_is_as_drawn_from_scratch() {
    let times: Vec<u64> = (0..12).map(|i| i * 17).collect();
    for (name, scale, transform) in ODD_MONITORS {
        // opening in place
        let (mut koema_comp, mut screen) = odd_monitor(scale, transform);
        let _app = opening_window(&mut koema_comp, true);
        let what = format!("{name}, opening");
        let opening = frames_as_from_scratch(&mut koema_comp, &mut screen, (0, &times[1..], OPEN), 0, &what);
        save_strip(
            &format!("opening-{name}"),
            &[opening[1].clone()],
            (0, 0, 1280, 720),
        );

        // the Gênio, both ways
        let (mut koema_comp, mut screen) = odd_monitor(scale, transform);
        let (mut list, _bar, _app) = minimizable_by(&mut koema_comp, &mut screen, "genie", Some(ICON_ON_BAR));
        let at_rest = screen.pixels();
        set_minimized(&mut koema_comp, &mut list, 0, true);
        let what = format!("{name}, the Gênio going");
        let going = frames_as_from_scratch(
            &mut koema_comp,
            &mut screen,
            (MINIMIZED_AT, &times, 250),
            0,
            &what,
        );
        const RESTORED_AT: u64 = MINIMIZED_AT + 2000;
        koema_comp.state.clock = Clock::Fixed(ms(RESTORED_AT));
        set_minimized(&mut koema_comp, &mut list, 0, false);
        let what = format!("{name}, the Gênio back");
        frames_as_from_scratch(&mut koema_comp, &mut screen, (RESTORED_AT, &times, 250), 0, &what);
        assert!(screen.pixels() == at_rest, "{name}: the Gênio ends at its place");
        save_strip(
            &format!("genie-{name}"),
            &[going[4].clone(), going[8].clone()],
            (0, 0, 1280, 720),
        );

        // the shrink, both ways; within 1, as on the turned monitor a few pixels of a frame
        // differ in the last bit from it drawn whole; the cause is not confirmed
        let (mut koema_comp, mut screen) = odd_monitor(scale, transform);
        let (mut list, _bar, _app) =
            minimizable_by(&mut koema_comp, &mut screen, "shrink", Some(ICON_ON_BAR));
        set_minimized(&mut koema_comp, &mut list, 0, true);
        let what = format!("{name}, shrinking");
        let going = (MINIMIZED_AT, &times[..], 250);
        let shrinking = frames_as_from_scratch(&mut koema_comp, &mut screen, going, 1, &what);
        koema_comp.state.clock = Clock::Fixed(ms(RESTORED_AT));
        set_minimized(&mut koema_comp, &mut list, 0, false);
        let what = format!("{name}, growing back");
        let back = (RESTORED_AT, &times[..], 250);
        frames_as_from_scratch(&mut koema_comp, &mut screen, back, 1, &what);
        save_strip(
            &format!("shrink-{name}"),
            &[shrinking[6].clone()],
            (0, 0, 1280, 720),
        );

        // closing
        let (mut koema_comp, mut screen) = odd_monitor(scale, transform);
        let mut app = window_at_rest(&mut koema_comp, &mut screen);
        press_close(&mut koema_comp, &mut screen);
        koema_comp.release(BTN_LEFT);
        destroy_window(&mut koema_comp, &mut app);
        let what = format!("{name}, closing");
        let closing = (CLOSED_AT, &times[..8], CLOSE_MS);
        let closing = frames_as_from_scratch(&mut koema_comp, &mut screen, closing, 0, &what);
        save_strip(
            &format!("closing-{name}"),
            &[closing[4].clone()],
            (0, 0, 1280, 720),
        );

        // a Painel of glass opening from its button and closing back into it
        let (mut koema_comp, mut screen) = odd_monitor(scale, transform);
        let mut s = shell(&mut koema_comp, true);
        koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
        let panel = show_panel(&mut koema_comp, &mut s, Some(BUTTON_ON_BAR), true);
        let what = format!("{name}, the Painel opening");
        let opening = (SHOWN_AT, &times[1..], 500);
        let opening = frames_as_from_scratch(&mut koema_comp, &mut screen, opening, 0, &what);
        koema_comp.state.clock = Clock::Fixed(ms(HIDDEN_AT));
        hide_panel(&mut koema_comp, &mut s, &panel, true);
        let what = format!("{name}, the Painel closing");
        frames_as_from_scratch(&mut koema_comp, &mut screen, (HIDDEN_AT, &times, 500), 0, &what);
        save_strip(
            &format!("painel-{name}"),
            &[opening[3].clone()],
            (0, 0, 1280, 720),
        );

        // a slide to the next Área
        let (mut koema_comp, mut screen) = odd_monitor(scale, transform);
        let _areas = slide_scene(&mut koema_comp, &mut screen, false);
        koema_comp.state.clock = Clock::Fixed(ms(SWITCHED_AT));
        koema_comp.chord(&NEXT);
        let what = format!("{name}, sliding");
        // from 17 ms: on the narrow turned monitor Área 1's window is off it, so at 0 ms nothing
        // seen has changed and nothing is drawn
        let sliding = frames_as_from_scratch(
            &mut koema_comp,
            &mut screen,
            (SWITCHED_AT, &times[1..], 250),
            0,
            &what,
        );
        save_strip(
            &format!("sliding-{name}"),
            &[sliding[3].clone()],
            (0, 0, 1280, 720),
        );
    }
}

// A window on its way to or from its icon is drawn in front of the bar.

/// The bar's rows, at the bottom of the screen.
const BAR_ROWS: Part = (
    0,
    OUTPUT_SIZE.1 - BAR_HEIGHT as i32,
    OUTPUT_SIZE.0,
    BAR_HEIGHT as i32,
);

/// Whether `frame` shows something over the bar of `alone`, the scene of the bar by itself.
fn over_the_bar(frame: &[u8], alone: &[u8]) -> bool {
    crop(frame, BAR_ROWS) != crop(alone, BAR_ROWS)
}

#[test]
fn on_its_way_to_and_from_its_icon_a_window_is_drawn_in_front_of_the_bar() {
    let alone = bar_scene(false);
    for minimize in ["shrink", "genie"] {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let (mut list, _bar, _app) =
            minimizable_by(&mut koema_comp, &mut screen, minimize, Some(ICON_ON_BAR));
        set_minimized(&mut koema_comp, &mut list, 0, true);
        let going = frames_at(
            &mut koema_comp,
            &mut screen,
            &[150, 200].map(|t| MINIMIZED_AT + t),
        );
        for (frame, t) in going.iter().zip([150, 200]) {
            assert!(over_the_bar(frame, &alone), "{minimize}, going, {t} ms");
        }
        assert_over_at(&mut koema_comp, &mut screen, MINIMIZED_AT + 250);
        assert!(screen.pixels() == alone, "{minimize}: the bar alone at the end");

        const RESTORED_AT: u64 = MINIMIZED_AT + 2000;
        koema_comp.state.clock = Clock::Fixed(ms(RESTORED_AT));
        set_minimized(&mut koema_comp, &mut list, 0, false);
        let back = frames_at(&mut koema_comp, &mut screen, &[50, 100].map(|t| RESTORED_AT + t));
        for (frame, t) in back.iter().zip([50, 100]) {
            assert!(over_the_bar(frame, &alone), "{minimize}, back, {t} ms");
        }
        assert_over_at(&mut koema_comp, &mut screen, RESTORED_AT + 250);
    }
}

#[test]
fn a_window_launched_from_an_icon_grows_from_it_in_front_of_the_bar() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (_launcher, token) = launch_from_icon(&mut koema_comp);
    let _app = launched_window(&mut koema_comp, Some(&token), LAUNCHED_AT, 100);
    let alone = launcher_scene(false);
    for t in (1..12).map(|i| i * 17) {
        assert!(screen.redraw_at(&mut koema_comp, ms(LAUNCHED_AT + t)), "{t} ms");
        // within 1: at 51 ms one pixel of its fading edge is off by 1, in the old order too
        let what = format!("{t} ms");
        assert_near_drawn_from_scratch(&mut koema_comp, &mut screen, LAUNCHED_AT + t, &what, 1);
        if t <= 34 {
            assert!(over_the_bar(&screen.pixels(), &alone), "{t} ms");
        }
    }
    assert_over_at(&mut koema_comp, &mut screen, LAUNCHED_AT + OPEN);
    assert!(
        screen.pixels() == launcher_scene(true),
        "the live window at rest at the end"
    );
}

/// A green framed 300x200 window at (450, 380), opened after the window of [`window_at`], so in
/// front of it, and across its way to its icon.
fn green_window_in_front(koema_comp: &mut Headless) -> App {
    let mut app = koema_comp.open_decorated_app(300, 200, None);
    koema_comp.place(&app, 450, 380);
    paint_plain(koema_comp, &mut app, 300, 200, [0, 200, 0, 255]);
    app
}

#[test]
fn on_its_way_to_its_icon_a_window_passes_in_front_of_the_one_that_was_in_front_of_it() {
    for minimize in ["shrink", "genie"] {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let (mut list, _bar, _app) =
            minimizable_by(&mut koema_comp, &mut screen, minimize, Some(ICON_ON_BAR));
        // opened long enough before to be at rest
        koema_comp.state.clock = Clock::Fixed(ms(MINIMIZED_AT - 500));
        let _green = green_window_in_front(&mut koema_comp);
        assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT)));
        let before = screen.pixels();
        assert_eq!(
            pixel(&before, 585, 575),
            [0, 200, 0, 255],
            "the green window in front"
        );
        set_minimized(&mut koema_comp, &mut list, 0, true);
        let mut drawn = Vec::new();
        for t in (0..15).map(|i| i * 17) {
            assert!(
                screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT + t)),
                "{minimize} {t}"
            );
            let what = format!("{minimize}, {t} ms");
            assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, MINIMIZED_AT + t, &what);
            drawn.push(screen.pixels());
        }
        save_strip(
            &format!("{minimize}-past-a-window-in-front"),
            &drawn[6..13],
            PATH_PART,
        );
        // 153 ms: the picture over the green window, and over the bar
        let p = pixel(&drawn[9], 585, 575);
        assert!(
            p[2] > 150 && p[1] < 150,
            "{minimize}: its blue over the green: {p:?}"
        );
        assert!(
            over_the_bar(&drawn[9], &bar_scene(false)),
            "{minimize}: over the bar"
        );
        assert_over_at(&mut koema_comp, &mut screen, MINIMIZED_AT + 250);
    }
}

/// A red 200x100 Painel of the shell's on the bar's top edge at x = 500, across the way of the
/// window of [`window_at`] to its icon; shown, it takes the keyboard, as the shell's Painéis do.
fn red_painel_on_the_way(koema_comp: &mut Headless, c: &mut TestClient) -> Bar {
    use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};
    use zwlr_layer_surface_v1::{Anchor, KeyboardInteractivity};
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let shm: wayland_client::protocol::wl_shm::WlShm = c.bind(1);
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = c.bind(4);
    let surface = compositor.create_surface(&c.qh, ());
    let top = zwlr_layer_shell_v1::Layer::Top;
    let layer = layer_shell.get_layer_surface(&surface, None, top, "painel".into(), &c.qh, ());
    layer.set_anchor(Anchor::Bottom | Anchor::Left);
    layer.set_size(200, 100);
    layer.set_margin(0, 0, 0, 500);
    layer.set_keyboard_interactivity(KeyboardInteractivity::OnDemand);
    surface.commit();
    koema_comp.roundtrip(c);
    let (serial, _, _) = *c.events.layer_configures.last().expect("layer configure");
    layer.ack_configure(serial);
    let red = |_, _| [0, 0, 200, 255];
    surface.attach(Some(&c.painted_buffer(&shm, 200, 100, Some(red))), 0, 0);
    surface.commit();
    koema_comp.roundtrip(c);
    Bar { surface, layer }
}

/// An open Painel, which has the keyboard, stays in front of a window on its way to its icon;
/// the bar, which has not, goes behind it.
#[test]
fn an_open_painel_on_the_way_stays_in_front_of_a_window_going_to_its_icon() {
    for minimize in ["shrink", "genie"] {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let (mut list, _bar, _app) =
            minimizable_by(&mut koema_comp, &mut screen, minimize, Some(ICON_ON_BAR));
        let _painel = red_painel_on_the_way(&mut koema_comp, &mut list);
        assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT)));
        let red = [200, 0, 0, 255];
        assert_eq!(pixel(&screen.pixels(), 585, 600), red, "the Painel");
        set_minimized(&mut koema_comp, &mut list, 0, true);
        let mut drawn = Vec::new();
        for t in (0..15).map(|i| i * 17) {
            assert!(
                screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT + t)),
                "{minimize} {t}"
            );
            let what = format!("{minimize}, {t} ms");
            assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, MINIMIZED_AT + t, &what);
            drawn.push(screen.pixels());
        }
        save_strip(
            &format!("{minimize}-behind-an-open-painel"),
            &drawn[6..13],
            PATH_PART,
        );
        // 153 ms: behind the Painel, in front of the bar
        assert_eq!(pixel(&drawn[9], 585, 600), red, "{minimize}: the Painel in front");
        assert!(
            over_the_bar(&drawn[9], &bar_scene(false)),
            "{minimize}: over the bar"
        );
        assert_over_at(&mut koema_comp, &mut screen, MINIMIZED_AT + 250);
    }
}

/// A fullscreen window hides a window going to its icon behind it, and itself goes to its icon,
/// and comes back, in front of the bar.
#[test]
fn a_fullscreen_window_hides_a_window_going_to_its_icon_and_goes_to_its_own_in_front_of_the_bar() {
    for minimize in ["shrink", "genie"] {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let (mut list, bar, _app) = minimizable_by(&mut koema_comp, &mut screen, minimize, Some(ICON_ON_BAR));
        // made fullscreen with nothing animating
        koema_comp.state.clock = Clock::Off;
        let mut full = koema_comp.open_app(400, 300);
        full.toplevel.set_fullscreen(None);
        koema_comp.sync(&mut [&mut full]);
        koema_comp.redraw_at_configured_size(&mut full);
        paint_plain(&mut koema_comp, &mut full, 1280, 720, GREEN);
        tell_icon(&mut koema_comp, &mut list, 1, &bar, (680, 4, 48, 40));
        assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT)));
        let fullscreen = screen.pixels();
        assert_eq!(pixel(&fullscreen, 640, 700), GREEN_SEEN, "in front of the bar");

        set_minimized(&mut koema_comp, &mut list, 0, true);
        for t in (0..15).map(|i| i * 17).chain([250]) {
            screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT + t));
            assert!(
                screen.pixels() == fullscreen,
                "{minimize}, {t} ms: hidden behind it"
            );
        }
        koema_comp.dispatch();
        assert_eq!(koema_comp.state.minimizing_windows(), 0);

        const GONE_AT: u64 = MINIMIZED_AT + 1000;
        for (minimized, from) in [(true, GONE_AT), (false, GONE_AT + 1000)] {
            koema_comp.state.clock = Clock::Fixed(ms(from));
            set_minimized(&mut koema_comp, &mut list, 1, minimized);
            let mut drawn = Vec::new();
            for t in (0..15).map(|i| i * 17) {
                let what = format!("{minimize}, minimised {minimized}, {t} ms");
                assert!(screen.redraw_at(&mut koema_comp, ms(from + t)), "{what}");
                assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, from + t, &what);
                drawn.push(screen.pixels());
            }
            // near the icon: 204 ms going, 51 ms coming back
            let near = if minimized { &drawn[12] } else { &drawn[3] };
            assert!(over_the_bar(near, &bar_scene(false)), "{minimize}: over the bar");
            assert_over_at(&mut koema_comp, &mut screen, from + 250);
            let end = if minimized {
                bar_scene(false)
            } else {
                fullscreen.clone()
            };
            assert!(
                screen.pixels() == end,
                "{minimize}, minimised {minimized}: the scene at rest"
            );
        }
    }
}

/// Gives the bar a Desfoque over all of it and paints it translucent grey, so what is behind it
/// shows blurred.
fn blur_bar(koema_comp: &mut Headless, c: &mut TestClient, bar: &Bar) {
    use koema_protocol::client::koema_effects_manager_v1::KoemaEffectsManagerV1;
    let manager: KoemaEffectsManagerV1 = c.bind(2);
    let effects = manager.get_surface_effects(&bar.surface, &c.qh, ());
    effects.set_blur(0, 0, OUTPUT_SIZE.0, BAR_HEIGHT as i32, 0, 3);
    let shm: wayland_client::protocol::wl_shm::WlShm = c.bind(1);
    let grey = |_, _| [30, 30, 30, 128];
    let buffer = c.painted_buffer(&shm, OUTPUT_SIZE.0, BAR_HEIGHT as i32, Some(grey));
    bar.surface.attach(Some(&buffer), 0, 0);
    bar.surface.damage_buffer(0, 0, OUTPUT_SIZE.0, BAR_HEIGHT as i32);
    bar.surface.commit();
    koema_comp.roundtrip(c);
}

/// For each frame, every 17 ms, of minimising and then of restoring with `minimize` as given,
/// whether the bar's Desfoque was captured again: that frame's damage holds all of the bar. Each
/// frame is also checked against the same instant drawn from scratch.
fn bar_recaptures(minimize: &str) -> (Vec<bool>, Vec<bool>) {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut list, bar, _app) = minimizable_by(&mut koema_comp, &mut screen, minimize, Some(ICON_ON_BAR));
    blur_bar(&mut koema_comp, &mut list, &bar);
    assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT)));
    let (x, y, w, h) = BAR_ROWS;
    let run = |koema_comp: &mut Headless, screen: &mut Screen, from: u64, what: &str| -> Vec<bool> {
        (0..15)
            .map(|i| i * 17)
            .chain([250])
            .map(|t| {
                assert!(screen.redraw_at(koema_comp, ms(from + t)), "{what}, {t} ms");
                // the damage comes in pieces: all of the bar's pixels in one of them
                let recaptured = (y..y + h)
                    .flat_map(|py| (x..x + w).map(move |px| Point::<i32, Physical>::from((px, py))))
                    .all(|p| screen.damage.iter().any(|d| d.contains(p)));
                assert_as_drawn_from_scratch(koema_comp, screen, from + t, &format!("{what}, {t} ms"));
                recaptured
            })
            .collect()
    };
    set_minimized(&mut koema_comp, &mut list, 0, true);
    let going = run(
        &mut koema_comp,
        &mut screen,
        MINIMIZED_AT,
        &format!("{minimize}, going"),
    );
    const RESTORED_AT: u64 = MINIMIZED_AT + 2000;
    koema_comp.state.clock = Clock::Fixed(ms(RESTORED_AT));
    set_minimized(&mut koema_comp, &mut list, 0, false);
    let back = run(
        &mut koema_comp,
        &mut screen,
        RESTORED_AT,
        &format!("{minimize}, back"),
    );
    (going, back)
}

/// Drawn behind the bar, the way captured the bar's Desfoque again at each frame it was behind it:
/// 9 and 10 of these 16 frames shrinking, 13 and 14 with the Gênio. In front, only the first and
/// the last, where the picture comes in front of the bar or leaves, which shifts the bar's place
/// in the list and so damages all of it.
#[test]
fn in_front_of_a_blurred_bar_the_way_to_the_icon_captures_its_desfoque_again_only_at_the_ends() {
    let mut ends = [false; 16];
    (ends[0], ends[15]) = (true, true);
    for minimize in ["shrink", "genie"] {
        let (going, back) = bar_recaptures(minimize);
        assert_eq!(going, ends, "{minimize}, going");
        assert_eq!(back, ends, "{minimize}, back");
    }
}

// The Gênio's outline is smooth.

/// The transparent margin of [`margined_window`]'s picture.
const MARGIN: f64 = 20.0;

/// The bar and, at (100, 300), a 400x300 window that draws its own shadow: blue inside a
/// transparent 20 px margin, so the outline seen is inside its picture, as a Moldura's line is;
/// its icon at `ICON_ON_BAR`, minimised with the Gênio at the high level.
fn margined_window(koema_comp: &mut Headless, screen: &mut Screen) -> (TestClient, App) {
    let name = format!("margin-{:?}", std::thread::current().id());
    koema_comp.configure(&name, "[animations]\nminimize = \"genie\"\n");
    koema_comp.state.quality = Level::High;
    let (mut list, bar) = bar_and_list(koema_comp, None);
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 300);
    let m = MARGIN as i32;
    let blue = move |x: i32, y: i32| match (m..400 - m).contains(&x) && (m..300 - m).contains(&y) {
        true => [255, 80, 0, 255],
        false => [0; 4],
    };
    let buffer = app.client.painted_buffer(&app.shm, 400, 300, Some(blue));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    tell_icon(koema_comp, &mut list, 0, &bar, ICON_ON_BAR);
    assert!(screen.redraw_at(koema_comp, ms(MINIMIZED_AT)));
    assert_eq!(pixel(&screen.pixels(), 120, 320), [0, 80, 255, 255], "its blue");
    (list, app)
}

/// Of the pixels the Gênio's sides cross in `frame`, the largest difference, in blue, from the
/// pixel drawn with its true share of the window's blue (16 by 16 points in it), and the mean.
fn outline_error(frame: &[u8], g: Genie<Logical>) -> (u8, f64) {
    let (top, bottom) = (g.top(), g.bottom());
    let (from, to) = (
        top + (bottom - top) * MARGIN / 300.0,
        bottom - (bottom - top) * MARGIN / 300.0,
    );
    // where the blue starts and ends on the screen's row at `y`
    let sides = |y: f64| {
        let (left, right) = (g.left(y), g.right(y));
        let inset = (right - left) * MARGIN / 400.0;
        (left + inset, right - inset)
    };
    let share = |x: i32, y: i32| {
        let points = (0..16).flat_map(|i| (0..16).map(move |j| (i, j)));
        let inside = points
            .filter(|&(i, j)| {
                let (px, py) = (
                    f64::from(x) + (f64::from(i) + 0.5) / 16.0,
                    f64::from(y) + (f64::from(j) + 0.5) / 16.0,
                );
                let (start, end) = sides(py);
                (from..to).contains(&py) && (start..end).contains(&px)
            })
            .count();
        inside as f64 / 256.0
    };
    let background = f64::from(pixel(frame, 20, 20)[2]);
    let (mut worst, mut sum, mut count) = (0u8, 0.0, 0);
    // rows well inside the blue's top and bottom, above the bar
    for y in (from.ceil() as i32 + 2)..(to.min(660.0) as i32 - 2) {
        let (a, b) = (sides(f64::from(y)), sides(f64::from(y + 1)));
        let left = a.0.min(b.0).floor() as i32 - 1..a.0.max(b.0).ceil() as i32 + 1;
        let right = a.1.min(b.1).floor() as i32 - 1..a.1.max(b.1).ceil() as i32 + 1;
        for x in left.chain(right) {
            let expected = background + (255.0 - background) * share(x, y);
            let error = (f64::from(pixel(frame, x, y)[2]) - expected).abs();
            worst = worst.max(error.round() as u8);
            sum += error;
            count += 1;
        }
    }
    (worst, sum / f64::from(count))
}

#[test]
fn the_genies_outline_inside_its_picture_is_smooth() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut list, _app) = margined_window(&mut koema_comp, &mut screen);
    set_minimized(&mut koema_comp, &mut list, 0, true);
    let bar_top = f64::from(OUTPUT_SIZE.1 - BAR_HEIGHT as i32);
    let (x, y, w, h) = ICON_ON_BAR;
    let icon = rect(f64::from(x), bar_top + f64::from(y), f64::from(w), f64::from(h));
    let mut frames = Vec::new();
    for t in [34, 51, 68, 85, 119, 153] {
        assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT + t)), "{t} ms");
        assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, MINIMIZED_AT + t, &format!("{t} ms"));
        let frame = screen.pixels();
        let g = Genie::new(rect(100.0, 300.0, 400.0, 300.0), icon, t as f64 / 250.0).unwrap();
        // one texture read per pixel left steps: up to 96 and 15 on average from 68 ms on
        let (worst, mean) = outline_error(&frame, g);
        assert!(
            worst <= 40 && mean <= 4.0,
            "{t} ms: worst {worst}, mean {mean:.1}"
        );
        frames.push(frame);
    }
    save_strip("genie-margined-outline", &frames, PATH_PART);
    assert_over_at(&mut koema_comp, &mut screen, MINIMIZED_AT + 250);
}

// Animations that cross: one that starts on a window over another not ended starts
// from how the window is drawn then, and the Áreas from where they are drawn.

/// When the first animation of a crossing starts, on the animations' clock.
const CROSSED_AT: u64 = 1000;

/// The frame at `at`, then `second` started at that instant and the same instant drawn again:
/// the screens before and after.
fn cross(
    koema_comp: &mut Headless,
    screen: &mut Screen,
    at: u64,
    second: impl FnOnce(&mut Headless),
) -> (Vec<u8>, Vec<u8>) {
    screen.redraw_at(koema_comp, ms(at));
    let before = screen.pixels();
    koema_comp.state.clock = Clock::Fixed(ms(at));
    second(koema_comp);
    // drawn whole: the loop draws the second animation's first frame at the next refresh
    screen.drawn_once = false;
    assert!(screen.redraw_at(koema_comp, ms(at)));
    (before, screen.pixels())
}

/// [`cross`], the two screens within `tolerance` of each other.
fn cross_without_jump(
    koema_comp: &mut Headless,
    screen: &mut Screen,
    at: u64,
    tolerance: u8,
    second: impl FnOnce(&mut Headless),
) -> Vec<Vec<u8>> {
    let (before, after) = cross(koema_comp, screen, at, second);
    let jump = max_difference(&before, &after);
    assert!(
        jump <= tolerance,
        "the first frame of the second animation is the last of the first: {jump}"
    );
    vec![before, after]
}

/// [`cross`] when the second takes the keyboard focus away: the two screens differ only by the
/// Moldura's colours, a few thousand pixels, never by the window's place, size or opacity.
fn cross_losing_the_focus(
    koema_comp: &mut Headless,
    screen: &mut Screen,
    at: u64,
    second: impl FnOnce(&mut Headless),
) -> Vec<Vec<u8>> {
    let (before, after) = cross(koema_comp, screen, at, second);
    let differ = (before.chunks(4).zip(after.chunks(4)))
        .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 1))
        .count();
    assert!(differ <= 4000, "only the Moldura changes: {differ} pixels");
    vec![before, after]
}

/// A frame at each of `times`, each as drawn from scratch, and the last at `end`: then nothing
/// animates, nothing is kept, queued nor drawn.
fn on_to_still(koema_comp: &mut Headless, screen: &mut Screen, times: &[u64], end: u64) -> Vec<Vec<u8>> {
    let mut frames = Vec::new();
    for &at in times {
        assert!(screen.redraw_at(koema_comp, ms(at)), "{at} ms: a frame");
        assert!(
            koema_comp.state.redraw_queued_on(&screen.output),
            "{at} ms: the next queued"
        );
        // a level off where the damage cuts a picture over what slides,
        assert_near_drawn_from_scratch(koema_comp, screen, at, &format!("{at} ms"), 1);
        frames.push(screen.pixels());
    }
    // drawn unless what still moved was out of sight
    screen.redraw_at(koema_comp, ms(end));
    assert_near_drawn_from_scratch(koema_comp, screen, end, "the last frame", 1);
    frames.push(screen.pixels());
    assert_eq!(screen.effects.kept_pictures(), 0, "no picture kept");
    assert!(
        !koema_comp.state.redraw_queued_on(&screen.output),
        "nothing queued"
    );
    koema_comp.dispatch();
    assert_eq!(koema_comp.state.closing_windows(), 0);
    assert_eq!(koema_comp.state.minimizing_windows(), 0);
    assert_eq!(koema_comp.state.animating_panels(), 0);
    for at in [end + 17, end + 1000] {
        assert!(!screen.redraw_at(koema_comp, ms(at)), "{at} ms: nothing drawn");
    }
    frames
}

/// The bar and its window list, with `[animations] minimize` as given, at the high quality
/// level, and a window of [`window_at`] opening from `CROSSED_AT`, its icon on the bar.
fn opening_with_icon(koema_comp: &mut Headless, minimize: &str) -> (TestClient, Bar, App) {
    let name = format!("{minimize}-{:?}", std::thread::current().id());
    koema_comp.configure(&name, &format!("[animations]\nminimize = \"{minimize}\"\n"));
    assert_eq!(koema_comp.state.config_errors, vec![]);
    koema_comp.state.quality = Level::High;
    let (mut list, bar) = bar_and_list(koema_comp, None);
    koema_comp.state.clock = Clock::Fixed(ms(CROSSED_AT));
    let app = window_at(koema_comp, 100);
    tell_icon(koema_comp, &mut list, 0, &bar, ICON_ON_BAR);
    (list, bar, app)
}

#[test]
fn minimised_while_it_opens_a_window_goes_to_its_icon_from_where_its_opening_got_to() {
    for minimize in ["shrink", "genie"] {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let (mut list, _bar, _app) = opening_with_icon(&mut koema_comp, minimize);
        frames_at(&mut koema_comp, &mut screen, &[1017, 1033]);
        let mut frames = cross_without_jump(&mut koema_comp, &mut screen, 1050, 1, |k| {
            set_minimized(k, &mut list, 0, true)
        });
        let times = [1067, 1100, 1150, 1200, 1250];
        frames.extend(on_to_still(&mut koema_comp, &mut screen, &times, 1300));
        assert!(screen.pixels() == bar_scene(false), "{minimize}: the bar alone");
        save_strip(&format!("abrindo-e-minimizando-{minimize}"), &frames, PATH_PART);
    }
}

#[test]
fn opened_minimised_and_restored_in_turn_a_window_never_jumps_and_ends_at_its_place() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut list, _bar, _app) = opening_with_icon(&mut koema_comp, "shrink");
    frames_at(&mut koema_comp, &mut screen, &[1017, 1033]);
    let mut frames = cross_without_jump(&mut koema_comp, &mut screen, 1050, 1, |k| {
        set_minimized(k, &mut list, 0, true)
    });
    frames.extend(frames_at(&mut koema_comp, &mut screen, &[1067, 1083]));
    frames.extend(cross_without_jump(&mut koema_comp, &mut screen, 1100, 1, |k| {
        set_minimized(k, &mut list, 0, false)
    }));
    // turned around 50 ms into its run, it is back in 50 ms
    frames.extend(on_to_still(&mut koema_comp, &mut screen, &[1117, 1133], 1150));
    assert!(screen.pixels() == bar_scene(true), "at its place, at rest");
    save_strip("abrindo-minimizando-restaurando", &frames, PATH_PART);
}

#[test]
fn closed_or_minimised_while_it_grows_from_its_icon_a_window_goes_on_from_where_it_got_to() {
    for close in [true, false] {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let (_launcher, token) = launch_from_icon(&mut koema_comp);
        let mut app = launched_window(&mut koema_comp, Some(&token), LAUNCHED_AT, 100);
        frames_at(&mut koema_comp, &mut screen, &[1017, 1033]);
        let mut frames = cross_without_jump(&mut koema_comp, &mut screen, 1050, 1, |k| {
            if close {
                destroy_window(k, &mut app);
            } else {
                k.state.minimize_window(&k.window(&app));
            }
        });
        // closing takes CLOSE_MS, minimising in place 250
        let end = if close { 1050 + CLOSE_MS } else { 1300 };
        frames.extend(on_to_still(
            &mut koema_comp,
            &mut screen,
            &[1067, 1100, 1150],
            end,
        ));
        assert!(screen.pixels() == launcher_scene(false), "the bar alone");
        let name = if close {
            "crescendo-e-fechando"
        } else {
            "crescendo-e-minimizando"
        };
        save_strip(name, &frames, PATH_PART);
    }
}

#[test]
fn closed_while_it_comes_back_from_its_icon_a_window_closes_from_where_it_got_to() {
    for minimize in ["shrink", "genie"] {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let (mut list, _bar, mut app) =
            minimizable_by(&mut koema_comp, &mut screen, minimize, Some(ICON_ON_BAR));
        set_minimized(&mut koema_comp, &mut list, 0, true);
        assert_over_at(&mut koema_comp, &mut screen, MINIMIZED_AT + 250);
        koema_comp.state.clock = Clock::Fixed(ms(2000));
        set_minimized(&mut koema_comp, &mut list, 0, false);
        frames_at(&mut koema_comp, &mut screen, &[2033, 2067]);
        let mut frames = cross_without_jump(&mut koema_comp, &mut screen, 2100, 1, |k| {
            destroy_window(k, &mut app)
        });
        frames.extend(on_to_still(
            &mut koema_comp,
            &mut screen,
            &[2117, 2150, 2200],
            2100 + CLOSE_MS,
        ));
        assert!(screen.pixels() == bar_scene(false), "{minimize}: the bar alone");
        save_strip(&format!("restaurando-e-fechando-{minimize}"), &frames, PATH_PART);
    }
}

#[test]
fn closed_while_it_minimises_a_window_goes_on_into_its_icon() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut list, _bar, mut app) = minimizable(&mut koema_comp, &mut screen, true);
    set_minimized(&mut koema_comp, &mut list, 0, true);
    frames_at(&mut koema_comp, &mut screen, &[1050, 1083]);
    let mut frames = cross_without_jump(&mut koema_comp, &mut screen, 1100, 0, |k| {
        destroy_window(k, &mut app)
    });
    assert_eq!(koema_comp.state.closing_windows(), 0, "no closing of its own");
    frames.extend(on_to_still(&mut koema_comp, &mut screen, &[1150, 1200], 1250));
    assert!(screen.pixels() == bar_scene(false), "the bar alone");
    save_strip("minimizando-e-fechando", &frames, PATH_PART);
}

#[test]
fn a_window_opening_growing_or_coming_back_when_its_area_slides_away_goes_on_with_it() {
    for case in ["abrindo", "crescendo", "restaurando"] {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let mut keep = Vec::new();
        let at = match case {
            "abrindo" => {
                let (list, bar) = bar_and_list(&mut koema_comp, None);
                koema_comp.state.clock = Clock::Fixed(ms(CROSSED_AT));
                keep.push((window_at(&mut koema_comp, 100), bar, Some(list)));
                1050
            }
            "crescendo" => {
                let (launcher, token) = launch_from_icon(&mut koema_comp);
                let app = launched_window(&mut koema_comp, Some(&token), LAUNCHED_AT, 100);
                keep.push((app, launcher.bar, Some(launcher.shell)));
                1050
            }
            _ => {
                let (mut list, bar, app) = minimizable(&mut koema_comp, &mut screen, true);
                set_minimized(&mut koema_comp, &mut list, 0, true);
                assert_over_at(&mut koema_comp, &mut screen, MINIMIZED_AT + 250);
                koema_comp.state.clock = Clock::Fixed(ms(2000));
                set_minimized(&mut koema_comp, &mut list, 0, false);
                keep.push((app, bar, Some(list)));
                2100
            }
        };
        frames_at(&mut koema_comp, &mut screen, &[at - 33, at - 17]);
        let mut frames = cross_losing_the_focus(&mut koema_comp, &mut screen, at, |k| k.chord(&NEW));
        assert_eq!(workspaces(&koema_comp, &screen.output), (2, 1), "{case}");
        let times = [17, 33].map(|t| at + t);
        frames.extend(on_to_still(&mut koema_comp, &mut screen, &times, at + 250));
        save_column(&format!("{case}-e-trocando-de-area"), &frames, 1280);
    }
}

#[test]
fn a_window_minimising_or_closing_when_the_areas_slide_goes_on_where_it_is() {
    for close in [false, true] {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let (mut list, _bar, mut app) = minimizable(&mut koema_comp, &mut screen, true);
        if close {
            destroy_window(&mut koema_comp, &mut app);
        } else {
            set_minimized(&mut koema_comp, &mut list, 0, true);
        }
        frames_at(&mut koema_comp, &mut screen, &[1033, 1067]);
        let mut frames = cross_without_jump(&mut koema_comp, &mut screen, 1083, 0, |k| k.chord(&NEW));
        assert_eq!(workspaces(&koema_comp, &screen.output), (2, 1));
        let times = [1100, 1133, 1200];
        frames.extend(on_to_still(&mut koema_comp, &mut screen, &times, 1333));
        let name = if close { "fechando" } else { "minimizando" };
        save_column(&format!("{name}-e-trocando-de-area"), &frames, 1280);
    }
}

#[test]
fn a_window_of_either_area_closed_or_minimised_while_they_slide_goes_from_where_it_is_drawn() {
    for (case, leaving) in [
        ("fechada-na-area-que-entra", false),
        ("fechada-na-area-que-sai", true),
        ("minimizada-na-area-que-entra", false),
    ] {
        let mut koema_comp = Headless::new();
        let mut screen = Screen::new(&koema_comp);
        let mut areas = slide_scene(&mut koema_comp, &mut screen, false);
        koema_comp.chord(&NEXT);
        frames_at(&mut koema_comp, &mut screen, &[1017, 1033]);
        let closed = case.starts_with("fechada");
        let mut frames = cross_without_jump(&mut koema_comp, &mut screen, 1050, 1, |k| {
            let app = if leaving {
                &mut areas.first
            } else {
                &mut areas.second
            };
            if closed {
                destroy_window(k, app);
            } else {
                k.state.minimize_window(&k.window(app));
            }
        });
        let end = if closed { 1250 } else { 1300 };
        let times = [1067, 1100, 1150, 1200];
        frames.extend(on_to_still(&mut koema_comp, &mut screen, &times, end));
        save_column(&format!("{case}-ao-deslizar"), &frames, 1280);
    }
}

/// The centre of `r`, in whole pixels.
fn centre(r: Rectangle<f64, Logical>) -> (i32, i32) {
    (
        (r.loc.x + r.size.w / 2.0) as i32,
        (r.loc.y + r.size.h / 2.0) as i32,
    )
}

#[test]
fn a_window_restored_or_launched_while_its_area_slides_in_comes_from_its_icon_where_it_is() {
    let icon = rect(616.0, 676.0, 48.0, 40.0);
    // Área 2's green window, minimised with its icon on the bar, restored as the slide starts
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let mut areas = slide_scene(&mut koema_comp, &mut screen, false);
    koema_comp.state.clock = Clock::Off;
    koema_comp.chord(&NEXT);
    let green = koema_comp.window(&areas.second);
    koema_comp.state.minimize_window(&green);
    koema_comp.chord(&PREVIOUS);
    let (list, bar, _) = &mut areas._shell;
    tell_icon(&mut koema_comp, list, 1, bar, ICON_ON_BAR);
    const AT: u64 = 3000;
    screen.redraw_at(&mut koema_comp, ms(AT - 100));
    koema_comp.state.clock = Clock::Fixed(ms(AT));
    koema_comp.chord(&NEXT);
    koema_comp.state.unminimize_window(&green);
    let times = [AT + 17, AT + 75, AT + 150];
    let frames = on_to_still(&mut koema_comp, &mut screen, &times, AT + 250);
    let shift = f64::from(entering(75));
    let at_rest = rect(120.0 + shift, 200.0, 400.0, 300.0);
    let expected = animation::minimizing(at_rest, Some(icon), 0.3);
    let (x, y) = centre(expected.rect);
    let p = pixel(&frames[1], x, y);
    assert!(
        p[1] > 170 && p[0] < 100,
        "75 ms: its picture at ({x}, {y}), on its way from the icon: {p:?}"
    );
    save_column("restaurando-ao-deslizar", &frames, 1280);

    // a window launched from the bar's icon as a new Área slides in
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (_launcher, token) = launch_from_icon(&mut koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(LAUNCHED_AT - 100)));
    let empty = screen.pixels();
    koema_comp.state.clock = Clock::Fixed(ms(LAUNCHED_AT));
    koema_comp.chord(&NEW);
    let _app = launched_window(&mut koema_comp, Some(&token), LAUNCHED_AT, 100);
    let times = [17, 33, 67, 100, 150].map(|t| LAUNCHED_AT + t);
    let frames = on_to_still(&mut koema_comp, &mut screen, &times, LAUNCHED_AT + 250);
    let shift = f64::from(entering(33));
    let expected = animation::panel(
        rect(100.0 + shift, 300.0, 400.0, 300.0),
        icon,
        33.0 / PANEL_MS as f64,
    );
    let (x, y) = centre(expected.rect);
    assert_ne!(
        pixel(&frames[1], x, y),
        pixel(&empty, x, y),
        "33 ms: its picture at ({x}, {y})"
    );
    save_column("crescendo-ao-deslizar", &frames, 1280);
}

#[test]
fn a_window_opening_while_its_area_slides_in_opens_moving_with_it() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let _areas = slide_scene(&mut koema_comp, &mut screen, false);
    koema_comp.chord(&NEXT);
    frames_at(&mut koema_comp, &mut screen, &[1017, 1033]);
    koema_comp.state.clock = Clock::Fixed(ms(1050));
    let _app = window_at(&mut koema_comp, 600);
    let frames = on_to_still(
        &mut koema_comp,
        &mut screen,
        &[1050, 1083, 1150, 1200, 1250],
        1050 + OPEN,
    );
    save_column("abrindo-ao-deslizar", &frames, 1280);
}

/// Where `colour` is in `frame`: its leftmost, rightmost, top and bottom pixels, and how many.
fn extent(frame: &[u8], colour: [u8; 4]) -> (i32, i32, i32, i32, usize) {
    let mut extent = (i32::MAX, i32::MIN, i32::MAX, i32::MIN, 0);
    for (index, p) in frame.chunks(4).enumerate() {
        if p == colour {
            let (x, y) = ((index % 1280) as i32, (index / 1280) as i32);
            extent = (
                extent.0.min(x),
                extent.1.max(x),
                extent.2.min(y),
                extent.3.max(y),
                extent.4 + 1,
            );
        }
    }
    extent
}

#[test]
fn an_area_made_while_the_areas_slide_back_opens_between_them_with_no_jump() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let _areas = slide_scene(&mut koema_comp, &mut screen, false);
    koema_comp.chord(&NEXT);
    frames_at(&mut koema_comp, &mut screen, &[1017, 1033]);
    koema_comp.state.clock = Clock::Fixed(ms(1050));
    koema_comp.chord(&PREVIOUS);
    frames_at(&mut koema_comp, &mut screen, &[1067, 1083]);
    // the Molduras' activation changes with the focus: the windows' content stays put
    let (before, after) = cross(&mut koema_comp, &mut screen, 1100, |k| k.chord(&NEW));
    assert_eq!(
        workspaces(&koema_comp, &screen.output),
        (3, 1),
        "made after Área 1"
    );
    for colour in [BLUE_SEEN, GREEN_SEEN] {
        let seen = extent(&before, colour);
        assert!(seen.4 > 1000, "{colour:?} in sight: {seen:?}");
        assert_eq!(extent(&after, colour), seen, "{colour:?} where it was");
    }
    let mut frames = vec![before, after];
    let times = [1117, 1150, 1200];
    frames.extend(on_to_still(&mut koema_comp, &mut screen, &times, 1350));
    let last = screen.pixels();
    assert_eq!(extent(&last, BLUE_SEEN).4, 0, "Área 1 out of sight");
    assert_eq!(extent(&last, GREEN_SEEN).4, 0, "Área 2 out of sight");
    save_column("area-nova-ao-deslizar", &frames, 1280);
}

#[test]
fn a_window_carried_along_goes_on_from_where_it_is_when_the_areas_slide_again() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let _areas = slide_scene(&mut koema_comp, &mut screen, false);
    koema_comp.chord(&MOVE_NEXT);
    frames_at(&mut koema_comp, &mut screen, &[1017, 1033]);
    let (before, after) = cross(&mut koema_comp, &mut screen, 1050, |k| k.chord(&PREVIOUS));
    assert_eq!(workspaces(&koema_comp, &screen.output), (2, 0));
    for colour in [BLUE_SEEN, GREEN_SEEN] {
        assert_eq!(
            extent(&after, colour),
            extent(&before, colour),
            "{colour:?} where it was"
        );
    }
    let mut frames = vec![before, after];
    let times = [1067, 1100, 1150, 1200];
    frames.extend(on_to_still(&mut koema_comp, &mut screen, &times, 1300));
    assert_eq!(extent(&screen.pixels(), BLUE_SEEN).4, 0, "gone with Área 2");
    save_column("levada-e-trocando-de-novo", &frames, 1280);
}

#[test]
fn a_painel_opening_while_a_window_minimises_or_the_areas_slide_animates_on_its_own() {
    for slide in [false, true] {
        let mut koema_comp = Headless::new();
        let mut s = shell(&mut koema_comp, false);
        let mut screen = Screen::new(&koema_comp);
        let app = window_at(&mut koema_comp, 600);
        assert!(screen.redraw_at(&mut koema_comp, ms(CROSSED_AT)));
        if slide {
            koema_comp.chord(&NEW);
        } else {
            koema_comp.state.minimize_window(&koema_comp.window(&app));
        }
        frames_at(&mut koema_comp, &mut screen, &[1017, 1033]);
        let mut panel = None;
        let (before, after) = cross(&mut koema_comp, &mut screen, 1050, |k| {
            panel = Some(show_panel(k, &mut s, Some(BUTTON_ON_BAR), true));
        });
        // the window's part of the screen, right of the Painel and its button
        let part = (420, 0, 860, 672);
        let jump = max_difference(&crop(&before, part), &crop(&after, part));
        assert!(jump <= 1, "slide {slide}: {jump}");
        let mut frames = vec![before, after];
        let times = [1067, 1100, 1150, 1200];
        frames.extend(on_to_still(&mut koema_comp, &mut screen, &times, 1300));
        let name = if slide {
            "painel-ao-deslizar"
        } else {
            "painel-ao-minimizar"
        };
        save_column(name, &frames, 1280);
    }
}

// What is behind a Painel is blurred from the first frame it shows to the last.

/// How much two pixels side by side differ at most, in `part` of `frame`: the 16 px squares
/// behind give 255 where sharp, far less where blurred.
fn sharpest(frame: &[u8], part: Rectangle<i32, Logical>) -> u8 {
    let mut most = 0;
    for y in part.loc.y..part.loc.y + part.size.h {
        for x in part.loc.x..part.loc.x + part.size.w - 1 {
            let (a, b) = (pixel(frame, x, y), pixel(frame, x + 1, y));
            most = most.max(a[1].abs_diff(b[1]));
        }
    }
    most
}

/// Of the Painel's picture `shown` of the way, opening or closing, the part with no "text": its
/// right strip, inside its rounded corners.
fn untexted(shown: f64, opening: bool) -> Rectangle<i32, Logical> {
    let (r, _) = panel_picture(shown, opening);
    let (x, w) = (r.size.w * 80 / 100, r.size.w * 15 / 100);
    let (y, h) = (r.size.h * 10 / 100, r.size.h * 80 / 100);
    Rectangle::new((r.loc.x + x, r.loc.y + y).into(), (w.max(2), h.max(1)).into())
}

/// Sharper than this, the squares behind show through.
const BLURRED: u8 = 40;

#[test]
fn what_is_behind_a_painel_is_blurred_from_the_first_frame_it_shows_to_the_last() {
    let times = [0, 17, 33, 50, 100, 183];
    let (opening, before) = panel_opening(true, &times);
    assert!(max_difference(&opening[0], &before) <= 1, "0 ms: nothing yet");
    for (t, frame) in times.iter().zip(&opening).skip(1) {
        let sharp = sharpest(frame, untexted(*t as f64 / PANEL_MS as f64, true));
        assert!(
            sharp <= BLURRED,
            "opening, {t} ms: the squares behind it show: {sharp}"
        );
    }
    let first = crop(&opening[1], PANEL_PART);
    assert_matches_reference("panel-opening-first", (340, 468), &first);

    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut s, panel) = panel_shown(&mut koema_comp, &mut screen);
    koema_comp.state.clock = Clock::Fixed(ms(HIDDEN_AT));
    hide_panel(&mut koema_comp, &mut s, &panel, true);
    let mut closing = Vec::new();
    for t in [0, 100, 150, 167, 183] {
        let at = HIDDEN_AT + t;
        assert!(screen.redraw_at(&mut koema_comp, ms(at)), "{t} ms: a frame");
        assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, at, &format!("closing, {t} ms"));
        let frame = screen.pixels();
        let sharp = sharpest(&frame, untexted(1.0 - t as f64 / PANEL_MS as f64, false));
        assert!(
            sharp <= BLURRED,
            "closing, {t} ms: the squares behind it show: {sharp}"
        );
        closing.push(frame);
    }
    assert!(
        screen.redraw_at(&mut koema_comp, ms(HIDDEN_AT + PANEL_MS)),
        "the last frame"
    );
    assert!(screen.pixels() == before, "then the screen without it");
    assert!(
        !koema_comp.state.redraw_queued_on(&screen.output),
        "nothing queued"
    );
    koema_comp.dispatch();
    assert!(
        !screen.redraw_at(&mut koema_comp, ms(HIDDEN_AT + PANEL_MS + 17)),
        "nothing drawn"
    );
    save_strip("painel-primeiros-quadros", &opening[..4], PANEL_PART);
    save_strip("painel-ultimos-quadros", &closing[1..], PANEL_PART);
}

// With KOEMA_COMP_DEBUG_FRAMES, the log tells how each window animation's frames came.

#[test]
fn a_pace_counts_frames_the_longest_interval_the_late_retraces_and_the_largest_step() {
    use animation::{FrameTime, Motion, Pace};
    let mut pace = Pace::default();
    let refresh = ms(10);
    let shows = |done: f64| [("a", Motion::Minimise, done), ("b", Motion::Restore, done * 2.0)];
    assert!(pace.presented(ms(0), refresh, &shows(0.0)).is_empty());
    assert!(pace.presented(ms(10), refresh, &shows(0.1)).is_empty());
    // a retrace with no frame: the frame took too long to draw
    let slow = FrameTime {
        elements: ms(1),
        render: ms(9),
        wait: ms(3),
        send: ms(1),
        turn: ms(15),
        parts: [ms(1), ms(2), ms(3), ms(4), ms(2), ms(0), ms(1)],
    };
    pace.drew(slow);
    assert!(pace.presented(ms(30), refresh, &shows(0.3)).is_empty());
    pace.drew(FrameTime {
        elements: ms(2),
        turn: ms(3),
        ..FrameTime::default()
    });
    // a check with nothing to draw, which lets the next retrace pass
    pace.unchanged(&shows(0.3));
    let ended = pace.presented(ms(50), refresh, &shows(0.5));
    assert_eq!(ended.len(), 1, "the one at the end of its run ends there");
    let b = &ended[0];
    assert_eq!(
        (b.motion, b.frames, b.missed, b.unchanged),
        (Motion::Restore, 4, 1, 1)
    );
    // the next frame shows the other at rest
    let ended = pace.presented(ms(60), refresh, &[]);
    assert_eq!(ended.len(), 1);
    let a = &ended[0];
    assert_eq!(
        (
            a.motion,
            a.frames,
            a.longest,
            a.missed,
            a.unchanged,
            a.longest_draw
        ),
        (Motion::Minimise, 5, ms(20), 1, 1, ms(14))
    );
    assert!((a.largest_step - 0.2).abs() < 1e-9, "{}", a.largest_step);
    // 0.1, 0.2 and 0.2; the frame at rest is no step
    assert!((a.mean_step() - 0.5 / 3.0).abs() < 1e-9, "{}", a.mean_step());
    assert_eq!(a.longest_draw_frame, 3, "the one shown at 30 ms");
    // the two of 0.2 differ by a hair of rounding: either may be the largest
    assert!(matches!(a.largest_step_frame, 3 | 4), "{}", a.largest_step_frame);
    assert_eq!(a.longest_turn, ms(15));
    assert_eq!(a.longest_draw_parts, slow);
    // only the frame over 3 ms gets a line of its own
    assert_eq!(
        a.slow_lines(),
        [
            "Koema Comp: quadro lento (minimizar, quadro 3): 14.0 ms (elementos 1.0, sendo 0.0 de barra de título \
          redesenhada e 1.0 de janelas em textura, 1.0 delas em textura nova, desenho 9.0, sendo 2.0 de cantos, 3.0 de captura do Desfoque, 2.0 dela com \
          texturas novas, e 4.0 de Desfoque, espera pela placa 3.0, envio 1.0)"
        ]
    );
    assert!(pace.presented(ms(1000), refresh, &[]).is_empty(), "nothing left");
    let line = a.line();
    assert!(
        line.contains(
            "(minimizar): 5 quadros, maior intervalo de 20.0 ms, 1 retraços perdidos, 1 \
             verificações vazias, desenho mais longo de 14.0 ms (quadro 3: elementos 1.0, sendo 1.0 \
             de janelas em textura, desenho 9.0, sendo 2.0 de cantos, 3.0 de captura do Desfoque e 4.0 \
             de Desfoque, espera pela placa 3.0, envio 1.0), do retraço lido ao quadro enviado no máximo \
             15.0 ms, maior passo de 20.0% do caminho (quadro"
        ),
        "{line}"
    );

    // Times a few ms off, one frame a retrace, none missed; counted interval by
    // interval, the 16 ms one would be a retrace missed and the 8 and 6 ms ones none the less
    let mut pace = Pace::default();
    for (at, done) in [(0, 0.0), (16, 0.1), (24, 0.2), (30, 0.3), (40, 0.4)] {
        assert!(
            pace.presented(ms(at), refresh, &[("c", Motion::Open, done)])
                .is_empty()
        );
    }
    let ended = pace.presented(ms(50), refresh, &[]);
    assert_eq!((ended[0].frames, ended[0].missed), (6, 0));
}

/// Every frame of a minimise and of a restore, one per refresh, followed as the real session's
/// retraces follow them: one pace each, none late.
#[test]
fn each_frame_of_a_minimise_and_a_restore_is_followed_to_its_end() {
    use animation::{Motion, Pace};
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    let (mut list, _bar, _app) = minimizable(&mut koema_comp, &mut screen, true);
    let refresh = Duration::from_micros(16_667);
    let mut pace = Pace::default();
    let mut run = |koema_comp: &mut Headless, screen: &mut Screen, from: Duration| {
        let mut ended = Vec::new();
        for frame in 0..20u32 {
            let at = from + refresh * frame;
            koema_comp.dispatch();
            if screen.redraw_at(koema_comp, at) {
                ended.extend(pace.presented(at, refresh, screen.effects.motions()));
            }
        }
        ended
    };
    let minimised = ms(MINIMIZED_AT + 100);
    koema_comp.state.clock = Clock::Fixed(minimised);
    set_minimized(&mut koema_comp, &mut list, 0, true);
    let going = run(&mut koema_comp, &mut screen, minimised);
    let restored = minimised + ms(2000);
    koema_comp.state.clock = Clock::Fixed(restored);
    set_minimized(&mut koema_comp, &mut list, 0, false);
    let back = run(&mut koema_comp, &mut screen, restored);
    for (ended, motion) in [(going, Motion::Minimise), (back, Motion::Restore)] {
        assert_eq!(ended.len(), 1, "{motion:?}: {ended:?}");
        let paced = &ended[0];
        // 250 ms: fifteen frames from 0 to 233 ms, and the one at 250 ms at rest
        assert_eq!(
            (paced.motion, paced.frames, paced.missed),
            (motion, 16, 0),
            "{paced:?}"
        );
        assert_eq!(paced.longest, refresh);
        assert!(paced.largest_step < 0.07, "{paced:?}");
    }
}

const KEY_T: Keycode = Keycode::new(20 + 8);

/// The same picture within 1 in each channel: a window gliding to another size is its picture
/// stretched, drawn again in the parts the damage cuts it in, which round its seams apart
///.
fn alike(a: &[u8], b: &[u8]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(*b) <= 1)
}

/// Hears what Koema Comp asked of `app`, if anything, and paints the size asked.
fn repaint_as_asked(koema_comp: &mut Headless, app: &mut App) {
    let heard = app.client.events.xdg_configures.len();
    koema_comp.roundtrip(&mut app.client);
    if app.client.events.xdg_configures.len() > heard {
        koema_comp.redraw_at_configured_size(app);
        let (width, height) = *app.client.events.toplevel_sizes.last().unwrap();
        paint(koema_comp, app, width, height);
    }
}

/// Two framed windows side by side in Tiling, at rest; the second, on the left, has the focus.
fn two_tiled(koema_comp: &mut Headless) -> (App, App) {
    let mut a = opening_window(koema_comp, false);
    let mut b = opening_window(koema_comp, false);
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    repaint_as_asked(koema_comp, &mut a);
    repaint_as_asked(koema_comp, &mut b);
    (a, b)
}

/// The screen after checks at each of `after` (ms after `CLOSED_AT`) of one of two tiled
/// windows closing, the other one painted at the size it is then asked.
fn tiled_closing_frames(after: &[u64]) -> Vec<u8> {
    let mut koema_comp = Headless::new();
    let (mut a, mut b) = two_tiled(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(CLOSED_AT)));
    destroy_window(&mut koema_comp, &mut b);
    repaint_as_asked(&mut koema_comp, &mut a);
    for &at in after {
        screen.redraw_at(&mut koema_comp, ms(CLOSED_AT + at));
    }
    if after.last() == Some(&CLOSE_MS) {
        assert!(
            !koema_comp.state.redraw_queued_on(&screen.output),
            "nothing queued after the last frame"
        );
        koema_comp.dispatch();
        assert!(
            !screen.redraw_at(&mut koema_comp, ms(CLOSED_AT + CLOSE_MS + 17)),
            "nothing drawn"
        );
    }
    screen.pixels()
}

/// In Tiling a window closes as it does floating, where it was,
/// while the others of the layout glide to their new place, 167 ms; and every frame is the
/// same reached in one step or several.
#[test]
fn in_tiling_a_window_closes_where_it_was_while_the_other_glides_to_fill_the_area() {
    let halfway = tiled_closing_frames(&[75]);
    assert!(
        alike(&halfway, &tiled_closing_frames(&[17, 33, 50, 75])),
        "through every frame"
    );
    let over = tiled_closing_frames(&[75, 150, CLOSE_MS]);
    assert!(halfway != over, "at 75 ms it is still closing");
    let still = still_scene(|koema_comp| {
        let mut a = opening_window(koema_comp, false);
        koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
        repaint_as_asked(koema_comp, &mut a);
    });
    assert!(
        over == still,
        "the last frame is the other window alone in the layout"
    );
}

/// A window of a layout closes with its border whole, though the border is
/// outside its rectangle, and each frame is the scene drawn from scratch.
#[test]
fn a_tiled_window_closes_with_its_border_whole() {
    const ACTIVE: [u8; 4] = [0x42, 0xa5, 0xf5, 255];
    // b's border, right of it, over the gap: b is 624 wide from 10, the border 2
    let border = (635, 360);
    let mut koema_comp = Headless::new();
    // a does not answer yet: it stays where it was, clear of b's border
    let (_a, mut b) = two_tiled(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(CLOSED_AT)));
    assert_eq!(pixel(&screen.pixels(), border.0, border.1), ACTIVE);

    destroy_window(&mut koema_comp, &mut b);
    let frames = closing_frames(&mut koema_comp, &mut screen, &[0]);
    assert_eq!(pixel(&frames[0], border.0, border.1), ACTIVE, "in its picture");
    assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, CLOSED_AT, "the first frame");
    closing_frames(&mut koema_comp, &mut screen, &[75]);
    assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, CLOSED_AT + 75, "halfway");
}

/// The shown window of a Pilha closes with the Pilha's tab bar in its
/// picture, both tabs as they were, and each frame is the scene drawn from scratch.
#[test]
fn the_shown_window_of_a_pilha_closes_with_the_tab_bar_in_its_picture() {
    pilha_closing(true);
}

/// So does one without Koema Comp's frame, its content still below the bar.
#[test]
fn a_window_without_koema_comps_frame_closes_in_a_pilha_with_the_tab_bar_above_it() {
    pilha_closing(false);
}

fn pilha_closing(framed: bool) {
    const TAB: [u8; 4] = [0x42, 0xa5, 0xf5, 255];
    let stack_right = [KEY_LEFTALT, Keycode::new(29 + 8), Keycode::new(38 + 8)];
    let mut koema_comp = Headless::new();
    let (mut a, mut b) = if framed {
        two_tiled(&mut koema_comp)
    } else {
        let open = |koema_comp: &mut Headless| {
            let mut app = koema_comp.open_app(400, 300);
            paint(koema_comp, &mut app, 400, 300);
            app
        };
        let (mut a, mut b) = (open(&mut koema_comp), open(&mut koema_comp));
        koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
        repaint_as_asked(&mut koema_comp, &mut a);
        repaint_as_asked(&mut koema_comp, &mut b);
        (a, b)
    };
    koema_comp.chord(&stack_right);
    repaint_as_asked(&mut koema_comp, &mut a);
    repaint_as_asked(&mut koema_comp, &mut b);
    let (shown, hidden) = match koema_comp.window(&a).behind_monocle() {
        true => (&mut b, &mut a),
        false => (&mut a, &mut b),
    };
    assert!(koema_comp.window(shown).has_tab_bar() && koema_comp.window(hidden).behind_monocle());
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(CLOSED_AT)));
    // the Pilha has the whole area, 1260 wide from (10, 10): two tabs of 561, one the shown's
    let live = screen.pixels();
    let tabs = [(14, 26), (10 + 561 + 4, 26)];
    let at = tabs
        .iter()
        .position(|&(x, y)| pixel(&live, x, y) == TAB)
        .expect("the shown tab");
    let (tab, other) = (tabs[at], tabs[1 - at]);
    assert_ne!(pixel(&live, other.0, other.1), TAB);
    // in the white square at the content's top left corner, below where the square of the
    // window shown next ends when that one has no bar above it
    let content = (20, 10 + 32 + 28);
    assert_eq!(pixel(&live, content.0, content.1), [255; 4]);

    destroy_window(&mut koema_comp, shown);
    repaint_as_asked(&mut koema_comp, hidden);
    let frames = closing_frames(&mut koema_comp, &mut screen, &[0]);
    for (x, y) in [tab, other, content] {
        assert_eq!(
            pixel(&frames[0], x, y),
            pixel(&live, x, y),
            "in its picture, at ({x}, {y})"
        );
    }
    assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, CLOSED_AT, "the first frame");
    closing_frames(&mut koema_comp, &mut screen, &[75]);
    assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, CLOSED_AT + 75, "halfway");
}

/// While a layout change waits for one window, no frame shows the
/// other at its new place, nor anything else new; both start to glide in the frame after the
/// last draws its new size, and 200 ms later the screen is the scene drawn from scratch.
#[test]
fn a_layout_change_draws_nothing_until_every_window_drew_its_new_size() {
    let mut koema_comp = Headless::new();
    let mut a = opening_window(&mut koema_comp, false);
    let mut b = opening_window(&mut koema_comp, false);
    koema_comp.place(&b, 600, 300);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(1000)));
    let floating = screen.pixels();

    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    repaint_as_asked(&mut koema_comp, &mut a);
    assert!(
        !screen.redraw_at(&mut koema_comp, ms(1017)),
        "nothing drawn while b has not answered"
    );
    assert!(screen.pixels() == floating);

    repaint_as_asked(&mut koema_comp, &mut b);
    assert!(screen.redraw_at(&mut koema_comp, ms(1033)));
    assert!(screen.pixels() != floating, "both on their way");
    let still = still_scene(|koema_comp| drop(two_tiled(koema_comp)));
    assert!(screen.pixels() != still);
    // the wait ended at 1017 ms on the animations' clock
    assert!(screen.redraw_at(&mut koema_comp, ms(1217)));
    assert!(screen.pixels() == still, "both at their new place");
}

/// A window of a layout bigger than its rectangle closes cut at its edge,
/// as it was drawn: its picture is drawn from what was cut.
#[test]
fn a_window_cut_to_its_rectangle_closes_cut_as_it_was() {
    let mut koema_comp = Headless::new();
    let (_a, mut b) = two_tiled(&mut koema_comp);
    // b, on the left, draws wider than asked, over a, and red
    paint_plain(&mut koema_comp, &mut b, 700, 688, [0, 0, 255, 255]);
    assert!(koema_comp.window(&b).tile_clip().is_some());
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(CLOSED_AT)));
    let live = screen.pixels();
    let past_the_edge = (660, 360);

    destroy_window(&mut koema_comp, &mut b);
    let strip = closing_frames(&mut koema_comp, &mut screen, &[0]);

    assert_ne!(
        pixel(&live, past_the_edge.0, past_the_edge.1),
        [255, 0, 0, 255],
        "not b's content"
    );
    assert_eq!(
        pixel(&strip[0], past_the_edge.0, past_the_edge.1),
        pixel(&live, past_the_edge.0, past_the_edge.1)
    );
}

const OPENED_AT: u64 = 1000;

/// A framed window opening beside `a`, alone in Tiling: painted at the size of its rectangle,
/// on the right, its first drawing held until `a` draws its new size, which it then does.
fn open_beside(koema_comp: &mut Headless, a: &mut App) -> App {
    let (width, height) = (624, 700 - koema_comp::frame::TITLE_BAR_HEIGHT);
    let mut b = koema_comp.open_decorated_app(width, height, None);
    paint(koema_comp, &mut b, width, height);
    repaint_as_asked(koema_comp, a);
    b
}

/// A framed window alone in Tiling, at rest.
fn one_tiled(koema_comp: &mut Headless) -> App {
    let mut a = opening_window(koema_comp, false);
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    repaint_as_asked(koema_comp, &mut a);
    a
}

/// The screen after checks at each of `after` (ms after `OPENED_AT`) of a window opening into
/// a layout, beside another.
fn tiled_opening_frames(after: &[u64]) -> Vec<u8> {
    let mut koema_comp = Headless::new();
    let mut a = one_tiled(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(OPENED_AT)));
    let _b = open_beside(&mut koema_comp, &mut a);
    for &at in after {
        screen.redraw_at(&mut koema_comp, ms(OPENED_AT + at));
    }
    if after.last() == Some(&OPEN) {
        assert!(
            !koema_comp.state.redraw_queued_on(&screen.output),
            "nothing queued after the last frame"
        );
        koema_comp.dispatch();
        assert!(
            !screen.redraw_at(&mut koema_comp, ms(OPENED_AT + OPEN + 17)),
            "nothing drawn"
        );
    }
    screen.pixels()
}

/// A window opening into a layout opens animated, once the
/// others drew their new size; every frame is the same reached in one step or several, and
/// the last one is the scene drawn from scratch.
#[test]
fn in_tiling_a_window_opens_animated_once_the_others_drew_their_new_size() {
    let halfway = tiled_opening_frames(&[100]);
    assert!(
        alike(&halfway, &tiled_opening_frames(&[17, 33, 50, 67, 83, 100])),
        "through every frame"
    );
    let over = tiled_opening_frames(&[100, OPEN]);
    assert!(halfway != over, "at 100 ms it is still opening");
    let still = still_scene(|koema_comp| {
        let mut a = one_tiled(koema_comp);
        drop(open_beside(koema_comp, &mut a));
    });
    assert!(over == still, "the last frame is both windows at rest");
}

/// A window whose first drawing waits for another of the layout opens
/// from when it shows, not from when it was opened: until then the screen is unchanged, the
/// keyboard focus already on it.
#[test]
fn in_tiling_an_opening_held_by_the_layout_starts_when_the_window_shows() {
    let mut koema_comp = Headless::new();
    let mut a = one_tiled(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(OPENED_AT)));
    let alone = screen.pixels();
    let (width, height) = (624, 700 - koema_comp::frame::TITLE_BAR_HEIGHT);
    let mut b = koema_comp.open_decorated_app(width, height, None);
    paint(&mut koema_comp, &mut b, width, height);
    screen.redraw_at(&mut koema_comp, ms(OPENED_AT + 100));
    assert_eq!(koema_comp.state.focused_window(), Some(koema_comp.window(&b)));
    // a, which lost the keyboard focus to b, keeps the look of it in its border and title bar
    // until the new arrangement shows
    assert!(
        screen.pixels() == alone,
        "b is not drawn while a has not drawn its new size"
    );

    // within the 300 ms the change waits at most
    koema_comp.state.clock = Clock::Fixed(ms(OPENED_AT + 200));
    repaint_as_asked(&mut koema_comp, &mut a);
    assert!(screen.redraw_at(&mut koema_comp, ms(OPENED_AT + 300)));
    assert!(
        screen.pixels() == tiled_opening_frames(&[100]),
        "100 ms into its opening"
    );
}

/// The screen after checks at each of `after` (ms after it starts) of the left one of two
/// tiled windows minimising with no icon, or, if `restore`, coming back after that; the
/// other one painted at the size it is then asked.
fn tiled_minimise_frames(restore: bool, after: &[u64]) -> Vec<u8> {
    let mut koema_comp = Headless::new();
    let (mut a, mut b) = two_tiled(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT)));
    let window = koema_comp.window(&b);
    koema_comp.state.minimize_window(&window);
    repaint_as_asked(&mut koema_comp, &mut a);
    let mut start = MINIMIZED_AT;
    if restore {
        assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT + 250)));
        start = MINIMIZED_AT + 2000;
        koema_comp.state.clock = Clock::Fixed(ms(start));
        koema_comp.state.unminimize_window(&window);
        repaint_as_asked(&mut koema_comp, &mut a);
        repaint_as_asked(&mut koema_comp, &mut b);
    }
    for &at in after {
        screen.redraw_at(&mut koema_comp, ms(start + at));
    }
    if after.last() == Some(&250) {
        assert!(
            !koema_comp.state.redraw_queued_on(&screen.output),
            "restore {restore}: nothing queued after the last frame"
        );
        koema_comp.dispatch();
        assert!(
            !screen.redraw_at(&mut koema_comp, ms(start + 267)),
            "restore {restore}: nothing drawn"
        );
    }
    screen.pixels()
}

/// In Tiling a window minimises in place as it does floating, while the
/// other takes its room, and comes back to its place; every frame is the same reached in one
/// step or several, and the last one is the scene drawn from scratch.
#[test]
fn in_tiling_a_window_minimises_and_comes_back_animated_while_the_other_takes_its_room() {
    for restore in [false, true] {
        let halfway = tiled_minimise_frames(restore, &[125]);
        assert!(
            alike(
                &halfway,
                &tiled_minimise_frames(restore, &[17, 33, 50, 67, 83, 100, 125])
            ),
            "restore {restore}: through every frame"
        );
        let over = tiled_minimise_frames(restore, &[125, 250]);
        assert!(halfway != over, "restore {restore}: at 125 ms it is still going");
        let still = match restore {
            false => still_scene(|koema_comp| drop(one_tiled(koema_comp))),
            true => still_scene(|koema_comp| drop(two_tiled(koema_comp))),
        };
        assert!(
            over == still,
            "restore {restore}: the last frame is the scene at rest"
        );
    }
}

/// At the defaults of `[tiling]`, the focused window of the layout has the
/// active border and the other the unfocused one; the focus moving between them by the
/// keyboard redraws both borders at once, before the apps answer, each frame drawn over the
/// last one is the scene drawn from scratch, and then the screen is still again.
#[test]
fn a_focus_change_in_the_layout_redraws_both_borders_and_then_nothing() {
    const ACTIVE: [u8; 4] = [0x42, 0xa5, 0xf5, 255];
    const UNFOCUSED: [u8; 4] = [0x80, 0x80, 0x80, 255];
    // inside the left border of each: b's from 8 to 10, a's from 644 to 646
    let (left, right) = ((9, 360), (645, 360));
    let mut koema_comp = Headless::new();
    let (mut a, mut b) = two_tiled(&mut koema_comp);
    repaint_as_asked(&mut koema_comp, &mut a);
    repaint_as_asked(&mut koema_comp, &mut b);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(1000)));
    let image = screen.pixels();
    assert_eq!(pixel(&image, left.0, left.1), ACTIVE, "b, focused");
    assert_eq!(pixel(&image, right.0, right.1), UNFOCUSED, "a");

    // the focus to the neighbour on the right, before the apps answer
    koema_comp.chord(&[KEY_LEFTALT, Keycode::new(38 + 8)]);
    assert!(screen.redraw_at(&mut koema_comp, ms(1017)), "redrawn");
    let image = screen.pixels();
    assert_eq!(pixel(&image, left.0, left.1), UNFOCUSED, "b");
    assert_eq!(pixel(&image, right.0, right.1), ACTIVE, "a, focused");
    assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, 1017, "after the focus moved");

    repaint_as_asked(&mut koema_comp, &mut a);
    repaint_as_asked(&mut koema_comp, &mut b);
    screen.redraw_at(&mut koema_comp, ms(1033));
    assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, 1033, "once the apps answered");
    assert!(
        !koema_comp.state.redraw_queued_on(&screen.output),
        "nothing queued"
    );
    koema_comp.dispatch();
    assert!(!screen.redraw_at(&mut koema_comp, ms(1050)), "nothing drawn");
}

/// A window without Koema Comp's frame floating in an Área de Trabalho in
/// Tiling closes with its floating border whole, though the border is outside it, and each
/// frame is the scene drawn from scratch.
#[test]
fn a_floating_window_without_a_frame_in_tiling_closes_with_its_border_whole() {
    const FLOATING: [u8; 4] = [0xf5, 0xf5, 0xa5, 255];
    // left of b, which is at 500: its border from 498
    let border = (499, 400);
    let mut koema_comp = Headless::new();
    one_tiled(&mut koema_comp);
    // of fixed size, it floats alone
    let mut b = koema_comp.open_app_with(300, 200, |_, toplevel| {
        toplevel.set_min_size(300, 200);
        toplevel.set_max_size(300, 200);
    });
    koema_comp.place(&b, 500, 300);
    paint(&mut koema_comp, &mut b, 300, 200);
    assert!(!koema_comp.window(&b).is_tiled());
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(CLOSED_AT)));
    assert_eq!(pixel(&screen.pixels(), border.0, border.1), FLOATING);

    destroy_window(&mut koema_comp, &mut b);
    let frames = closing_frames(&mut koema_comp, &mut screen, &[0]);
    assert_eq!(pixel(&frames[0], border.0, border.1), FLOATING, "in its picture");
    assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, CLOSED_AT, "the first frame");
    closing_frames(&mut koema_comp, &mut screen, &[75]);
    assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, CLOSED_AT + 75, "halfway");
}

/// A window a `workspace` rule opens on a hidden Área de Trabalho does not
/// open animated there: when that Área shows and the window draws again, it is at rest.
#[test]
fn a_window_a_rule_opens_on_a_hidden_area_is_at_rest_when_that_area_shows() {
    let mut koema_comp = Headless::new();
    koema_comp.configure(
        "animations-rule-workspace",
        "[[tiling.rules]]\napp_id = \"mail\"\nworkspace = 2\n",
    );
    koema_comp.chord(&NEW);
    koema_comp.chord(&PREVIOUS);
    koema_comp.state.clock = Clock::Fixed(Duration::ZERO);
    let mut app = koema_comp.open_app_with(400, 300, |_, toplevel| toplevel.set_app_id("mail".into()));
    paint(&mut koema_comp, &mut app, 400, 300);

    koema_comp.state.clock = Clock::Fixed(ms(1000));
    koema_comp.chord(&NEXT);
    let mut screen = Screen::new(&koema_comp);
    screen.redraw_at(&mut koema_comp, ms(2000));
    // as an app does at its frame callback
    paint(&mut koema_comp, &mut app, 400, 300);
    screen.redraw_at(&mut koema_comp, ms(2033));

    assert!(!koema_comp.state.redraw_queued_on(&screen.output), "at rest");
    // the window opens in the middle of the monitor
    assert_eq!(
        koema_comp.geometry(&app),
        Rectangle::new((440, 210).into(), (400, 300).into())
    );
    assert_eq!(
        pixel(&screen.pixels(), 640, 360),
        [0, 80, 255, 255],
        "the app's blue, whole"
    );
}

/// Two framed windows of [`two_tiled`] in one Pilha over the whole usable area, 1260 wide from
/// (10, 10): b's tab, then a's, shown. A point on each tab, left of its title.
fn tiled_pilha(koema_comp: &mut Headless) -> (App, App, [(i32, i32); 2]) {
    let stack_right = [KEY_LEFTALT, Keycode::new(29 + 8), Keycode::new(38 + 8)];
    let (mut a, mut b) = two_tiled(koema_comp);
    koema_comp.chord(&stack_right);
    repaint_as_asked(koema_comp, &mut a);
    repaint_as_asked(koema_comp, &mut b);
    assert!(koema_comp.window(&a).has_tab_bar() && koema_comp.window(&b).behind_monocle());
    (a, b, [(14, 26), (10 + 561 + 4, 26)])
}

/// The tab bar's shown tab, in `tab_active`'s default colour.
const SHOWN_TAB: [u8; 4] = [0x42, 0xa5, 0xf5, 255];

/// The shown window of a Pilha minimises with the Gênio
/// with the Pilha's tab bar in its picture, both tabs as they were, and each frame is the
/// scene drawn from scratch.
#[test]
fn the_shown_window_of_a_pilha_minimises_with_the_genie_with_the_tab_bar_in_its_picture() {
    let mut koema_comp = Headless::new();
    let name = format!("genie-pilha-{:?}", std::thread::current().id());
    koema_comp.configure(&name, "[animations]\nminimize = \"genie\"\n");
    koema_comp.state.quality = Level::High;
    let (mut list, bar) = bar_and_list(&mut koema_comp, None);
    let (_a, mut b, tabs) = tiled_pilha(&mut koema_comp);
    // a, shown, is the list's first window
    tell_icon(&mut koema_comp, &mut list, 0, &bar, ICON_ON_BAR);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT)));
    let live = screen.pixels();
    assert_eq!(pixel(&live, tabs[1].0, tabs[1].1), SHOWN_TAB);
    assert_ne!(pixel(&live, tabs[0].0, tabs[0].1), SHOWN_TAB);

    set_minimized(&mut koema_comp, &mut list, 0, true);
    repaint_as_asked(&mut koema_comp, &mut b);
    for t in (0..15).map(|i| i * 17).chain([250]) {
        let what = format!("{t} ms");
        assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT + t)), "{what}");
        if t == 0 {
            for (x, y) in tabs {
                let (now, before) = (pixel(&screen.pixels(), x, y), pixel(&live, x, y));
                assert_eq!(now, before, "in its picture, at ({x}, {y})");
            }
        }
        assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, MINIMIZED_AT + t, &what);
    }
    assert!(!koema_comp.window(&b).behind_monocle(), "b shown in its stead");
}

/// Switching Áreas, a Pilha slides away and back with
/// its tab bar, the shown tab where the slide has it, and each frame is the scene drawn from
/// scratch.
#[test]
fn a_pilha_slides_with_its_tab_bar_as_the_areas_switch() {
    let mut koema_comp = Headless::new();
    let (_a, _b, tabs) = tiled_pilha(&mut koema_comp);
    koema_comp.chord(&NEW);
    koema_comp.chord(&PREVIOUS);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(SWITCHED_AT)));
    let at_rest = screen.pixels();
    assert_eq!(pixel(&at_rest, tabs[1].0, tabs[1].1), SHOWN_TAB);

    for (going, chord, start, to) in [
        ("up", NEXT, SWITCHED_AT, 1),
        ("down", PREVIOUS, SWITCHED_AT + 1000, 0),
    ] {
        koema_comp.state.clock = Clock::Fixed(ms(start));
        koema_comp.chord(&chord);
        let mut seen = 0;
        // going down, the first frame is the empty Área 2 at rest, so not drawn again
        for t in [10, 17, 25, 33, 50, 83, 133, 200] {
            let what = format!("{going}, {t} ms");
            assert!(
                screen.redraw_at(&mut koema_comp, ms(start + t)),
                "{what}: a frame"
            );
            assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, start + t, &what);
            let second = if to == 1 { entering(t) } else { 1280 - entering(t) };
            let (x, y) = (tabs[1].0 + second - 1280, tabs[1].1);
            assert_seen(&screen.pixels(), (x, y), SHOWN_TAB, &what);
            seen += usize::from((8..1272).contains(&x));
        }
        assert!(seen >= 2, "{going}: the tab seen {seen} times");
        assert_slide_over_at(&mut koema_comp, &mut screen, start + 250);
    }
    assert!(screen.pixels() == at_rest, "back exactly as it was");
}

/// The shown window of a Pilha smaller than its piece, centred below the
/// tab bar across the piece, closes with that bar in its picture, and each frame is the scene
/// drawn from scratch.
#[test]
fn a_shown_window_smaller_than_its_piece_closes_with_the_tab_bar_across_the_piece() {
    use wayland_protocols::xdg::decoration::zv1::client::zxdg_decoration_manager_v1::ZxdgDecorationManagerV1;
    let stack_right = [KEY_LEFTALT, Keycode::new(29 + 8), Keycode::new(38 + 8)];
    let mut koema_comp = Headless::new();
    let mut decoration = None;
    let a = koema_comp.open_app_with(400, 300, |client, toplevel| {
        let manager: ZxdgDecorationManagerV1 = client.bind(1);
        decoration = Some(manager.get_toplevel_decoration(toplevel, &client.qh, ()));
        toplevel.set_max_size(400, 300);
    });
    let mut a = App { decoration, ..a };
    paint(&mut koema_comp, &mut a, 400, 300);
    let mut b = opening_window(&mut koema_comp, false);
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    repaint_as_asked(&mut koema_comp, &mut a);
    repaint_as_asked(&mut koema_comp, &mut b);
    koema_comp.chord(&stack_right);
    repaint_as_asked(&mut koema_comp, &mut a);
    repaint_as_asked(&mut koema_comp, &mut b);
    assert!(koema_comp.window(&a).has_tab_bar() && koema_comp.window(&b).behind_monocle());
    // centred in the piece 1260x700 from (10, 10), below the bar across it
    assert_eq!(
        koema_comp.geometry(&a),
        Rectangle::new((440, 194).into(), (400, 332).into())
    );
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(CLOSED_AT)));
    let live = screen.pixels();
    let tabs = [(14, 26), (10 + 561 + 4, 26)];
    assert_eq!(pixel(&live, tabs[1].0, tabs[1].1), SHOWN_TAB);
    assert_ne!(pixel(&live, tabs[0].0, tabs[0].1), SHOWN_TAB);

    destroy_window(&mut koema_comp, &mut a);
    repaint_as_asked(&mut koema_comp, &mut b);
    let frames = closing_frames(&mut koema_comp, &mut screen, &[0]);
    for (x, y) in tabs {
        assert_eq!(
            pixel(&frames[0], x, y),
            pixel(&live, x, y),
            "in its picture, at ({x}, {y})"
        );
    }
    assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, CLOSED_AT, "the first frame");
    closing_frames(&mut koema_comp, &mut screen, &[75]);
    assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, CLOSED_AT + 75, "halfway");
}

/// A window of a layout that shows through, without the focus, closes from
/// the picture it had: content and title bar at the opacity of the file on the closing's first
/// frame, and fading from there.
#[test]
fn a_window_that_shows_through_closes_from_the_picture_it_had() {
    let mut koema_comp = Headless::new();
    koema_comp.configure(
        "see-through-closing",
        "[tiling]\ntransparent_unfocused = true\nunfocused_opacity = 60\n",
    );
    let mut screen = Screen::new(&koema_comp);
    let mut a = koema_comp.open_decorated_app(400, 300, None);
    let mut b = koema_comp.open_decorated_app(400, 300, None);
    koema_comp.chord(&[KEY_LEFTALT, Keycode::new(20 + 8)]);
    for app in [&mut a, &mut b] {
        koema_comp.roundtrip(&mut app.client);
        koema_comp.redraw_at_configured_size(app);
        let (width, height) = *app.client.events.toplevel_sizes.last().unwrap();
        paint_plain(&mut koema_comp, app, width, height, GREEN);
    }
    // a is the second of the layout, on the right, without the focus
    let window = koema_comp.window(&a);
    assert!(window.is_tiled() && !window.is_activated());
    let place = koema_comp.geometry(&a);
    assert!(place.loc.x > 600, "{place:?}");
    assert!(screen.redraw_at(&mut koema_comp, ms(CLOSED_AT)));
    let rest = screen.pixels();
    let (content, bar) = ((place.loc.x + 200, 400), (place.loc.x + 200, place.loc.y + 8));

    destroy_window(&mut koema_comp, &mut a);
    let strip = closing_frames(&mut koema_comp, &mut screen, &[0, 75]);
    for (x, y) in [content, bar] {
        let (was, first, later) = (pixel(&rest, x, y), pixel(&strip[0], x, y), pixel(&strip[1], x, y));
        let near = |a: [u8; 4], b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2);
        assert!(near(first, was), "at {x}, {y}: {first:?} after {was:?}");
        // the bar is too near the background's colour to tell
        assert!(
            !near(later, was) || (x, y) == bar,
            "at {x}, {y}: fading, {later:?}"
        );
    }
}

/// The focused window of a layout, minimised, starts its way to its icon
/// whole as it was, not at the opacity of the windows without the focus, though the focus
/// leaves it at once.
#[test]
fn a_window_of_a_layout_minimised_with_the_focus_starts_whole_as_it_was() {
    let mut koema_comp = Headless::new();
    koema_comp.configure(
        "see-through-minimising",
        "[tiling]\ntransparent_unfocused = true\nunfocused_opacity = 60\n",
    );
    let mut screen = Screen::new(&koema_comp);
    let (mut list, bar) = bar_and_list(&mut koema_comp, None);
    let mut a = koema_comp.open_decorated_app(400, 300, None);
    let mut b = koema_comp.open_decorated_app(400, 300, None);
    koema_comp.chord(&[KEY_LEFTALT, Keycode::new(20 + 8)]);
    for app in [&mut a, &mut b] {
        koema_comp.roundtrip(&mut app.client);
        koema_comp.redraw_at_configured_size(app);
        let (width, height) = *app.client.events.toplevel_sizes.last().unwrap();
        paint_plain(&mut koema_comp, app, width, height, GREEN);
    }
    let window = koema_comp.window(&b);
    assert!(window.is_tiled() && window.is_activated());
    tell_icon(&mut koema_comp, &mut list, 1, &bar, ICON_ON_BAR);
    assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT)));
    let place = koema_comp.geometry(&b);
    let (x, y) = (place.loc.x + 200, place.loc.y + 200);
    assert_eq!(pixel(&screen.pixels(), x, y), [0, 255, 0, 255]);

    set_minimized(&mut koema_comp, &mut list, 1, true);
    assert!(koema_comp.state.is_minimized(&window) && !window.is_activated());
    assert!(screen.redraw_at(&mut koema_comp, ms(MINIMIZED_AT)));
    let first = pixel(&screen.pixels(), x, y);
    assert!(first[1] >= 253 && first[0] <= 2, "{first:?}");
}

// When a layout changes, its windows glide to their new rectangles.

const NEXT_LAYOUT: [Keycode; 3] = [KEY_LEFTALT, Keycode::new(29 + 8), Keycode::new(57 + 8)];
const MOVE_RIGHT: [Keycode; 3] = [KEY_LEFTALT, KEY_LEFTSHIFT, Keycode::new(38 + 8)];

/// When the tests change a layout, on the animations' clock.
const GLIDED_AT: u64 = 1000;

/// Three framed windows in Tiling, in BSP, at rest: the last on the left with the focus, the
/// others one above the other on the right.
fn three_tiled(koema_comp: &mut Headless) -> [App; 3] {
    let mut apps = [(); 3].map(|_| opening_window(koema_comp, false));
    koema_comp.chord(&[KEY_LEFTALT, KEY_T]);
    repaint_all(koema_comp, &mut apps);
    apps
}

fn repaint_all(koema_comp: &mut Headless, apps: &mut [App]) {
    for app in apps {
        repaint_as_asked(koema_comp, app);
    }
}

/// [`cross`] when the second changes what the windows show but not where: the two screens
/// cover the same part of the wallpaper, within a pixel at the windows' edges. A window that
/// jumped to its new rectangle would uncover or cover ten times more.
fn cross_keeping_every_place(
    koema_comp: &mut Headless,
    screen: &mut Screen,
    at: u64,
    second: impl FnOnce(&mut Headless),
) -> Vec<Vec<u8>> {
    let (before, after) = cross(koema_comp, screen, at, second);
    // no window is ever at the screen's bottom left corner, below the layout's margin
    let wallpaper = pixel(&before, 2, OUTPUT_SIZE.1 - 2);
    let covered = |image: &[u8]| -> Vec<bool> { image.chunks(4).map(|p| p != wallpaper).collect() };
    let (was, is) = (covered(&before), covered(&after));
    let all = was.iter().filter(|c| **c).count();
    let changed = was.iter().zip(&is).filter(|(a, b)| a != b).count();
    assert!(all > 300_000, "the windows cover most of the screen: {all}");
    // a pixel along the edges of three windows is some 7000: the border, drawn into each
    // picture, is stretched with it, a little thicker or thinner in the new one
    assert!(
        changed <= 12_000,
        "no window changed place or size: {changed} pixels of {all}"
    );
    vec![before, after]
}

/// Each window is exactly in the rectangle its layout gave it.
#[track_caller]
fn assert_in_their_tiles(koema_comp: &Headless, apps: &[&App]) {
    for app in apps {
        let window = koema_comp.window(app);
        assert_eq!(
            Some(koema_comp.geometry(app)),
            window.tile(),
            "{}",
            window.title()
        );
    }
}

/// A change of layout shows the windows gliding from where they were to
/// their new rectangles, 200 ms, each frame the scene drawn from scratch at that instant; at
/// the end each is exactly in its rectangle, the screen is the one with no animation, and
/// nothing more is drawn.
#[test]
fn a_change_of_layout_glides_each_window_to_its_new_rectangle() {
    let mut koema_comp = Headless::new();
    let mut apps = three_tiled(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(GLIDED_AT)));
    let before = screen.pixels();
    let was: Vec<_> = apps.iter().map(|app| koema_comp.geometry(app)).collect();

    koema_comp.chord(&NEXT_LAYOUT);
    repaint_all(&mut koema_comp, &mut apps);
    assert_eq!(koema_comp.state.gliding_windows(), 3);
    assert_in_their_tiles(&koema_comp, &apps.each_ref());
    let now: Vec<_> = apps.iter().map(|app| koema_comp.geometry(app)).collect();
    assert!(was.iter().zip(&now).all(|(was, now)| was != now));

    let times = [17, 50, 100, 150].map(|t| GLIDED_AT + t);
    let frames = on_to_still(&mut koema_comp, &mut screen, &times, GLIDED_AT + GLIDE);
    assert_eq!(koema_comp.state.gliding_windows(), 0);
    let still = still_scene(|koema_comp| {
        let mut apps = three_tiled(koema_comp);
        koema_comp.chord(&NEXT_LAYOUT);
        repaint_all(koema_comp, &mut apps);
    });
    assert!(
        frames[4] == still,
        "the last frame is the new arrangement at rest"
    );
    assert!(frames[0] != before && frames[0] != still, "on the way at 17 ms");
    assert!(
        frames[2] != frames[3] && frames[3] != still,
        "still on the way at 150 ms"
    );
    save_strip("tiling-trocando-de-layout", &frames, (0, 0, 1280, 720));
}

/// Two windows that swap places keep their size, so each is drawn live,
/// shifted, each frame exactly the scene drawn from scratch; its border and its title bar go
/// with it.
#[test]
fn windows_that_swap_places_glide_live_with_their_border_and_title_bar() {
    const ACTIVE: [u8; 4] = [0x42, 0xa5, 0xf5, 255];
    let mut koema_comp = Headless::new();
    let (mut a, mut b) = two_tiled(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(GLIDED_AT)));
    let rest = screen.pixels();
    // b, on the left with the focus, has its border from 8 to 10 and its title bar from 10 down
    assert_eq!(pixel(&rest, 9, 360), ACTIVE);
    let in_the_bar = pixel(&rest, 10 + 100, 18);

    koema_comp.chord(&MOVE_RIGHT);
    repaint_as_asked(&mut koema_comp, &mut a);
    repaint_as_asked(&mut koema_comp, &mut b);
    assert_eq!(koema_comp.state.gliding_windows(), 2);
    for at in [17, 50, 100, 150] {
        let frame = frames_at(&mut koema_comp, &mut screen, &[GLIDED_AT + at]).remove(0);
        assert_eq!(screen.effects.kept_pictures(), 0, "{at} ms: drawn live");
        assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, GLIDED_AT + at, &format!("{at} ms"));
        // b's left border, somewhere between its old place and its new one
        let border = (11..644).find(|&x| pixel(&frame, x, 360) == ACTIVE);
        let x = border.unwrap_or_else(|| panic!("{at} ms: b's border on the way"));
        assert_eq!(pixel(&frame, x + 1, 360), ACTIVE, "{at} ms: 2 wide");
        assert_eq!(
            pixel(&frame, x + 2 + 100, 18),
            in_the_bar,
            "{at} ms: its title bar"
        );
    }
    on_to_still(&mut koema_comp, &mut screen, &[], GLIDED_AT + 200);
    assert_in_their_tiles(&koema_comp, &[&a, &b]);
    assert_eq!(pixel(&screen.pixels(), 645, 360), ACTIVE, "b, on the right now");
}

/// A second change of layout halfway through the first starts from what is
/// on the screen, with no jump, and ends at rest.
#[test]
fn a_second_change_of_layout_halfway_starts_from_what_is_on_screen() {
    let mut koema_comp = Headless::new();
    let mut apps = three_tiled(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(GLIDED_AT)));
    koema_comp.chord(&NEXT_LAYOUT);
    repaint_all(&mut koema_comp, &mut apps);
    let mut frames = frames_at(&mut koema_comp, &mut screen, &[GLIDED_AT + 17, GLIDED_AT + 50]);

    // each window stays where it was drawn; under its picture as it was, which goes on
    // fading, its content is now the one drawn at its newest size
    frames.extend(cross_keeping_every_place(
        &mut koema_comp,
        &mut screen,
        GLIDED_AT + 83,
        |k| {
            k.chord(&NEXT_LAYOUT);
            repaint_all(k, &mut apps);
        },
    ));
    assert_eq!(koema_comp.state.gliding_windows(), 3);
    let times = [100, 150, 200, 233].map(|t| GLIDED_AT + t);
    frames.extend(on_to_still(
        &mut koema_comp,
        &mut screen,
        &times,
        GLIDED_AT + 83 + GLIDE,
    ));
    assert_in_their_tiles(&koema_comp, &apps.each_ref());
    let still = still_scene(|koema_comp| {
        let mut apps = three_tiled(koema_comp);
        for _ in 0..2 {
            koema_comp.chord(&NEXT_LAYOUT);
            repaint_all(koema_comp, &mut apps);
        }
    });
    assert!(frames.last() == Some(&still), "the third layout at rest");
    save_strip("tiling-duas-trocas-de-layout", &frames, (0, 0, 1280, 720));
}

/// A window that opens into a layout, and one that closes in it, with the
/// others gliding to make or take its room: each frame is the scene drawn from scratch.
#[test]
fn the_others_glide_as_a_window_opens_into_the_layout_or_closes_each_frame_as_from_scratch() {
    let mut koema_comp = Headless::new();
    let mut a = one_tiled(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(OPENED_AT)));
    let mut b = open_beside(&mut koema_comp, &mut a);
    assert_eq!(koema_comp.state.gliding_windows(), 1, "a; b opens in place");
    let times = [17, 50, 100, 150].map(|t| OPENED_AT + t);
    on_to_still(&mut koema_comp, &mut screen, &times, OPENED_AT + OPEN);
    assert_in_their_tiles(&koema_comp, &[&a, &b]);

    // b closes: a glides back over the whole area while b's picture fades where it was
    destroy_window(&mut koema_comp, &mut b);
    repaint_as_asked(&mut koema_comp, &mut a);
    assert_eq!(koema_comp.state.gliding_windows(), 1);
    // the animations' clock is where the last check left it
    let closed = OPENED_AT + OPEN + 1000;
    assert_eq!(koema_comp.state.clock, Clock::Fixed(ms(closed)));
    let times = [17, 50, 100, 150].map(|t| closed + t);
    on_to_still(&mut koema_comp, &mut screen, &times, closed + GLIDE);
    assert_in_their_tiles(&koema_comp, &[&a]);
}

/// An app that never draws the size asked does not hold the
/// others: when the 300 ms of the wait are over they glide, it too, at the size it has, and
/// the last frame is the scene at rest.
#[test]
fn an_app_that_never_answers_glides_with_the_others_once_the_wait_is_over() {
    let mut koema_comp = Headless::new();
    let mut apps = three_tiled(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(GLIDED_AT)));
    let before = screen.pixels();
    let silent = koema_comp.geometry(&apps[0]);
    koema_comp.chord(&NEXT_LAYOUT);
    repaint_all(&mut koema_comp, &mut apps[1..]);
    for at in [17, 150, 283] {
        koema_comp.dispatch();
        screen.redraw_at(&mut koema_comp, ms(GLIDED_AT + at));
        assert!(screen.pixels() == before, "{at} ms: the old arrangement");
        assert_eq!(koema_comp.state.gliding_windows(), 0, "{at} ms");
    }
    let over = GLIDED_AT + 300;
    koema_comp.state.clock = Clock::Fixed(ms(over));
    koema_comp.dispatch();
    assert_eq!(koema_comp.state.gliding_windows(), 3);
    let times = [17, 50, 100, 150].map(|t| over + t);
    on_to_still(&mut koema_comp, &mut screen, &times, over + GLIDE);
    assert_eq!(
        koema_comp.geometry(&apps[0]).size,
        silent.size,
        "as big as it was"
    );
    assert_in_their_tiles(&koema_comp, &[&apps[1], &apps[2]]);
}

/// At scale 1,25 and on a monitor turned 90°:
/// each frame of a change of layout is the scene drawn from scratch.
#[test]
fn at_scale_1_25_and_on_a_turned_monitor_each_frame_of_a_glide_is_as_drawn_from_scratch() {
    for (name, scale, transform) in ODD_MONITORS {
        let (mut koema_comp, mut screen) = odd_monitor(scale, transform);
        let mut apps = three_tiled(&mut koema_comp);
        assert!(screen.redraw_at(&mut koema_comp, ms(GLIDED_AT)), "{name}");
        koema_comp.chord(&NEXT_LAYOUT);
        repaint_all(&mut koema_comp, &mut apps);
        assert_eq!(koema_comp.state.gliding_windows(), 3, "{name}");
        let times = [17, 50, 100, 150].map(|t| GLIDED_AT + t);
        let frames = on_to_still(&mut koema_comp, &mut screen, &times, GLIDED_AT + GLIDE);
        assert_in_their_tiles(&koema_comp, &apps.each_ref());
        save_strip(
            &format!("tiling-layout-{name}"),
            &[frames[1].clone()],
            (0, 0, 1280, 720),
        );

        // and two that swap places, drawn live
        koema_comp.chord(&MOVE_RIGHT);
        repaint_all(&mut koema_comp, &mut apps);
        // the animations' clock is where the last check left it
        let swapped = GLIDED_AT + GLIDE + 1000;
        assert_eq!(koema_comp.state.clock, Clock::Fixed(ms(swapped)), "{name}");
        let times = [17, 50, 100, 150].map(|t| swapped + t);
        on_to_still(&mut koema_comp, &mut screen, &times, swapped + GLIDE);
    }
}

/// A window closed halfway through its glide closes from where it was
/// drawn, and the others go on from where they were, with no jump.
#[test]
fn a_window_closed_halfway_through_its_glide_closes_from_where_it_was_drawn() {
    let mut koema_comp = Headless::new();
    let mut apps = three_tiled(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(GLIDED_AT)));
    koema_comp.chord(&NEXT_LAYOUT);
    repaint_all(&mut koema_comp, &mut apps);
    frames_at(&mut koema_comp, &mut screen, &[GLIDED_AT + 17, GLIDED_AT + 50]);

    let [a, b, mut c] = apps;
    let mut left = [a, b];
    let mut frames = cross_keeping_every_place(&mut koema_comp, &mut screen, GLIDED_AT + 83, |k| {
        destroy_window(k, &mut c);
        repaint_all(k, &mut left);
    });
    assert_eq!(koema_comp.state.closing_windows(), 1);
    let times = [100, 150, 200, 233].map(|t| GLIDED_AT + t);
    frames.extend(on_to_still(
        &mut koema_comp,
        &mut screen,
        &times,
        GLIDED_AT + 83 + GLIDE,
    ));
    assert_in_their_tiles(&koema_comp, &left.each_ref());
    save_strip("tiling-fechando-no-meio", &frames, (0, 0, 1280, 720));
}

/// Nothing glides with the animations off or of no duration, nor when the
/// pointer drags a divide: there the windows follow it as before.
#[test]
fn nothing_glides_with_the_animations_off_nor_under_the_pointer() {
    for (name, text) in [
        ("off", "[animations]\nenabled = false\n"),
        ("no-duration", "[animations]\nduration_factor = 0\n"),
    ] {
        let mut koema_comp = Headless::new();
        koema_comp.configure(&format!("glide-{name}"), text);
        let mut apps = three_tiled(&mut koema_comp);
        let mut screen = Screen::new(&koema_comp);
        assert!(screen.redraw_at(&mut koema_comp, ms(GLIDED_AT)));
        koema_comp.chord(&NEXT_LAYOUT);
        repaint_all(&mut koema_comp, &mut apps);
        assert_eq!(koema_comp.state.gliding_windows(), 0, "{name}");
        on_to_still(&mut koema_comp, &mut screen, &[], GLIDED_AT + 17);
    }
    // no clock, as before anything is drawn
    let mut koema_comp = Headless::new();
    let mut apps = three_tiled(&mut koema_comp);
    koema_comp.chord(&NEXT_LAYOUT);
    repaint_all(&mut koema_comp, &mut apps);
    assert_eq!(koema_comp.state.gliding_windows(), 0, "the clock off");

    // the divide between the two columns of BSP, dragged 100 px to the right
    let mut koema_comp = Headless::new();
    let mut apps = three_tiled(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(GLIDED_AT)));
    let was = koema_comp.geometry(&apps[2]);
    koema_comp.motion(640.0, 200.0);
    koema_comp.press(BTN_LEFT);
    koema_comp.motion(740.0, 200.0);
    repaint_all(&mut koema_comp, &mut apps);
    assert_ne!(koema_comp.geometry(&apps[2]), was, "the divide moved");
    assert_eq!(koema_comp.state.gliding_windows(), 0, "dragged by the pointer");
    koema_comp.release(BTN_LEFT);
    repaint_all(&mut koema_comp, &mut apps);
    assert_eq!(koema_comp.state.gliding_windows(), 0, "dropped");
    assert_in_their_tiles(&koema_comp, &apps.each_ref());
}

/// A Pilha that swaps places with its neighbour glides with its tab bar,
/// each frame the scene drawn from scratch.
#[test]
fn a_pilha_glides_with_its_tab_bar() {
    const TAB: [u8; 4] = [0x42, 0xa5, 0xf5, 255];
    const STACK_RIGHT: [Keycode; 3] = [KEY_LEFTALT, Keycode::new(29 + 8), Keycode::new(38 + 8)];
    // where the shown window's tab starts in the bar's row: 20 pixels of its colour in a row
    let tab =
        |image: &[u8]| (0..OUTPUT_SIZE.0 - 20).find(|&x| (x..x + 20).all(|x| pixel(image, x, 18) == TAB));
    let mut koema_comp = Headless::new();
    let (a, b) = two_tiled(&mut koema_comp);
    let mut apps = vec![a, b];
    koema_comp.chord(&STACK_RIGHT);
    repaint_all(&mut koema_comp, &mut apps);
    // a third window beside the Pilha, each on one half
    apps.push(opening_window(&mut koema_comp, false));
    repaint_all(&mut koema_comp, &mut apps);
    repaint_all(&mut koema_comp, &mut apps);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(GLIDED_AT)));
    let from = tab(&screen.pixels()).expect("the Pilha's tab bar at rest");

    // the focused window swaps places with the Pilha, or the Pilha with it
    let focused = koema_comp.state.focused_window().unwrap();
    let on_the_left = koema_comp.state.space.element_location(&focused).unwrap().x < 600;
    koema_comp.chord(&[
        KEY_LEFTALT,
        KEY_LEFTSHIFT,
        Keycode::new(if on_the_left { 38 } else { 35 } + 8),
    ]);
    repaint_all(&mut koema_comp, &mut apps);
    assert_eq!(
        koema_comp.state.gliding_windows(),
        2,
        "the shown one of the Pilha and the other"
    );
    let frame = frames_at(&mut koema_comp, &mut screen, &[GLIDED_AT + 50]).remove(0);
    assert_as_drawn_from_scratch(&mut koema_comp, &mut screen, GLIDED_AT + 50, "50 ms");
    let halfway = tab(&frame).expect("the tab bar on the way");
    on_to_still(
        &mut koema_comp,
        &mut screen,
        &[GLIDED_AT + 100],
        GLIDED_AT + GLIDE,
    );
    let to = tab(&screen.pixels()).expect("the tab bar at its new place");
    assert!((from - to).abs() > 500, "{from} to {to}");
    assert!(
        from.min(to) < halfway && halfway < from.max(to),
        "{from}, {halfway}, {to}"
    );
}

/// How many pixels of two screens differ by more than 2 in a channel, and the most one does.
fn unlike(a: &[u8], b: &[u8]) -> (usize, u8) {
    let jump = |(p, q): (&[u8], &[u8])| p.iter().zip(q).map(|(p, q)| p.abs_diff(*q)).max().unwrap();
    let jumps = a.chunks(4).zip(b.chunks(4)).map(jump).filter(|j| *j > 2);
    jumps.fold((0, 0), |(count, most), j| (count + 1, most.max(j)))
}

/// The first frame of a glide to another size is what was on the screen,
/// but for a pixel of border: each window's picture as it was covers it drawn as it is now, at
/// its new size; and with `transparent_unfocused` the two together are as opaque as it was.
#[test]
fn the_first_frame_of_a_glide_to_another_size_is_what_was_on_screen() {
    for (name, text) in [
        ("whole", ""),
        ("see-through-90", "[tiling]\ntransparent_unfocused = true\n"),
        (
            "see-through-60",
            "[tiling]\ntransparent_unfocused = true\nunfocused_opacity = 60\n",
        ),
    ] {
        let mut koema_comp = Headless::new();
        koema_comp.configure(&format!("glide-first-{name}"), text);
        let mut apps = three_tiled(&mut koema_comp);
        let mut screen = Screen::new(&koema_comp);
        let (before, after) = cross(&mut koema_comp, &mut screen, GLIDED_AT, |k| {
            k.chord(&NEXT_LAYOUT);
            repaint_all(k, &mut apps);
        });
        assert_eq!(koema_comp.state.gliding_windows(), 3, "{name}");
        // the border, drawn into the picture of the window as it is now, is stretched with it:
        // a pixel thicker around the three windows, some 3000 pixels; without the picture as
        // it was on top, ten times that
        let (pixels, most) = unlike(&before, &after);
        assert!(
            pixels <= 5000,
            "{name}: {pixels} pixels unlike, by {most} at most"
        );
    }
}

/// A command on a hidden Área de Trabalho draws nothing, and when that
/// Área slides in its windows are in their new rectangles from the first frame, none gliding,
/// each frame the scene drawn from scratch.
#[test]
fn a_hidden_area_arranged_by_a_command_slides_in_with_its_windows_in_place() {
    let mut koema_comp = Headless::new();
    let mut apps = three_tiled(&mut koema_comp);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(GLIDED_AT)));
    let windows = apps.each_ref().map(|app| koema_comp.window(app));
    let hidden = koema_comp.state.workspaces[&koema_comp.output].list[0]
        .id
        .number();
    koema_comp.chord(&NEW);
    on_to_still(&mut koema_comp, &mut screen, &[GLIDED_AT + 100], GLIDED_AT + 250);
    let empty = screen.pixels();
    let before = windows.each_ref().map(|window| window.tile());

    let request = format!(r#"{{"command":"next-tiling-layout","workspace":{hidden}}}"#);
    let reply = koema_comp::query::answer(&mut koema_comp.state, request.as_bytes());
    assert!(String::from_utf8(reply).unwrap().contains("\"ok\":null"));
    assert!(
        !koema_comp.state.redraw_queued_on(&screen.output),
        "nothing drawn"
    );
    assert_ne!(windows.each_ref().map(|window| window.tile()), before);
    repaint_all(&mut koema_comp, &mut apps);
    screen.redraw_at(&mut koema_comp, ms(GLIDED_AT + 2000));
    assert!(screen.pixels() == empty, "the screen is as it was");

    let back = GLIDED_AT + 3000;
    koema_comp.state.clock = Clock::Fixed(ms(back));
    koema_comp.chord(&PREVIOUS);
    assert_eq!(koema_comp.state.gliding_windows(), 0);
    assert_in_their_tiles(&koema_comp, &apps.each_ref());
    on_to_still(
        &mut koema_comp,
        &mut screen,
        &[back + 17, back + 100, back + 200],
        back + 250,
    );
    assert_in_their_tiles(&koema_comp, &apps.each_ref());
}

/// What the Koema Shell does for a Painel of the Ilha: a layer surface anchored to the top, its
/// Widget (in the Ilha, at the top of the monitor) told as the button it opens from.
fn show_island_panel(koema_comp: &mut Headless, s: &mut Shell, widget: Rectangle<f64, Logical>) -> Bar {
    let paint = |px: i32, py: i32| {
        let text = (30..230).contains(&px) && py % 40 >= 20 && py % 40 < 28 && py > 30;
        if text { [255; 4] } else { [28, 22, 19, 184] }
    };
    let bar_top = f64::from(OUTPUT_SIZE.1 - BAR_HEIGHT as i32);
    show_island_panel_with(koema_comp, s, widget, (false, bar_top), paint)
}

/// [`show_island_panel`] with the Painel's own paint, and, if `glass`, the Vidro Líquido of the
/// Temas over the whole surface, as the Koema Shell asks for it.
fn show_island_panel_with(
    koema_comp: &mut Headless,
    s: &mut Shell,
    widget: Rectangle<f64, Logical>,
    glass_and_bar: (bool, f64),
    paint: impl Fn(i32, i32) -> [u8; 4],
) -> Bar {
    show_island_layer_as(koema_comp, s, widget, "koema-panel", glass_and_bar, paint)
}

/// [`show_island_panel_with`] for a layer surface of the namespace `namespace`: the Koema Shell's
/// Painéis are `koema-panel` and its Avisos `koema-notification`, hung from the Ilha alike.
fn show_island_layer_as(
    koema_comp: &mut Headless,
    s: &mut Shell,
    widget: Rectangle<f64, Logical>,
    namespace: &str,
    (glass, bar_top): (bool, f64),
    paint: impl Fn(i32, i32) -> [u8; 4],
) -> Bar {
    use wayland_protocols_wlr::layer_shell::v1::client::{zwlr_layer_shell_v1, zwlr_layer_surface_v1};
    use zwlr_layer_surface_v1::Anchor;
    let c = &mut s.c;
    let compositor: wl_compositor::WlCompositor = c.bind(6);
    let shm: wayland_client::protocol::wl_shm::WlShm = c.bind(1);
    let layer_shell: zwlr_layer_shell_v1::ZwlrLayerShellV1 = c.bind(4);
    let surface = compositor.create_surface(&c.qh, ());
    let layer = layer_shell.get_layer_surface(
        &surface,
        None,
        zwlr_layer_shell_v1::Layer::Top,
        namespace.into(),
        &c.qh,
        (),
    );
    let (x, y, width, height) = ISLAND_PLACE;
    layer.set_anchor(Anchor::Top | Anchor::Left);
    layer.set_size(width as u32, height as u32);
    layer.set_margin(y, 0, 0, x);
    layer.set_keyboard_interactivity(zwlr_layer_surface_v1::KeyboardInteractivity::OnDemand);
    surface.commit();
    koema_comp.roundtrip(c);
    let (serial, _, _) = *c.events.layer_configures.last().expect("layer configure");
    layer.ack_configure(serial);
    // relative to the bar's surface, which is at the bottom of the monitor, `bar_top` on it
    s.shell.set_panel_origin(
        &surface,
        &s.bar.surface,
        widget.loc.x as i32,
        (widget.loc.y - bar_top) as i32,
        widget.size.w as i32,
        widget.size.h as i32,
    );
    if glass {
        let manager: koema_protocol::client::koema_effects_manager_v1::KoemaEffectsManagerV1 = c.bind(3);
        let effects = manager.get_surface_effects(&surface, &c.qh, ());
        effects.set_liquid_glass(
            0,
            0,
            width,
            height,
            ISLAND_RADIUS as u32,
            3,
            1000,
            12,
            500,
            1,
            0xffffffff,
            420,
            16,
            0x000000ff,
        );
    }
    surface.attach(Some(&c.painted_buffer(&shm, width, height, Some(paint))), 0, 0);
    surface.commit();
    koema_comp.roundtrip(c);
    Bar { surface, layer }
}

/// The radius of the corners of the Painel of the Ilha in the tests below.
const ISLAND_RADIUS: i32 = 12;

/// The Painel of the Ilha's place at rest: 300x360, 520 px from the left, 48 px from the top.
const ISLAND_PLACE: (i32, i32, i32, i32) = (520, 48, 300, 360);

#[test]
fn a_painel_of_the_ilha_grows_from_its_widget_width_first_with_a_slight_bounce_and_closes_faster() {
    let widget = rect(600.0, 8.0, 60.0, 24.0);
    let place = rect(520.0, 48.0, 300.0, 360.0);
    let mut koema_comp = Headless::new();
    let mut s = shell(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT - 100)));
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
    let panel = show_island_panel(&mut koema_comp, &mut s, widget);
    let times = [0u64, 17, 33, 50, 67, 83, 100, 133, 167, 200, 250, 300, 333];
    let mut frames = Vec::new();
    for t in times {
        assert!(
            screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + t)),
            "{t} ms: a frame"
        );
        frames.push(screen.pixels());
    }
    // the picture the compositor draws is the Regra's, over the Painel's own place
    let panel_px = |frame: &[u8], x: i32, y: i32| pixel(frame, x, y);
    let covered = |frame: &[u8], r: Rectangle<f64, Logical>, margin: f64| {
        let (x, y) = (
            (r.loc.x + r.size.w + margin) as i32,
            (r.loc.y + r.size.h / 2.0) as i32,
        );
        panel_px(frame, x, y) != panel_px(&frames[0], x, y)
    };
    // wide before tall: at 67 ms (shown 0.2) the width is nearer its end than the height is
    let shown = |t: u64| t as f64 / animation::ISLAND_PANEL.as_millis() as f64;
    let mid = animation::island_panel(place, widget, shown(67), true).rect;
    assert!(
        (mid.size.w - widget.size.w) / (place.size.w - widget.size.w)
            > (mid.size.h - widget.size.h) / (place.size.h - widget.size.h)
    );
    // it passes its place at the right edge a little, then settles: the band just outside the
    // place is painted at the peak and is not at the end
    let peak = times
        .iter()
        .map(|&t| animation::island_panel(place, widget, shown(t), true).rect)
        .map(|r| r.loc.x + r.size.w)
        .fold(0.0_f64, f64::max);
    assert!(
        peak > place.loc.x + place.size.w + 3.0,
        "it passes by {}",
        peak - (place.loc.x + place.size.w)
    );
    assert!(
        !covered(&frames[frames.len() - 1], place, 3.0),
        "settled: nothing past the place"
    );
    if let Some(dir) = std::env::var_os("KOEMA_PICTURES") {
        for (t, frame) in times.iter().zip(&frames) {
            let path = std::path::Path::new(&dir).join(format!("ilha-abre-{t:03}.png"));
            let part = crop(frame, (400, 0, 560, 460));
            common::reference::write_png(&path, (560, 460), &part);
        }
    }
    // it ends at rest, nothing kept; closing takes 167 ms and nothing passes the place
    screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 400));
    assert!(
        !screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 450)),
        "at rest: nothing more is drawn"
    );
    let hidden_at = SHOWN_AT + 400;
    koema_comp.state.clock = Clock::Fixed(ms(hidden_at));
    hide_panel(&mut koema_comp, &mut s, &panel, true);
    for t in [17u64, 50, 83, 117, 150] {
        assert!(
            screen.redraw_at(&mut koema_comp, ms(hidden_at + t)),
            "closing {t} ms"
        );
        assert!(
            !covered(&screen.pixels(), place, 1.0),
            "closing never passes the place"
        );
    }
    screen.redraw_at(&mut koema_comp, ms(hidden_at + 200));
    assert!(
        !screen.redraw_at(&mut koema_comp, ms(hidden_at + 250)),
        "closed in 167 ms: nothing more is drawn"
    );
}

#[test]
fn a_painel_of_the_ilha_closed_while_it_opens_closes_from_the_picture_it_had_and_then_goes() {
    let widget = rect(600.0, 8.0, 60.0, 24.0);
    let mut koema_comp = Headless::new();
    let mut s = shell(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT - 100)));
    let before = screen.pixels();
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
    let panel = show_island_panel(&mut koema_comp, &mut s, widget);
    // 100 ms into its 333: the way out is another curve, and over the opening's bounce, so the
    // same point of the way is a different picture
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 100)));
    let opening = screen.pixels();
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT + 100));
    hide_panel(&mut koema_comp, &mut s, &panel, true);
    // a millisecond on, it has barely moved from the opening's picture
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 101)));
    let part = Rectangle::new((400, 0).into(), (560, 460).into());
    let (far, all) = differing_by(&screen.pixels(), &opening, part, 24);
    assert!(
        far * 100 < all * 5,
        "it closes from where it was: {far} of {all} pixels differ much (a jump is 25%)"
    );
    // the 30% of the way left takes 30% of the closing's 167 ms, 50 ms
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 130)));
    assert!(koema_comp.state.redraw_queued_on(&screen.output), "still closing");
    assert!(
        screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 160)),
        "the last frame"
    );
    assert!(screen.pixels() == before, "then the screen without it");
}

#[test]
fn a_painel_of_the_ilha_turned_around_twice_in_one_run_goes_on_from_the_picture_it_had_each_time() {
    let widget = rect(600.0, 8.0, 60.0, 24.0);
    let mut koema_comp = Headless::new();
    let mut s = shell(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT - 100)));
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
    let panel = show_island_panel(&mut koema_comp, &mut s, widget);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 100)));
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT + 100));
    hide_panel(&mut koema_comp, &mut s, &panel, true);
    // halfway through the 50 ms it has to close, it is opened again: someone clicked its Widget
    // twice. The picture it has is the blend of the first turn, which the second must start from
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 125)));
    let closing = screen.pixels();
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT + 125));
    let _again = show_island_panel(&mut koema_comp, &mut s, widget);
    assert_eq!(
        koema_comp.state.animating_panels(),
        1,
        "the closing one taken over"
    );
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 126)));
    let part = Rectangle::new((400, 0).into(), (560, 460).into());
    let (far, all) = differing_by(&screen.pixels(), &closing, part, 24);
    assert!(
        far * 100 < all * 5,
        "it opens again from where it was: {far} of {all} pixels differ much (a jump is 25%)"
    );
}

/// A Painel of the Ilha as the Koema Shell draws one: rounded corners cut from the surface, an
/// opaque purple body and white bars 8 px tall, 40 px apart, like lines of text.
fn text_like(px: i32, py: i32) -> [u8; 4] {
    let (_, _, width, height) = ISLAND_PLACE;
    let r = ISLAND_RADIUS;
    let (cx, cy) = (px.clamp(r, width - r - 1), py.clamp(r, height - r - 1));
    if (px - cx).pow(2) + (py - cy).pow(2) > r * r {
        return [0; 4];
    }
    let text = (30..230).contains(&px) && py % 40 >= 20 && py % 40 < 28 && py > 30;
    // [B, G, R, A]
    if text { [255; 4] } else { [200, 0, 200, 255] }
}

/// Whether a pixel of a frame is the Painel's own (purple, white or the pink between) and not
/// what is behind it.
fn of_the_panel(p: [u8; 4]) -> bool {
    p[0] >= 190 && p[2] >= 190
}

/// What a frame of a Painel of the Ilha opening or closing must show for `shape`, its place on
/// the screen: all of the shape (but its four rounded corners) is the Painel's own content, its
/// corners are cut round and nothing of it shows outside; and the lines of text keep their height,
/// 8 px, in each of the frames where the shape is not past its place (the bounce stretches the
/// content a few percent, which is 7 to 9 px).
fn assert_revealed(frame: &[u8], shape: Rectangle<i32, Logical>, bounced: bool, what: &str) {
    let (left, top) = (shape.loc.x, shape.loc.y);
    let (right, bottom) = (left + shape.size.w, top + shape.size.h);
    let r = ISLAND_RADIUS.min(shape.size.w / 2).min(shape.size.h / 2);
    let at = |x: i32, y: i32| pixel(frame, x, y);
    for y in top + 3..bottom - 3 {
        for x in left + 3..right - 3 {
            let in_a_corner =
                (x < left + r + 3 || x >= right - r - 3) && (y < top + r + 3 || y >= bottom - r - 3);
            assert!(
                in_a_corner || of_the_panel(at(x, y)),
                "{what}: ({x}, {y}) inside {shape:?} shows what is behind: {:?}",
                at(x, y)
            );
        }
    }
    for (x, y) in [
        (left, top),
        (right - 1, top),
        (left, bottom - 1),
        (right - 1, bottom - 1),
    ] {
        assert!(
            !of_the_panel(at(x, y)),
            "{what}: the corner ({x}, {y}) of {shape:?} is square: {:?}",
            at(x, y)
        );
    }
    assert!(
        !of_the_panel(at(right + 3, (top + bottom) / 2)) && !of_the_panel(at((left + right) / 2, bottom + 3)),
        "{what}: nothing of the content past {shape:?}"
    );
    // the lines of text down the shape's middle, each whole one
    let x = (left + right) / 2;
    let white = |y: i32| at(x, y)[..3].iter().all(|c| *c >= 200);
    let mut y = top + 1;
    while y < bottom - 1 {
        if !white(y) {
            y += 1;
            continue;
        }
        let start = y;
        while y < bottom - 1 && white(y) {
            y += 1;
        }
        // one the shape cuts is not whole
        if start > top + 1 && y < bottom - 1 {
            let height = y - start;
            let allowed = if bounced { 7..=9 } else { 8..=8 };
            assert!(
                allowed.contains(&height),
                "{what}: a line of text {height} px tall at y {start} in {shape:?}, not {allowed:?}: squeezed"
            );
        }
    }
}

#[test]
fn a_painel_of_the_ilha_is_revealed_by_its_shape_at_its_natural_size_never_squeezed_opening_and_closing() {
    let widget = rect(600.0, 8.0, 60.0, 24.0);
    let place = rect(520.0, 48.0, 300.0, 360.0);
    let mut koema_comp = Headless::new();
    let mut s = shell(&mut koema_comp, false);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT - 100)));
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
    let bar_top = f64::from(OUTPUT_SIZE.1 - BAR_HEIGHT as i32);
    let panel = show_island_panel_with(&mut koema_comp, &mut s, widget, (true, bar_top), text_like);

    let opening = animation::ISLAND_PANEL.as_millis() as f64;
    let mut whole_lines = 0;
    for t in [0u64, 17, 33, 50, 67, 83, 100, 133, 167, 200, 250, 300, 333] {
        assert!(
            screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + t)),
            "{t} ms: a frame"
        );
        let picture = animation::island_panel(place, widget, t as f64 / opening, true);
        // fading in: the content is not fully there, but the shape is
        if picture.alpha < 1.0 {
            continue;
        }
        let shape = picture.rect.to_i32_round();
        let bounced = picture.rect.size.w > place.size.w || picture.rect.size.h > place.size.h;
        assert_revealed(&screen.pixels(), shape, bounced, &format!("opening, {t} ms"));
        // and the frame drawn on the last one is the same instant drawn from scratch
        assert_near_drawn_from_scratch(
            &mut koema_comp,
            &mut screen,
            SHOWN_AT + t,
            &format!("opening, {t} ms"),
            1,
        );
        whole_lines += usize::from(shape.size.h > 80);
    }
    assert!(whole_lines >= 6, "most frames have whole lines of text to check");

    // settled, then closing: the shape goes back into the Widget, and the content with it
    screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 400));
    assert!(!screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 450)), "at rest");
    let hidden_at = SHOWN_AT + 400;
    koema_comp.state.clock = Clock::Fixed(ms(hidden_at));
    hide_panel(&mut koema_comp, &mut s, &panel, true);
    let closing = animation::ISLAND_PANEL_CLOSING.as_millis() as f64;
    for t in [17u64, 50, 83, 117, 150] {
        assert!(
            screen.redraw_at(&mut koema_comp, ms(hidden_at + t)),
            "closing {t} ms"
        );
        let picture = animation::island_panel(place, widget, 1.0 - t as f64 / closing, false);
        if picture.alpha < 1.0 {
            continue;
        }
        let shape = picture.rect.to_i32_round();
        assert_revealed(&screen.pixels(), shape, false, &format!("closing, {t} ms"));
        assert_near_drawn_from_scratch(
            &mut koema_comp,
            &mut screen,
            hidden_at + t,
            &format!("closing, {t} ms"),
            1,
        );
    }
}

#[test]
fn at_scale_1_25_each_frame_of_a_painel_of_the_ilha_revealed_is_as_drawn_from_scratch() {
    let widget = rect(600.0, 8.0, 60.0, 24.0);
    let (mut koema_comp, mut screen) = odd_monitor(1.25, Transform::Normal);
    let mut s = shell(&mut koema_comp, false);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT - 100)));
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
    // the monitor is 1024 x 576 logical: its bar is at the bottom of that
    let bar_top = f64::from(OUTPUT_SIZE.1) / 1.25 - f64::from(BAR_HEIGHT as i32);
    let panel = show_island_panel_with(&mut koema_comp, &mut s, widget, (true, bar_top), text_like);
    let mut painted = 0;
    for t in [17u64, 50, 83, 133, 200, 250, 333] {
        assert!(
            screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + t)),
            "{t} ms: a frame"
        );
        let frame = screen.pixels();
        painted += frame
            .chunks(4)
            .filter(|p| of_the_panel([p[0], p[1], p[2], p[3]]))
            .count();
        assert_near_drawn_from_scratch(
            &mut koema_comp,
            &mut screen,
            SHOWN_AT + t,
            &format!("opening, {t} ms"),
            1,
        );
    }
    assert!(painted > 100_000, "the Painel's content is drawn: {painted} px");
    screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 400));
    let hidden_at = SHOWN_AT + 400;
    koema_comp.state.clock = Clock::Fixed(ms(hidden_at));
    hide_panel(&mut koema_comp, &mut s, &panel, true);
    for t in [17u64, 83, 150] {
        assert!(
            screen.redraw_at(&mut koema_comp, ms(hidden_at + t)),
            "closing {t} ms"
        );
        assert_near_drawn_from_scratch(
            &mut koema_comp,
            &mut screen,
            hidden_at + t,
            &format!("closing, {t} ms"),
            1,
        );
    }
}

// The level and the speed of `[motion]` in `appearance.toml`, over what `[animations]` says.

/// Saves `koema_comp_toml` and `appearance_toml` as the two files of a configuration folder of their
/// own, named after `name`, and reads them as Koema Comp reads saved files.
fn save_both(koema_comp: &mut Headless, name: &str, koema_comp_toml: &str, appearance_toml: &str) {
    let dir = config_dir(name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("koema-comp.toml"), koema_comp_toml).unwrap();
    std::fs::write(dir.join("appearance.toml"), appearance_toml).unwrap();
    koema_comp.state.load_config(&dir);
    assert_eq!(koema_comp.state.config_errors, vec![], "{name}");
}

/// Whether a window that opens on a screen already drawn is at rest in its first frame.
fn window_rests_at_once(koema_comp: &mut Headless) -> bool {
    let mut screen = Screen::new(koema_comp);
    let mut app = koema_comp.open_decorated_app(200, 100, None);
    koema_comp.place(&app, 700, 100);
    paint(koema_comp, &mut app, 200, 100);
    screen.redraw_at(koema_comp, Duration::ZERO);
    !koema_comp.state.redraw_queued_on(&screen.output)
}

#[test]
fn the_level_none_opens_a_window_at_rest_at_once_and_the_level_all_animates_it_again() {
    let mut koema_comp = Headless::new();
    save_both(&mut koema_comp, "motion-none", "", "[motion]\nlevel = \"none\"\n");
    let _app = opening_window(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, Duration::ZERO));
    let still = still_scene(|k| drop(opening_window(k, false)));
    assert!(screen.pixels() == still, "at rest at once");
    assert!(
        !koema_comp.state.redraw_queued_on(&screen.output),
        "nothing more to draw"
    );

    // saved again, live: the next window opens animated
    save_both(&mut koema_comp, "motion-none", "", "[motion]\nlevel = \"all\"\n");
    let mut other = koema_comp.open_decorated_app(200, 100, None);
    koema_comp.place(&other, 700, 100);
    paint(&mut koema_comp, &mut other, 200, 100);
    assert!(screen.redraw_at(&mut koema_comp, ms(17)));
    assert!(
        koema_comp.state.redraw_queued_on(&screen.output),
        "animating again"
    );
}

#[test]
fn the_level_reduced_animates_a_window_as_all_does() {
    for (name, text) in [
        ("motion-all", ""),
        ("motion-reduced", "[motion]\nlevel = \"reduced\"\n"),
    ] {
        let mut koema_comp = Headless::new();
        save_both(&mut koema_comp, name, "", text);
        let _app = opening_window(&mut koema_comp, true);
        let mut screen = Screen::new(&koema_comp);
        screen.redraw_at(&mut koema_comp, Duration::ZERO);
        assert!(screen.redraw_at(&mut koema_comp, ms(OPEN / 2)), "{name}: halfway");
        assert!(
            koema_comp.state.redraw_queued_on(&screen.output),
            "{name}: still opening"
        );
        screen.redraw_at(&mut koema_comp, ms(OPEN));
        assert!(
            !koema_comp.state.redraw_queued_on(&screen.output),
            "{name}: at rest"
        );
    }
}

#[test]
fn the_speed_divides_every_duration_and_the_old_factor_multiplies_it() {
    // (the old factor, the speed, what the opening of a window takes)
    for (name, factor, speed, takes) in [
        ("motion-speed-2", 1.0, 2.0, OPEN / 2),
        ("motion-speed-half", 1.0, 0.5, OPEN * 2),
        ("motion-speed-and-factor", 2.0, 2.0, OPEN),
        ("motion-factor-only", 0.5, 1.0, OPEN / 2),
    ] {
        let mut koema_comp = Headless::new();
        save_both(
            &mut koema_comp,
            name,
            &format!("[animations]\nduration_factor = {factor}\n"),
            &format!("[motion]\nspeed = {speed}\n"),
        );
        let _app = opening_window(&mut koema_comp, true);
        let mut screen = Screen::new(&koema_comp);
        screen.redraw_at(&mut koema_comp, Duration::ZERO);
        // a frame short of its time it is still moving, and at its time it has arrived
        screen.redraw_at(&mut koema_comp, ms(takes - 17));
        assert!(
            koema_comp.state.redraw_queued_on(&screen.output),
            "{name}: opening at {}",
            takes - 17
        );
        screen.redraw_at(&mut koema_comp, ms(takes));
        assert!(
            !koema_comp.state.redraw_queued_on(&screen.output),
            "{name}: at rest at {takes}"
        );
    }
}

#[test]
fn the_old_keys_keep_ruling_koema_comp_whatever_the_level_says() {
    // nothing for the people who have them changes: off is off, with every level
    for (name, appearance) in [
        ("motion-old-off-all", ""),
        ("motion-old-off-reduced", "[motion]\nlevel = \"reduced\"\n"),
    ] {
        let mut koema_comp = Headless::new();
        save_both(
            &mut koema_comp,
            name,
            "[animations]\nenabled = false\n",
            appearance,
        );
        assert!(window_rests_at_once(&mut koema_comp), "{name}");
    }
    // and with Menos movimento on, off whatever the level
    let mut koema_comp = Headless::new();
    save_both(
        &mut koema_comp,
        "motion-menos-movimento",
        "",
        "[accessibility]\nreduce_motion = true\n[motion]\nlevel = \"all\"\nspeed = 4\n",
    );
    assert!(window_rests_at_once(&mut koema_comp));
}

/// How many pixels the Painel of the Ilha opening at `opened` reaches past the right edge of its
/// place, over the frames of its opening.
fn island_overshoot(koema_comp: &mut Headless, screen: &mut Screen, opened: u64) -> i32 {
    let widget = rect(600.0, 8.0, 60.0, 24.0);
    let place = rect(520.0, 48.0, 300.0, 360.0);
    let mut s = shell(koema_comp, true);
    assert!(screen.redraw_at(koema_comp, ms(opened - 100)));
    let before = screen.pixels();
    koema_comp.state.clock = Clock::Fixed(ms(opened));
    let panel = show_island_panel(koema_comp, &mut s, widget);
    let (x, y) = (
        (place.loc.x + place.size.w) as i32,
        (place.loc.y + place.size.h / 2.0) as i32,
    );
    let mut most = 0;
    for t in (0..=333u64).step_by(17).chain([333]) {
        screen.redraw_at(koema_comp, ms(opened + t));
        let frame = screen.pixels();
        for past in 1..=8 {
            if pixel(&frame, x + past, y) != pixel(&before, x + past, y) {
                most = most.max(past);
            }
        }
    }
    // it is at rest in the same 333 ms, bounce or not
    screen.redraw_at(koema_comp, ms(opened + 340));
    assert!(
        !koema_comp.state.redraw_queued_on(&screen.output),
        "at rest at 333 ms"
    );
    koema_comp.state.clock = Clock::Fixed(ms(opened + 400));
    hide_panel(koema_comp, &mut s, &panel, true);
    screen.redraw_at(koema_comp, ms(opened + 400 + 200));
    most
}

#[test]
fn the_level_reduced_opens_the_painel_of_the_ilha_without_the_bounce_and_live_when_saved() {
    let mut koema_comp = Headless::new();
    let mut screen = Screen::new(&koema_comp);
    // all: it passes its place by a few pixels
    let with = island_overshoot(&mut koema_comp, &mut screen, 1000);
    assert!(with >= 3, "the bounce shows past the place: {with} px");
    // saved as reduced, while it runs: the next one does not pass its place at all
    save_both(
        &mut koema_comp,
        "motion-bounce",
        "",
        "[motion]\nlevel = \"reduced\"\n",
    );
    let without = island_overshoot(&mut koema_comp, &mut screen, 3000);
    assert_eq!(without, 0, "no bounce with reduced animations");
    // and back
    save_both(
        &mut koema_comp,
        "motion-bounce",
        "",
        "[motion]\nlevel = \"all\"\n",
    );
    assert!(island_overshoot(&mut koema_comp, &mut screen, 5000) >= 3);
}

#[test]
fn the_level_none_shows_the_painel_of_the_ilha_at_once() {
    let mut koema_comp = Headless::new();
    save_both(
        &mut koema_comp,
        "motion-island-none",
        "",
        "[motion]\nlevel = \"none\"\n",
    );
    let widget = rect(600.0, 8.0, 60.0, 24.0);
    let mut s = shell(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT - 100)));
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
    let panel = show_island_panel(&mut koema_comp, &mut s, widget);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 17)));
    assert!(
        !koema_comp.state.redraw_queued_on(&screen.output),
        "at rest in its first frame"
    );
    koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT + 400));
    hide_panel(&mut koema_comp, &mut s, &panel, true);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 417)));
    assert!(
        !koema_comp.state.redraw_queued_on(&screen.output),
        "gone in its first frame"
    );
}

/// An Aviso hangs from the Ilha as a Painel of a Widget does, and is born from the same Widget
/// as the Avisos before it: so the closing of another surface into that Widget is not the same
/// Painel opened again. An Aviso that comes as another goes back, a Painel that opens as an Aviso
/// goes back, and the Avisos that come and go together, each has its own run.
#[test]
fn an_aviso_of_the_ilha_and_a_surface_going_back_into_the_same_widget_each_have_their_own_run() {
    let widget = rect(600.0, 8.0, 60.0, 24.0);
    let solid = |_: i32, _: i32| [200, 0, 200, 255];
    let bar_top = f64::from(OUTPUT_SIZE.1 - BAR_HEIGHT as i32);
    let mut koema_comp = Headless::new();
    let mut s = shell(&mut koema_comp, true);
    let mut screen = Screen::new(&koema_comp);
    assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT - 100)));
    let mut at = SHOWN_AT;
    let mut run = |koema_comp: &mut Headless, s: &mut Shell, goes: &str, comes: &str| {
        koema_comp.state.clock = Clock::Fixed(ms(at));
        let going = show_island_layer_as(koema_comp, s, widget, goes, (false, bar_top), solid);
        // at rest, and then it goes back into its Widget
        at += 1000;
        koema_comp.state.clock = Clock::Fixed(ms(at));
        assert!(screen.redraw_at(koema_comp, ms(at)));
        hide_panel(koema_comp, s, &going, true);
        // halfway through its closing another one comes out of the same Widget
        at += 25;
        koema_comp.state.clock = Clock::Fixed(ms(at));
        let coming = show_island_layer_as(koema_comp, s, widget, comes, (false, bar_top), solid);
        let runs = koema_comp.state.animating_panels();
        // both let go and at rest again
        at += 1000;
        koema_comp.state.clock = Clock::Fixed(ms(at));
        hide_panel(koema_comp, s, &coming, true);
        at += 1000;
        assert!(screen.redraw_at(koema_comp, ms(at)));
        runs
    };
    assert_eq!(
        run(&mut koema_comp, &mut s, "koema-panel", "koema-panel"),
        1,
        "a Painel opened again takes over its own closing"
    );
    for (goes, comes) in [
        ("koema-notification", "koema-notification"),
        ("koema-panel", "koema-notification"),
        ("koema-notification", "koema-panel"),
    ] {
        assert_eq!(
            run(&mut koema_comp, &mut s, goes, comes),
            2,
            "{comes} after {goes}: the one going goes on, the one coming starts from the Widget"
        );
    }
}

/// The level "none" gives an Aviso of the Ilha, which for the compositor is the same layer surface a
/// Painel of a Widget is, at once: nothing grows from the Widget when it shows, and nothing goes
/// back into it when it goes, in the first frame; with "reduced" and "all" both are animated (the
/// bounce of "all" is the Painel's, proved by `a_painel_of_the_ilha_grows_from_its_widget...` and
/// the overshoot tests above).
#[test]
fn the_level_none_shows_an_aviso_of_the_ilha_at_once_and_the_others_animate_it() {
    for (level, moves) in [("none", false), ("reduced", true), ("all", true)] {
        let mut koema_comp = Headless::new();
        save_both(
            &mut koema_comp,
            &format!("motion-aviso-{level}"),
            "",
            &format!("[motion]\nlevel = \"{level}\"\n"),
        );
        let widget = rect(600.0, 8.0, 60.0, 24.0);
        let bar_top = f64::from(OUTPUT_SIZE.1 - BAR_HEIGHT as i32);
        let mut s = shell(&mut koema_comp, true);
        let mut screen = Screen::new(&koema_comp);
        assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT - 100)));
        koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT));
        let aviso = show_island_layer_as(
            &mut koema_comp,
            &mut s,
            widget,
            "koema-notification",
            (false, bar_top),
            |_, _| [200, 0, 200, 255],
        );
        assert_eq!(
            koema_comp.state.animating_panels() > 0,
            moves,
            "{level}: it grows from the Widget"
        );
        koema_comp.state.clock = Clock::Fixed(ms(SHOWN_AT + 400));
        assert!(screen.redraw_at(&mut koema_comp, ms(SHOWN_AT + 400)));
        hide_panel(&mut koema_comp, &mut s, &aviso, true);
        assert_eq!(
            koema_comp.state.animating_panels() > 0,
            moves,
            "{level}: it goes back into the Widget"
        );
    }
}
