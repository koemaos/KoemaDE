//! Writing a program a test is about to run.
//!
//! Another thread of the test binary may start a process while the file is open for writing; the
//! child keeps that descriptor until its own `exec`, and an `exec` of the file meanwhile fails
//! with "Text file busy". Writing through a temporary name and renaming does not help (the
//! descriptor is of the same inode), and looking in `/proc` for who holds the file misses a child
//! the kernel is still making. So this process never opens the file for writing: a shell of its
//! own writes it, and nothing else is started by that shell while it does.

use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};

/// Writes `content` at `path` and makes it executable; it can be executed when this returns.
pub fn write_executable(path: impl AsRef<Path>, content: impl AsRef<[u8]>) {
    let path = path.as_ref();
    // with a PATH of its own: a test may have emptied the process's
    let mut writer = Command::new("/bin/sh")
        .env("PATH", "/usr/bin:/bin")
        .args(["-c", r#"cat > "$0" && chmod 755 "$0""#])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    // the pipe is closed here, so `cat` sees the end
    writer.stdin.take().unwrap().write_all(content.as_ref()).unwrap();
    let status = writer.wait().unwrap();
    assert!(status.success(), "writing {}: {status}", path.display());
}
