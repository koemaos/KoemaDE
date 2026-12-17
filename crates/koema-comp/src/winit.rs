// Portions derived from Smithay's smallvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

//! Koema Comp as a window inside another session. Only glue, untested (it needs a display): what
//! to draw and who gets frame callbacks is decided in `render.rs` and `state.rs`.
//!
//! A redraw is asked of winit only when [`State::redraw_queued_on`] says something may have
//! changed on a monitor. Presenting a frame arms the host's frame callback, so winit delivers
//! the next redraw no sooner than the host's next frame; a check that finds no damage presents
//! nothing
//! (presenting an undrawn buffer would show a stale frame) and asks for no new redraw, so the
//! loop sleeps.
//!
//! With `--monitors N` the window is split into N monitors side by side, each drawn into its
//! own texture with its own damage tracker and Efeitos de Fundo, and paced on its own; winit
//! allows one window per process. All of them share the host's pace.
//!
//! The frame is drawn into a texture and then copied to the window, never drawn straight to
//! the window: the Desfoque's passes render into other textures in the middle of the frame,
//! which releases the window's EGL surface, and after that the NVIDIA driver loses whatever
//! else is drawn to the window in that frame (the Desfoque and the Barra de Tarefas over it).

use std::{
    cell::RefCell,
    rc::Rc,
    time::{Duration, Instant},
};

use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Blit, ImportDma, Offscreen, TextureFilter,
            damage::OutputDamageTracker,
            gles::{GlesRenderer, GlesTexture, ffi},
        },
        winit::{self, WinitEvent},
    },
    input::pointer::{CursorIcon, CursorImageStatus},
    output::{Mode, Output, PhysicalProperties, Subpixel},
    reexports::calloop::EventLoop,
    utils::{Physical, Rectangle, Size, Transform},
};

use crate::{
    State,
    animation::{self, Clock},
    render::{BackgroundEffects, FrameCounter},
    window::WindowElement,
};

/// One monitor of the window: a slice of it, drawn on its own.
struct Monitor {
    output: Output,
    damage_tracker: OutputDamageTracker,
    effects: BackgroundEffects,
    /// what the slice shows, and the size it was drawn for
    scene: Option<(Size<i32, Physical>, GlesTexture)>,
    /// With `KOEMA_COMP_DEBUG_FRAMES`, how its window animations' frames came to the screen.
    pace: Option<animation::Pace<WindowElement>>,
}

/// Where monitor `index` of `count` is in a window of `size`: equal slices left to right, the
/// last one also taking the pixels the division leaves.
fn slice(size: Size<i32, Physical>, count: usize, index: usize) -> Rectangle<i32, Physical> {
    let width = size.w / count as i32;
    let x = width * index as i32;
    let width = if index + 1 == count { size.w - x } else { width };
    Rectangle::new((x, 0).into(), (width, size.h).into())
}

