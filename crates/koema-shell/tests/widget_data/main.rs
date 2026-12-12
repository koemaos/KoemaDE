//! "Dados dos widgets": simulated data sources go in, what each part of the Barra de Tarefas
//! and of the Ilha would show comes out. No window, graphical session or D-Bus: only the models
//! in the library.
//!
//! One module per widget, next to this file, all in this one test binary.

mod accounts;
mod apps;
mod bluetooth;
mod brightness;
mod brightness_ddc;
mod clock;
mod error_strip;
mod island;
mod keyboard_and_monitors;
mod keyboard_layout;
mod media;
mod network;
mod notifications;
mod panel;
mod polkit;
mod power;
mod power_menu;
mod start_menu;
mod tiling;
mod timedate;
mod tray;
mod tray_menu;
mod updates;
mod volume;
mod wallpaper;
mod window_title;
mod workspaces;
