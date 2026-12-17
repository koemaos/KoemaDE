//! Running a program of the AUR's world (the archive reader, makepkg, gpg) inside bubblewrap, in the
//! way `koema_appimage::confine` runs its reader, with what a build also needs: a folder it may write
//! (and that is watched for size), a short list of `/etc`, a network that is on or off, a wall clock,
//! a cap on what is kept of its output, and a kill that takes the whole tree.
//!
//! Always: no capabilities, no new user namespaces inside, every namespace but the network (unless
//! the job asks for it) unshared, an empty environment, `/usr` read-only, a small `/tmp` of its own,
//! no `/run`, and nothing of the person's folders. `RLIMIT_NPROC` is set inside the sandbox, where it
//! counts the sandbox's own processes (outside it counts the person's whole session).
//!
//! A job with the network has a network namespace of its own, which `pasta` (the `passt` package)
//! bridges to the internet: this machine's loopback services and abstract unix sockets are out of
//! reach. The local network (the router, a printer) is not. It is only on while sources are
//! downloaded (or when the person allowed it for the build).

use std::{
    collections::VecDeque,
    fs,
    io::Read,
    os::unix::{fs::MetadataExt, process::ExitStatusExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use gio::prelude::*;

use crate::{error::Error, marks::visible_bytes};

pub const BWRAP: &str = "/usr/bin/bwrap";
pub const PRLIMIT: &str = "/usr/bin/prlimit";
pub const NICE: &str = "/usr/bin/nice";
pub const SYSTEMD_RUN: &str = "/usr/bin/systemd-run";
pub const CHOOM: &str = "/usr/bin/choom";
pub const PASTA: &str = "/usr/bin/pasta";
/// Where a sandbox with the network asks for names: `pasta` passes it on to the machine's resolver,
/// which may be a loopback service.
pub(crate) const DNS: &str = "169.254.1.1";
/// What is kept of a build's output (the end of it).
pub const TAIL_BYTES: usize = 64 * 1024;
const MAX_LINE: usize = 2000;

#[derive(Debug, Clone)]
pub struct Limits {
    /// The whole tree is killed after this long.
    pub wall: Duration,
    /// Bytes the watched folder may hold (and the size of any one file the sandbox writes).
    pub disk: u64,
    /// Processes the sandbox may have at once.
    pub processes: u64,
    /// Bytes of output after which the tree is killed.
    pub flood: u64,
    /// Size of the sandbox's `/tmp` (memory: it is a `tmpfs`).
    pub tmp: u64,
    /// Bytes of memory (and no swap) the whole sandbox may use; 0 is 75% of the machine's.
    pub memory: u64,
    pub nice: i32,
}

pub const LIMITS: Limits = Limits {
    wall: Duration::from_secs(4 * 3600),
    disk: 16 * 1024 * 1024 * 1024,
    processes: 2048,
    flood: 512 * 1024 * 1024,
    tmp: 512 * 1024 * 1024,
    memory: 0,
    nice: 10,
};

/// The limits of reading an archive: small and quick.
pub const ARCHIVE_LIMITS: Limits = Limits {
    wall: Duration::from_secs(60),
    disk: 64 * 1024 * 1024,
    processes: 16,
    flood: 4 * 1024 * 1024,
    tmp: 8 * 1024 * 1024,
    memory: 1024 * 1024 * 1024,
    nice: 10,
};

pub(crate) struct Job {
    pub network: bool,
    /// The made-up `/etc` files and `/var/lib/pacman/local`: for makepkg and gpg.
    pub build_env: Option<PathBuf>,
    /// Host path, path in the sandbox, writable.
    pub binds: Vec<(PathBuf, String, bool)>,
    pub chdir: String,
    pub env: Vec<(String, String)>,
    pub argv: Vec<String>,
    /// A folder whose size is held to `Limits::disk`.
    pub watch: Option<PathBuf>,
}

#[derive(Debug)]
pub(crate) struct Outcome {
    pub code: Option<i32>,
    pub signal: Option<i32>,
    /// The end of the output, with the marks of `visible`.
    pub tail: String,
}

impl Outcome {
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }
}

/// `pasta`, which the tests' build lets a test point at its own copy.
fn pasta() -> PathBuf {
    #[cfg(feature = "test-server")]
    if let Some(path) = std::env::var_os("KOEMA_PASTA") {
        return path.into();
    }
    PASTA.into()
}

/// The user's systemd is reached at the fixed place, never by what the environment says (the tests'
/// build lets a test point at another one).
fn runtime_dir() -> PathBuf {
    #[cfg(feature = "test-server")]
    if let Some(dir) = std::env::var_os("KOEMA_RUNTIME_DIR") {
        return dir.into();
    }
    let uid = fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0);
    format!("/run/user/{uid}").into()
}

