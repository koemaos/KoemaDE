// Portions derived from Smithay's anvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

//! Koema Comp as the real session: straight on the primary graphics card and the input devices,
//! started from a TTY. Only glue, never run by the tests (it needs a seat, a card and a
//! monitor): what to draw, frame callbacks and what input does are the window mode's code in
//! `render.rs`, `state.rs` and `input.rs`.
//!
//! A monitor for each connected connector, on or off and in the mode `koema-comp.toml` arranges
//! for the set plugged in (else on, in its fastest mode at its own size), found again whenever udev says the
//! card changed (a cable plugged in or pulled out) and whenever the arrangement changes; the
//! decisions are [`State::wanted_mode`]'s. Smithay's `DrmCompositor` draws
//! each frame straight into a buffer of the monitor, only where something changed since that
//! buffer was last shown (its age). It uses no plane but the primary one, so everything goes
//! through the render pass where the Desfoque captures what is behind it. A frame is queued
//! only when something was drawn, and that monitor's next one waits for its retrace: a still
//! screen draws nothing. Leaving for another TTY lets go of the card and the input devices;
//! coming back takes them again and draws everything.

use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    fmt::Display,
    io::ErrorKind,
    rc::{Rc, Weak},
    time::{Duration, Instant},
};

use gettextrs::gettext;
use smithay::{
    backend::{
        allocator::{
            Fourcc, Modifier as FormatModifier,
            format::FormatSet,
            gbm::{GbmAllocator, GbmBufferFlags, GbmDevice},
        },
        drm::{
            DrmAccessError, DrmDevice, DrmDeviceFd, DrmError, DrmEvent, DrmEventMetadata, DrmEventTime,
            compositor::{FrameError, FrameFlags, PrimaryPlaneElement, RenderFrameError},
            exporter::gbm::{GbmFramebufferExporter, NodeFilter},
            output::{DrmOutput, DrmOutputManager, DrmOutputRenderElements},
        },
        egl::{EGLContext, EGLDevice, EGLDisplay},
        input::InputEvent,
        libinput::{LibinputInputBackend, LibinputSessionInterface},
        renderer::{ImportDma, damage::Error as DamageError, gles::GlesRenderer, utils::import_surface_tree},
        session::{Event as SessionEvent, Session, libseat::LibSeatSession},
        udev::{UdevBackend, UdevEvent, primary_gpu},
    },
    output::{Mode, OutputModeSource, PhysicalProperties},
    reexports::{
        calloop::{
            EventLoop, LoopHandle,
            timer::{TimeoutAction, Timer},
        },
        drm::control::{ModeTypeFlags, connector, crtc},
        input::Libinput,
        rustix::fs::OFlags,
    },
    utils::{DeviceFd, Transform},
};
use smithay_drm_extras::{
    display_info,
    drm_scanner::{DrmScanEvent, DrmScanner},
};

use crate::{
    State,
    animation::{self, Clock},
    arrangement::{Connected, fastest},
    failed,
    render::{BackgroundEffects, CLEAR_COLOR, FrameCounter, OutputElement},
    window::WindowElement,
};

type Allocator = GbmAllocator<DrmDeviceFd>;
type Exporter = GbmFramebufferExporter<DrmDeviceFd>;

/// A monitor and what draws on it.
struct Monitor {
    output: smithay::output::Output,
    drm_output: DrmOutput<Allocator, Exporter, (), DrmDeviceFd>,
    effects: BackgroundEffects,
    /// A frame is queued and its retrace has not come yet: the next one waits.
    frame_pending: bool,
    /// Turned off by Koema Comp (see [`State::power_off_monitors`]): no signal until the next frame.
    dark: bool,
    /// When its last retrace came, on the monotonic clock: the frames after it are timed from it.
    last_retrace: Option<Duration>,
    /// The instant the last frame drawn was drawn for, if it had an animation not over: the
    /// next one is drawn for one refresh after it.
    animated: Option<Duration>,
    /// With `KOEMA_COMP_DEBUG_FRAMES`: when its last retrace was read, for the time from it to the
    /// next frame sent.
    retrace_read: Option<Instant>,
    /// Where the time of the last frame drawn went, for `KOEMA_COMP_DEBUG_FRAMES`.
    frame_time: animation::FrameTime,
    /// With `KOEMA_COMP_DEBUG_FRAMES`, how its window animations' frames came to the screen.
    pace: Option<animation::Pace<WindowElement>>,
    /// The last frame queued showed a window's own buffer, with no frame composed (told once
    /// each time it changes).
    direct: bool,
}

