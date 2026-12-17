//! Copy and paste between X11 and Wayland test apps, through the clipboard and the primary
//! selection, with the XWayland of a headless Koema Comp.

mod common;

use std::{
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
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop, event_created_child,
    protocol::{wl_data_device, wl_data_device_manager, wl_data_offer, wl_data_source},
};
use wayland_protocols::wp::primary_selection::zv1::client::{
    zwp_primary_selection_device_manager_v1 as primary_manager,
    zwp_primary_selection_device_v1 as primary_device, zwp_primary_selection_offer_v1 as primary_offer,
    zwp_primary_selection_source_v1 as primary_source,
};
use x11rb::{
    COPY_DEPTH_FROM_PARENT, CURRENT_TIME,
    connection::Connection as _,
    protocol::{
        Event,
        xproto::{
            AtomEnum, ConnectionExt, CreateWindowAux, EventMask, PropMode, SelectionNotifyEvent, WindowClass,
        },
    },
    wrapper::ConnectionExt as _,
};

/// What the copying app offers: (type, content). The Wayland side names the types by MIME
/// type, the X11 side by atom; Koema Comp's XWayland bridge maps `UTF8_STRING` to UTF-8 text
/// and passes any other type through under its own name.
type Offers = &'static [(&'static str, &'static [u8])];

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const SILENT: &str = "text/x-silent";
const HINT: &str = "x-kde-passwordManagerHint";
const TEXT: &str = "text/plain;charset=utf-8";
const FROM_X11: &[u8] = "Olá do X11".as_bytes();
const FROM_WAYLAND: &[u8] = "Olá do Wayland".as_bytes();
const SELECTED_IN_X11: &[u8] = "selecionado no X11".as_bytes();
const SELECTED_IN_WAYLAND: &[u8] = "selecionado no Wayland".as_bytes();

#[test]
fn copying_in_an_x11_app_pastes_in_a_wayland_app() {
    let mut koema_comp = XHeadless::new();
    let mut wayland = koema_comp.open_app(300, 200);
    let device = Device::new(&mut koema_comp, &mut wayland, Selection::Clipboard);

    let _owner = X11Owner::start(
        &koema_comp.display(),
        "CLIPBOARD",
        &[("UTF8_STRING", FROM_X11), ("image/png", PNG)],
    );
    let offered = device.wait_for_offer(&mut koema_comp, &mut wayland);
    assert!(offered.contains(&TEXT.to_string()), "{offered:?}");
    assert!(offered.contains(&"image/png".to_string()), "{offered:?}");

    assert_eq!(device.paste(&mut koema_comp, &mut wayland, TEXT), FROM_X11);
    assert_eq!(device.paste(&mut koema_comp, &mut wayland, "image/png"), PNG);
}

#[test]
fn copying_in_a_wayland_app_pastes_in_an_x11_app() {
    let mut koema_comp = XHeadless::new();
    let mut wayland = koema_comp.open_app(300, 200);
    let device = Device::new(&mut koema_comp, &mut wayland, Selection::Clipboard);
    device.copy(
        &mut koema_comp,
        &mut wayland,
        &[(TEXT, FROM_WAYLAND), ("image/png", PNG)],
    );
    let mut x11 = koema_comp.open_x11_app("X11", false);

    assert_eq!(
        x11_paste(
            &mut koema_comp,
            &mut x11,
            &mut wayland,
            "CLIPBOARD",
            "UTF8_STRING"
        ),
        FROM_WAYLAND
    );
    assert_eq!(
        x11_paste(&mut koema_comp, &mut x11, &mut wayland, "CLIPBOARD", "image/png"),
        PNG
    );
}

#[test]
fn the_primary_selection_crosses_both_ways() {
    let mut koema_comp = XHeadless::new();
    let mut wayland = koema_comp.open_app(300, 200);
    assert!(
        wayland
            .client
            .global_names()
            .contains(&"zwp_primary_selection_device_manager_v1")
    );
    let device = Device::new(&mut koema_comp, &mut wayland, Selection::Primary);

    // X11 to Wayland
    let owner = X11Owner::start(
        &koema_comp.display(),
        "PRIMARY",
        &[("UTF8_STRING", SELECTED_IN_X11)],
    );
    device.wait_for_offer(&mut koema_comp, &mut wayland);
    assert_eq!(device.paste(&mut koema_comp, &mut wayland, TEXT), SELECTED_IN_X11);
    drop(owner);

    // Wayland to X11
    device.copy(&mut koema_comp, &mut wayland, &[(TEXT, SELECTED_IN_WAYLAND)]);
    let mut x11 = koema_comp.open_x11_app("X11", false);
    assert_eq!(
        x11_paste(&mut koema_comp, &mut x11, &mut wayland, "PRIMARY", "UTF8_STRING"),
        SELECTED_IN_WAYLAND
    );
}

