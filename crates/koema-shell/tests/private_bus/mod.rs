//! A private D-Bus bus for tests: a `dbus-daemon` with its own configuration, with no service
//! activation (nothing real is ever started) and no tie to the session of whoever runs the
//! tests. Every party connects to its address explicitly.

use std::{
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Stdio},
};

use glib::variant::ToVariant;

/// A private bus, gone when this is dropped.
pub struct Bus {
    daemon: Child,
    pub address: String,
    /// The folder of the socket of [`Bus::start`], deleted with the bus.
    socket_dir: Option<PathBuf>,
}

impl Bus {
    /// `name`: this bus's folder in Cargo's test directory, one per test.
    pub fn start(name: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("bus-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // the socket goes to a short folder of its own: a socket path holds 107 bytes, and Cargo's
        // test directory can be deeper than that
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let number = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let socket_dir = std::env::temp_dir().join(format!("kb-{}-{number}", std::process::id()));
        let _ = std::fs::remove_dir_all(&socket_dir);
        std::fs::create_dir_all(&socket_dir).unwrap();
        let mut bus = Self::listening(&dir, "dir", &socket_dir);
        bus.socket_dir = Some(socket_dir);
        bus
    }

    /// The system bus of the shell started in `runtime_dir`, at [`system_address`]: a bus like
    /// any other, which the shell takes for the machine's.
    #[allow(dead_code)] // not every test binary has a system service
    pub fn system(runtime_dir: &std::path::Path) -> Self {
        let dir = runtime_dir.join("system-bus-files");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = runtime_dir.join("system-bus");
        let _ = std::fs::remove_file(&socket);
        Self::listening(&dir, "path", &socket)
    }

    /// The session bus of the Painel started in `runtime_dir`, at the address it is given: the
    /// one place its session bus can be, so a test that needs one starts this.
    #[allow(dead_code)] // not every test binary has a Painel
    pub fn session(runtime_dir: &std::path::Path) -> Self {
        let dir = runtime_dir.join("session-bus-files");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let socket = runtime_dir.join("no-bus");
        let _ = std::fs::remove_file(&socket);
        Self::listening(&dir, "path", &socket)
    }

    /// A bus with its files in `dir`, listening at `unix:<kind>=<at>`.
    fn listening(dir: &std::path::Path, kind: &str, at: &std::path::Path) -> Self {
        let config = dir.join("bus.conf");
        // the socket in this folder, removed with it on the next run; an address escapes every
        // byte but these, which also keeps the XML well formed
        let escaped: String = at
            .to_str()
            .unwrap()
            .bytes()
            .map(|byte| match byte {
                b'-' | b'_' | b'/' | b'.' | b'*' | b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' => {
                    char::from(byte).to_string()
                }
                _ => format!("%{byte:02x}"),
            })
            .collect();
        std::fs::write(
            &config,
            format!(
                r#"<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:{kind}={escaped}</listen>
  <auth>EXTERNAL</auth>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>"#
            ),
        )
        .unwrap();
        let mut daemon = Command::new("dbus-daemon")
            .arg("--nofork")
            .arg("--print-address=1")
            .arg(format!("--config-file={}", config.display()))
            .env("HOME", dir)
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon is installed");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Self {
            daemon,
            address: address.trim().to_owned(),
            socket_dir: None,
        }
    }

    pub fn connect(&self) -> gio::DBusConnection {
        gio::DBusConnection::for_address_sync(
            &self.address,
            gio::DBusConnectionFlags::AUTHENTICATION_CLIENT
                | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION,
            None,
            None::<&gio::Cancellable>,
        )
        .unwrap()
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
        if let Some(dir) = &self.socket_dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Where the shell started in `runtime_dir` looks for the system bus: nothing is there unless the
/// test started [`Bus::system`].
#[allow(dead_code)]
pub fn system_address(runtime_dir: &std::path::Path) -> String {
    format!("unix:path={}", runtime_dir.join("system-bus").display())
}

/// The unique name of whoever owns `name` now, if anyone.
pub fn owner(probe: &gio::DBusConnection, name: &str) -> Option<String> {
    probe
        .call_sync(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "GetNameOwner",
            Some(&(name,).to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            1000,
            None::<&gio::Cancellable>,
        )
        .ok()
        .and_then(|reply| reply.get::<(String,)>())
        .map(|(owner,)| owner)
}