/// Everything the real session keeps, dropped in this order when Koema Comp ends: the monitors
/// and the card first, the seat last (with the event loop, which holds its notifier), which
/// gives the TTY back.
struct RealSession {
    /// By the CRTC that shows each one, which is what its retrace names.
    monitors: HashMap<crtc::Handle, Monitor>,
    manager: DrmOutputManager<Allocator, Exporter, (), DrmDeviceFd>,
    /// The connectors as last seen, to tell which were plugged in or pulled out since.
    scanner: DrmScanner,
    /// CRTCs whose monitor went away with a frame queued: the retrace of that frame is still
    /// to come, and names only the CRTC, so a new monitor there waits for it.
    stale_retraces: HashSet<crtc::Handle>,
    /// The log said what time the card gives its retraces, once a session.
    retrace_told: bool,
    renderer: Rc<RefCell<GlesRenderer>>,
    libinput: Libinput,
    loop_handle: LoopHandle<'static, State>,
    frames: FrameCounter,
    session: LibSeatSession,
}

/// Takes the seat, the primary card and the monitors connected to it, and the input devices,
/// and returns what `main` must run after every event-loop iteration. On failure returns the
/// translated reason, with nothing left open, so the TTY is back as it was.
pub fn init_tty(
    event_loop: &mut EventLoop<'static, State>,
    state: &mut State,
) -> Result<impl FnMut(&mut State) + use<>, String> {
    let (mut session, notifier) = LibSeatSession::new().map_err(|err| {
        failed(
            gettext(
                "não foi possível tomar o assento ({error}). Rode o koema-comp num TTY, numa sessão \
                 do systemd-logind ou com o seatd.",
            ),
            err,
        )
    })?;
    let seat = session.seat();
    let path = primary_gpu(&seat).ok().flatten().ok_or_else(|| {
        gettext("nenhuma placa de vídeo encontrada no assento {seat}.").replace("{seat}", &seat)
    })?;
    let card_failed = |err: &dyn Display| {
        failed(
            gettext("a placa de vídeo {card} não pôde ser usada ({error}).")
                .replace("{card}", &path.display().to_string()),
            err,
        )
    };

    let fd = session
        .open(
            &path,
            OFlags::RDWR | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK,
        )
        .map_err(|err| card_failed(&err))?;
    let fd = DrmDeviceFd::new(DeviceFd::from(fd));
    let syncobj_device = fd.clone();
    let (drm, drm_notifier) = DrmDevice::new(fd.clone(), true).map_err(|err| card_failed(&err))?;
    let gbm = GbmDevice::new(fd).map_err(|err| card_failed(&err))?;
    // a card without acceleration (Mesa's software device in a VM) is used as it is
    let display = unsafe { EGLDisplay::new(gbm.clone()) }.map_err(|err| card_failed(&err))?;
    let context = EGLContext::new(&display).map_err(|err| card_failed(&err))?;
    let renderer = unsafe { GlesRenderer::new(context) }.map_err(|err| card_failed(&err))?;
    let render_node = EGLDevice::device_for_display(&display)
        .ok()
        .and_then(|device| device.try_get_render_node().ok().flatten());
    let has_render_node = render_node.is_some();
    // without a render node (a card that only scans out) only linear buffers can be shared
    let render_formats: FormatSet = renderer
        .egl_context()
        .dmabuf_render_formats()
        .iter()
        .filter(|format| has_render_node || format.modifier == FormatModifier::Linear)
        .copied()
        .collect();
    let allocator = GbmAllocator::new(gbm.clone(), GbmBufferFlags::RENDERING | GbmBufferFlags::SCANOUT);
    // apps' buffers are never put on a plane, unless the owner asked for it and the card has a
    // render node to tell their buffers by (see `crate::direct`): every frame is drawn
    state.direct_scanout = std::env::var("KOEMA_COMP_DIRECT_SCANOUT").is_ok_and(|value| value == "1");
    let exporter = GbmFramebufferExporter::new(
        gbm,
        match render_node {
            Some(node) if state.direct_scanout => NodeFilter::from(node),
            _ => NodeFilter::None,
        },
    );
    // no GBM device: no cursor plane, the pointer is drawn into the frame
    let manager = DrmOutputManager::new(
        drm,
        allocator,
        exporter,
        None::<GbmDevice<DrmDeviceFd>>,
        [Fourcc::Argb8888, Fourcc::Xrgb8888],
        render_formats,
    );
    let card = manager.device().device_id();

    let mut libinput =
        Libinput::new_with_udev::<LibinputSessionInterface<LibSeatSession>>(session.clone().into());
    libinput.udev_assign_seat(&seat).map_err(|()| {
        gettext("o libinput não conseguiu ler os dispositivos de entrada do assento {seat}.")
            .replace("{seat}", &seat)
    })?;
    let udev = UdevBackend::new(&seat).map_err(|err| card_failed(&err))?;

    let mut real_session = RealSession {
        monitors: HashMap::new(),
        manager,
        scanner: DrmScanner::new(),
        stale_retraces: HashSet::new(),
        retrace_told: false,
        renderer: Rc::new(RefCell::new(renderer)),
        libinput: libinput.clone(),
        loop_handle: event_loop.handle(),
        // shortcut: one count for all the monitors together; give each its own if the counts of
        // two monitors ever need telling apart
        frames: FrameCounter::from_env(),
        session: session.clone(),
    };
    let failures = real_session.scan(state).map_err(|err| card_failed(&err))?;
    if real_session.monitors.is_empty() {
        return Err(failures.into_iter().next_back().unwrap_or_else(|| {
            gettext("nenhum monitor ligado à placa de vídeo {card}.")
                .replace("{card}", &path.display().to_string())
        }));
    }
    print_all(failures);

    // nothing below fails but the event loop's own registration
    // Super is the modifier here: `main` sets it before it reads the configuration
    state.cursor.draw_system_theme();
    // libinput's devices come as added ones in the first dispatch
    state.count_devices();
    state.switch_vt = Some(Box::new(move |vt| {
        if let Err(err) = session.change_vt(vt) {
            eprintln!(
                "{}",
                failed(
                    gettext("Koema Comp: não foi possível ir para o TTY {vt} ({error})"),
                    err
                )
                .replace("{vt}", &vt.to_string())
            );
        }
    }));
    let importer = real_session.renderer.clone();
    state.set_renderer(&mut real_session.renderer.borrow_mut());
    state.clock = Clock::Monotonic;
    state.create_dmabuf_global(&real_session.renderer.borrow(), move |dmabuf| {
        importer.borrow_mut().import_dmabuf(dmabuf, None).is_ok()
    });
    // before XWayland starts (it is where the games come in) and before any client has a surface
    // (see `explicit_sync`); a card that cannot wait on a point offers nothing
    // KOEMA_COMP_NO_EXPLICIT_SYNC tells a defect of the card's driver from one of Koema Comp's
    // told once, as the explicit sync is; the frames tell only when a monitor changes
    if state.direct_scanout {
        eprintln!(
            "{}",
            if has_render_node {
                gettext(
                    "Koema Comp: tela cheia direta ligada por KOEMA_COMP_DIRECT_SCANOUT; só o plano primário é usado",
                )
            } else {
                gettext(
                    "Koema Comp: KOEMA_COMP_DIRECT_SCANOUT sem efeito: a placa de vídeo não tem nó de renderização",
                )
            }
        );
    }
    eprintln!(
        "{}",
        if std::env::var_os("KOEMA_COMP_NO_EXPLICIT_SYNC").is_some() {
            gettext(
                "Koema Comp: sincronia explícita desligada por KOEMA_COMP_NO_EXPLICIT_SYNC; ela não é oferecida",
            )
        } else if state.create_syncobj_global(syncobj_device) {
            gettext("Koema Comp: sincronia explícita (linux-drm-syncobj) oferecida aos aplicativos")
        } else {
            gettext("Koema Comp: a placa de vídeo não aceita a sincronia explícita; ela não é oferecida")
        }
    );
    let importer = real_session.renderer.clone();
    state.early_import = Some(Box::new(move |surface| {
        // a failed one is tried again, and told, by the frame
        if let Ok(mut renderer) = importer.try_borrow_mut() {
            let _ = import_surface_tree(&mut *renderer, surface);
        }
    }));
    let real_session = Rc::new(RefCell::new(real_session));

    let handle = event_loop.handle();
    let registration =
        |err: smithay::reexports::calloop::Error| failed(gettext("o laço de eventos falhou ({error})."), err);
    // the sources only reach the real session while `main` keeps it, so it is let go first
    let shared = Rc::downgrade(&real_session);
    let with = move |run: &mut dyn FnMut(&mut RealSession)| {
        if let Some(real_session) = Weak::upgrade(&shared) {
            run(&mut real_session.borrow_mut());
        }
    };
    let retraced = with.clone();
    handle
        .insert_source(drm_notifier, move |event, metadata, _| {
            retraced(&mut |real_session| real_session.retraced(&event, metadata.as_ref()))
        })
        .map_err(|err| registration(err.error))?;
    let away_and_back = with.clone();
    handle
        .insert_source(notifier, move |event, _, state| {
            away_and_back(&mut |real_session| match event {
                SessionEvent::PauseSession => {
                    // no picture waits for Koema Comp to come back and is taken late
                    state.fail_captures(None);
                    state.fail_thumbnails();
                    state.cancel_screenshots();
                    state.stop_recording(crate::recording::End::Saved);
                    state.cancel_switcher();
                    real_session.pause()
                }
                SessionEvent::ActivateSession => real_session.activate(state),
            })
        })
        .map_err(|err| registration(err.error))?;
    handle
        .insert_source(udev, move |event, _, state| {
            // shortcut: the primary card only; another card plugged in or the primary one
            // pulled out is not followed (one card is supported for now)
            if let UdevEvent::Changed { device_id } = event
                && device_id == card
            {
                with(&mut |real_session| {
                    if real_session.session.is_active() {
                        real_session.rescan(state);
                    }
                })
            }
        })
        .map_err(|err| registration(err.error))?;
    handle
        .insert_source(LibinputInputBackend::new(libinput), |event, _, state| {
            match &event {
                InputEvent::DeviceAdded { device } => state.device_added(Box::new(device.clone())),
                InputEvent::DeviceRemoved { device } => state.device_removed(device.sysname()),
                _ => {}
            }
            state.process_input_event(event);
        })
        .map_err(|err| registration(err.error))?;
    // the first frame is drawn after the first dispatch, which this keeps from waiting for an
    // event (a pending idle callback would not)
    handle
        .insert_source(Timer::immediate(), |_, _, _| TimeoutAction::Drop)
        .map_err(|err| registration(err.error))?;

    Ok(move |state: &mut State| real_session.borrow_mut().after_dispatch(state))
}

