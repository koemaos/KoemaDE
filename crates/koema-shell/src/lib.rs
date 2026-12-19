//! The Koema Shell's models, without GTK on screen: what the interface in `main.rs` shows comes
//! from here. They need no display, no graphical session and no D-Bus, so the tests in `tests/`
//! reach them directly.
//!
//! Each widget of the Barra de Tarefas is three pieces:
//! - a model here, one module per widget, that turns what its data source reports into what the
//!   widget shows: plain data in (a narrow trait or input type, one per source), plain data out;
//! - the real data source (the system clock, the window list protocol, D-Bus...) and the GTK
//!   view, a thin layer in the binary under `src/bar/`, which feeds the model and shows its output;
//!   Koema Comp's protocols are one source for the whole binary, `src/koema_comp.rs`, on GTK's
//!   connection;
//! - the "Dados dos widgets" tests, `tests/widget_data/<widget>.rs`, which feed the model a
//!   simulated source instead.
//!
//! [`clock`] is the first one; [`apps`], the pinned and open apps, the second, narrowed to the visible Área
//! de Trabalho by [`workspaces`]. [`panel`] is what every Painel does, whichever widget opens it;
//! [`start_menu`], what the Menu Iniciar shows and where it goes; [`error_strip`], the faixa de erros above the bar;
//! [`keyboard_and_monitors`], what Koema Comp tells of the keyboard's layouts and each monitor's serial;
//! [`island`], which bars of the Ilha go on a monitor and when they are made anew;
//! [`window_title`], the Ilha's title of the active window.
//! [`keyboard_layout`] is what the Ilha's Widget of the keyboard layout shows and switches to.
//! [`media`] is which player the Ilha's media Widget shows and what its buttons ask.
//! [`volume`] is what the Ilha's volume Widget shows and what its wheel and click ask for.
//!
//! [`zones`] is the one view here: the zones of the bar and of the Ilha, and the Ilha's Widgets
//! from data already read, which the Painel de Configurações' previews share.
//!
//! One real source lives here instead, beside its model: the tray's D-Bus source,
//! [`tray::dbus`], so that `tests/tray_dbus.rs` can run it against fake apps on a private bus;
//! the media Widget's, [`media::dbus`], is there for `tests/media_dbus.rs` the same way.
//! It speaks only to the bus it is given; the models and the "Dados dos widgets" tests still need
//! no D-Bus. The volume's sound server source, [`volume::pulse`], lives here too, so that
//! `tests/volume_pulse.rs` can run it against a private sound server.
//!
//! [`bluetooth`] is what the Ajustes rápidos and the Ilha show of the Bluetooth; its source,
//! [`bluetooth::dbus`], is the first on the system bus, through [`system_objects`], the copy of
//! the objects a system service lists. `tests/bluetooth_dbus.rs` runs it against a fake BlueZ.
//! [`network`] is the same for the Wi-Fi and the cable, with [`network::dbus`] against a fake
//! NetworkManager in `tests/network_dbus.rs`. [`updates`] is the Painel's Atualizações page's
//! model, with [`updates::dbus`] against a fake PackageKit in `tests/updates_dbus.rs`.
//! [`timedate`] is the Data e hora page's, with [`timedate::dbus`] against a fake `timedated` in
//! `tests/timedate_dbus.rs`.

pub mod accessibility;
pub mod accounts;
pub mod apps;
pub mod bluetooth;
pub mod boottime;
pub mod brightness;
pub mod calendar;
pub mod clock;
pub mod disks;
pub mod error_strip;
pub mod exclusive;
pub mod events;
pub mod island;
pub mod keyboard_and_monitors;
pub mod keyboard_layout;
pub mod layout_picker;
pub mod loja_index;
pub mod media;
pub mod network;
pub mod notifications;
pub mod osd;
pub mod panel;
pub mod pinned;
pub mod polkit;
pub mod power;
pub mod power_menu;
pub mod printers;
pub mod privacy;
pub mod start_menu;
pub mod system_objects;
pub mod theme;
pub mod tiling;
pub mod tiling_words;
pub mod timedate;
pub mod timer;
pub mod tray;
pub mod updates;
pub mod usage;
pub mod volume;
pub mod wallpaper;
pub mod weather;
pub mod window_title;
pub mod workspaces;
pub mod zones;
