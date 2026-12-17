//! The volume's real source: the default output of the PulseAudio protocol's server, which
//! PipeWire offers as pipewire-pulse (and, for the Painel's Som page, its outputs, inputs and
//! streams of sound: [`Source::mixer`]), through libpulse on the thread-default GLib main context,
//! with no thread. Every call is asynchronous, so a server that does not answer never holds up
//! the loop; a connection that fails or ends is made anew every second.
//!
//! The server is the caller's: the shell passes none (libpulse's own lookup), tests a private
//! one.

use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::Duration,
};

use libpulse_binding::{
    callbacks::ListResult,
    context::{
        Context, FlagSet, State,
        subscribe::{Facility, InterestMaskSet},
    },
    volume::{ChannelVolumes, Volume},
};
use libpulse_glib_binding::Mainloop;

use super::{App, Device, Mixer, Output, Recorder, Stream};

/// How long after a failed or ended connection the next one starts.
const RETRY: Duration = Duration::from_secs(1);

/// The default output of one server. Cloning gives the same source.
#[derive(Clone)]
pub struct Source(Rc<Inner>);

struct Inner {
    server: Option<String>,
    context: glib::MainContext,
    // before the main loop it runs on, so it is dropped first
    connection: RefCell<Option<Context>>,
    mainloop: Mainloop,
    /// Bumped by each connection and each failure: what an older one reports is dropped.
    generation: Cell<u64>,
    sink: RefCell<Option<Sink>>,
    changed: Box<dyn Fn(&Source)>,
    /// What the Som page lists, read only once [`Source::watch`] is called.
    raw: RefCell<Raw>,
    watcher: RefCell<Option<Watcher>>,
}

type Watcher = Rc<dyn Fn(&Source)>;

/// What the Som page lists as the server last told, with the volumes of each channel that the
/// setters scale (a volume change keeps the channels' balance).
#[derive(Default)]
struct Raw {
    outputs: Vec<(Device, ChannelVolumes)>,
    inputs: Vec<(Device, ChannelVolumes)>,
    apps: Vec<(App, ChannelVolumes)>,
    recorders: Vec<Recorder>,
    default_output: Option<String>,
    default_input: Option<String>,
    server: Option<bool>,
}

/// The default output as the server last told it.
struct Sink {
    name: String,
    volume: ChannelVolumes,
    muted: bool,
}

impl Source {
    /// Follows the default output of `server` (libpulse's address, "unix:/path"; `None` for
    /// libpulse's own lookup), calling `changed` each time [`Source::output`] changes.
    pub fn start(server: Option<&str>, changed: impl Fn(&Source) + 'static) -> Self {
        let context = glib::MainContext::ref_thread_default();
        let source = Self(Rc::new(Inner {
            server: server.map(str::to_owned),
            mainloop: Mainloop::new(Some(&mut context.clone())).expect("libpulse's GLib main loop"),
            context,
            connection: RefCell::default(),
            generation: Cell::new(0),
            sink: RefCell::default(),
            changed: Box::new(changed),
            raw: RefCell::default(),
            watcher: RefCell::default(),
        }));
        source.connect();
        source
    }

    /// The default output; `None` without a server or a real output.
    pub fn output(&self) -> Option<Output> {
        let sink = self.0.sink.borrow();
        let sink = sink.as_ref()?;
        let channels: Vec<u32> = sink.volume.get().iter().map(|volume| volume.0).collect();
        super::output(&sink.name, &channels, sink.muted)
    }

    /// Sets the default output's loudest channel to `percent`, the others in proportion.
    pub fn set_percent(&self, percent: u32) {
        self.change(|sink, context| {
            sink.volume.scale(Volume(super::volume(percent)));
            context
                .introspect()
                .set_sink_volume_by_name(&sink.name, &sink.volume, None);
        });
    }

    pub fn set_mute(&self, muted: bool) {
        self.change(|sink, context| {
            sink.muted = muted;
            context
                .introspect()
                .set_sink_mute_by_name(&sink.name, muted, None);
        });
    }