/// The index of the mode the monitor says is its own.
fn own_mode(connector: &connector::Info) -> usize {
    (connector.modes().iter())
        .position(|mode| mode.mode_type().contains(ModeTypeFlags::PREFERRED))
        .unwrap_or(0)
}

/// The connector's name as the user sees it, `<interface>-<id>` (`HDMI-A-1`).
fn connector_name(connector: &connector::Info) -> String {
    format!("{}-{}", connector.interface().as_str(), connector.interface_id())
}

fn print_all(failures: Vec<String>) {
    for failure in failures {
        eprintln!("Koema Comp: {failure}");
    }
}

impl RealSession {
    /// Brings the monitors in line with the connectors: none for each one pulled out since the
    /// last scan, then Koema Comp is told which are plugged in and each is set as it wants
    /// ([`follow`](Self::follow)). Returns why the monitors that could not be set up were not.
    fn scan(&mut self, state: &mut State) -> std::io::Result<Vec<String>> {
        let mut failures = Vec::new();
        for event in self.scanner.scan_connectors(self.manager.device())? {
            match event {
                DrmScanEvent::Disconnected { crtc: Some(crtc), .. } => self.disconnect(state, crtc),
                // its modes changed after it was found (Smithay compares only those): it is set
                // up again with them, below
                DrmScanEvent::Changed { crtc: Some(crtc), .. } => self.disconnect(state, crtc),
                DrmScanEvent::Connected {
                    connector,
                    crtc: None,
                } => failures.push(
                    gettext("o monitor {monitor} ficou apagado: a placa não tem como mostrar mais um.")
                        .replace("{monitor}", &connector_name(&connector)),
                ),
                _ => {}
            }
        }
        let connected = self
            .scanner
            .crtcs()
            .map(|(connector, _)| {
                let modes: Vec<Mode> = connector.modes().iter().map(|&mode| Mode::from(mode)).collect();
                Connected {
                    name: connector_name(connector),
                    properties: self.properties(connector),
                    preferred: fastest(&modes, own_mode(connector)),
                    modes,
                }
            })
            .collect();
        state.set_connected(connected);
        failures.extend(self.follow(state));
        Ok(failures)
    }