/// The X11 app `x11`, which must have the keyboard focus, pastes `selection` as `target`.
fn x11_paste(
    koema_comp: &mut XHeadless,
    x11: &mut X11App,
    wayland: &mut App,
    selection: &str,
    target: &str,
) -> Vec<u8> {
    let (conn, window) = (x11.conn.clone(), x11.window);
    let (selection, target) = (selection.to_string(), target.to_string());
    let (target, property) = koema_comp.run(move || {
        let (selection, target) = (intern(&conn, &selection), intern(&conn, &target));
        let property = intern(&conn, "KOEMA_PASTE");
        conn.convert_selection(window, selection, target, property, CURRENT_TIME)
            .unwrap();
        conn.flush().unwrap();
        (target, property)
    });
    // the Wayland app writes the content when Koema Comp asks it to
    koema_comp.pump_until("the X11 app to get the pasted content", |_| {
        read(wayland);
        x11.poll()
            .iter()
            .any(|e| matches!(e, Event::SelectionNotify(n) if n.target == target))
    });
    let refused = x11
        .events
        .iter()
        .any(|e| matches!(e, Event::SelectionNotify(n) if n.target == target && n.property == x11rb::NONE));
    assert!(!refused, "Koema Comp refused the paste");
    let conn = x11.conn.clone();
    koema_comp.run(move || {
        let reply = conn.get_property(true, window, property, AtomEnum::ANY, 0, u32::MAX);
        reply.unwrap().reply().unwrap().value
    })
}

enum Selection {
    Clipboard,
    Primary,
}

/// A Wayland app's device for the clipboard or the primary selection.
enum Device {
    Clipboard(
        wl_data_device_manager::WlDataDeviceManager,
        wl_data_device::WlDataDevice,
    ),
    Primary(
        primary_manager::ZwpPrimarySelectionDeviceManagerV1,
        primary_device::ZwpPrimarySelectionDeviceV1,
    ),
}

/// The offer of the current selection, if any, for a device's user data.
type CurrentOffer<T> = Mutex<Option<T>>;
/// The types an offer has, for an offer's user data.
type OfferTypes = Mutex<Vec<String>>;

impl Device {
    fn new(koema_comp: &mut XHeadless, app: &mut App, selection: Selection) -> Self {
        let (client, seat) = (&app.client, &app.seat);
        let device = match selection {
            Selection::Clipboard => {
                let manager: wl_data_device_manager::WlDataDeviceManager = client.bind(3);
                let device = manager.get_data_device(seat, &client.qh, CurrentOffer::default());
                Device::Clipboard(manager, device)
            }
            Selection::Primary => {
                let manager: primary_manager::ZwpPrimarySelectionDeviceManagerV1 = client.bind(1);
                let device = manager.get_device(seat, &client.qh, CurrentOffer::default());
                Device::Primary(manager, device)
            }
        };
        koema_comp.roundtrip(&mut app.client);
        device
    }

    /// Sets the selection to what `offers` has; the app must have the keyboard focus.
    fn copy(&self, koema_comp: &mut XHeadless, app: &mut App, offers: Offers) {
        let qh = &app.client.qh;
        // Koema Comp checks the keyboard focus, not the serial
        match self {
            Device::Clipboard(manager, device) => {
                let source = manager.create_data_source(qh, offers);
                offers.iter().for_each(|(mime, _)| source.offer(mime.to_string()));
                device.set_selection(Some(&source), 0);
            }
            Device::Primary(manager, device) => {
                let source = manager.create_source(qh, offers);
                offers.iter().for_each(|(mime, _)| source.offer(mime.to_string()));
                device.set_selection(Some(&source), 0);
            }
        }
        koema_comp.roundtrip(&mut app.client);
    }