    /// What the Som page lists; empty without a server, and until [`Source::watch`] is called
    /// and the server answers. Outputs and inputs come in the server's order.
    pub fn mixer(&self) -> Mixer {
        let raw = self.0.raw.borrow();
        let marked = |list: &[(Device, ChannelVolumes)], default: &Option<String>| {
            (list.iter())
                .map(|(device, _)| Device {
                    default: default.as_deref() == Some(&device.name),
                    ..device.clone()
                })
                .collect()
        };
        Mixer {
            server: raw.server,
            outputs: marked(&raw.outputs, &raw.default_output),
            inputs: marked(&raw.inputs, &raw.default_input),
            apps: raw.apps.iter().map(|(app, _)| app.clone()).collect(),
            recorders: raw.recorders.clone(),
        }
    }

    /// Calls `changed` each time [`Source::mixer`] changes, and starts reading what it lists
    /// (the default output alone, for the Ilha, needs none of that). One watcher: a second
    /// call replaces the first.
    pub fn watch(&self, changed: impl Fn(&Source) + 'static) {
        *self.0.watcher.borrow_mut() = Some(Rc::new(changed));
        let ready = (self.0.connection.borrow().as_ref()).is_some_and(|c| c.get_state() == State::Ready);
        if ready {
            self.refresh(self.0.generation.get(), None);
        }
    }

    /// Makes the output `name` the server's default.
    pub fn set_default_output(&self, name: &str) {
        self.alter(|raw, context| {
            raw.default_output = Some(name.to_owned());
            context.set_default_sink(name, |_| {});
        });
    }

    /// Makes the input `name` the server's default.
    pub fn set_default_input(&self, name: &str) {
        self.alter(|raw, context| {
            raw.default_input = Some(name.to_owned());
            context.set_default_source(name, |_| {});
        });
    }

    /// Sets the loudest channel of the output `name` to `percent`, the others in proportion.
    pub fn set_output_percent(&self, name: &str, percent: u32) {
        self.alter(|raw, context| {
            if let Some(volume) = scaled(&mut raw.outputs, |d| d.name == name, percent) {
                context.introspect().set_sink_volume_by_name(name, &volume, None);
            }
        });
    }

    pub fn set_output_mute(&self, name: &str, muted: bool) {
        self.alter(|raw, context| {
            if let Some((device, _)) = (raw.outputs.iter_mut()).find(|(d, _)| d.name == name) {
                device.muted = muted;
                context.introspect().set_sink_mute_by_name(name, muted, None);
            }
        });
    }

    /// Sets the loudest channel of the input `name` to `percent`, the others in proportion.
    pub fn set_input_percent(&self, name: &str, percent: u32) {
        self.alter(|raw, context| {
            if let Some(volume) = scaled(&mut raw.inputs, |d| d.name == name, percent) {
                context
                    .introspect()
                    .set_source_volume_by_name(name, &volume, None);
            }
        });
    }

    pub fn set_input_mute(&self, name: &str, muted: bool) {
        self.alter(|raw, context| {
            if let Some((device, _)) = (raw.inputs.iter_mut()).find(|(d, _)| d.name == name) {
                device.muted = muted;
                context.introspect().set_source_mute_by_name(name, muted, None);
            }
        });
    }

    /// Sets the loudest channel of the stream `index` to `percent`, the others in proportion;
    /// nothing for a stream whose volume is not [`App::adjustable`], or that has ended.
    pub fn set_app_percent(&self, index: u32, percent: u32) {
        self.alter(|raw, context| {
            let found = |app: &App| app.index == index && app.adjustable;
            if let Some(volume) = scaled_app(&mut raw.apps, found, percent) {
                context.introspect().set_sink_input_volume(index, &volume, None);
            }
        });
    }

    pub fn set_app_mute(&self, index: u32, muted: bool) {
        self.alter(|raw, context| {
            if let Some((app, _)) = (raw.apps.iter_mut()).find(|(app, _)| app.index == index) {
                app.muted = muted;
                context.introspect().set_sink_input_mute(index, muted, None);
            }
        });
    }

    /// Asks the server for a change of what the page lists, kept at once like [`Source::change`].
    fn alter(&self, change: impl FnOnce(&mut Raw, &mut Context)) {
        let before = self.mixer();
        {
            let mut connection = self.0.connection.borrow_mut();
            let Some(context) = connection.as_mut() else {
                return;
            };
            change(&mut self.0.raw.borrow_mut(), context);
        }
        self.notify_if_changed(&before);
    }