    /// Turns each connected monitor on, off or to another mode, as Koema Comp wants it. The
    /// scanner reports a connector as connected only once, so one that failed to come on is
    /// tried again here at every scan; one the file turns off is not.
    fn follow(&mut self, state: &mut State) -> Vec<String> {
        state.arrangement_changed = false;
        let mut failures = Vec::new();
        let mut connectors: Vec<(connector::Info, crtc::Handle)> = self
            .scanner
            .crtcs()
            .map(|(connector, crtc)| (connector.clone(), crtc))
            .collect();
        // the monitors that mirror one come after it, or each would be a monitor of its own
        // until its source is lit
        connectors.sort_by_key(|(connector, _)| state.mirrors_another(&connector_name(connector)));
        for (connector, crtc) in connectors {
            let name = connector_name(&connector);
            let wanted = state.wanted_mode(&name).map(|index| connector.modes()[index]);
            match (self.monitors.get_mut(&crtc), wanted) {
                (None, Some(drm_mode)) => {
                    // a fast mode the board refuses (two big monitors on one board) must not leave
                    // the monitor dark: it comes on in the mode it says is its own
                    let own = connector.modes()[own_mode(&connector)];
                    if let Err(failure) = self.connect(state, &connector, crtc, drm_mode) {
                        failures.push(failure);
                        if own != drm_mode {
                            failures.extend(self.connect(state, &connector, crtc, own).err());
                        }
                    }
                }
                (None, None) if connector.modes().is_empty() => failures.push(failed(
                    gettext("o monitor {monitor} não pôde ser ligado ({error}).").replace("{monitor}", &name),
                    gettext("o monitor não informou nenhum modo"),
                )),
                (Some(_), None) => self.disconnect(state, crtc),
                (Some(monitor), Some(drm_mode))
                    if monitor.output.current_mode() != Some(Mode::from(drm_mode)) =>
                {
                    // the modeset is made with the next frame
                    match monitor.drm_output.use_mode(
                        drm_mode,
                        &mut *self.renderer.borrow_mut(),
                        &DrmOutputRenderElements::<GlesRenderer, OutputElement>::default(),
                    ) {
                        Ok(()) => state.change_output_mode(&monitor.output, Mode::from(drm_mode)),
                        Err(err) => failures.push(failed(
                            gettext("o monitor {monitor} não mudou de modo ({error}).")
                                .replace("{monitor}", &name),
                            err,
                        )),
                    }
                }
                _ => {}
            }
        }
        failures
    }