fn memory_max(limits: &Limits) -> Result<u64, Error> {
    if limits.memory > 0 {
        return Ok(limits.memory);
    }
    let meminfo = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kb = meminfo.lines().find_map(|l| l.strip_prefix("MemTotal:")?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok());
    kb.map(|kb| kb * 1024 / 4 * 3).ok_or(Error::NoMemoryLimit)
}

/// `systemd-run` of the user, with the limits of the scope: the program that follows runs in its place.
fn scoped(limits: &Limits) -> Result<Command, Error> {
    let mut c = Command::new(SYSTEMD_RUN);
    let dir = runtime_dir();
    c.env_clear().env("XDG_RUNTIME_DIR", &dir).env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}/bus", dir.display()));
    c.args(["--user", "--scope", "--quiet", "--collect", "--slice-inherit"]);
    // the sandbox's own processes (bwrap, pasta, nice) count too
    c.arg(format!("-pMemoryMax={}", memory_max(limits)?)).args(["-pMemorySwapMax=0", "-pOOMPolicy=kill"]);
    c.arg(format!("-pTasksMax={}", limits.processes + 32)).arg("--");
    Ok(c)
}

/// The kills for lack of memory the kernel has counted (its own and those of any cgroup).
fn oom_kills() -> u64 {
    let vmstat = fs::read_to_string("/proc/vmstat").unwrap_or_default();
    vmstat.lines().find_map(|l| l.strip_prefix("oom_kill ")?.trim().parse().ok()).unwrap_or(0)
}

fn command(job: &Job, limits: &Limits) -> Result<Command, Error> {
    // the first to go when the machine's memory ends, so that the session never is
    let mut c = scoped(limits)?;
    c.args([CHOOM, "-n", "1000", "--", NICE, "-n", &limits.nice.to_string()]);
    if job.network {
        c.arg(pasta()).args(["--config-net", "--quiet", "--dns-forward", DNS]);
        // nothing of the machine's loopback, in either direction; the tests' own server is there
        if cfg!(feature = "test-server") {
            c.args(["--map-host-loopback", "169.254.1.2"]);
        } else {
            c.arg("--no-map-gw");
        }
        c.args(["-t", "none", "-u", "none", "-T", "none", "-U", "none", "--"]);
    }
    c.arg(BWRAP);
    c.args([
        "--unshare-user", "--disable-userns", "--unshare-ipc", "--unshare-pid", "--unshare-uts", "--unshare-cgroup-try",
        "--die-with-parent", "--new-session", "--cap-drop", "ALL", "--clearenv",
        "--ro-bind", "/usr", "/usr", "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib", "/lib64",
        "--symlink", "usr/bin", "/bin", "--symlink", "usr/bin", "/sbin", "--proc", "/proc", "--dev", "/dev",
    ]);
    if !job.network {
        c.arg("--unshare-net");
    } else if let Ok(me) = fs::metadata("/proc/self") {
        // inside pasta the person is root, which makepkg refuses to be
        c.args(["--uid", &me.uid().to_string(), "--gid", &me.gid().to_string()]);
    }
    c.arg("--size").arg(limits.tmp.to_string()).args(["--tmpfs", "/tmp"]);
    if let Some(etc) = &job.build_env {
        c.args(["--dir", "/etc"]);
        for certs in ["/etc/ssl", "/etc/ca-certificates"] {
            if Path::new(certs).is_dir() {
                c.args(["--ro-bind", certs, certs]);
            }
        }
        for name in ["passwd", "group", "nsswitch.conf", "resolv.conf", "hosts", "makepkg.conf", "pacman.conf"] {
            c.arg("--ro-bind").arg(etc.join(name)).arg(format!("/etc/{name}"));
        }
        c.args(["--ro-bind", "/var/lib/pacman/local", "/var/lib/pacman/local"]);
    }
    for (host, inside, writable) in &job.binds {
        c.arg(if *writable { "--bind" } else { "--ro-bind" }).arg(host).arg(inside);
    }
    // the root is a tmpfs that bwrap fills: nothing is written there, only in the binds and /tmp
    c.args(["--remount-ro", "/", "--chdir", &job.chdir]);
    for (k, v) in &job.env {
        c.args(["--setenv", k, v]);
    }
    c.args(["--", PRLIMIT])
        .arg(format!("--nproc={}", limits.processes))
        .arg(format!("--fsize={}", limits.disk))
        .args(["--core=0", "--nofile=8192", "--"])
        .args(&job.argv);
    Ok(c)
}

