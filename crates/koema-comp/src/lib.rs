// Portions derived from Smithay's smallvil example (MIT, Copyright (c) 2017 Victor Berger and Victoria Brekenfeld); see LICENSES/MIT-smithay.txt

//! Koema Comp, the KoemaOS Wayland compositor.

#![allow(irrefutable_let_patterns)]

pub mod animation;
pub mod arrangement;
pub mod blur;
mod clipboard;
pub mod config;
pub mod cursor;
pub mod direct;
pub mod devices;
pub mod effects;
pub mod explicit_sync;
mod ext_capture;
pub mod ext_workspace;
pub mod focus;
mod foreign_toplevel;
pub mod frame;
mod grabs;
mod handlers;
mod idle;
mod input;
pub mod journal;
mod keyboard;
mod koema_shell;
mod lock;
pub mod locker;
mod logind;
pub mod night_light;
mod on_top;
mod painel;
mod pointer_constraints;
pub mod pointer_focus;
pub mod query;
pub mod render;
pub mod scale;
pub mod screen_reader;
mod screen_reader_state;
mod screencopy;
mod screensaver;
pub mod recording;
pub mod screenshot;
pub mod shell;
mod shortcuts;
pub mod spawn;
mod state;
mod switcher;
mod thumbnail;
pub mod tiling;
pub mod tty;
pub mod window;
pub mod winit;
pub mod workspaces;
mod xwayland;

pub use input::{BTN_LEFT, BTN_RIGHT};
pub use shortcuts::Modifier;
pub use state::{ClientState, State, init_wayland_listener};

/// A translated `message` with `{error}` replaced by `error`.
pub(crate) fn failed(message: String, error: impl std::fmt::Display) -> String {
    message.replace("{error}", &error.to_string())
}