    /// What the monitor on `connector` says of itself, so it is told apart from others when it
    /// comes back.
    fn properties(&self, connector: &connector::Info) -> PhysicalProperties {
        let (width_mm, height_mm) = connector.size().unwrap_or((0, 0));
        let edid = display_info::for_connector(self.manager.device(), connector.handle());
        // "Unknown" is a field the EDID does not give: the monitor is then told apart by its
        // connector (`MonitorId::new`)
        let read = |field: Option<String>| field.unwrap_or_else(|| "Unknown".into());
        PhysicalProperties {
            size: (width_mm as i32, height_mm as i32).into(),
            subpixel: connector.subpixel().into(),
            make: read(edid.as_ref().and_then(|edid| edid.make())),
            model: read(edid.as_ref().and_then(|edid| edid.model())),
            serial_number: read(edid.as_ref().and_then(|edid| edid.serial())),
        }
    }

    /// Scans again after udev or a return from another TTY, telling what went wrong.
    fn rescan(&mut self, state: &mut State) {
        match self.scan(state) {
            Ok(failures) => print_all(failures),
            Err(err) => eprintln!(
                "{}",
                failed(
                    gettext("Koema Comp: os monitores não puderam ser lidos ({error})"),
                    err
                )
            ),
        }
    }

    /// Turns `connector` on, in `drm_mode`, on `crtc`, and then registers it as a monitor.
    fn connect(
        &mut self,
        state: &mut State,
        connector: &connector::Info,
        crtc: crtc::Handle,
        drm_mode: smithay::reexports::drm::control::Mode,
    ) -> Result<(), String> {
        let name = connector_name(connector);
        let not_on = |err: &dyn Display| {
            failed(
                gettext("o monitor {monitor} não pôde ser ligado ({error}).").replace("{monitor}", &name),
                err,
            )
        };
        let properties = self.properties(connector);
        let (width, height) = drm_mode.size();
        // a mode source of its own until it is on: a monitor that fails is never registered, so
        // clients and the Áreas de Trabalho never see it come and go
        let drm_output = self
            .manager
            .lock()
            .initialize_output::<GlesRenderer, OutputElement>(
                crtc,
                drm_mode,
                &[connector.handle()],
                OutputModeSource::Static {
                    size: (width as i32, height as i32).into(),
                    scale: 1.0.into(),
                    transform: Transform::Normal,
                },
                None,
                &mut self.renderer.borrow_mut(),
                &DrmOutputRenderElements::default(),
            )
            .map_err(|err| not_on(&err))?;
        let output = state.add_output(name, properties, Mode::from(drm_mode), Transform::Normal);
        // from now on the scale and the mode are the registered monitor's
        drm_output.with_compositor(|compositor| compositor.set_output_mode_source((&output).into()));
        self.monitors.insert(
            crtc,
            Monitor {
                output,
                drm_output,
                effects: BackgroundEffects::default(),
                // the retrace of the frame the monitor here before had queued would otherwise be
                // taken for this one's first
                frame_pending: self.stale_retraces.contains(&crtc),
                dark: false,
                last_retrace: None,
                animated: None,
                retrace_read: None,
                frame_time: Default::default(),
                pace: std::env::var_os("KOEMA_COMP_DEBUG_FRAMES").map(|_| Default::default()),
                direct: false,
            },
        );
        // what the primary plane takes, for the feedback of the window that is a candidate
        if let Some(monitor) = self.monitors.get(&crtc) {
            let formats = monitor
                .drm_output
                .with_compositor(|compositor| compositor.surface().plane_info().formats.clone());
            state.set_scanout_formats(&monitor.output.name(), self.manager.device().device_id(), formats);
        }
        Ok(())
    }