/// Opens the window, split into `monitors` monitors, and returns what `main` must run after
/// every event-loop iteration.
pub fn init_winit(
    event_loop: &mut EventLoop<State>,
    state: &mut State,
    monitors: usize,
) -> Result<impl FnMut(&mut State) + use<>, Box<dyn std::error::Error>> {
    let (backend, winit) = winit::init::<GlesRenderer>()?;
    let backend = Rc::new(RefCell::new(backend));
    state.set_renderer(backend.borrow_mut().renderer());
    state.clock = Clock::Monotonic;
    // apps' buffers are imported while their requests are dispatched, never during a redraw
    let importer = backend.clone();
    state.create_dmabuf_global(backend.borrow_mut().renderer(), move |dmabuf| {
        importer
            .borrow_mut()
            .renderer()
            .import_dmabuf(dmabuf, None)
            .is_ok()
    });

    let window_size = backend.borrow().window_size();
    let mut monitors: Vec<Monitor> = (0..monitors)
        .map(|index| {
            let mode = Mode {
                size: slice(window_size, monitors, index).size,
                refresh: crate::state::REFRESH_MHZ,
            };
            let properties = PhysicalProperties {
                size: (0, 0).into(),
                subpixel: Subpixel::Unknown,
                make: "Smithay".into(),
                model: "Winit".into(),
                serial_number: index.to_string(),
            };
            let name = format!("winit-{index}");
            let output = state.add_output(name, properties, mode, Transform::Flipped180);
            Monitor {
                damage_tracker: OutputDamageTracker::from_output(&output),
                effects: BackgroundEffects::default(),
                scene: None,
                pace: std::env::var_os("KOEMA_COMP_DEBUG_FRAMES").map(|_| Default::default()),
                output,
            }
        })
        .collect();
    let outputs: Vec<Output> = monitors.iter().map(|m| m.output.clone()).collect();
    // the host draws the pointer; KOEMA_COMP_DRAW_POINTER=1 draws Koema Comp's own instead, to check it
    let draws_pointer = std::env::var_os("KOEMA_COMP_DRAW_POINTER").is_some();
    if draws_pointer {
        state.cursor.draw_system_theme();
        backend.borrow().window().set_cursor_visible(false);
    }
    // the pointer image the host was last told
    let mut host_pointer = None;
    let mut frames = FrameCounter::from_env();
    let loop_signal = event_loop.get_signal();
    let loop_handle = event_loop.handle();
    let window = backend.clone();

    event_loop.handle().insert_source(winit, move |event, _, state| {
        match event {
            WinitEvent::Resized { size, .. } => {
                let count = monitors.len();
                for (index, monitor) in monitors.iter().enumerate() {
                    state.resize_output(&monitor.output, slice(size, count, index).size);
                }
            }
            WinitEvent::Input(event) => state.process_input_event(event),
            WinitEvent::Focus(false) => state.host_focus_lost(),
            WinitEvent::Redraw => {
                let mut backend = backend.borrow_mut();
                let size = backend.window_size();
                let count = monitors.len();
                let mut drawn = Vec::with_capacity(count);
                let mut drawing = Vec::with_capacity(count);
                // the host does not say when it shows a frame: every animation is drawn at now
                let now = animation::monotonic_now();
                state.clock = Clock::Fixed(now);
                let sending;
                {
                    let (renderer, mut window) = backend.bind().unwrap();
                    for (index, monitor) in monitors.iter_mut().enumerate() {
                        let area = slice(size, count, index);
                        // the texture holds the previous frame (age 1); a new one holds
                        // nothing (age 0)
                        let mut age = 1;
                        if monitor
                            .scene
                            .as_ref()
                            .is_none_or(|(scene_size, _)| *scene_size != area.size)
                        {
                            let texture = renderer
                                .create_buffer(Fourcc::Abgr8888, (area.size.w, area.size.h).into())
                                .unwrap();
                            monitor.scene = Some((area.size, texture));
                            age = 0;
                        }
                        let (_, texture) = monitor.scene.as_mut().unwrap();
                        let mut framebuffer = renderer.bind(texture).unwrap();
                        let started = Instant::now();
                        let damage = monitor
                            .effects
                            .draw(
                                state,
                                &monitor.output,
                                renderer,
                                &mut framebuffer,
                                &mut monitor.damage_tracker,
                                age,
                            )
                            .unwrap();
                        drawing.push(started.elapsed());
                        drawn.push(damage.is_some());
                    }
                    sending = Instant::now();
                    if drawn.contains(&true) {
                        // every monitor is copied, so the window's new buffer shows them all
                        // shortcut: whole slices are copied and presented, not only the
                        // damage; copy per buffer age if the copy shows up in a profile
                        for (index, monitor) in monitors.iter_mut().enumerate() {
                            let area = slice(size, count, index);
                            let (_, texture) = monitor.scene.as_mut().unwrap();
                            let framebuffer = renderer.bind(texture).unwrap();
                            // Smithay's blit leaves the draw framebuffer as it was when the
                            // destination is a window: point it at the window (0) first
                            renderer
                                .with_context(|gl| unsafe { gl.BindFramebuffer(ffi::DRAW_FRAMEBUFFER, 0) })
                                .unwrap();
                            // the swap that follows runs on the same context, after the copy
                            let _sync = renderer
                                .blit(
                                    &framebuffer,
                                    &mut window,
                                    Rectangle::from_size(area.size),
                                    area,
                                    TextureFilter::Nearest,
                                )
                                .unwrap();
                        }
                    }
                }
                state.clock = Clock::Monotonic;
                if drawn.contains(&true) {
                    backend.submit(None).unwrap();
                }
                // the copy and the swap are the window's, shared by its monitors; the host waits
                // for the card inside the swap, so the wait shows up as sending
                let send = sending.elapsed();
                frames.count(drawn.contains(&true));
                for (index, (monitor, &drawn)) in monitors.iter_mut().zip(&drawn).enumerate() {
                    // the host does not say when a frame shows: timed when drawn, against the
                    // 60 Hz Koema Comp takes the host for, so a faster host misses no retrace here
                    let Some(pace) = &mut monitor.pace else { continue };
                    if drawn {
                        let elements = monitor.effects.elements_took();
                        let took = drawing.get(index).copied().unwrap_or_default();
                        let render = took.saturating_sub(elements);
                        pace.drew(animation::FrameTime {
                            elements,
                            render,
                            wait: Duration::ZERO,
                            // shortcut: the parts of all the window's monitors together
                            parts: animation::take_parts(),
                            send,
                            turn: elements + render + send,
                        });
                        let refresh = crate::state::refresh_interval(&monitor.output);
                        for paced in pace.presented(now, refresh, monitor.effects.motions()) {
                            eprintln!("{}", paced.line());
                            paced.slow_lines().iter().for_each(|line| eprintln!("{line}"));
                        }
                    } else {
                        pace.unchanged(monitor.effects.motions());
                    }
                }
                for (monitor, drawn) in monitors.iter().zip(drawn) {
                    state.after_redraw_check(&loop_handle, &monitor.output, drawn, Instant::now());
                }
            }
            WinitEvent::CloseRequested => {
                loop_signal.stop();
            }
            _ => (),
        };
    })?;

    Ok(move |state: &mut State| {
        state.after_dispatch();
        // the host draws the pointer: it shows the image in force, told when that changes
        let current = state.cursor.current();
        if !draws_pointer && host_pointer.as_ref() != Some(&current) {
            let backend = window.borrow();
            let host = backend.window();
            host.set_cursor_visible(current != CursorImageStatus::Hidden);
            match &current {
                CursorImageStatus::Named(icon) => host.set_cursor((*icon).into()),
                // shortcut: an app's own pointer surface shows as the default arrow; hand its
                // buffer to the host as a custom cursor if apps that need it show up
                CursorImageStatus::Surface(_) => host.set_cursor(CursorIcon::Default.into()),
                CursorImageStatus::Hidden => {}
            }
            host_pointer = Some(current);
        }
        if outputs.iter().any(|output| state.redraw_queued_on(output)) {
            window.borrow().window().request_redraw();
        }
    })
}