/// Bytes the folder takes on disk, links not followed.
pub(crate) fn disk_use(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = fs::read_dir(&d) else { continue };
        for e in entries.flatten() {
            let Ok(m) = fs::symlink_metadata(e.path()) else { continue };
            total += m.blocks() * 512;
            if m.is_dir() {
                stack.push(e.path());
            }
        }
    }
    total
}

pub(crate) fn run(
    job: &Job,
    limits: &Limits,
    cancel: &gio::Cancellable,
    on_line: &mut dyn FnMut(&str),
) -> Result<Outcome, Error> {
    for (tool, name) in [(BWRAP, "bwrap"), (PRLIMIT, "prlimit"), (NICE, "nice"), (SYSTEMD_RUN, "systemd-run"), (CHOOM, "choom")] {
        if !Path::new(tool).exists() {
            return Err(Error::NoTool(name));
        }
    }
    if job.network && !pasta().exists() {
        return Err(Error::NoTool("pasta"));
    }
    let (mut reader, writer) = std::io::pipe().map_err(|e| Error::io(gettextrs::gettext("preparar a saída da montagem"), e))?;
    // without a scope that holds the memory, nothing starts
    let probe = scoped(limits)?.arg("/usr/bin/true").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    if !probe.is_ok_and(|s| s.success()) {
        return Err(Error::NoMemoryLimit);
    }
    let killed_before = oom_kills();
    let mut cmd = command(job, limits)?;
    cmd.stdin(Stdio::null())
        .stdout(Stdio::from(writer.try_clone().map_err(|e| Error::io(gettextrs::gettext("preparar a saída da montagem"), e))?))
        .stderr(Stdio::from(writer));
    let mut child = cmd.spawn().map_err(|_| Error::NoTool("bwrap"))?;
    drop(cmd); // the parent's copies of the pipe's write end

    let tail = Arc::new(Mutex::new(VecDeque::<u8>::new()));
    let total = Arc::new(AtomicU64::new(0));
    let (send, lines) = mpsc::sync_channel::<String>(65536);
    let thread = {
        let (tail, total) = (tail.clone(), total.clone());
        thread::spawn(move || {
            let (mut buf, mut line) = ([0u8; 16 * 1024], Vec::<u8>::new());
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                total.fetch_add(n as u64, Ordering::Relaxed);
                {
                    let mut t = tail.lock().unwrap();
                    t.extend(&buf[..n]);
                    let extra = t.len().saturating_sub(TAIL_BYTES);
                    t.drain(..extra);
                }
                for &b in &buf[..n] {
                    if b == b'\n' {
                        let _ = send.try_send(shown(&line));
                        line.clear();
                    } else if line.len() < MAX_LINE * 4 {
                        line.push(b);
                    }
                }
            }
            if !line.is_empty() {
                let _ = send.try_send(shown(&line));
            }
        })
    };

    let start = Instant::now();
    let mut last_disk = Instant::now();
    let mut stop = None;
    let status = loop {
        while let Ok(line) = lines.try_recv() {
            on_line(&line);
        }
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Err(_) => break None,
            Ok(None) => {}
        }
        if cancel.is_cancelled() {
            stop = Some(Error::Cancelled);
        } else if start.elapsed() > limits.wall {
            stop = Some(Error::Timeout);
        } else if total.load(Ordering::Relaxed) > limits.flood {
            stop = Some(Error::TooMuchOutput);
        } else if let Some(dir) = &job.watch
            && last_disk.elapsed() > Duration::from_millis(250)
        {
            last_disk = Instant::now();
            if disk_use(dir) > limits.disk {
                stop = Some(Error::DiskFull);
            }
        }
        if stop.is_some() {
            // bwrap's death takes the sandbox's pid namespace with it (--die-with-parent)
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        thread::sleep(Duration::from_millis(20));
    };
    let _ = thread.join();
    while let Ok(line) = lines.try_recv() {
        on_line(&line);
    }
    if let Some(e) = stop {
        return Err(e);
    }
    let tail: Vec<u8> = tail.lock().unwrap().iter().copied().collect();
    let status = status.ok_or(Error::NoTool("bwrap"))?;
    // a kill that was not ours, or one the kernel counted while the step failed
    if !status.success() && (status.signal() == Some(9) || oom_kills() > killed_before) {
        return Err(Error::OutOfMemory);
    }
    Ok(Outcome { code: status.code(), signal: status.signal(), tail: visible_bytes(&tail) })
}