    /// Forgets the monitor `crtc` showed, which turns the CRTC off.
    // shortcut: the monitors that stay keep the buffers they had, even if a pulled-out one had
    // made them fall back to simpler ones (`try_to_restore_modifiers`); call it if a monitor
    // that stays looks wrong after another is pulled out
    fn disconnect(&mut self, state: &mut State, crtc: crtc::Handle) {
        if let Some(monitor) = self.monitors.remove(&crtc) {
            state.forget_scanout_formats(&monitor.output.name());
            state.remove_output(&monitor.output);
            if monitor.frame_pending {
                self.stale_retraces.insert(crtc);
            }
        }
    }

    /// A retrace came: the frame it shows is on screen, and that monitor may draw the next.
    fn retraced(&mut self, event: &DrmEvent, metadata: Option<&DrmEventMetadata>) {
        let monitors: Vec<&mut Monitor> = match event {
            DrmEvent::VBlank(crtc) => {
                // owed or not, nothing more is to come for that CRTC
                self.stale_retraces.remove(crtc);
                if let Some(monitor) = self.monitors.get_mut(crtc) {
                    // a card with only wall-clock times leaves the animations on the monotonic now
                    monitor.last_retrace = match metadata.map(|m| m.time) {
                        Some(DrmEventTime::Monotonic(time)) => Some(time),
                        _ => None,
                    };
                    // for a manual run, which only the real card can do: no test reaches here
                    if !self.retrace_told {
                        self.retrace_told = true;
                        // koema-hw ends the trial of a video driver on this: the screen came up
                        // (the folder is there only where koema-hw is installed)
                        let _ = std::fs::write("/run/koema-hw/quadro", "");
                        eprintln!("{}", retrace_line(monitor.last_retrace));
                    }
                    // the frame this retrace shows is the one its last check drew
                    if let Some(pace) = &mut monitor.pace {
                        monitor.retrace_read = Some(Instant::now());
                        let shown = monitor.last_retrace.unwrap_or_else(animation::monotonic_now);
                        let refresh = crate::state::refresh_interval(&monitor.output);
                        for paced in pace.presented(shown, refresh, monitor.effects.motions()) {
                            eprintln!("{}", paced.line());
                            paced.slow_lines().iter().for_each(|line| eprintln!("{line}"));
                        }
                    }
                }
                self.monitors.get_mut(crtc).into_iter().collect()
            }
            DrmEvent::Error(err) => {
                eprintln!(
                    "{}",
                    failed(gettext("Koema Comp: erro da placa de vídeo ({error})"), err)
                );
                // it names no monitor: every waiting one goes on, since Smithay sends a frame
                // queued while one is pending only from here, so the next would wait for good;
                // for the same reason, no retrace still owed is waited for
                self.stale_retraces.clear();
                self.monitors.values_mut().filter(|m| m.frame_pending).collect()
            }
        };
        for monitor in monitors {
            monitor.submitted();
        }
    }

    /// Another TTY took the screen: the input devices and the card are let go.
    fn pause(&mut self) {
        self.libinput.suspend();
        self.manager.pause();
    }