    /// Clears the selection; the app must have the keyboard focus.
    fn clear(&self, koema_comp: &mut XHeadless, app: &mut App) {
        match self {
            Device::Clipboard(_, device) => device.set_selection(None, 0),
            Device::Primary(_, device) => device.set_selection(None, 0),
        }
        koema_comp.roundtrip(&mut app.client);
    }

    /// The types of the current selection, once there is one.
    fn wait_for_offer(&self, koema_comp: &mut XHeadless, app: &mut App) -> Vec<String> {
        koema_comp.pump_until("the Wayland app to be offered the selection", |_| {
            read(app);
            self.offered().is_some()
        });
        self.offered().unwrap()
    }

    fn offered(&self) -> Option<Vec<String>> {
        let types = |data: Option<&OfferTypes>| data.unwrap().lock().unwrap().clone();
        match self {
            Device::Clipboard(_, device) => {
                let offer = device.data::<CurrentOffer<wl_data_offer::WlDataOffer>>()?;
                offer.lock().unwrap().as_ref().map(|o| types(o.data()))
            }
            Device::Primary(_, device) => {
                let offer = device.data::<CurrentOffer<primary_offer::ZwpPrimarySelectionOfferV1>>()?;
                offer.lock().unwrap().as_ref().map(|o| types(o.data()))
            }
        }
    }

    /// Reads the current selection as `mime`.
    fn paste(&self, koema_comp: &mut XHeadless, app: &mut App, mime: &str) -> Vec<u8> {
        let (reader, writer) = std::io::pipe().unwrap();
        match self {
            Device::Clipboard(_, device) => {
                let offer = device.data::<CurrentOffer<wl_data_offer::WlDataOffer>>().unwrap();
                let offer = offer.lock().unwrap();
                offer.as_ref().unwrap().receive(mime.to_string(), writer.as_fd());
            }
            Device::Primary(_, device) => {
                let offer = device
                    .data::<CurrentOffer<primary_offer::ZwpPrimarySelectionOfferV1>>()
                    .unwrap();
                let offer = offer.lock().unwrap();
                offer.as_ref().unwrap().receive(mime.to_string(), writer.as_fd());
            }
        }
        app.client.conn.flush().unwrap();
        // the read ends when every copy of the write end is closed
        drop(writer);
        let reading = thread::spawn(move || {
            let mut content = Vec::new();
            let mut reader = reader;
            reader.read_to_end(&mut content).unwrap();
            content
        });
        koema_comp.pump_until("the pasted content", |_| {
            read(app);
            reading.is_finished()
        });
        reading.join().unwrap()
    }
}

/// Lets the Wayland app send its requests and handle Koema Comp's events.
fn read(app: &mut App) {
    app.client.conn.flush().unwrap();
    app.client.read();
}

/// An X11 app that owns a selection and serves `offers` from its own thread until dropped.
struct X11Owner {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl X11Owner {
    fn start(display: &str, selection: &'static str, offers: Offers) -> Self {
        let display = display.to_string();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = thread::spawn(move || {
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
            let targets = intern(&conn, "TARGETS");
            let offers: Vec<(u32, &[u8])> = offers
                .iter()
                .map(|(name, content)| (intern(&conn, name), *content))
                .collect();
            conn.set_selection_owner(window, intern(&conn, selection), CURRENT_TIME)
                .unwrap();
            conn.flush().unwrap();
            while !stopped.load(Ordering::SeqCst) {
                let Some(event) = conn.poll_for_event().unwrap() else {
                    thread::sleep(Duration::from_millis(1));
                    continue;
                };
                let Event::SelectionRequest(request) = event else {
                    continue;
                };
                let mut property = request.property;
                if request.target == targets {
                    let mut atoms = vec![targets];
                    atoms.extend(offers.iter().map(|(atom, _)| *atom));
                    conn.change_property32(
                        PropMode::REPLACE,
                        request.requestor,
                        property,
                        AtomEnum::ATOM,
                        &atoms,
                    )
                    .unwrap();
                } else if let Some((atom, content)) = offers.iter().find(|(atom, _)| *atom == request.target)
                {
                    conn.change_property8(PropMode::REPLACE, request.requestor, property, *atom, content)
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
                conn.send_event(false, request.requestor, EventMask::NO_EVENT, notify)
                    .unwrap();
                conn.flush().unwrap();
            }
        });
        Self {
            stop,
            thread: Some(thread),
        }
    }
}

impl Drop for X11Owner {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

delegate_noop!(Events: ignore wl_data_device_manager::WlDataDeviceManager);
delegate_noop!(Events: ignore primary_manager::ZwpPrimarySelectionDeviceManagerV1);

impl Dispatch<wl_data_device::WlDataDevice, CurrentOffer<wl_data_offer::WlDataOffer>> for Events {
    fn event(
        _: &mut Self,
        _: &wl_data_device::WlDataDevice,
        event: wl_data_device::Event,
        current: &CurrentOffer<wl_data_offer::WlDataOffer>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_device::Event::Selection { id } = event {
            *current.lock().unwrap() = id;
        }
    }

