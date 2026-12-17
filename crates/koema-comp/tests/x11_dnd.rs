//! Drag and drop between X11 and Wayland test apps, with the XWayland of a headless Koema Comp:
//! the X11 side speaks XDND by hand, the Wayland side the data device protocol.

mod common;

use std::{
    borrow::Cow,
    fs::File,
    io::{Read, Write},
    os::fd::AsFd,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use common::{x11::*, *};
use koema_comp::{BTN_LEFT, frame::TITLE_BAR_HEIGHT};
use smithay::input::pointer::CursorImageStatus;
use smithay::wayland::seat::WaylandFocus;
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
    protocol::{wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source},
};
use x11rb::{
    COPY_DEPTH_FROM_PARENT, CURRENT_TIME,
    connection::Connection as _,
    protocol::{
        Event,
        xproto::{
            AtomEnum, ClientMessageEvent, ConnectionExt, CreateWindowAux, EventMask, PropMode,
            SelectionNotifyEvent, Window, WindowClass,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

const BAR: i32 = TITLE_BAR_HEIGHT;
const TEXT: &str = "text/plain;charset=utf-8";
const URIS: &str = "text/uri-list";
const TEXT_CONTENT: &[u8] = "Arrastado do X11".as_bytes();
const URI_CONTENT: &[u8] = b"file:///tmp/koema/um.txt\r\nfile:///tmp/koema/dois.txt\r\n";
const FROM_WAYLAND: &[u8] = "Arrastado do Wayland".as_bytes();

/// What a Wayland app's data device was told about a drag, and the offer it was made.
#[derive(Default)]
struct Seen {
    /// (x, y) of each enter and motion, in the surface's coordinates
    at: Vec<(f64, f64)>,
    entered: bool,
    left: bool,
    dropped: bool,
    offer: Option<wl_data_offer::WlDataOffer>,
    /// what the latest offer lists
    mimes: Vec<String>,
    /// what the app takes from a drag: the first of these the offer has
    wants: Vec<&'static str>,
    /// every event of the data device, in order, the motions left out
    log: Vec<&'static str>,
}

type Shared = Arc<Mutex<Seen>>;

/// What an offer says, for its user data: the types it lists, and the action chosen.
#[derive(Default)]
struct OfferInfo {
    mimes: Mutex<Vec<String>>,
    action: Mutex<Option<WEnum<wl_data_device_manager::DndAction>>>,
}

delegate_noop!(Events: ignore wl_data_device_manager::WlDataDeviceManager);

impl Dispatch<wl_data_device::WlDataDevice, Shared> for Events {
    fn event(
        _: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        seen: &Shared,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let mut seen = seen.lock().unwrap();
        match &event {
            wl_data_device::Event::Enter { .. } => seen.log.push("enter"),
            wl_data_device::Event::Leave => seen.log.push("leave"),
            wl_data_device::Event::Drop => seen.log.push("drop"),
            _ => {}
        }
        match event {
            wl_data_device::Event::Enter { serial, x, y, id, .. } => {
                seen.entered = true;
                seen.at.push((x, y));
                if let Some(offer) = id {
                    seen.mimes = offer.data::<OfferInfo>().unwrap().mimes.lock().unwrap().clone();
                    let take = seen
                        .wants
                        .iter()
                        .find(|w| seen.mimes.iter().any(|m| m == **w))
                        .copied();
                    offer.accept(serial, take.map(String::from));
                    if take.is_some() {
                        let copy = wl_data_device_manager::DndAction::Copy;
                        offer.set_actions(copy, copy);
                    }
                    seen.offer = Some(offer);
                }
            }
            wl_data_device::Event::Motion { x, y, .. } => seen.at.push((x, y)),
            wl_data_device::Event::Leave => seen.left = true,
            wl_data_device::Event::Drop => seen.dropped = true,
            _ => {}
        }
    }

    event_created_child!(Events, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, OfferInfo::default()),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, OfferInfo> for Events {
    fn event(
        _: &mut Self,
        _: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        info: &OfferInfo,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_offer::Event::Offer { mime_type } => info.mimes.lock().unwrap().push(mime_type),
            wl_data_offer::Event::Action { dnd_action } => *info.action.lock().unwrap() = Some(dnd_action),
            _ => {}
        }
    }
}

/// What a Wayland app drags: (type, content), and what the compositor told its source.
struct Dragged {
    offers: &'static [(&'static str, &'static [u8])],
    cancelled: AtomicBool,
    performed: AtomicBool,
    finished: AtomicBool,
    /// the compositor told the source the action chosen
    acted: AtomicBool,
    /// every event of the source but the requests for data and the actions, in order
    log: Mutex<Vec<&'static str>>,
}

impl Dispatch<wl_data_source::WlDataSource, Arc<Dragged>> for Events {
    fn event(
        _: &mut Self,
        _: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        dragged: &Arc<Dragged>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_source::Event::Send { mime_type, fd } => {
                if let Some((_, content)) = dragged.offers.iter().find(|(mime, _)| *mime == mime_type) {
                    let _ = File::from(fd).write_all(content);
                }
            }
            wl_data_source::Event::Cancelled => {
                dragged.log.lock().unwrap().push("cancelled");
                dragged.cancelled.store(true, Ordering::SeqCst)
            }
            wl_data_source::Event::DndDropPerformed => {
                dragged.log.lock().unwrap().push("dnd_drop_performed");
                dragged.performed.store(true, Ordering::SeqCst)
            }
            wl_data_source::Event::Action { .. } => dragged.acted.store(true, Ordering::SeqCst),
            wl_data_source::Event::DndFinished => {
                dragged.log.lock().unwrap().push("dnd_finished");
                dragged.finished.store(true, Ordering::SeqCst)
            }
            _ => {}
        }
    }
}

/// Lets the Wayland app send its requests and handle Koema Comp's events.
fn read(app: &mut App) {
    app.client.conn.flush().unwrap();
    app.client.read();
}

/// A Wayland window of `size` at `place`, painted, with a data device that takes `wants`.
struct WaylandApp {
    app: App,
    device: wl_data_device::WlDataDevice,
    manager: wl_data_device_manager::WlDataDeviceManager,
    seen: Shared,
}

impl WaylandApp {
    fn open(koema_comp: &mut XHeadless, place: (i32, i32), wants: &[&'static str]) -> Self {
        let mut app = koema_comp.open_app(300, 200);
        koema_comp.place(&app, place.0, place.1);
        let green = |_, _| [0, 255, 0, 255];
        let buffer = app.client.painted_buffer(&app.shm, 300, 200, Some(green));
        app.surface.attach(Some(&buffer), 0, 0);
        app.surface.damage_buffer(0, 0, 300, 200);
        app.surface.commit();
        let manager: wl_data_device_manager::WlDataDeviceManager = app.client.bind(3);
        let seen = Shared::default();
        seen.lock().unwrap().wants = wants.to_vec();
        let device = manager.get_data_device(&app.seat, &app.client.qh, seen.clone());
        koema_comp.roundtrip(&mut app.client);
        Self {
            app,
            device,
            manager,
            seen,
        }
    }

    /// The action Koema Comp chose for the drag, once it has.
    fn offered_action(&self) -> Option<WEnum<wl_data_device_manager::DndAction>> {
        let offer = self.seen.lock().unwrap().offer.clone()?;
        *offer.data::<OfferInfo>().unwrap().action.lock().unwrap()
    }

    /// Reads what the offer of the drag has as `mime`, once dropped.
    fn receive(&mut self, koema_comp: &mut XHeadless, mime: &str) -> Vec<u8> {
        self.receive_from(koema_comp, mime, None)
    }

    /// [`receive`](Self::receive), with the Wayland app that drags to send what it is asked.
    fn receive_from(
        &mut self,
        koema_comp: &mut XHeadless,
        mime: &str,
        mut source: Option<&mut App>,
    ) -> Vec<u8> {
        let offer = self.seen.lock().unwrap().offer.clone().expect("an offer");
        let (reader, writer) = std::io::pipe().unwrap();
        offer.receive(mime.to_string(), writer.as_fd());
        read(&mut self.app);
        drop(writer);
        let reading = thread::spawn(move || {
            let mut content = Vec::new();
            let mut reader = reader;
            reader.read_to_end(&mut content).unwrap();
            content
        });
        koema_comp.pump_until("the dropped content", |_| {
            if let Some(source) = source.as_deref_mut() {
                read(source);
            }
            read(&mut self.app);
            reading.is_finished()
        });
        let content = reading.join().unwrap();
        offer.finish();
        read(&mut self.app);
        content
    }
}

/// The atoms XDND uses.
#[derive(Clone, Copy)]
struct Atoms {
    selection: u32,
    enter: u32,
    position: u32,
    status: u32,
    leave: u32,
    drop: u32,
    finished: u32,
    copy: u32,
    targets: u32,
    utf8: u32,
    uris: u32,
}

impl Atoms {
    fn intern(conn: &RustConnection) -> Self {
        let atom = |name| intern(conn, name);
        Self {
            selection: atom("XdndSelection"),
            enter: atom("XdndEnter"),
            position: atom("XdndPosition"),
            status: atom("XdndStatus"),
            leave: atom("XdndLeave"),
            drop: atom("XdndDrop"),
            finished: atom("XdndFinished"),
            copy: atom("XdndActionCopy"),
            targets: atom("TARGETS"),
            utf8: atom("UTF8_STRING"),
            uris: atom("text/uri-list"),
        }
    }
}

fn message(conn: &RustConnection, to: Window, kind: u32, data: [u32; 5]) {
    conn.send_event(
        false,
        to,
        EventMask::NO_EVENT,
        ClientMessageEvent::new(32, to, kind, data),
    )
    .unwrap();
    conn.flush().unwrap();
}

/// The XDND messages an X11 app got, `(kind, data)`.
type Messages = Arc<Mutex<Vec<(u32, [u32; 5])>>>;

/// An X11 app that drags: it owns `XdndSelection` once the drag starts, answers what the
/// target asks for from its own thread, and sends the XDND messages the test tells it to.
struct X11Dragger {
    conn: Arc<RustConnection>,
    window: Window,
    atoms: Atoms,
    got: Messages,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl X11Dragger {
    fn start(koema_comp: &mut XHeadless, offers: &'static [(&'static str, &'static [u8])]) -> Self {
        let display = koema_comp.display();
        let (conn, window, atoms) = koema_comp.run(move || {
            let (conn, screen) = x11rb::connect(Some(&display)).unwrap();
            let root = conn.setup().roots[screen].root;
            let window = conn.generate_id().unwrap();
            conn.create_window(
                COPY_DEPTH_FROM_PARENT,
                window,
                root,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_ONLY,
                0,
                &CreateWindowAux::new(),
            )
            .unwrap();
            conn.flush().unwrap();
            let atoms = Atoms::intern(&conn);
            (Arc::new(conn), window, atoms)
        });
        let got = Messages::default();
        let stop = Arc::new(AtomicBool::new(false));
        let (serving, recorded, stopped) = (conn.clone(), got.clone(), stop.clone());
        let thread = thread::spawn(move || {
            let by_atom: Vec<(u32, &[u8])> = offers
                .iter()
                .map(|(name, content)| (intern(&serving, name), *content))
                .collect();
            while !stopped.load(Ordering::SeqCst) {
                let Some(event) = serving.poll_for_event().unwrap() else {
                    thread::sleep(Duration::from_millis(1));
                    continue;
                };
                match event {
                    Event::ClientMessage(m) => recorded.lock().unwrap().push((m.type_, m.data.as_data32())),
                    Event::SelectionRequest(request) => {
                        let mut property = request.property;
                        if request.target == atoms.targets {
                            let mut types = vec![atoms.targets];
                            types.extend(by_atom.iter().map(|(atom, _)| *atom));
                            serving
                                .change_property32(
                                    PropMode::REPLACE,
                                    request.requestor,
                                    property,
                                    AtomEnum::ATOM,
                                    &types,
                                )
                                .unwrap();
                        } else if let Some((atom, content)) =
                            by_atom.iter().find(|(atom, _)| *atom == request.target)
                        {
                            serving
                                .change_property8(
                                    PropMode::REPLACE,
                                    request.requestor,
                                    property,
                                    *atom,
                                    content,
                                )
                                .unwrap();
                        } else {
                            property = x11rb::NONE;
                        }
                        let notify = SelectionNotifyEvent {
                            response_type: x11rb::protocol::xproto::SELECTION_NOTIFY_EVENT,
                            sequence: 0,
                            time: request.time,
                            requestor: request.requestor,
                            selection: request.selection,
                            target: request.target,
                            property,
                        };
                        serving
                            .send_event(false, request.requestor, EventMask::NO_EVENT, notify)
                            .unwrap();
                        serving.flush().unwrap();
                    }
                    _ => {}
                }
            }
        });
        Self {
            conn,
            window,
            atoms,
            got,
            stop,
            thread: Some(thread),
        }
    }

    /// The app starts a drag: it takes `XdndSelection`.
    fn begin(&self) {
        self.conn
            .set_selection_owner(self.window, self.atoms.selection, CURRENT_TIME)
            .unwrap();
        self.conn.flush().unwrap();
    }

    /// Tells the window `target` the drag is over it, offering text and files.
    fn enter(&self, target: Window) {
        let a = self.atoms;
        message(
            &self.conn,
            target,
            a.enter,
            [self.window, 5 << 24, a.utf8, a.uris, 0],
        );
    }

    /// Tells `target` where the drag is, in root coordinates.
    fn position(&self, target: Window, x: i32, y: i32) {
        let a = self.atoms;
        let at = ((x as u32) << 16) | (y as u32 & 0xffff);
        message(
            &self.conn,
            target,
            a.position,
            [self.window, 0, at, CURRENT_TIME, a.copy],
        );
    }

    fn message_to(&self, target: Window, kind: u32, data: [u32; 5]) {
        message(&self.conn, target, kind, data);
    }

    fn drop_on(&self, target: Window) {
        message(
            &self.conn,
            target,
            self.atoms.drop,
            [self.window, 0, CURRENT_TIME, 0, 0],
        );
    }

    /// How many messages of `kind` came.
    fn count(&self, kind: u32) -> usize {
        self.got
            .lock()
            .unwrap()
            .iter()
            .filter(|(k, _)| *k == kind)
            .count()
    }
}

impl Drop for X11Dragger {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The window Koema Comp maps over the screen while an X11 drag is on, the target an X11 source
/// sends its XDND messages to; none while no drag is on.
fn proxy_window(koema_comp: &mut XHeadless, conn: &Arc<RustConnection>) -> Option<Window> {
    let conn = conn.clone();
    koema_comp.run(move || {
        let root = conn.setup().roots[0].root;
        let children = conn.query_tree(root).unwrap().reply().unwrap().children;
        children.into_iter().find(|&child| {
            let name = conn
                .get_property(false, child, AtomEnum::WM_NAME, AtomEnum::ANY, 0, 64)
                .unwrap()
                .reply()
                .unwrap()
                .value;
            name == b"Smithay XDND proxy"
        })
    })
}

/// An X11 app's press on its window, where the pointer then is, and the drag it starts with
/// `XdndSelection`; waits for the proxy window Koema Comp puts under the pointer. Gives the
/// proxy.
fn x11_starts_a_drag(koema_comp: &mut XHeadless, x11: &mut X11App, dragger: &X11Dragger) -> Window {
    let from = koema_comp
        .state
        .space
        .element_geometry(&koema_comp.x11_window(x11).unwrap())
        .unwrap();
    koema_comp.motion(f64::from(from.loc.x + 50), f64::from(from.loc.y + BAR + 25));
    koema_comp.press(BTN_LEFT);
    koema_comp.wait_for_event(x11, "the press", |e| matches!(e, Event::ButtonPress(_)));
    dragger.begin();
    let mut proxy = None;
    koema_comp.pump_until("the drag's proxy window", |k| {
        proxy = proxy_window(k, &dragger.conn);
        proxy.is_some()
    });
    proxy.unwrap()
}

/// The pointer as the X server has it, `(x, y, window under it)`, in root coordinates.
fn x_pointer(koema_comp: &mut XHeadless, conn: &Arc<RustConnection>) -> (i16, i16, Window) {
    let conn = conn.clone();
    koema_comp.run(move || {
        let root = conn.setup().roots[0].root;
        let pointer = conn.query_pointer(root).unwrap().reply().unwrap();
        (pointer.root_x, pointer.root_y, pointer.child)
    })
}

/// Drags `wanted`, a type of the X11 app's, from it to a Wayland app, on a monitor of `scale`.
fn x11_to_wayland(scale: f64, wanted: &'static str, expected: &[u8]) {
    let mut koema_comp = XHeadless::new();
    let output = koema_comp.output.clone();
    koema_comp.state.set_output_scale(&output, scale);
    let mut x11 = koema_comp.open_x11_app("X11", false);
    let mut wayland = WaylandApp::open(&mut koema_comp, (340, 120), &[wanted]);
    let dragger = X11Dragger::start(
        &mut koema_comp,
        &[("UTF8_STRING", TEXT_CONTENT), ("text/uri-list", URI_CONTENT)],
    );
    let proxy = x11_starts_a_drag(&mut koema_comp, &mut x11, &dragger);

    // as X does, the source tells the window under the pointer, here the proxy, what it drags
    dragger.enter(proxy);
    dragger.position(proxy, 400, 200);
    koema_comp.pump_until("the status of the drag", |_| {
        dragger.count(dragger.atoms.status) > 0
    });

    // over the Wayland app: it is offered what was dragged
    koema_comp.motion(400.0, 200.0);
    koema_comp.pump_until("the Wayland app to be offered the drag", |_| {
        read(&mut wayland.app);
        wayland.seen.lock().unwrap().entered
    });
    assert_eq!(
        wayland.seen.lock().unwrap().at[0],
        (60.0, 80.0),
        "in the surface's coordinates"
    );
    assert_eq!(wayland.seen.lock().unwrap().mimes, [TEXT, URIS]);

    // XWayland keeps the X pointer with the real one, so a source that asks where it is, as
    // toolkits do to find the window under it, gets the proxy where the Wayland app is
    let pointer = x_pointer(&mut koema_comp, &dragger.conn);
    assert_eq!(pointer, ((400.0 * scale) as i16, (200.0 * scale) as i16, proxy));

    // it takes what it wants, and Koema Comp tells it the action that results
    koema_comp.pump_until("the action of the drag", |_| {
        read(&mut wayland.app);
        wayland.offered_action().is_some()
    });
    assert_eq!(
        wayland.offered_action(),
        Some(WEnum::Value(wl_data_device_manager::DndAction::Copy))
    );

    koema_comp.release(BTN_LEFT);
    dragger.drop_on(proxy);
    koema_comp.pump_until("the drop", |_| {
        read(&mut wayland.app);
        wayland.seen.lock().unwrap().dropped
    });
    assert_eq!(wayland.receive(&mut koema_comp, wanted), expected);
    koema_comp.pump_until("the X11 app to be told the drop is done", |_| {
        dragger.count(dragger.atoms.finished) > 0
    });
    let finished = dragger
        .got
        .lock()
        .unwrap()
        .iter()
        .find(|(k, _)| *k == dragger.atoms.finished)
        .copied();
    let (_, data) = finished.unwrap();
    assert_eq!(
        (data[1] & 1, data[2]),
        (1, dragger.atoms.copy),
        "accepted, as a copy"
    );
    assert!(
        !koema_comp.state.seat.get_pointer().unwrap().is_grabbed(),
        "the drag's grab is gone"
    );
}

#[test]
fn dragging_files_from_an_x11_app_to_a_wayland_app_offers_its_types_and_hands_over_the_data() {
    x11_to_wayland(1.0, URIS, URI_CONTENT);
}

#[test]
fn dragging_text_from_an_x11_app_to_a_wayland_app_hands_over_the_text() {
    x11_to_wayland(1.0, TEXT, TEXT_CONTENT);
}

#[test]
fn dragging_from_an_x11_app_to_a_wayland_app_at_x11_scale_2_hands_over_the_data() {
    x11_to_wayland(2.0, URIS, URI_CONTENT);
}

/// An X11 app that takes drops, as XDND says: it lists `XdndAware`, answers each position
/// with a status that accepts the copy, and reads the data when the drop comes.
struct X11Target {
    app: X11App,
    /// the app whose window `app`'s `XdndProxy` names, which XDND then talks to for it
    listener: Option<X11App>,
    atoms: Atoms,
    /// the window that drags, which every answer goes to
    source: Option<Window>,
    /// the positions told, as (x, y) in root coordinates
    positions: Vec<(i32, i32)>,
    /// how many events of the app were looked at
    looked: usize,
    left: bool,
    dropped: bool,
    /// whether the app accepts what is over it
    accepts: bool,
}

impl X11Target {
    fn open(koema_comp: &mut XHeadless) -> Self {
        let app = koema_comp.open_x11_app_with("Alvo", false, |conn, window| {
            let aware = intern(conn, "XdndAware");
            conn.change_property32(PropMode::REPLACE, window, aware, AtomEnum::ATOM, &[5])
                .unwrap();
        });
        let conn = app.conn.clone();
        let atoms = koema_comp.run(move || Atoms::intern(&conn));
        Self {
            app,
            listener: None,
            atoms,
            source: None,
            positions: Vec::new(),
            looked: 0,
            left: false,
            dropped: false,
            accepts: true,
        }
    }

    /// [`open`](Self::open), its window naming as `XdndProxy` a window of another app, as one
    /// does that has a helper take its drops: XDND talks to that window, not to this one.
    fn open_behind_proxy(koema_comp: &mut XHeadless) -> Self {
        let listener = hidden_x11_client(koema_comp);
        let (conn, proxy) = (listener.conn.clone(), listener.window);
        koema_comp.run(move || {
            let (aware, named) = (intern(&conn, "XdndAware"), intern(&conn, "XdndProxy"));
            conn.change_property32(PropMode::REPLACE, proxy, aware, AtomEnum::ATOM, &[5])
                .unwrap();
            // the window names itself, which says it is a proxy and not a lie of the target
            conn.change_property32(PropMode::REPLACE, proxy, named, AtomEnum::WINDOW, &[proxy])
                .unwrap();
            conn.flush().unwrap();
        });
        let app = koema_comp.open_x11_app_with("Alvo", false, move |conn, window| {
            let (aware, named) = (intern(conn, "XdndAware"), intern(conn, "XdndProxy"));
            conn.change_property32(PropMode::REPLACE, window, aware, AtomEnum::ATOM, &[5])
                .unwrap();
            conn.change_property32(PropMode::REPLACE, window, named, AtomEnum::WINDOW, &[proxy])
                .unwrap();
        });
        let conn = app.conn.clone();
        let atoms = koema_comp.run(move || Atoms::intern(&conn));
        Self {
            app,
            listener: Some(listener),
            atoms,
            source: None,
            positions: Vec::new(),
            looked: 0,
            left: false,
            dropped: false,
            accepts: true,
        }
    }

    /// Looks at the events that came since, and answers positions as an app that takes drops.
    /// Behind a proxy, the events are the proxy app's, and the answers are for the window.
    fn handle(&mut self) {
        let atoms = self.atoms;
        let window = self.app.window;
        let heard = self.listener.as_mut().unwrap_or(&mut self.app);
        heard.poll();
        for event in &heard.events[self.looked..] {
            let Event::ClientMessage(sent) = event else {
                continue;
            };
            let data = sent.data.as_data32();
            if sent.type_ == atoms.enter {
                self.source = Some(data[0]);
                self.left = false;
            } else if sent.type_ == atoms.position {
                self.positions
                    .push(((data[2] >> 16) as i32, (data[2] & 0xffff) as i32));
                let accept = u32::from(self.accepts);
                let action = if self.accepts { atoms.copy } else { 0 };
                message(&heard.conn, data[0], atoms.status, [window, accept, 0, 0, action]);
            } else if sent.type_ == atoms.leave {
                self.left = true;
            } else if sent.type_ == atoms.drop {
                self.dropped = true;
            }
        }
        self.looked = heard.events.len();
    }

    /// Asks for the dragged data as `target` and, once it came, tells the source it is done.
    /// `meanwhile` runs at every turn of Koema Comp's loop, for a Wayland app that has to serve it.
    fn take(&mut self, koema_comp: &mut XHeadless, target: u32, mut meanwhile: impl FnMut()) -> Vec<u8> {
        let (conn, window, a) = (self.app.conn.clone(), self.app.window, self.atoms);
        let property = koema_comp.run({
            let conn = conn.clone();
            move || intern(&conn, "KOEMA_DND")
        });
        conn.convert_selection(window, a.selection, target, property, CURRENT_TIME)
            .unwrap();
        conn.flush().unwrap();
        koema_comp.pump_until("the dragged data", |_| {
            meanwhile();
            self.app
                .poll()
                .iter()
                .any(|e| matches!(e, Event::SelectionNotify(n) if n.target == target))
        });
        let refused = self.app.events.iter().any(
            |e| matches!(e, Event::SelectionNotify(n) if n.target == target && n.property == x11rb::NONE),
        );
        assert!(!refused, "Koema Comp refused the data");
        let content = koema_comp.run(move || {
            let reply = conn.get_property(true, window, property, AtomEnum::ANY, 0, u32::MAX);
            reply.unwrap().reply().unwrap().value
        });
        let source = self.source.unwrap();
        message(&self.app.conn, source, a.finished, [window, 1, a.copy, 0, 0]);
        content
    }
}

/// Presses on the Wayland app at `from` and starts a drag of `offers` from it.
fn start_wayland_drag(
    koema_comp: &mut XHeadless,
    wayland: &mut WaylandApp,
    from: (f64, f64),
    offers: &'static [(&'static str, &'static [u8])],
) -> Arc<Dragged> {
    let app = &mut wayland.app;
    koema_comp.motion(from.0, from.1);
    koema_comp.press(BTN_LEFT);
    koema_comp.roundtrip(&mut app.client);
    let (serial, _) = *app
        .client
        .events
        .button_presses
        .last()
        .expect("the press reached the app");
    let dragged = Arc::new(Dragged {
        offers,
        cancelled: AtomicBool::new(false),
        performed: AtomicBool::new(false),
        finished: AtomicBool::new(false),
        acted: AtomicBool::new(false),
        log: Mutex::default(),
    });
    let source = wayland
        .manager
        .create_data_source(&app.client.qh, dragged.clone());
    offers.iter().for_each(|(mime, _)| source.offer(mime.to_string()));
    source.set_actions(wl_data_device_manager::DndAction::Copy);
    wayland
        .device
        .start_drag(Some(&source), &app.surface, None, serial);
    koema_comp.roundtrip(&mut app.client);
    dragged
}

/// The root coordinates an X11 app's window says the pointer has over it, as a click does.
fn click_on(koema_comp: &mut XHeadless, target: &mut X11Target, at: (f64, f64)) -> (i32, i32) {
    koema_comp.motion(at.0, at.1);
    koema_comp.press(BTN_LEFT);
    let mut clicked = None;
    koema_comp.pump_until("the click", |_| {
        clicked = target.app.poll().iter().rev().find_map(|e| match e {
            Event::ButtonPress(p) => Some((i32::from(p.root_x), i32::from(p.root_y))),
            _ => None,
        });
        clicked.is_some()
    });
    koema_comp.release(BTN_LEFT);
    clicked.unwrap()
}

/// A drag of the Wayland app's, with the pointer then over the X11 target at `over`.
struct WaylandToX11 {
    koema_comp: XHeadless,
    wayland: WaylandApp,
    target: X11Target,
    dragged: Arc<Dragged>,
    over: (f64, f64),
    clicked: (i32, i32),
}

/// A Wayland app starts a drag of text and files over an X11 app, on a monitor of `scale`;
/// the X11 app has answered where the pointer is.
fn wayland_drags_over_x11(scale: f64, accepts: bool) -> WaylandToX11 {
    let mut koema_comp = XHeadless::new();
    let output = koema_comp.output.clone();
    koema_comp.state.set_output_scale(&output, scale);
    let mut target = X11Target::open(&mut koema_comp);
    target.accepts = accepts;
    let mut wayland = WaylandApp::open(&mut koema_comp, (340, 120), &[]);
    let place = koema_comp
        .state
        .space
        .element_geometry(&koema_comp.x11_window(&target.app).unwrap())
        .unwrap();
    let over = (f64::from(place.loc.x + 50), f64::from(place.loc.y + BAR + 25));
    // where the app says a pointer at `over` is
    let clicked = click_on(&mut koema_comp, &mut target, over);

    let dragged = start_wayland_drag(
        &mut koema_comp,
        &mut wayland,
        (400.0, 200.0),
        &[(TEXT, FROM_WAYLAND), (URIS, URI_CONTENT)],
    );
    koema_comp.motion(over.0, over.1);
    koema_comp.pump_until("the drag to reach the X11 app", |_| {
        read(&mut wayland.app);
        target.handle();
        !target.positions.is_empty()
    });
    WaylandToX11 {
        koema_comp,
        wayland,
        target,
        dragged,
        over,
        clicked,
    }
}

fn wayland_to_x11(scale: f64) {
    let WaylandToX11 {
        mut koema_comp,
        mut wayland,
        mut target,
        dragged,
        clicked,
        ..
    } = wayland_drags_over_x11(scale, true);
    assert_eq!(
        target.positions.last().copied(),
        Some(clicked),
        "where the pointer is"
    );

    // the app's answer reached Koema Comp, which told the Wayland app what it chose
    koema_comp.pump_until("the answer of the X11 app", |_| {
        read(&mut wayland.app);
        dragged.acted.load(Ordering::SeqCst)
    });
    koema_comp.release(BTN_LEFT);
    koema_comp.pump_until("the drop to reach the X11 app", |_| {
        read(&mut wayland.app);
        target.handle();
        target.dropped
    });
    let a = target.atoms;
    assert_eq!(
        target.take(&mut koema_comp, a.utf8, || read(&mut wayland.app)),
        FROM_WAYLAND
    );
    koema_comp.pump_until("the Wayland app to be told the drop is done", |_| {
        read(&mut wayland.app);
        dragged.finished.load(Ordering::SeqCst)
    });
    assert!(dragged.performed.load(Ordering::SeqCst));
    assert!(!dragged.cancelled.load(Ordering::SeqCst));
    assert!(
        !koema_comp.state.seat.get_pointer().unwrap().is_grabbed(),
        "the drag's grab is gone"
    );
    // GTK 3 takes each end of a drag once: a source told of the drop twice frees it twice
    settle(&mut koema_comp, &mut wayland);
    assert_eq!(source_heard(&dragged), ["dnd_drop_performed", "dnd_finished"]);
}

#[test]
fn dragging_from_a_wayland_app_to_an_x11_app_tells_it_where_and_hands_over_the_data() {
    wayland_to_x11(1.0);
}

#[test]
fn dragging_from_a_wayland_app_to_an_x11_app_at_x11_scale_2_tells_it_where_the_drop_is() {
    wayland_to_x11(2.0);
}

#[test]
fn a_drop_the_x11_app_refuses_cancels_the_drag_and_leaves_the_pointer_as_before() {
    let WaylandToX11 {
        mut koema_comp,
        mut wayland,
        mut target,
        dragged,
        over,
        ..
    } = wayland_drags_over_x11(1.0, false);
    koema_comp.pump_until("the answer of the X11 app", |_| {
        read(&mut wayland.app);
        target.handle();
        dragged.acted.load(Ordering::SeqCst)
    });
    koema_comp.release(BTN_LEFT);
    koema_comp.pump_until("the Wayland app to be told the drag is cancelled", |_| {
        read(&mut wayland.app);
        target.handle();
        dragged.cancelled.load(Ordering::SeqCst)
    });
    koema_comp.pump_until("the X11 app to be told the drag left", |_| {
        target.handle();
        target.left
    });
    assert!(
        !target.dropped,
        "a drop it refused is a leave, not a drop to read from"
    );
    assert!(!dragged.performed.load(Ordering::SeqCst));
    settle(&mut koema_comp, &mut wayland);
    assert_eq!(source_heard(&dragged), ["cancelled"], "told once, and no drop");

    // the pointer is as after any click: no grab, and on the app it is over
    let pointer = koema_comp.state.seat.get_pointer().unwrap();
    assert!(!pointer.is_grabbed());
    let focus = pointer.current_focus().and_then(|focus| focus.surface());
    let window = koema_comp.x11_window(&target.app).unwrap();
    assert_eq!(
        focus,
        window.wl_surface().map(Cow::into_owned),
        "over the X11 app, at {over:?}"
    );
    let (x, y, _) = x_pointer(&mut koema_comp, &target.app.conn);
    assert_eq!(
        (f64::from(x), f64::from(y)),
        over,
        "the X pointer is where the real one is"
    );
}

/// Whether the proxy window Koema Comp puts over the screen for an X11 drag is shown.
fn proxy_is_shown(koema_comp: &mut XHeadless, conn: &Arc<RustConnection>, proxy: Window) -> bool {
    let conn = conn.clone();
    koema_comp.run(move || {
        let attributes = conn.get_window_attributes(proxy).unwrap().reply().unwrap();
        attributes.map_state != x11rb::protocol::xproto::MapState::UNMAPPED
    })
}

#[test]
fn dragging_from_an_x11_app_over_another_x11_app_leaves_it_to_x_and_the_proxy_gets_out_of_the_way() {
    let mut koema_comp = XHeadless::new();
    let mut source = koema_comp.open_x11_app("origem", false);
    // out of the way of the next window, which opens where this one did
    koema_comp.modifier_drag(BTN_LEFT, (50.0, 50.0), (450.0, 50.0));
    koema_comp.pump_until("the window to move", |k| {
        k.state
            .space
            .element_geometry(&k.x11_window(&source).unwrap())
            .unwrap()
            .loc
            .x
            > 300
    });
    let mut target = X11Target::open(&mut koema_comp);
    let dragger = X11Dragger::start(&mut koema_comp, &[("UTF8_STRING", TEXT_CONTENT)]);
    let proxy = x11_starts_a_drag(&mut koema_comp, &mut source, &dragger);
    assert!(
        proxy_is_shown(&mut koema_comp, &dragger.conn, proxy),
        "over the screen, to get the drag"
    );

    // the source starts over the proxy, which tells Koema Comp what is dragged
    dragger.enter(proxy);
    dragger.position(proxy, 10, 10);
    koema_comp.pump_until("the status of the drag", |_| {
        dragger.count(dragger.atoms.status) > 0
    });

    // over the other X11 app, X is left to find the window under the pointer
    let place = koema_comp
        .state
        .space
        .element_geometry(&koema_comp.x11_window(&target.app).unwrap())
        .unwrap();
    assert!(place.loc.x + 300 < 450, "the two windows are apart");
    koema_comp.motion(f64::from(place.loc.x + 50), f64::from(place.loc.y + BAR + 25));
    koema_comp.pump_until("the proxy to give way", |k| {
        !proxy_is_shown(k, &dragger.conn, proxy)
    });
    let (conn, window) = (dragger.conn.clone(), target.app.window);
    let frame = koema_comp.run(move || conn.query_tree(window).unwrap().reply().unwrap().parent);
    let (_, _, child) = x_pointer(&mut koema_comp, &dragger.conn);
    assert_eq!(child, frame, "the other app's window is under the X pointer");

    // and the drag is the apps' own, whose data does not go through Koema Comp
    dragger.message_to(
        target.app.window,
        dragger.atoms.enter,
        [dragger.window, 5 << 24, dragger.atoms.utf8, 0, 0],
    );
    dragger.position(target.app.window, 100, 100);
    koema_comp.pump_until("the answer of the other app", |_| {
        target.handle();
        dragger.count(dragger.atoms.status) > 0
    });
    koema_comp.release(BTN_LEFT);
    dragger.drop_on(target.app.window);
    koema_comp.pump_until("the drop", |_| {
        target.handle();
        target.dropped
    });
    assert_eq!(
        target.take(&mut koema_comp, dragger.atoms.utf8, || {}),
        TEXT_CONTENT
    );
    koema_comp.pump_until("the proxy to go away", |k| {
        proxy_window(k, &dragger.conn).is_none()
    });
    assert!(
        !koema_comp.state.seat.get_pointer().unwrap().is_grabbed(),
        "the drag's grab is gone"
    );
}

#[test]
fn an_x11_drag_dropped_on_nothing_is_cancelled_and_leaves_no_grab_nor_proxy() {
    let mut koema_comp = XHeadless::new();
    let mut x11 = koema_comp.open_x11_app("X11", false);
    let dragger = X11Dragger::start(&mut koema_comp, &[("UTF8_STRING", TEXT_CONTENT)]);
    let proxy = x11_starts_a_drag(&mut koema_comp, &mut x11, &dragger);
    dragger.enter(proxy);
    dragger.position(proxy, 900, 600);
    koema_comp.pump_until("the status of the drag", |_| {
        dragger.count(dragger.atoms.status) > 0
    });

    // the background: no app takes it
    koema_comp.motion(900.0, 600.0);
    koema_comp.release(BTN_LEFT);
    dragger.drop_on(proxy);
    koema_comp.pump_until("the X11 app to be told the drop failed", |_| {
        dragger.count(dragger.atoms.finished) > 0
    });
    let finished = dragger
        .got
        .lock()
        .unwrap()
        .iter()
        .find(|(k, _)| *k == dragger.atoms.finished)
        .copied();
    assert_eq!(finished.unwrap().1[1] & 1, 0, "not accepted");
    koema_comp.pump_until("the proxy to go away", |k| {
        proxy_window(k, &dragger.conn).is_none()
    });
    assert!(
        !koema_comp.state.seat.get_pointer().unwrap().is_grabbed(),
        "the drag's grab is gone"
    );
}

#[test]
fn locking_the_session_in_the_middle_of_a_drag_cancels_it_and_nothing_reaches_the_x11_app() {
    let WaylandToX11 {
        mut koema_comp,
        mut wayland,
        mut target,
        dragged,
        over,
        ..
    } = wayland_drags_over_x11(1.0, true);
    let told = target.positions.len();

    let _screen = koema_comp.lock_session();
    koema_comp.pump_until("the Wayland app to be told the drag is cancelled", |_| {
        read(&mut wayland.app);
        target.handle();
        dragged.cancelled.load(Ordering::SeqCst)
    });
    assert!(!koema_comp.state.seat.get_pointer().unwrap().is_grabbed());
    // moving about, locked, tells the X11 app nothing more
    koema_comp.motion(over.0 + 5.0, over.1 + 5.0);
    koema_comp.release(BTN_LEFT);
    for _ in 0..20 {
        koema_comp.pump();
        target.handle();
    }
    assert_eq!(target.positions.len(), told);
    assert!(!target.dropped, "no drop reached it");
    settle(&mut koema_comp, &mut wayland);
    assert_eq!(source_heard(&dragged), ["cancelled"], "told once, and no drop");
}

#[test]
fn an_x11_drag_started_while_locked_offers_nothing_to_the_lock_screen() {
    let mut koema_comp = XHeadless::new();
    let _x11 = koema_comp.open_x11_app("X11", false);
    let mut screen = koema_comp.lock_session();
    // the lock screen has a data device, as a toolkit's has
    let manager: wl_data_device_manager::WlDataDeviceManager = screen.client.bind(3);
    let seat: wayland_client::protocol::wl_seat::WlSeat = screen.client.bind(9);
    let seen = Shared::default();
    seen.lock().unwrap().wants = vec![TEXT, URIS];
    let _device = manager.get_data_device(&seat, &screen.client.qh, seen.clone());
    koema_comp.roundtrip(&mut screen.client);

    // a click on the lock screen holds the pointer, and an X11 app takes the chance to drag
    koema_comp.motion(100.0, 100.0);
    koema_comp.press(BTN_LEFT);
    let dragger = X11Dragger::start(&mut koema_comp, &[("UTF8_STRING", TEXT_CONTENT)]);
    dragger.begin();
    let mut proxy = None;
    koema_comp.pump_until("the drag's proxy window", |k| {
        proxy = proxy_window(k, &dragger.conn);
        proxy.is_some()
    });
    let proxy = proxy.unwrap();
    dragger.enter(proxy);
    dragger.position(proxy, 300, 300);
    koema_comp.pump_until("the status of the drag", |_| {
        dragger.count(dragger.atoms.status) > 0
    });
    koema_comp.motion(300.0, 300.0);
    for _ in 0..20 {
        koema_comp.pump();
        read_client(&mut screen.client);
    }
    assert!(
        !seen.lock().unwrap().entered,
        "the lock screen was offered a drag"
    );
    koema_comp.release(BTN_LEFT);
    assert!(!koema_comp.state.seat.get_pointer().unwrap().is_grabbed());
}

/// Lets Koema Comp and the Wayland app go on for a while, for the events still to come.
fn settle(koema_comp: &mut XHeadless, wayland: &mut WaylandApp) {
    for _ in 0..20 {
        koema_comp.pump();
        read(&mut wayland.app);
    }
}

/// What a source was told of the drag's end, in order.
fn source_heard(dragged: &Dragged) -> Vec<&'static str> {
    dragged.log.lock().unwrap().clone()
}

/// A Wayland app drags text over another Wayland app, which takes `wants`; the pointer is over it.
fn wayland_drags_over_wayland(wants: &[&'static str]) -> (XHeadless, WaylandApp, WaylandApp, Arc<Dragged>) {
    let mut koema_comp = XHeadless::new();
    let mut source = WaylandApp::open(&mut koema_comp, (340, 120), &[]);
    let mut target = WaylandApp::open(&mut koema_comp, (700, 120), wants);
    let dragged = start_wayland_drag(
        &mut koema_comp,
        &mut source,
        (400.0, 200.0),
        &[(TEXT, FROM_WAYLAND)],
    );
    koema_comp.motion(760.0, 200.0);
    koema_comp.pump_until("the target to be offered the drag", |_| {
        read(&mut source.app);
        read(&mut target.app);
        target.seen.lock().unwrap().entered
    });
    (koema_comp, source, target, dragged)
}

fn target_heard(target: &WaylandApp) -> Vec<&'static str> {
    target.seen.lock().unwrap().log.clone()
}

#[test]
fn a_drop_a_wayland_app_takes_tells_its_source_once_that_it_was_performed_and_then_finished() {
    let (mut koema_comp, mut source, mut target, dragged) = wayland_drags_over_wayland(&[TEXT]);
    koema_comp.pump_until("the action of the drag", |_| {
        read(&mut target.app);
        target.offered_action().is_some()
    });
    koema_comp.release(BTN_LEFT);
    koema_comp.pump_until("the drop", |_| {
        read(&mut target.app);
        target.seen.lock().unwrap().dropped
    });
    assert_eq!(
        target.receive_from(&mut koema_comp, TEXT, Some(&mut source.app)),
        FROM_WAYLAND
    );
    settle(&mut koema_comp, &mut source);
    assert_eq!(source_heard(&dragged), ["dnd_drop_performed", "dnd_finished"]);
    assert_eq!(target_heard(&target), ["enter", "drop", "leave"]);
}

#[test]
fn a_drop_no_wayland_app_takes_cancels_the_source_once_and_drops_nothing() {
    let (mut koema_comp, mut source, mut target, dragged) = wayland_drags_over_wayland(&[]);
    koema_comp.release(BTN_LEFT);
    settle(&mut koema_comp, &mut source);
    read(&mut target.app);
    assert_eq!(source_heard(&dragged), ["cancelled"]);
    assert_eq!(target_heard(&target), ["enter", "leave"]);
    assert!(!koema_comp.state.seat.get_pointer().unwrap().is_grabbed());
}

#[test]
fn a_drop_on_nothing_cancels_the_wayland_source_once() {
    let (mut koema_comp, mut source, mut target, dragged) = wayland_drags_over_wayland(&[TEXT]);
    koema_comp.motion(1000.0, 700.0);
    koema_comp.release(BTN_LEFT);
    settle(&mut koema_comp, &mut source);
    read(&mut target.app);
    assert_eq!(source_heard(&dragged), ["cancelled"]);
    assert_eq!(target_heard(&target), ["enter", "leave"]);
}

#[test]
fn esc_in_the_middle_of_a_drag_of_a_wayland_app_cancels_it_and_nothing_is_dropped() {
    let (mut koema_comp, mut source, mut target, dragged) = wayland_drags_over_wayland(&[TEXT]);
    koema_comp.pump_until("the action of the drag", |_| {
        read(&mut target.app);
        target.offered_action().is_some()
    });
    koema_comp.type_key(1);
    settle(&mut koema_comp, &mut source);
    read(&mut target.app);
    assert_eq!(source_heard(&dragged), ["cancelled"]);
    assert!(!koema_comp.state.seat.get_pointer().unwrap().is_grabbed());
    // the button let go afterwards drops nothing
    koema_comp.release(BTN_LEFT);
    settle(&mut koema_comp, &mut source);
    read(&mut target.app);
    assert_eq!(source_heard(&dragged), ["cancelled"]);
    assert_eq!(target_heard(&target), ["enter", "leave"]);
}

#[test]
fn esc_with_no_drag_still_goes_to_the_app() {
    let mut koema_comp = XHeadless::new();
    let mut app = WaylandApp::open(&mut koema_comp, (340, 120), &[]);
    koema_comp.click(400.0, 200.0);
    koema_comp.roundtrip(&mut app.app.client);
    let before = app.app.client.events.keys.len();
    koema_comp.type_key(1);
    koema_comp.roundtrip(&mut app.app.client);
    assert!(app.app.client.events.keys.len() > before, "the app got Esc");
}

#[test]
fn a_wayland_drag_released_over_the_title_bar_of_an_x11_window_leaves_the_default_pointer() {
    let WaylandToX11 {
        mut koema_comp,
        mut wayland,
        target,
        ..
    } = wayland_drags_over_x11(1.0, true);
    // the source asks for its own pointer image for the drag
    wayland.app.pointer.set_cursor(0, None, 0, 0);
    koema_comp.roundtrip(&mut wayland.app.client);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::Hidden,
        "the drag's"
    );
    let place = koema_comp
        .state
        .space
        .element_geometry(&koema_comp.x11_window(&target.app).unwrap())
        .unwrap();
    let bar = (f64::from(place.loc.x + 50), f64::from(place.loc.y + BAR / 2));
    koema_comp.motion(bar.0, bar.1);
    koema_comp.release(BTN_LEFT);
    settle(&mut koema_comp, &mut wayland);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::default_named()
    );
    koema_comp.motion(bar.0 + 5.0, bar.1);
    assert_eq!(
        koema_comp.state.cursor.current(),
        CursorImageStatus::default_named()
    );
}

#[test]
fn locking_in_the_middle_of_an_x11_drag_ends_it_for_the_x11_app_and_leaves_no_proxy_nor_grab() {
    let mut koema_comp = XHeadless::new();
    let mut x11 = koema_comp.open_x11_app("X11", false);
    let mut wayland = WaylandApp::open(&mut koema_comp, (340, 120), &[TEXT]);
    let dragger = X11Dragger::start(&mut koema_comp, &[("UTF8_STRING", TEXT_CONTENT)]);
    let proxy = x11_starts_a_drag(&mut koema_comp, &mut x11, &dragger);
    dragger.enter(proxy);
    dragger.position(proxy, 400, 200);
    koema_comp.pump_until("the status of the drag", |_| {
        dragger.count(dragger.atoms.status) > 0
    });
    koema_comp.motion(400.0, 200.0);
    koema_comp.pump_until("the Wayland app to be offered the drag", |_| {
        read(&mut wayland.app);
        wayland.seen.lock().unwrap().entered
    });
    let mut screen = koema_comp.lock_session();
    // the real release goes to the lock screen: the X11 app that took the press, and a drag
    // of its own with its icon, is told it here, or it waits for it over the unlocked session
    koema_comp.wait_for_event(&mut x11, "the X11 app to be told the button is up", |e| {
        matches!(e, Event::ButtonRelease(_))
    });
    koema_comp.release(BTN_LEFT);
    for _ in 0..20 {
        koema_comp.pump();
        read(&mut wayland.app);
        read_client(&mut screen.client);
    }
    assert!(!koema_comp.state.seat.get_pointer().unwrap().is_grabbed());
    assert!(
        proxy_window(&mut koema_comp, &dragger.conn).is_none_or(|proxy| !proxy_is_shown(
            &mut koema_comp,
            &dragger.conn,
            proxy
        )),
        "the proxy is not over the screen"
    );
    let seen = wayland.seen.lock().unwrap();
    assert!(!seen.dropped, "nothing was dropped");
    assert_eq!(seen.log.last(), Some(&"leave"));
    drop(seen);
    let focus = koema_comp.state.seat.get_pointer().unwrap().current_focus();
    assert!(
        focus.is_none_or(|focus| !matches!(focus, koema_comp::pointer_focus::PointerFocusTarget::X11(_))),
        "the pointer is not left on the X11 app"
    );
}

/// Lets a client other than an app send its requests and handle Koema Comp's events.
fn read_client(client: &mut TestClient) {
    client.conn.flush().unwrap();
    client.read();
}

// Who can read what a Wayland app drags: XDND hands the data to the window under the pointer,
// and X11 has no rule that keeps another app from asking for `XdndSelection` as well, so the
// X11 window manager of Koema Comp answers it only to the X client the drag is offered to.

/// What an X11 app learned by asking for the drag's `XdndSelection`.
#[derive(Debug, Default, PartialEq)]
struct Learned {
    /// the types, `None` when it was refused
    types: Option<Vec<String>>,
    /// each type it asked for, and the content it got, `None` when refused
    contents: Vec<(String, Option<Vec<u8>>)>,
}

/// An X11 client with a window nobody sees, as an app running in the background: nothing of it
/// is mapped, so neither the window manager nor the pointer ever meets it.
fn hidden_x11_client(koema_comp: &mut XHeadless) -> X11App {
    let display = koema_comp.display();
    let (conn, window) = koema_comp.run(move || {
        let (conn, screen) = x11rb::connect(Some(&display)).unwrap();
        let root = conn.setup().roots[screen].root;
        let window = conn.generate_id().unwrap();
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            window,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new(),
        )
        .unwrap();
        conn.flush().unwrap();
        (Arc::new(conn), window)
    });
    X11App {
        conn,
        window,
        events: Vec::new(),
    }
}

/// Asks for `XdndSelection` as `target` on behalf of `who` and waits for the answer: the
/// content, or `None` when it was refused. `wayland` serves what the source is asked for.
fn convert_xdnd_selection(
    koema_comp: &mut XHeadless,
    wayland: &mut WaylandApp,
    who: &mut X11App,
    target: u32,
) -> Option<Vec<u8>> {
    let (conn, window) = (who.conn.clone(), who.window);
    let (property, selection) = koema_comp.run({
        let conn = conn.clone();
        move || (intern(&conn, "KOEMA_DND_ASKED"), intern(&conn, "XdndSelection"))
    });
    let from = who.events.len();
    conn.convert_selection(window, selection, target, property, CURRENT_TIME)
        .unwrap();
    conn.flush().unwrap();
    let mut answer = None;
    koema_comp.pump_until("the answer to the request for the drag", |_| {
        read(&mut wayland.app);
        answer = who.poll()[from..].iter().find_map(|e| match e {
            Event::SelectionNotify(n) if n.target == target => Some(n.property),
            _ => None,
        });
        answer.is_some()
    });
    if answer == Some(x11rb::NONE) {
        return None;
    }
    Some(koema_comp.run(move || {
        let reply = conn.get_property(true, window, property, AtomEnum::ANY, 0, u32::MAX);
        reply.unwrap().reply().unwrap().value
    }))
}

/// What `who` learns by asking for the types of the drag and then for the content of each one;
/// told no types, it asks for the usual ones anyway.
fn ask_for_the_drag(koema_comp: &mut XHeadless, wayland: &mut WaylandApp, who: &mut X11App) -> Learned {
    let conn = who.conn.clone();
    let atoms = koema_comp.run({
        let conn = conn.clone();
        move || Atoms::intern(&conn)
    });
    let timestamp = koema_comp.run({
        let conn = conn.clone();
        move || intern(&conn, "TIMESTAMP")
    });
    let mut learned = Learned::default();
    let mut asked = vec![atoms.utf8, atoms.uris];
    if let Some(list) = convert_xdnd_selection(koema_comp, wayland, who, atoms.targets) {
        asked = list
            .as_chunks::<4>()
            .0
            .iter()
            .map(|atom| u32::from_ne_bytes(*atom))
            .filter(|&atom| atom != atoms.targets && atom != timestamp)
            .collect();
        learned.types = Some(atom_names(koema_comp, &conn, &asked));
    }
    for (atom, name) in asked.iter().zip(atom_names(koema_comp, &conn, &asked)) {
        let content = convert_xdnd_selection(koema_comp, wayland, who, *atom);
        learned.contents.push((name, content));
    }
    learned
}

fn atom_names(koema_comp: &mut XHeadless, conn: &Arc<RustConnection>, atoms: &[u32]) -> Vec<String> {
    let (conn, atoms) = (conn.clone(), atoms.to_vec());
    koema_comp.run(move || {
        atoms
            .iter()
            .map(|&atom| {
                let reply = conn.get_atom_name(atom).unwrap().reply().unwrap();
                String::from_utf8(reply.name).unwrap()
            })
            .collect()
    })
}

impl Learned {
    /// What it was handed of the dragged data, in bytes: none when refused, or told nothing.
    fn bytes(&self) -> usize {
        self.contents
            .iter()
            .map(|(_, content)| content.as_ref().map_or(0, Vec::len))
            .sum()
    }

    /// Neither a type nor a byte of the drag.
    fn is_nothing(&self) -> bool {
        self.types.is_none() && self.bytes() == 0
    }
}

/// What the Wayland app drags in the tests below: text and a list of files.
const DRAGGED: &[(&str, &[u8])] = &[(TEXT, FROM_WAYLAND), (URIS, URI_CONTENT)];

/// A Wayland app that drags, an X11 app that takes drops (`target`, at the lower left), another
/// that is not near the drag (`spy`, at the lower right) and one whose window nobody sees
/// (`hidden`). Any X11 app can ask for `XdndSelection`, and each of these does.
struct ReadingDrag {
    koema_comp: XHeadless,
    wayland: WaylandApp,
    dragged: Arc<Dragged>,
    target: X11Target,
    spy: X11App,
    hidden: X11App,
    /// where the pointer is over `target`
    over: (f64, f64),
}

/// Where the pointer is over nothing: no window of any kind there.
const OVER_NOTHING: (f64, f64) = (700.0, 650.0);

impl ReadingDrag {
    /// The drag has begun, with the pointer still over the Wayland app that drags. No X11 app
    /// has the keyboard focus.
    fn begin() -> Self {
        Self::begin_with(X11Target::open)
    }

    /// [`begin`](Self::begin), the X11 app that takes drops made by `open`.
    fn begin_with(open: fn(&mut XHeadless) -> X11Target) -> Self {
        let mut koema_comp = XHeadless::new();
        let target = open(&mut koema_comp);
        let spy = koema_comp.open_x11_app("espiao", false);
        let hidden = hidden_x11_client(&mut koema_comp);
        let window = koema_comp.x11_window(&target.app).unwrap();
        koema_comp.state.relocate_window(&window, (0, 400).into());
        let window = koema_comp.x11_window(&spy).unwrap();
        koema_comp.state.relocate_window(&window, (900, 400).into());
        let mut wayland = WaylandApp::open(&mut koema_comp, (340, 120), &[]);
        let place = koema_comp
            .state
            .space
            .element_geometry(&koema_comp.x11_window(&target.app).unwrap())
            .unwrap();
        let over = (f64::from(place.loc.x + 50), f64::from(place.loc.y + BAR + 25));
        let focus = koema_comp.state.focused_window();
        assert!(
            focus.is_none_or(|window| window.x11_surface().is_none()),
            "an X11 app has the focus"
        );
        let dragged = start_wayland_drag(&mut koema_comp, &mut wayland, (400.0, 200.0), DRAGGED);
        Self {
            koema_comp,
            wayland,
            dragged,
            target,
            spy,
            hidden,
            over,
        }
    }

    /// Lets Koema Comp, the Wayland app and the X11 target go on until `done`.
    fn until(&mut self, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while !done(self) {
            assert!(
                std::time::Instant::now() < deadline,
                "timed out waiting for {what}"
            );
            self.koema_comp.pump();
            read(&mut self.wayland.app);
            self.target.handle();
        }
    }

    /// The pointer goes over the X11 target, which says where it is and what it accepts.
    fn go_over_the_target(&mut self) {
        self.target.positions.clear();
        self.koema_comp.motion(self.over.0, self.over.1);
        self.until("the drag to reach the X11 app", |s| {
            !s.target.positions.is_empty() && s.dragged.acted.load(Ordering::SeqCst)
        });
    }

    /// The pointer goes where there is no window, and the X11 target is told the drag left.
    fn go_over_nothing(&mut self) {
        self.target.left = false;
        self.koema_comp.motion(OVER_NOTHING.0, OVER_NOTHING.1);
        self.until("the X11 app to be told the drag left", |s| s.target.left);
    }

    /// The button is let go over the X11 target, which takes the drop.
    fn drop_on_the_target(&mut self) {
        self.target.dropped = false;
        self.koema_comp.release(BTN_LEFT);
        self.until("the drop to reach the X11 app", |s| s.target.dropped);
    }

    fn ask(&mut self, who: Who) -> Learned {
        let app = match who {
            Who::Target => &mut self.target.app,
            Who::Spy => &mut self.spy,
            Who::Hidden => &mut self.hidden,
            Who::Proxy => self.target.listener.as_mut().expect("a target behind a proxy"),
            Who::TargetHelper => return self.ask_from_a_second_window_of_the_target(),
        };
        ask_for_the_drag(&mut self.koema_comp, &mut self.wayland, app)
    }

    /// What the X11 app that takes drops learns when it asks from a window other than the one the
    /// drop is on, on the same connection: where toolkits ask from.
    fn ask_from_a_second_window_of_the_target(&mut self) -> Learned {
        let conn = self.target.app.conn.clone();
        let window = self.koema_comp.run({
            let conn = conn.clone();
            move || {
                let window = conn.generate_id().unwrap();
                let root = conn.setup().roots[0].root;
                conn.create_window(
                    COPY_DEPTH_FROM_PARENT,
                    window,
                    root,
                    0,
                    0,
                    1,
                    1,
                    0,
                    WindowClass::INPUT_ONLY,
                    0,
                    &CreateWindowAux::new(),
                )
                .unwrap();
                conn.flush().unwrap();
                window
            }
        });
        let mut helper = X11App {
            conn,
            window,
            events: Vec::new(),
        };
        let learned = ask_for_the_drag(&mut self.koema_comp, &mut self.wayland, &mut helper);
        // the connection is the target's: what the helper took off it is the target's to see
        self.target.app.events.append(&mut helper.events);
        learned
    }

    /// Lets the events still to come arrive.
    fn settle(&mut self) {
        settle(&mut self.koema_comp, &mut self.wayland);
        self.target.handle();
    }
}

#[derive(Clone, Copy, Debug)]
enum Who {
    /// the X11 app that takes drops
    Target,
    /// another X11 app with a window, not near the drag
    Spy,
    /// an X11 app whose window nobody sees
    Hidden,
    /// a second window of the app that takes drops, which toolkits ask for a drag from
    TargetHelper,
    /// the app a target that names a proxy leaves its drops to
    Proxy,
}

/// Every X11 app of the tests that the drag is not offered to once it is over: the app that took
/// drops, a second window of it, one with a window elsewhere and one nobody sees.
const EVERY_X11_APP: [Who; 4] = [Who::Target, Who::TargetHelper, Who::Spy, Who::Hidden];

#[test]
fn a_wayland_drag_that_has_not_reached_an_x11_window_gives_an_x11_app_nothing() {
    let mut drag = ReadingDrag::begin();
    for who in EVERY_X11_APP {
        let learned = drag.ask(who);
        assert!(learned.is_nothing(), "{who:?} read the drag: {learned:?}");
    }
}

/// XDND hands the types and the data to the X11 app the pointer is over, as a Wayland app
/// gets them from its offer once the drag enters it: it may read them before the drop too.
#[test]
fn the_x11_app_the_pointer_is_over_reads_the_types_and_the_data_of_a_wayland_drag() {
    let mut drag = ReadingDrag::begin();
    drag.go_over_the_target();
    let learned = drag.ask(Who::Target);
    let mut types = learned.types.clone().expect("the types");
    types.sort();
    assert_eq!(types, ["UTF8_STRING", "text/uri-list"], "{learned:?}");
    let mut contents = learned.contents;
    contents.sort();
    assert_eq!(
        contents,
        [
            ("UTF8_STRING".to_string(), Some(FROM_WAYLAND.to_vec())),
            ("text/uri-list".to_string(), Some(URI_CONTENT.to_vec())),
        ]
    );
}

/// The drag is offered to the X11 app the pointer is over, and only to it: the XDND offer was
/// not made to another one, whatever its window and whether or not it has the focus.
fn another_x11_app_reads_a_wayland_drag_over_an_x11_app(who: Who) {
    let mut drag = ReadingDrag::begin();
    drag.go_over_the_target();
    let learned = drag.ask(who);
    assert!(
        learned.is_nothing(),
        "{who:?} read the drag while it was over another X11 app: {learned:?}"
    );
}

#[test]
fn an_x11_app_with_a_window_the_pointer_is_not_over_reads_nothing_of_a_wayland_drag_over_another_x11_app() {
    another_x11_app_reads_a_wayland_drag_over_an_x11_app(Who::Spy);
}

#[test]
fn an_x11_app_whose_window_nobody_sees_reads_nothing_of_a_wayland_drag_over_an_x11_app() {
    another_x11_app_reads_a_wayland_drag_over_an_x11_app(Who::Hidden);
}

/// Toolkits ask for a drag from a window of their own, not from the one it was dropped on: the
/// app the drag is offered to is the X client, not the window.
#[test]
fn the_x11_app_the_pointer_is_over_reads_a_wayland_drag_from_a_second_window_of_its_own() {
    let mut drag = ReadingDrag::begin();
    drag.go_over_the_target();
    let learned = drag.ask(Who::TargetHelper);
    assert_the_whole_drag_was_read(learned);
}

fn assert_the_whole_drag_was_read(learned: Learned) {
    let mut types = learned.types.clone().expect("the types");
    types.sort();
    assert_eq!(types, ["UTF8_STRING", "text/uri-list"], "{learned:?}");
    let mut contents = learned.contents;
    contents.sort();
    assert_eq!(
        contents,
        [
            ("UTF8_STRING".to_string(), Some(FROM_WAYLAND.to_vec())),
            ("text/uri-list".to_string(), Some(URI_CONTENT.to_vec())),
        ]
    );
}

/// An app whose window names a proxy leaves its drops to the proxy's app, which is told of the
/// drag and reads it; the app of the window is offered it too, and nobody else.
#[test]
fn a_target_behind_a_proxy_has_the_drag_read_by_the_proxys_app_and_by_its_own_and_by_no_other() {
    let mut drag = ReadingDrag::begin_with(X11Target::open_behind_proxy);
    drag.go_over_the_target();
    assert_the_whole_drag_was_read(drag.ask(Who::Proxy));
    assert_the_whole_drag_was_read(drag.ask(Who::Target));
    for who in [Who::Spy, Who::Hidden] {
        let learned = drag.ask(who);
        assert!(learned.is_nothing(), "{who:?} read the drag: {learned:?}");
    }
}

#[test]
fn once_a_wayland_drag_leaves_an_x11_window_for_no_x11_window_nobody_reads_the_data_of_it() {
    let mut drag = ReadingDrag::begin();
    drag.go_over_the_target();
    drag.go_over_nothing();
    for who in EVERY_X11_APP {
        let learned = drag.ask(who);
        assert!(
            learned.is_nothing(),
            "{who:?} read the drag after it left: {learned:?}"
        );
    }
}

/// The drag is over, one way or another: neither its types nor its content are left to read.
fn assert_a_drag_that_ended_has_no_data(drag: &mut ReadingDrag) {
    for who in EVERY_X11_APP {
        let learned = drag.ask(who);
        assert!(
            learned.is_nothing(),
            "{who:?} learned of the drag after it ended: {learned:?}"
        );
    }
}

#[test]
fn nobody_reads_the_data_of_a_wayland_drag_after_it_is_cancelled_with_esc_over_an_x11_app() {
    let mut drag = ReadingDrag::begin();
    drag.go_over_the_target();
    drag.koema_comp.type_key(1);
    drag.until("the Wayland app to be told the drag is cancelled", |s| {
        s.dragged.cancelled.load(Ordering::SeqCst)
    });
    assert_a_drag_that_ended_has_no_data(&mut drag);
}

#[test]
fn nobody_reads_the_data_of_a_wayland_drag_after_it_is_dropped_on_nothing() {
    let mut drag = ReadingDrag::begin();
    drag.go_over_the_target();
    drag.go_over_nothing();
    drag.koema_comp.release(BTN_LEFT);
    drag.until("the Wayland app to be told the drag is cancelled", |s| {
        s.dragged.cancelled.load(Ordering::SeqCst)
    });
    assert_a_drag_that_ended_has_no_data(&mut drag);
}

#[test]
fn nobody_reads_the_data_of_a_wayland_drag_after_the_x11_app_took_the_drop_and_said_it_finished() {
    let mut drag = ReadingDrag::begin();
    drag.go_over_the_target();
    drag.drop_on_the_target();
    let a = drag.target.atoms;
    let ReadingDrag {
        koema_comp,
        wayland,
        target,
        ..
    } = &mut drag;
    assert_eq!(
        target.take(koema_comp, a.utf8, || read(&mut wayland.app)),
        FROM_WAYLAND
    );
    drag.until("the Wayland app to be told the drop is done", |s| {
        s.dragged.finished.load(Ordering::SeqCst)
    });
    drag.settle();
    assert_a_drag_that_ended_has_no_data(&mut drag);
}

/// The offer to an X11 app lasts until the app says `XdndFinished`, which an app that died or
/// ignores the drop never does: until then it is for that app's client alone, whatever window it
/// asks from, and for nobody else.
fn another_x11_app_reads_a_wayland_drag_dropped_on_an_x11_app_that_never_finishes(who: Who) {
    let mut drag = ReadingDrag::begin();
    drag.go_over_the_target();
    drag.drop_on_the_target();
    drag.settle();
    let learned = drag.ask(who);
    assert!(
        learned.is_nothing(),
        "{who:?} read the drag after the drop: {learned:?}"
    );
}

#[test]
fn an_x11_app_with_a_window_reads_nothing_of_a_wayland_drag_dropped_on_an_x11_app_that_never_finishes() {
    another_x11_app_reads_a_wayland_drag_dropped_on_an_x11_app_that_never_finishes(Who::Spy);
}

#[test]
fn an_x11_app_whose_window_nobody_sees_reads_nothing_of_a_wayland_drag_dropped_on_one_that_never_finishes() {
    another_x11_app_reads_a_wayland_drag_dropped_on_an_x11_app_that_never_finishes(Who::Hidden);
}

/// Between the drop and `XdndFinished`, the app that took the drop reads the drag, from the
/// window it was dropped on and from another of its own, and nobody else does.
#[test]
fn between_the_drop_and_xdnd_finished_only_the_app_that_took_the_drop_reads_the_drag() {
    let mut drag = ReadingDrag::begin();
    drag.go_over_the_target();
    drag.drop_on_the_target();
    drag.settle();
    assert_the_whole_drag_was_read(drag.ask(Who::TargetHelper));
    assert_the_whole_drag_was_read(drag.ask(Who::Target));
    for who in [Who::Spy, Who::Hidden] {
        let learned = drag.ask(who);
        assert!(
            learned.is_nothing(),
            "{who:?} read the drag after the drop: {learned:?}"
        );
    }
}

/// The types of a drag were kept on `XdndSelection`, which Koema Comp's X11 window manager keeps
/// owning, after the drag was over.
fn an_x11_app_is_told_the_types_of_a_wayland_drag_that_ended(who: Who) {
    let mut drag = ReadingDrag::begin();
    drag.go_over_the_target();
    drag.go_over_nothing();
    drag.koema_comp.release(BTN_LEFT);
    drag.until("the Wayland app to be told the drag is cancelled", |s| {
        s.dragged.cancelled.load(Ordering::SeqCst)
    });
    let learned = drag.ask(who);
    assert!(
        learned.types.is_none(),
        "{who:?} was told the types of a drag that ended: {learned:?}"
    );
}

#[test]
fn the_x11_app_the_drag_passed_over_is_told_no_types_once_a_wayland_drag_ended() {
    an_x11_app_is_told_the_types_of_a_wayland_drag_that_ended(Who::Target);
}

#[test]
fn an_x11_app_with_a_window_is_told_no_types_once_a_wayland_drag_ended() {
    an_x11_app_is_told_the_types_of_a_wayland_drag_that_ended(Who::Spy);
}

#[test]
fn an_x11_app_whose_window_nobody_sees_is_told_no_types_once_a_wayland_drag_ended() {
    an_x11_app_is_told_the_types_of_a_wayland_drag_that_ended(Who::Hidden);
}

/// A drop the X11 app refuses is a leave and a cancelled drag (the one end of a drag that
/// Koema Comp itself decides, not Smithay): nothing is left to read after it either.
#[test]
fn nobody_reads_the_data_of_a_wayland_drag_after_a_drop_the_x11_app_refused() {
    let mut drag = ReadingDrag::begin();
    drag.target.accepts = false;
    drag.go_over_the_target();
    drag.koema_comp.release(BTN_LEFT);
    drag.until("the Wayland app to be told the drag is cancelled", |s| {
        s.dragged.cancelled.load(Ordering::SeqCst) && s.target.left
    });
    assert!(!drag.target.dropped, "the refused drop was a leave");
    assert_a_drag_that_ended_has_no_data(&mut drag);
}

/// What the Wayland app drags the second time, apart from the first: one type, other content.
const SECOND_DRAG: &[(&str, &[u8])] = &[(TEXT, SECOND_FROM_WAYLAND)];
const SECOND_FROM_WAYLAND: &[u8] = "Segundo arrasto do Wayland".as_bytes();

/// The first drag is over, or its drop was never finished (`end_the_first` does it, with the
/// pointer over the X11 target), and the Wayland app starts a second one. Before the second
/// reaches an X11 window, `asked` are told nothing of either drag; once it does, the app it
/// reaches reads the second and no other is told anything.
fn a_second_drag_in_the_same_xwayland_tells_nothing_of_the_first(
    end_the_first: impl FnOnce(&mut ReadingDrag),
    asked: &[Who],
) {
    let mut drag = ReadingDrag::begin();
    drag.go_over_the_target();
    end_the_first(&mut drag);
    drag.settle();
    drag.dragged = start_wayland_drag(
        &mut drag.koema_comp,
        &mut drag.wayland,
        (400.0, 200.0),
        SECOND_DRAG,
    );
    for &who in asked {
        let learned = drag.ask(who);
        assert!(
            learned.is_nothing(),
            "{who:?} learned of a drag before the second reached an X11 window: {learned:?}"
        );
    }

    drag.go_over_the_target();
    for who in [Who::Target, Who::TargetHelper] {
        let learned = drag.ask(who);
        assert_eq!(
            learned.types,
            Some(vec!["UTF8_STRING".to_string()]),
            "{who:?}: {learned:?}"
        );
        assert_eq!(
            learned.contents,
            [("UTF8_STRING".to_string(), Some(SECOND_FROM_WAYLAND.to_vec()))],
            "{who:?}"
        );
    }
    for who in [Who::Spy, Who::Hidden] {
        let learned = drag.ask(who);
        assert!(
            learned.is_nothing(),
            "{who:?} read the second drag over another X11 app: {learned:?}"
        );
    }
}

#[test]
fn a_second_drag_tells_nothing_of_the_first_that_was_cancelled_with_esc() {
    a_second_drag_in_the_same_xwayland_tells_nothing_of_the_first(
        |drag| {
            drag.koema_comp.type_key(1);
            drag.until("the Wayland app to be told the drag is cancelled", |s| {
                s.dragged.cancelled.load(Ordering::SeqCst)
            });
            // Esc leaves the button down
            drag.koema_comp.release(BTN_LEFT);
        },
        &EVERY_X11_APP,
    );
}

#[test]
fn a_second_drag_tells_nothing_of_the_first_that_the_x11_app_took_and_finished() {
    a_second_drag_in_the_same_xwayland_tells_nothing_of_the_first(
        |drag| {
            drag.drop_on_the_target();
            let a = drag.target.atoms;
            let ReadingDrag {
                koema_comp,
                wayland,
                target,
                ..
            } = &mut *drag;
            assert_eq!(
                target.take(koema_comp, a.utf8, || read(&mut wayland.app)),
                FROM_WAYLAND
            );
            drag.until("the Wayland app to be told the drop is done", |s| {
                s.dragged.finished.load(Ordering::SeqCst)
            });
        },
        &EVERY_X11_APP,
    );
}

#[test]
fn a_second_drag_tells_nothing_of_the_first_that_the_x11_app_took_and_never_finished() {
    // the app that took the drop and never finished it keeps its offer, which is its own
    // to read, until the next drag reaches an X11 window: the others are told nothing
    a_second_drag_in_the_same_xwayland_tells_nothing_of_the_first(
        |drag| drag.drop_on_the_target(),
        &[Who::Spy, Who::Hidden],
    );
}

/// The app a drag was dropped on is gone before it said `XdndFinished`: nobody is left to take
/// the drop, and a window of the same client, which the id of a later app may be given, is not
/// handed what is dragged.
#[test]
fn a_drag_dropped_on_an_x11_app_is_over_once_its_window_is_destroyed() {
    let mut drag = ReadingDrag::begin();
    drag.go_over_the_target();
    drag.drop_on_the_target();
    drag.settle();
    let (conn, window) = (drag.target.app.conn.clone(), drag.target.app.window);
    drag.koema_comp.run(move || {
        conn.destroy_window(window).unwrap();
        conn.flush().unwrap();
    });
    drag.until("Koema Comp to see the window go", |s| {
        s.koema_comp.x11_window(&s.target.app).is_none()
    });
    let learned = drag.ask(Who::TargetHelper);
    assert!(
        learned.is_nothing(),
        "the app read the drag after its window was destroyed: {learned:?}"
    );
}

/// An app that never says `XdndFinished` leaves the offer open. The next drag, an X11 app's,
/// is still taken over by Koema Comp, which puts its proxy window over the screen for it, as it
/// does when no drop went unfinished.
#[test]
fn an_x11_drag_starts_after_a_wayland_drag_was_dropped_on_an_app_that_never_finished() {
    let mut drag = ReadingDrag::begin();
    drag.go_over_the_target();
    drag.drop_on_the_target();
    drag.settle();
    let dragger = X11Dragger::start(
        &mut drag.koema_comp,
        &[("UTF8_STRING", TEXT_CONTENT), ("text/uri-list", URI_CONTENT)],
    );
    let ReadingDrag { koema_comp, spy, .. } = &mut drag;
    x11_starts_a_drag(koema_comp, spy, &dragger);
}

/// What the filter cannot do, because X11 cannot tell it: a request says which window the answer
/// is for, not who sent it, and any client may read any window's properties. One that names the
/// window of the app the drag is offered to as the requestor is answered as that app is, and
/// reads the answer off that window. The filter keeps out the app that asks for itself, not one
/// that lies about who is asking: this is hardening, and X11 gives no more.
#[test]
fn a_client_that_names_the_window_of_the_app_the_drag_is_offered_to_as_the_requestor_is_answered() {
    let mut drag = ReadingDrag::begin();
    drag.go_over_the_target();
    let (conn, victim) = (drag.spy.conn.clone(), drag.target.app.window);
    let property = drag.koema_comp.run({
        let conn = conn.clone();
        move || {
            let (selection, targets) = (intern(&conn, "XdndSelection"), intern(&conn, "TARGETS"));
            let property = intern(&conn, "KOEMA_DND_NAMED");
            conn.convert_selection(victim, selection, targets, property, CURRENT_TIME)
                .unwrap();
            conn.flush().unwrap();
            property
        }
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let conn = conn.clone();
        let told = drag.koema_comp.run(move || {
            let reply = conn.get_property(false, victim, property, AtomEnum::ANY, 0, u32::MAX);
            reply.unwrap().reply().unwrap().value
        });
        if !told.is_empty() {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the answer never came to the window named"
        );
        drag.koema_comp.pump();
    }
}