fn shown(line: &[u8]) -> String {
    let mut s = visible_bytes(line);
    if s.chars().count() > MAX_LINE {
        s = s.chars().take(MAX_LINE).collect::<String>() + "…";
    }
    s
}

/// A private folder under `root` for one job, locked while it lives and deleted with it. A crash
/// leaves the folder behind, but not its lock: `clean_leftovers` finds those.
pub struct Work {
    pub dir: PathBuf,
    _lock: fs::File,
}

impl Work {
    pub fn new(root: &Path) -> Result<Work, Error> {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        let ctx = |e| Error::io(gettextrs::gettext("criar a pasta privada da montagem"), e);
        fs::DirBuilder::new().recursive(true).mode(0o700).create(root).map_err(ctx)?;
        let dir = root.join(format!("{}-{}", std::process::id(), glib::monotonic_time()));
        fs::DirBuilder::new().mode(0o700).create(&dir).map_err(ctx)?;
        let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).mode(0o600).open(dir.join(".lock")).map_err(ctx)?;
        lock.lock().map_err(ctx)?;
        Ok(Work { dir, _lock: lock })
    }
}

impl Work {
    /// A folder held open the way a running build holds its own, for a test of `clean_leftovers`.
    #[doc(hidden)]
    pub fn new_for_tests(root: &Path) -> Work {
        Work::new(root).expect("a folder")
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        remove_tree(&self.dir);
    }
}

/// Deletes a tree the sandbox wrote: folders it made unreadable are opened first, links are removed
/// and never followed.
pub(crate) fn remove_tree(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = fs::symlink_metadata(path) else { return };
    if meta.is_dir() {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
        if let Ok(entries) = fs::read_dir(path) {
            for e in entries.flatten() {
                remove_tree(&e.path());
            }
        }
        let _ = fs::remove_dir(path);
    } else {
        let _ = fs::remove_file(path);
    }
}

/// The folders of jobs that no live process holds: what a crash left.
pub(crate) fn clean_leftovers(root: &Path) {
    let Ok(entries) = fs::read_dir(root) else { return };
    for e in entries.flatten() {
        let dir = e.path();
        match fs::OpenOptions::new().write(true).open(dir.join(".lock")) {
            Ok(lock) if lock.try_lock().is_ok() => remove_tree(&dir),
            Ok(_) => {}
            // no lock file: a folder being made, unless it is old
            Err(_) => {
                let old = fs::metadata(&dir).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
                if old.is_some_and(|age| age > Duration::from_secs(60)) {
                    remove_tree(&dir);
                }
            }
        }
    }
}
