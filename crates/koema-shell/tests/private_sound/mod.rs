//! A private sound server for tests: PipeWire with null sinks only, and pipewire-pulse, its
//! PulseAudio server, in a folder of its own. No session manager (WirePlumber would find the
//! real sound cards and restore their volumes), no D-Bus, none of the user's configuration, and
//! the children get only the environment set here. Every party connects to its address
//! explicitly: nothing here ever reaches the user's sound. Without PipeWire's programs, or when
//! the server cannot start, [`Sound::start`] says why and the test is skipped.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    io::Write,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// What the server and the tests run.
const PROGRAMS: [&str; 5] = ["pipewire", "pipewire-pulse", "pw-metadata", "pactl", "pacat"];

/// A private sound server, gone when this is dropped.
pub struct Sound {
    name: String,
    dir: PathBuf,
    pipewire: Child,
    pulse: Option<Child>,
    /// The programs [`Sound::play`] started.
    players: Vec<Child>,
    /// Its libpulse address, "unix:/path".
    pub address: String,
}

/// A device given as "name", as "name|Description with spaces" or as "name|Description|Card": the
/// description the server lists for it, the name when it has none, and the name of the sound card
/// it says it belongs to, when it has one.
fn described(entry: &str) -> (&str, &str, Option<&str>) {
    let mut parts = entry.splitn(3, '|');
    let name = parts.next().unwrap_or(entry);
    (name, parts.next().unwrap_or(name), parts.next())
}

/// The node's `alsa.card_name` property, in the configuration's words.
fn card_property(card: Option<&str>) -> String {
    card.map_or_else(String::new, |card| format!(" alsa.card_name = \"{card}\""))
}

/// The libpulse address of the private server named `name`, started or not. Its folder is
/// short, in the system's temporary one: a socket's path has at most 107 bytes, and libpulse
/// splits an address at its spaces.
pub fn address(name: &str) -> String {
    format!("unix:{}", dir(name).join("pulse/native").display())
}

fn dir(name: &str) -> PathBuf {
    // one per checkout, so two running their tests at once never share it
    let mut checkout = DefaultHasher::new();
    env!("CARGO_TARGET_TMPDIR").hash(&mut checkout);
    let dir = std::env::temp_dir().join(format!("koema-sound-{:08x}-{name}", checkout.finish() as u32));
    assert!(!dir.to_str().unwrap().contains(char::is_whitespace), "{dir:?}");
    dir
}

impl Sound {
    /// Starts the server named `name` with a null sink for each of `sinks`, the first the
    /// default; `None`, saying why, when it cannot. A sink or a source is its name, or its name
    /// and the description it lists, or those and the card it says it is of, apart by "|".
    pub fn start(name: &str, sinks: &[&str]) -> Option<Self> {
        Self::start_with_microphones(name, sinks, &[])
    }