    /// Back from another TTY: the input devices and the card are taken again, and everything
    /// is drawn from scratch, on the monitors connected now.
    fn activate(&mut self, state: &mut State) {
        if self.libinput.resume().is_err() {
            eprintln!(
                "{}",
                gettext("Koema Comp: os dispositivos de entrada não voltaram")
            );
        }
        // `true`: every connector is turned off first, so whatever the other TTY left on the
        // card cannot make the next frames fail
        if let Err(err) = self.manager.lock().activate(true) {
            eprintln!(
                "{}",
                failed(gettext("Koema Comp: a placa de vídeo não voltou ({error})"), err)
            );
        }
        for monitor in self.monitors.values_mut() {
            // a retrace due before leaving may never come, and Smithay would keep the next
            // frame behind it; the connectors were turned off, so it shows nothing anyway
            if monitor.frame_pending {
                monitor.submitted();
            }
            monitor.drm_output.reset_buffers();
        }
        // the same for the retraces owed to monitors that went away
        self.stale_retraces.clear();
        // the keys that brought the user back were typed on the other TTY: back is at it
        state.power_on_monitors();
        state.note_activity();
        state.redraw_queued = true;
        self.rescan(state);
    }

    fn after_dispatch(&mut self, state: &mut State) {
        state.after_dispatch();
        if !self.session.is_active() {
            return;
        }
        if state.arrangement_changed {
            print_all(self.follow(state));
        }
        let mut renderer = self.renderer.borrow_mut();
        // the monitors that show their own picture first: a mirror is drawn after its source
        // has been, so it shows the frame the source just queued
        let mut monitors: Vec<&mut Monitor> = self.monitors.values_mut().collect();
        monitors.sort_by_key(|monitor| state.mirror_source(&monitor.output).is_some());
        for monitor in monitors {
            // only the check right after a retrace follows it: a later one would count the wait
            let retrace_read = monitor.retrace_read.take();
            if state.monitors_off() {
                monitor
                    .effects
                    .picture_without_a_frame(state, &monitor.output, &mut renderer);
                // once the frame on its way is shown: its retrace is still to come
                if !monitor.dark && !monitor.frame_pending {
                    monitor.dark = true;
                    if let Err(err) = monitor
                        .drm_output
                        .with_compositor(|compositor| compositor.clear())
                    {
                        eprintln!(
                            "{}",
                            failed(gettext("Koema Comp: o monitor não apagou ({error})"), err)
                        );
                    }
                }
                continue;
            }
            if std::mem::take(&mut monitor.dark) {
                // on again: the next frame turns it on, and is drawn whole
                monitor.drm_output.reset_buffers();
            }
            if monitor.frame_pending || !state.redraw_queued_on(&monitor.output) {
                continue;
            }
            // the animations are drawn at the time the frame will be shown
            let refresh = crate::state::refresh_interval(&monitor.output);
            let shown = animation::frame_instant(
                animation::monotonic_now(),
                monitor.last_retrace,
                refresh,
                monitor.animated,
            );
            state.clock = Clock::Fixed(shown);
            let drawn = monitor.draw(state, &mut renderer);
            state.clock = Clock::Monotonic;
            // a check that drew nothing leaves the motion where its last frame put it
            let animating = state.animating_on(&monitor.output);
            if drawn || !animating {
                monitor.animated = animating.then_some(shown);
            }
            if let Some(pace) = &mut monitor.pace {
                if drawn {
                    // from the retrace this check followed, if it followed one
                    let time = monitor.frame_time;
                    let turn = retrace_read.map_or(time.took(), |read| read.elapsed());
                    pace.drew(animation::FrameTime { turn, ..time });
                } else {
                    pace.unchanged(monitor.effects.motions());
                }
            }
            self.frames.count(drawn);
            state.after_redraw_check(&self.loop_handle, &monitor.output, drawn, Instant::now());
        }
        let _ = state.display_handle.flush_clients();
    }
}

/// What the first retrace of the session says of the time the card gives, `retrace` on the
/// monotonic clock if it gives one: the animations are timed by it.
fn retrace_line(retrace: Option<Duration>) -> String {
    match retrace {
        Some(time) => {
            let ago = animation::monotonic_now().as_secs_f64() - time.as_secs_f64();
            gettext("Koema Comp: a placa de vídeo dá a hora do retraço no relógio monotônico; o primeiro foi {ms} ms antes de ser lido")
                .replace("{ms}", &format!("{:.1}", ago * 1000.0))
        }
        None => gettext(
            "Koema Comp: a placa de vídeo não dá a hora do retraço no relógio monotônico; as animações seguem a hora de agora",
        ),
    }
}

impl Drop for RealSession {
    fn drop(&mut self) {
        // each monitor's CRTC is turned off while the card is still Koema Comp's
        self.monitors.clear();
        // paused, Smithay does not try to put the card back as it found it, in one commit of
        // every property it read at start, read-only ones and the console's freed mode among
        // them, which the kernel refused (EINVAL); the kernel puts the console back
        // itself when Koema Comp lets go of the TTY
        self.manager.pause();
    }
}

