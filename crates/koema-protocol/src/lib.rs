//! The Koema protocol, Koema Comp's own Wayland protocol, and its generated bindings.
//!
//! `protocol/koema-effects-v1.xml`: background effects (Efeitos de Fundo) drawn by the
//! compositor behind a region of a client's surface.
//!
//!
//! `protocol/koema-shell-v1.xml`: what the compositor tells the desktop shell, such as the Área
//! de Trabalho of each window. It refers to the objects of `wlr-foreign-toplevel-management`
//! and `ext-workspace`, imported from `wayland-protocols-wlr` and `wayland-protocols` as
//! `wayland-protocols-wlr` imports `xdg_popup` for layer-shell.

#![allow(dead_code, non_camel_case_types, unused_unsafe, unused_variables)]
#![allow(non_upper_case_globals, non_snake_case, unused_imports)]
#![allow(missing_docs, clippy::all)]

#[cfg(feature = "client")]
pub mod client {
    use wayland_client;
    use wayland_client::protocol::*;

    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocol/koema-effects-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("protocol/koema-effects-v1.xml");

    // each XML in its own module: the generated interfaces of two XMLs clash in one
    pub use self::shell::{koema_shell_v1, koema_toplevel_capture_v1};
    pub mod shell {
        use wayland_client;
        use wayland_client::protocol::*;
        use wayland_protocols::ext::workspace::v1::client::*;
        use wayland_protocols_wlr::foreign_toplevel::v1::client::*;

        pub mod __interfaces {
            use wayland_client::protocol::__interfaces::*;
            use wayland_protocols::ext::workspace::v1::client::__interfaces::*;
            use wayland_protocols_wlr::foreign_toplevel::v1::client::__interfaces::*;
            wayland_scanner::generate_interfaces!("protocol/koema-shell-v1.xml");
        }
        use self::__interfaces::*;

        wayland_scanner::generate_client_code!("protocol/koema-shell-v1.xml");
    }
}

#[cfg(feature = "server")]
pub mod server {
    use wayland_server;
    use wayland_server::protocol::*;

    pub mod __interfaces {
        use wayland_server::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocol/koema-effects-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_server_code!("protocol/koema-effects-v1.xml");

    pub use self::shell::{koema_shell_v1, koema_toplevel_capture_v1};
    pub mod shell {
        use wayland_protocols::ext::workspace::v1::server::*;
        use wayland_protocols_wlr::foreign_toplevel::v1::server::*;
        use wayland_server;
        use wayland_server::protocol::*;

        pub mod __interfaces {
            use wayland_protocols::ext::workspace::v1::server::__interfaces::*;
            use wayland_protocols_wlr::foreign_toplevel::v1::server::__interfaces::*;
            use wayland_server::protocol::__interfaces::*;
            wayland_scanner::generate_interfaces!("protocol/koema-shell-v1.xml");
        }
        use self::__interfaces::*;

        wayland_scanner::generate_server_code!("protocol/koema-shell-v1.xml");
    }
}

// The scanner macros read the XML files themselves, which Cargo does not see: including them
// here makes an edited protocol rebuild this crate instead of leaving stale generated code.
const _: &str = include_str!("../protocol/koema-effects-v1.xml");
const _: &str = include_str!("../protocol/koema-shell-v1.xml");