    fn notify_if_changed(&self, before: &Mixer) {
        if self.mixer() == *before {
            return;
        }
        let watcher = self.0.watcher.borrow().clone();
        if let Some(watcher) = watcher {
            watcher(self);
        }
    }

    /// Edits what the page lists, for an answer of the server to the connection `generation`.
    fn edit_if_current(&self, generation: u64, edit: impl FnOnce(&mut Raw)) {
        if generation != self.0.generation.get() {
            return;
        }
        let before = self.mixer();
        edit(&mut self.0.raw.borrow_mut());
        self.notify_if_changed(&before);
    }

    /// Reads again what a change of `facility` (everything for `None`) may have changed, once
    /// someone watches.
    fn refresh(&self, generation: u64, facility: Option<Facility>) {
        if self.0.watcher.borrow().is_none() {
            return;
        }
        let connection = self.0.connection.borrow();
        let Some(context) = connection.as_ref() else {
            return;
        };
        let all = facility.is_none();
        let introspect = context.introspect();
        if all || facility == Some(Facility::Sink) {
            let (weak, mut items) = (Rc::downgrade(&self.0), Vec::new());
            introspect.get_sink_info_list(move |result| match result {
                ListResult::Item(sink) => {
                    let name = sink.name.as_deref().unwrap_or_default();
                    let device = super::device(
                        name,
                        sink.description.as_deref(),
                        &channels(&sink.volume),
                        sink.mute,
                        false,
                    )
                    .map(|device| {
                        let port = sink
                            .active_port
                            .as_ref()
                            .and_then(|port| port.description.as_deref());
                        device.found_at(port, card(&sink.proplist).as_deref())
                    });
                    items.extend(device.map(|device| (device, sink.volume)));
                }
                ListResult::End => {
                    if let Some(source) = upgrade(&weak) {
                        source.edit_if_current(generation, |raw| raw.outputs = std::mem::take(&mut items));
                    }
                }
                ListResult::Error => {}
            });
        }
        if all || facility == Some(Facility::Source) {
            let (weak, mut items) = (Rc::downgrade(&self.0), Vec::new());
            introspect.get_source_info_list(move |result| match result {
                ListResult::Item(input) => {
                    let name = input.name.as_deref().unwrap_or_default();
                    let monitor = input.monitor_of_sink.is_some();
                    let device = super::device(
                        name,
                        input.description.as_deref(),
                        &channels(&input.volume),
                        input.mute,
                        monitor,
                    )
                    .map(|device| {
                        let port = input
                            .active_port
                            .as_ref()
                            .and_then(|port| port.description.as_deref());
                        device.found_at(port, card(&input.proplist).as_deref())
                    });
                    items.extend(device.map(|device| (device, input.volume)));
                }
                ListResult::End => {
                    if let Some(source) = upgrade(&weak) {
                        source.edit_if_current(generation, |raw| raw.inputs = std::mem::take(&mut items));
                    }
                }
                ListResult::Error => {}
            });
        }
        if all || facility == Some(Facility::SinkInput) {
            let (weak, mut items) = (Rc::downgrade(&self.0), Vec::new());
            introspect.get_sink_input_info_list(move |result| match result {
                // a short sound of an event (a notification's) would only flash a row
                ListResult::Item(input)
                    if input.proplist.get_str("media.role").as_deref() == Some("event") => {}
                ListResult::Item(input) => {
                    let get = |key| input.proplist.get_str(key);
                    let (name, media, icon) = (
                        get("application.name"),
                        get("media.name"),
                        get("application.icon_name"),
                    );
                    let stream = Stream {
                        name: name.as_deref(),
                        media_name: media.as_deref(),
                        icon_name: icon.as_deref(),
                        has_volume: input.has_volume,
                        volume_writable: input.volume_writable,
                    };
                    items.push((
                        super::app(input.index, stream, &channels(&input.volume), input.mute),
                        input.volume,
                    ));
                }
                ListResult::End => {
                    if let Some(source) = upgrade(&weak) {
                        source.edit_if_current(generation, |raw| raw.apps = std::mem::take(&mut items));
                    }
                }
                ListResult::Error => {}
            });
        }
        if all || facility == Some(Facility::SourceOutput) {
            let (weak, mut items) = (Rc::downgrade(&self.0), Vec::new());
            introspect.get_source_output_info_list(move |result| match result {
                ListResult::Item(output) => {
                    let get = |key| output.proplist.get_str(key);
                    let (name, media, icon) = (
                        get("application.name"),
                        get("media.name"),
                        // a program of PipeWire's own writes the icon's key with a hyphen
                        get("application.icon_name").or_else(|| get("application.icon-name")),
                    );
                    let stream = Stream {
                        name: name.as_deref(),
                        media_name: media.as_deref(),
                        icon_name: icon.as_deref(),
                        ..Stream::default()
                    };
                    let monitor = super::listens_to_a_monitor(
                        get("stream.capture.sink").as_deref(),
                        get("stream.monitor").as_deref(),
                    );
                    items.push(super::recorder(output.index, stream, output.corked, monitor));
                }
                ListResult::End => {
                    if let Some(source) = upgrade(&weak) {
                        source.edit_if_current(generation, |raw| raw.recorders = std::mem::take(&mut items));
                    }
                }
                ListResult::Error => {}
            });
        }
        if all || facility == Some(Facility::Server) {
            let weak = Rc::downgrade(&self.0);
            introspect.get_server_info(move |info| {
                let names = (
                    info.default_sink_name.as_deref().map(str::to_owned),
                    info.default_source_name.as_deref().map(str::to_owned),
                );
                if let Some(source) = upgrade(&weak) {
                    source.edit_if_current(generation, |raw| (raw.default_output, raw.default_input) = names);
                }
            });
        }
    }