impl Monitor {
    /// The frame queued last is on screen: the next one may be drawn.
    fn submitted(&mut self) {
        if let Err(err) = self.drm_output.frame_submitted() {
            eprintln!(
                "{}",
                failed(
                    gettext("Koema Comp: o quadro não chegou ao monitor ({error})"),
                    err
                )
            );
        }
        // the drawing after this dispatch may go on
        self.frame_pending = false;
    }

    /// Draws what changed and queues it for the next retrace; false when nothing was queued.
    fn draw(&mut self, state: &mut State, renderer: &mut GlesRenderer) -> bool {
        let drm_output = &mut self.drm_output;
        let (mut render, mut wait) = (Duration::ZERO, Duration::ZERO);
        animation::take_parts();
        let was_direct = self.direct;
        let mut direct_now = false;
        // the same for both kinds of frame; a macro because its error type is Smithay's, unnamed here;
        // `$direct` is whether the elements may go to the primary plane as they are (a mirror's never)
        macro_rules! frame {
            ($direct:expr) => {
                |renderer: &mut GlesRenderer, elements: &[OutputElement], from_scratch: bool, direct: bool| {
                    // what the buffers hold is not what was last drawn, if a window was on the plane
                    if from_scratch || (was_direct && !direct) {
                        drm_output.reset_buffers();
                    }
                    let started = Instant::now();
                    let flags = if direct && $direct {
                        FrameFlags::ALLOW_PRIMARY_PLANE_SCANOUT
                    } else {
                        FrameFlags::empty()
                    };
                    let frame = drm_output.render_frame(renderer, elements, CLEAR_COLOR, flags)?;
                    direct_now = matches!(frame.primary_element, PrimaryPlaneElement::Element(_));
                    render = started.elapsed();
                    // without fences the card could show the buffer before the drawing is done
                    if frame.needs_sync()
                        && let PrimaryPlaneElement::Swapchain(element) = &frame.primary_element
                    {
                        let started = Instant::now();
                        let _ = element.sync.wait();
                        wait = started.elapsed();
                    }
                    Ok(!frame.is_empty)
                }
            };
        }
        // a mirror shows the picture of its source, which `draw_mirror` draws apart
        let drawn = match state.mirror_source(&self.output) {
            Some(source) => self.effects.draw_mirror(state, &self.output, &source, renderer, {
                let mut frame = frame!(false);
                move |renderer: &mut GlesRenderer, elements: &[OutputElement], from_scratch| {
                    frame(renderer, elements, from_scratch, false)
                }
            }),
            None => self
                .effects
                .draw_with(state, &self.output, renderer, frame!(true), |err| match err {
                    RenderFrameError::RenderFrame(DamageError::Rendering(err)) => Some(err),
                    _ => None,
                }),
        };
        // told when a monitor starts or stops showing a window's own buffer, not on every frame
        if matches!(drawn, Ok(true)) && direct_now != self.direct {
            self.direct = direct_now;
            eprintln!(
                "{}",
                if direct_now {
                    gettext("Koema Comp: o monitor {monitor} passou a mostrar a janela direto, sem compor o quadro")
                } else {
                    gettext("Koema Comp: o monitor {monitor} voltou ao desenho comum")
                }
                .replace("{monitor}", &self.output.name())
            );
        }
        let sending = Instant::now();
        let queued = match drawn {
            Ok(false) => return false,
            Ok(true) => match self.drm_output.queue_frame(()) {
                // the card went to another TTY before its PauseSession came: `activate` redraws
                Err(FrameError::DrmError(DrmError::Access(DrmAccessError { source, .. })))
                    if source.kind() == ErrorKind::PermissionDenied =>
                {
                    self.drm_output.reset_buffers();
                    return false;
                }
                queued => queued.map_err(|err| err.to_string()),
            },
            Err(err) => Err(err.to_string()),
        };
        self.frame_time = animation::FrameTime {
            elements: self.effects.elements_took(),
            render,
            parts: animation::take_parts(),
            wait,
            send: sending.elapsed(),
            turn: Duration::ZERO,
        };
        match queued {
            Ok(()) => {
                self.frame_pending = true;
                true
            }
            Err(err) => {
                eprintln!(
                    "{}",
                    failed(
                        gettext("Koema Comp: o quadro do monitor {monitor} não pôde ser mostrado ({error})")
                            .replace("{monitor}", &self.output.name()),
                        err,
                    )
                );
                // what the buffers hold is unknown: the next frame draws everything
                self.drm_output.reset_buffers();
                false
            }
        }
    }
}