    event_created_child!(Events, wl_data_device::WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (wl_data_offer::WlDataOffer, OfferTypes::default()),
    ]);
}

impl Dispatch<wl_data_offer::WlDataOffer, OfferTypes> for Events {
    fn event(
        _: &mut Self,
        _: &wl_data_offer::WlDataOffer,
        event: wl_data_offer::Event,
        types: &OfferTypes,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = event {
            types.lock().unwrap().push(mime_type);
        }
    }
}

impl Dispatch<wl_data_source::WlDataSource, Offers> for Events {
    fn event(
        _: &mut Self,
        _: &wl_data_source::WlDataSource,
        event: wl_data_source::Event,
        offers: &Offers,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_source::Event::Send { mime_type, fd } = event {
            send(offers, &mime_type, fd);
        }
    }
}

impl
    Dispatch<
        primary_device::ZwpPrimarySelectionDeviceV1,
        CurrentOffer<primary_offer::ZwpPrimarySelectionOfferV1>,
    > for Events
{
    fn event(
        _: &mut Self,
        _: &primary_device::ZwpPrimarySelectionDeviceV1,
        event: primary_device::Event,
        current: &CurrentOffer<primary_offer::ZwpPrimarySelectionOfferV1>,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let primary_device::Event::Selection { id } = event {
            *current.lock().unwrap() = id;
        }
    }

    event_created_child!(Events, primary_device::ZwpPrimarySelectionDeviceV1, [
        primary_device::EVT_DATA_OFFER_OPCODE => (primary_offer::ZwpPrimarySelectionOfferV1, OfferTypes::default()),
    ]);
}

impl Dispatch<primary_offer::ZwpPrimarySelectionOfferV1, OfferTypes> for Events {
    fn event(
        _: &mut Self,
        _: &primary_offer::ZwpPrimarySelectionOfferV1,
        event: primary_offer::Event,
        types: &OfferTypes,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let primary_offer::Event::Offer { mime_type } = event {
            types.lock().unwrap().push(mime_type);
        }
    }
}

impl Dispatch<primary_source::ZwpPrimarySelectionSourceV1, Offers> for Events {
    fn event(
        _: &mut Self,
        _: &primary_source::ZwpPrimarySelectionSourceV1,
        event: primary_source::Event,
        offers: &Offers,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let primary_source::Event::Send { mime_type, fd } = event {
            send(offers, &mime_type, fd);
        }
    }
}

/// A Wayland source writes the content of `mime` and closes the pipe.
fn send(offers: &Offers, mime: &str, fd: std::os::fd::OwnedFd) {
    if mime == SILENT {
        // an app that never writes and never closes
        return std::mem::forget(fd);
    }
    let (_, content) = offers.iter().find(|(m, _)| *m == mime).unwrap();
    // Koema Comp may stop reading a content it does not keep
    let _ = File::from(fd).write_all(content);
}

/// A screenshot is Koema Comp's own clipboard, and an X11 app pastes it as `image/png`.
#[test]
fn a_screenshot_on_the_clipboard_pastes_in_an_x11_app() {
    let mut koema_comp = XHeadless::new();
    let folder = std::env::temp_dir().join(format!("koema-comp-x11-shot-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    koema_comp.state.screenshots.folder = Some(folder.clone());
    let mut wayland = koema_comp.open_app(300, 200);
    let mut effects = koema_comp::render::BackgroundEffects::default();
    let mut renderer = software_renderer();
    // Print
    koema_comp.chord(&[smithay::input::keyboard::Keycode::new(99 + 8)]);
    render(&mut koema_comp, &mut effects, &mut renderer);
    let file = std::fs::read_dir(folder.join("Capturas de tela"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let mut x11 = koema_comp.open_x11_app("X11", false);
    let pasted = x11_paste(&mut koema_comp, &mut x11, &mut wayland, "CLIPBOARD", "image/png");
    assert_eq!(pasted, std::fs::read(&file).unwrap());
    assert!(pasted.starts_with(PNG));
    let _ = std::fs::remove_dir_all(&folder);
}

// What was copied can still be pasted after the app it came from closes.

const TEXT_TYPES: Offers = &[
    (TEXT, "Olá, copiado".as_bytes()),
    ("text/plain", "Olá, copiado".as_bytes()),
    ("UTF8_STRING", "Olá, copiado".as_bytes()),
    ("image/png", PNG),
];

/// Waits until Koema Comp has read what `app`, which answers its requests meanwhile, copied.
fn wait_for_the_copy_to_be_read(koema_comp: &mut XHeadless, app: &mut App) {
    koema_comp.pump_until("Koema Comp to read the copy", |k| {
        read(app);
        k.state.clipboard_settled()
    });
}

/// An app that copies `offers` and closes, once Koema Comp has read them; a second app that opened
/// meanwhile, with a device already, is the one that pastes: it and its device.
fn copy_and_close(koema_comp: &mut XHeadless, offers: Offers) -> (App, Device) {
    let mut first = koema_comp.open_app(300, 200);
    let device = Device::new(koema_comp, &mut first, Selection::Clipboard);
    device.copy(koema_comp, &mut first, offers);
    wait_for_the_copy_to_be_read(koema_comp, &mut first);
    let mut second = koema_comp.open_app(300, 200);
    let device = Device::new(koema_comp, &mut second, Selection::Clipboard);
    drop(first);
    koema_comp.roundtrip(&mut second.client);
    (second, device)
}

#[test]
fn text_and_an_image_are_pasted_after_the_app_that_copied_closes() {
    let mut koema_comp = XHeadless::new();
    let (mut second, device) = copy_and_close(&mut koema_comp, TEXT_TYPES);
    let offered = device.wait_for_offer(&mut koema_comp, &mut second);
    for (mime, content) in TEXT_TYPES {
        assert!(offered.contains(&mime.to_string()), "{offered:?}");
        assert_eq!(device.paste(&mut koema_comp, &mut second, mime), *content);
    }
}

/// Six text types do not push the image out of what Koema Comp keeps.
#[test]
fn an_image_is_kept_when_the_source_offers_many_text_types() {
    const MANY: Offers = &[
        ("text/html", b"<b>x</b>"),
        ("text/uri-list", b"file:///x"),
        ("text/x-moz-url", b"x"),
        ("text/rtf", b"x"),
        ("text/plain;charset=utf-8", b"x"),
        ("text/plain", b"x"),
        ("image/jpeg", b"jpeg"),
        ("image/png", PNG),
    ];
    let mut koema_comp = XHeadless::new();
    let (mut second, device) = copy_and_close(&mut koema_comp, MANY);
    let offered = device.wait_for_offer(&mut koema_comp, &mut second);
    assert!(offered.contains(&"text/plain".to_string()), "{offered:?}");
    assert_eq!(device.paste(&mut koema_comp, &mut second, "image/png"), PNG);
}

#[test]
fn what_an_x11_app_copied_is_pasted_after_it_closes() {
    let mut koema_comp = XHeadless::new();
    let mut wayland = koema_comp.open_app(300, 200);
    let device = Device::new(&mut koema_comp, &mut wayland, Selection::Clipboard);
    let owner = X11Owner::start(
        &koema_comp.display(),
        "CLIPBOARD",
        &[("UTF8_STRING", FROM_X11), ("image/png", PNG)],
    );
    koema_comp.pump_until("Koema Comp to read the copy", |k| {
        read(&mut wayland);
        k.state.clipboard_settled() && k.state.clipboard_kept_types().len() == 2
    });
    drop(owner);
    // the X11 app is gone: Koema Comp offers the copy as its own, and the content stays the same
    koema_comp.pump_until("the copy to be Koema Comp's", |k| {
        read(&mut wayland);
        k.state.clipboard_kept_types().is_empty()
    });
    koema_comp.roundtrip(&mut wayland.client);
    device.wait_for_offer(&mut koema_comp, &mut wayland);
    assert_eq!(device.paste(&mut koema_comp, &mut wayland, TEXT), FROM_X11);
    assert_eq!(device.paste(&mut koema_comp, &mut wayland, "image/png"), PNG);
}

#[test]
fn what_a_password_manager_marks_as_secret_is_not_kept() {
    const SECRET: Offers = &[(TEXT, b"hunter2"), (HINT, b"secret")];
    let mut koema_comp = XHeadless::new();
    let (mut second, device) = copy_and_close(&mut koema_comp, SECRET);
    koema_comp.roundtrip(&mut second.client);
    assert_eq!(device.offered(), None);
}

#[test]
fn a_content_over_the_size_cap_is_not_kept_and_one_that_never_arrives_does_not_hold_koema_comp() {
    let big: &'static [u8] = Box::leak(vec![b'x'; 9 << 20].into_boxed_slice());
    let offers: Offers = Box::leak(Box::new([
        (TEXT, FROM_WAYLAND),
        ("image/png", big),
        (SILENT, b""),
    ]));
    let mut koema_comp = XHeadless::new();
    let mut first = koema_comp.open_app(300, 200);
    let device = Device::new(&mut koema_comp, &mut first, Selection::Clipboard);
    device.copy(&mut koema_comp, &mut first, offers);
    // Koema Comp keeps running while the silent one waits for its deadline
    let mut turns = 0;
    koema_comp.pump_until("Koema Comp to give up on what it will not keep", |k| {
        read(&mut first);
        turns += 1;
        k.state.clipboard_settled()
    });
    assert!(turns > 1);
    assert_eq!(koema_comp.state.clipboard_kept_types(), vec![TEXT.to_string()]);
}

#[test]
fn a_new_copy_replaces_what_was_kept_and_clearing_clears_it() {
    let mut koema_comp = XHeadless::new();
    let mut first = koema_comp.open_app(300, 200);
    let device = Device::new(&mut koema_comp, &mut first, Selection::Clipboard);
    for offers in [&[(TEXT, FROM_X11)][..], &[(TEXT, FROM_WAYLAND)]] {
        device.copy(&mut koema_comp, &mut first, offers);
        wait_for_the_copy_to_be_read(&mut koema_comp, &mut first);
    }
    let mut second = koema_comp.open_app(300, 200);
    let paste = Device::new(&mut koema_comp, &mut second, Selection::Clipboard);
    drop(first);
    paste.wait_for_offer(&mut koema_comp, &mut second);
    assert_eq!(paste.paste(&mut koema_comp, &mut second, TEXT), FROM_WAYLAND);

    // a third app copies and then clears: nothing is left when it closes
    let mut third = koema_comp.open_app(300, 200);
    let device = Device::new(&mut koema_comp, &mut third, Selection::Clipboard);
    device.copy(&mut koema_comp, &mut third, &[(TEXT, FROM_X11)]);
    wait_for_the_copy_to_be_read(&mut koema_comp, &mut third);
    device.clear(&mut koema_comp, &mut third);
    let mut fourth = koema_comp.open_app(300, 200);
    let last = Device::new(&mut koema_comp, &mut fourth, Selection::Clipboard);
    drop(third);
    koema_comp.roundtrip(&mut fourth.client);
    assert_eq!(last.offered(), None);
}

#[test]
fn the_primary_selection_is_not_kept() {
    let mut koema_comp = XHeadless::new();
    let mut first = koema_comp.open_app(300, 200);
    let device = Device::new(&mut koema_comp, &mut first, Selection::Primary);
    device.copy(&mut koema_comp, &mut first, &[(TEXT, FROM_X11)]);
    let mut second = koema_comp.open_app(300, 200);
    let paste = Device::new(&mut koema_comp, &mut second, Selection::Primary);
    drop(first);
    koema_comp.roundtrip(&mut second.client);
    assert_eq!(paste.offered(), None);
}