    /// Asks the server for a change, kept at once so that the next wheel step starts from it.
    fn change(&self, change: impl FnOnce(&mut Sink, &Context)) {
        {
            let connection = self.0.connection.borrow();
            let mut sink = self.0.sink.borrow_mut();
            let (Some(context), Some(sink)) = (connection.as_ref(), sink.as_mut()) else {
                return;
            };
            change(sink, context);
        }
        (self.0.changed)(self);
    }

    fn connect(&self) {
        let generation = self.0.generation.get() + 1;
        self.0.generation.set(generation);
        let Some(mut context) = Context::new(&self.0.mainloop, "Koema Shell") else {
            return self.failed(generation);
        };
        let weak = Rc::downgrade(&self.0);
        // libpulse calls this inside connect() too, and twice for one failure: on the next turn
        // of the loop, once per generation
        context.set_state_callback(Some(Box::new(move || {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            let weak = weak.clone();
            inner.context.spawn_local(async move {
                if let Some(source) = upgrade(&weak) {
                    source.state_changed(generation);
                }
            });
        })));
        let connected = context.connect(self.0.server.as_deref(), FlagSet::NOAUTOSPAWN, None);
        *self.0.connection.borrow_mut() = Some(context);
        if connected.is_err() {
            self.failed(generation);
        }
    }

    fn state_changed(&self, generation: u64) {
        if generation != self.0.generation.get() {
            return;
        }
        let state = (self.0.connection.borrow().as_ref()).map_or(State::Failed, Context::get_state);
        match state {
            State::Ready => {
                let weak = Rc::downgrade(&self.0);
                let mut connection = self.0.connection.borrow_mut();
                let context = connection.as_mut().unwrap();
                // a change of default output comes only as the server's
                context.set_subscribe_callback(Some(Box::new(move |facility, _, _| {
                    if let Some(source) = upgrade(&weak) {
                        if matches!(facility, Some(Facility::Sink | Facility::Server)) {
                            source.read(generation);
                        }
                        source.refresh(generation, facility);
                    }
                })));
                let mask = InterestMaskSet::SINK
                    | InterestMaskSet::SOURCE
                    | InterestMaskSet::SINK_INPUT
                    | InterestMaskSet::SOURCE_OUTPUT
                    | InterestMaskSet::SERVER;
                context.subscribe(mask, |_| {});
                drop(connection);
                self.edit_if_current(generation, |raw| raw.server = Some(true));
                self.read(generation);
                self.refresh(generation, None);
            }
            State::Failed | State::Terminated => self.failed(generation),
            _ => {}
        }
    }