    /// Like [`Sound::start`], and a fake microphone (a null source) for each of `sources`.
    pub fn start_with_microphones(name: &str, sinks: &[&str], sources: &[&str]) -> Option<Self> {
        if let Some(missing) = PROGRAMS.iter().find(|program| !installed(program)) {
            return skipped(&format!(
                "{missing} is not installed, so no private sound server can start"
            ));
        }
        let dir = dir(name);
        let _ = std::fs::remove_dir_all(&dir);
        for folder in ["", "conf", "pulse", "home"] {
            std::fs::DirBuilder::new()
                .mode(0o700)
                .create(dir.join(folder))
                .unwrap();
        }
        let nodes: String = (sinks.iter().enumerate())
            .map(|(place, sink)| {
                let (sink, description, card) = described(sink);
                let card = card_property(card);
                format!(
                    "  {{ factory = adapter args = {{ factory.name = support.null-audio-sink \
                     node.name = {sink} node.description = \"{description}\"{card} media.class = Audio/Sink \
                     audio.position = [ FL FR ] priority.session = {} }} }}\n",
                    1000 - place
                )
            })
            .chain(sources.iter().map(|source| {
                let (source, description, card) = described(source);
                let card = card_property(card);
                format!(
                    "  {{ factory = adapter args = {{ factory.name = support.null-audio-sink \
                     node.name = {source} node.description = \"{description}\"{card} media.class = Audio/Source/Virtual \
                     audio.position = [ FL FR ] }} }}\n"
                )
            }))
            .collect();
        let libs = "context.spa-libs = { support.* = support/libspa-support \
                    audio.convert.* = audioconvert/libspa-audioconvert }\n";
        let conf = dir.join("conf");
        std::fs::write(
            conf.join("pipewire.conf"),
            format!(
                "context.properties = {{ core.daemon = true core.name = pipewire-0 support.dbus = false }}\n{libs}\
                 context.modules = [\n  {{ name = libpipewire-module-protocol-native }}\n  \
                 {{ name = libpipewire-module-access }}\n  {{ name = libpipewire-module-metadata }}\n  \
                 {{ name = libpipewire-module-client-node }}\n  {{ name = libpipewire-module-adapter }}\n]\n\
                 context.objects = [\n  {{ factory = metadata args = {{ metadata.name = default }} }}\n{nodes}]\n"
            ),
        )
        .unwrap();
        std::fs::write(
            conf.join("pipewire-pulse.conf"),
            format!(
                "context.properties = {{ support.dbus = false }}\n{libs}\
                 context.modules = [\n  {{ name = libpipewire-module-protocol-native }}\n  \
                 {{ name = libpipewire-module-client-node }}\n  {{ name = libpipewire-module-adapter }}\n  \
                 {{ name = libpipewire-module-metadata }}\n  {{ name = libpipewire-module-protocol-pulse }}\n]\n\
                 pulse.properties = {{ server.address = [ \"{}\" ] }}\n",
                address(name)
            ),
        )
        .unwrap();
        // what pw-metadata reads
        std::fs::write(
            conf.join("client.conf"),
            "context.modules = [ { name = libpipewire-module-protocol-native } \
             { name = libpipewire-module-metadata } ]\n",
        )
        .unwrap();
        let mut sound = Self {
            pipewire: command(&dir, name, "pipewire")
                .args(["-c", "pipewire.conf"])
                .spawn()
                .unwrap(),
            name: name.to_owned(),
            dir,
            pulse: None,
            players: Vec::new(),
            address: address(name),
        };
        if !sound.came_up("pipewire-0") || !sound.start_pulse() {
            return skipped("the private sound server did not start (its errors are above)");
        }
        // never anything but the sinks made here
        let listed = sound.pactl(&["list", "short", "sinks"]);
        let listed: Vec<_> = (listed.lines())
            .filter_map(|line| line.split('\t').nth(1))
            .collect();
        fn names<'a>(list: &[&'a str]) -> Vec<&'a str> {
            list.iter().map(|entry| described(entry).0).collect()
        }
        assert_eq!(listed, names(sinks), "the private server's sinks");
        let listed = sound.pactl(&["list", "short", "sources"]);
        let listed: Vec<_> = (listed.lines())
            .filter_map(|line| line.split('\t').nth(1))
            .filter(|source| !source.ends_with(".monitor"))
            .collect();
        assert_eq!(listed, names(sources), "the private server's sources");
        Some(sound)
    }

    /// Starts pipewire-pulse again after [`Sound::stop_pulse`]; whether it came up.
    pub fn start_pulse(&mut self) -> bool {
        self.pulse = Some(
            command(&self.dir, &self.name, "pipewire-pulse")
                .args(["-c", "pipewire-pulse.conf"])
                .spawn()
                .unwrap(),
        );
        self.came_up("pulse/native")
    }

    /// Kills pipewire-pulse, as a crash would; the sinks stay in PipeWire.
    pub fn stop_pulse(&mut self) {
        if let Some(mut pulse) = self.pulse.take() {
            let _ = pulse.kill();
            let _ = pulse.wait();
        }
        for file in ["pulse/native", "pulse/pid"] {
            let _ = std::fs::remove_file(self.dir.join(file));
        }
    }

    /// `pactl`'s output, which must succeed.
    pub fn pactl(&self, args: &[&str]) -> String {
        let output = command(&self.dir, &self.name, "pactl")
            .args(args)
            .stdout(Stdio::piped())
            .output()
            .unwrap();
        assert!(output.status.success(), "pactl {args:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// Starts a program that plays silence as the app `app`, with `properties` ("key=value")
    /// on its stream, until [`Sound::stop_player`] or the drop; its number.
    pub fn play(&mut self, app: &str, properties: &[&str]) -> usize {
        let mut pacat = command(&self.dir, &self.name, "pacat");
        pacat
            .args(["--playback", "--rate=8000", "--channels=1", "--format=u8"])
            .arg(format!("--client-name={app}"))
            .arg(format!("--stream-name={app} stream"));
        for property in properties {
            pacat.arg(format!("--property={property}"));
        }
        let silence = std::fs::File::open("/dev/zero").unwrap();
        self.players.push(pacat.stdin(silence).spawn().unwrap());
        self.players.len() - 1
    }

    /// Starts a program that records from `device` ("name", or "name.monitor" for what an output
    /// plays) as the app `app`, with `properties` ("key=value") on its stream, and throws what it
    /// hears away, until [`Sound::stop_player`] or the drop; its number. Nothing here reaches a
    /// real microphone: `device` is one of the fake ones of this server.
    pub fn record(&mut self, app: &str, device: &str, properties: &[&str]) -> usize {
        let mut pacat = command(&self.dir, &self.name, "pacat");
        pacat
            .args(["--record", "--rate=8000", "--channels=1", "--format=u8"])
            .arg(format!("--device={device}"))
            .arg(format!("--client-name={app}"))
            .arg(format!("--stream-name={app} stream"));
        for property in properties {
            pacat.arg(format!("--property={property}"));
        }
        let heard = std::fs::File::create("/dev/null").unwrap();
        self.players.push(pacat.stdout(heard).spawn().unwrap());
        self.players.len() - 1
    }

    /// Ends the program `player` (a number [`Sound::play`] gave), so its stream ends.
    pub fn stop_player(&mut self, player: usize) {
        let _ = self.players[player].kill();
        let _ = self.players[player].wait();
    }

    /// Makes `sink` the default output, as WirePlumber would.
    pub fn set_default(&self, sink: &str) {
        self.set_default_node("default.audio.sink", sink);
    }

    /// Makes `source` the default input, as WirePlumber would.
    pub fn set_default_source(&self, source: &str) {
        self.set_default_node("default.audio.source", source);
    }

    /// What the server's own `set_default_sink` and `set_default_source` leave in PipeWire's
    /// metadata: the choice the session manager would act on ("default.configured.audio.sink").
    pub fn configured(&self, key: &str) -> Option<String> {
        let output = command(&self.dir, &self.name, "pw-metadata")
            .args(["-n", "default"])
            .stdout(Stdio::piped())
            .output()
            .unwrap();
        let listed = String::from_utf8(output.stdout).unwrap();
        let line = listed
            .lines()
            .find(|line| line.contains(&format!("key:'{key}'")))?;
        let value = line.split("value:'").nth(1)?.split('\'').next()?;
        Some(value.to_owned())
    }

    fn set_default_node(&self, key: &str, node: &str) {
        let status = command(&self.dir, &self.name, "pw-metadata")
            .args(["-n", "default", "0", key])
            .arg(format!("{{\"name\":\"{node}\"}}"))
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success());
    }

    /// Waits for the socket at `path` in the folder; false if it never comes.
    fn came_up(&mut self, path: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !self.dir.join(path).exists() {
            let exited = [Some(&mut self.pipewire), self.pulse.as_mut()]
                .into_iter()
                .flatten()
                .any(|child| child.try_wait().unwrap().is_some());
            if exited || Instant::now() > deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(10));
        }
        true
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        for player in &mut self.players {
            let _ = player.kill();
            let _ = player.wait();
        }
        self.stop_pulse();
        let _ = self.pipewire.kill();
        let _ = self.pipewire.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Says why the test is skipped, past the test harness, which hides what a passing test prints.
fn skipped(why: &str) -> Option<Sound> {
    let _ = writeln!(std::io::stderr(), "skipped: {why}");
    None
}

fn installed(program: &str) -> bool {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|dir| dir.join(program).is_file())
}

/// `program` with only the private server's environment.
fn command(dir: &Path, name: &str, program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(dir.join("conf"))
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", dir.join("home"))
        .env("XDG_CONFIG_HOME", dir.join("home/config"))
        .env("XDG_STATE_HOME", dir.join("home/state"))
        .env("XDG_RUNTIME_DIR", dir)
        .env("PIPEWIRE_RUNTIME_DIR", dir)
        .env("PIPEWIRE_REMOTE", dir.join("pipewire-0"))
        .env("PIPEWIRE_CONFIG_DIR", dir.join("conf"))
        .env("PULSE_RUNTIME_PATH", dir.join("pulse"))
        .env("PULSE_SERVER", address(name))
        .env("PULSE_COOKIE", dir.join("home/cookie"))
        // errors only
        .env("PIPEWIRE_DEBUG", "1")
        .env("LC_ALL", "C")
        .stdin(Stdio::null());
    command
}