    /// No output until the next connection, a second from now.
    fn failed(&self, generation: u64) {
        if generation != self.0.generation.get() {
            return;
        }
        self.0.generation.set(generation + 1);
        self.show(None);
        self.edit_if_current(generation + 1, |raw| {
            *raw = Raw {
                server: Some(false),
                ..Raw::default()
            }
        });
        let weak = Rc::downgrade(&self.0);
        self.0.context.spawn_local(async move {
            glib::timeout_future(RETRY).await;
            if let Some(source) = upgrade(&weak) {
                source.connect();
            }
        });
    }

    /// Reads the default output anew: its name from the server, then the sink by that name,
    /// never by an index, which a restarted server changes.
    fn read(&self, generation: u64) {
        let connection = self.0.connection.borrow();
        let Some(context) = connection.as_ref() else {
            return;
        };
        let weak = Rc::downgrade(&self.0);
        context.introspect().get_server_info(move |info| {
            let Some(source) = upgrade(&weak) else {
                return;
            };
            let Some(name) = info.default_sink_name.as_deref().map(str::to_owned) else {
                return source.shown_if_current(generation, None);
            };
            let connection = source.0.connection.borrow();
            let Some(context) = connection.as_ref() else {
                return;
            };
            let weak = Rc::downgrade(&source.0);
            context
                .introspect()
                .get_sink_info_by_name(&name.clone(), move |result| {
                    let Some(source) = upgrade(&weak) else {
                        return;
                    };
                    match result {
                        ListResult::Item(sink) => source.shown_if_current(
                            generation,
                            Some(Sink {
                                name: name.clone(),
                                volume: sink.volume,
                                muted: sink.mute,
                            }),
                        ),
                        // the server's name for a default output it does not have
                        ListResult::Error => source.shown_if_current(generation, None),
                        ListResult::End => {}
                    }
                });
        });
    }

    fn shown_if_current(&self, generation: u64, sink: Option<Sink>) {
        if generation == self.0.generation.get() {
            self.show(sink);
        }
    }

    fn show(&self, sink: Option<Sink>) {
        let before = self.output();
        *self.0.sink.borrow_mut() = sink;
        if self.output() != before {
            (self.0.changed)(self);
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(context) = self.connection.get_mut() {
            context.set_state_callback(None);
            context.disconnect();
        }
    }
}

fn channels(volume: &ChannelVolumes) -> Vec<u32> {
    volume.get().iter().map(|volume| volume.0).collect()
}

/// The name of the sound card a device belongs to, when its properties say.
fn card(properties: &libpulse_binding::proplist::Proplist) -> Option<String> {
    ["alsa.card_name", "device.product.name"]
        .iter()
        .find_map(|key| properties.get_str(key))
}

/// The volume of the device the test finds, scaled so its loudest channel is `percent`, and its
/// percent shown so; `None` when there is none, or the server gave it no channels.
fn scaled(
    list: &mut [(Device, ChannelVolumes)],
    found: impl Fn(&Device) -> bool,
    percent: u32,
) -> Option<ChannelVolumes> {
    let (device, volume) = list.iter_mut().find(|(device, _)| found(device))?;
    scale(volume, percent)?;
    device.percent = super::percent(volume.max().0);
    Some(*volume)
}

fn scaled_app(
    list: &mut [(App, ChannelVolumes)],
    found: impl Fn(&App) -> bool,
    percent: u32,
) -> Option<ChannelVolumes> {
    let (app, volume) = list.iter_mut().find(|(app, _)| found(app))?;
    scale(volume, percent)?;
    app.percent = super::percent(volume.max().0);
    Some(*volume)
}

fn scale(volume: &mut ChannelVolumes, percent: u32) -> Option<()> {
    (volume.len() > 0).then(|| volume.scale(Volume(super::volume(percent))))?;
    Some(())
}

fn upgrade(weak: &Weak<Inner>) -> Option<Source> {
    weak.upgrade().map(Source)
}
