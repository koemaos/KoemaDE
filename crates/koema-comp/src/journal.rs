//! Sends what Koema Comp and its children print (the Koema Shell, the lock screen, the apps without
//! an output of their own) to the systemd journal, in the installed system's session.
//!
//! greetd starts the session on the VT, so stdout and stderr are `/dev/tty1`, which nobody
//! reads. The children inherit Koema Comp's two descriptors, so connecting them once here covers
//! all of them, with no change to any `eprintln!`. This is the journal's stream protocol
//! (`sd_journal_stream_fd`) over the plain socket: no new dependency. Where there is no journald
//! (or no socket) nothing changes: the output stays where it was.

use std::{
    io::Write,
    os::{fd::AsRawFd, unix::net::UnixStream},
    path::Path,
};

/// journald's socket for the output of a service.
pub const JOURNAL_STREAM_SOCKET: &str = "/run/systemd/journal/stdout";

/// What the stream protocol starts with: the identifier (`journalctl -t`), no unit, priority 6
/// (info), no level prefixes, no forwarding.
fn header(identifier: &str) -> String {
    format!("{identifier}\n\n6\n0\n0\n0\n0\n")
}

/// Points the descriptors of `fds` that are terminals at the journal. Does nothing for a
/// descriptor that is a file or a pipe (a test, a manual run, `koema-comp 2> log`), or when the
/// output is already the journal's (`JOURNAL_STREAM`, set by systemd). Never fails the caller:
/// without a journal the output stays on the terminal.
pub fn attach(socket: &Path, identifier: &str, fds: &[i32]) {
    if std::env::var_os("JOURNAL_STREAM").is_none() {
        connect_terminals(socket, identifier, fds);
    }
}

fn connect_terminals(socket: &Path, identifier: &str, fds: &[i32]) {
    let fds: Vec<i32> = fds
        .iter()
        .copied()
        // SAFETY: `isatty` only reads the descriptor's kind
        .filter(|&fd| unsafe { libc::isatty(fd) } == 1)
        .collect();
    for fd in fds {
        let Ok(mut stream) = UnixStream::connect(socket) else {
            return;
        };
        if stream.write_all(header(identifier).as_bytes()).is_err() {
            return;
        }
        // the journal never writes back; one connection for each descriptor keeps them apart
        let _ = stream.shutdown(std::net::Shutdown::Read);
        // SAFETY: both are open descriptors of this process; `dup2` closes `fd` first
        unsafe { libc::dup2(stream.as_raw_fd(), fd) };
    }
}

#[cfg(test)]
mod tests {
    use std::{io::Read, os::unix::net::UnixListener};

    use super::*;

    #[test]
    fn the_stream_starts_with_the_identifier_and_the_protocol_fields() {
        assert_eq!(header("koema-comp"), "koema-comp\n\n6\n0\n0\n0\n0\n");
    }

    #[test]
    fn a_terminal_is_connected_to_the_journal_and_what_is_written_there_arrives() {
        let dir = std::env::temp_dir().join(format!("koema-comp-journal-tty-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("stdout");
        let listener = UnixListener::bind(&socket).unwrap();
        let (mut master, mut slave) = (0, 0);
        // SAFETY: plain pty creation; both descriptors are closed below or by the process end
        let opened = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
            )
        };
        assert_eq!(opened, 0);
        connect_terminals(&socket, "koema-comp", &[slave]);
        let (mut stream, _) = listener.accept().unwrap();
        let line = b"Koema Comp: uma linha\n";
        // SAFETY: `slave` is open (now the stream's end) and `line` is valid for its length
        unsafe { libc::write(slave, line.as_ptr().cast(), line.len()) };
        let mut got = vec![0; header("koema-comp").len() + line.len()];
        stream.read_exact(&mut got).unwrap();
        assert_eq!(got, [header("koema-comp").as_bytes(), line].concat());
        // SAFETY: the two descriptors opened above
        unsafe {
            libc::close(slave);
            libc::close(master);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_descriptor_that_is_not_a_terminal_is_left_alone_and_a_missing_socket_is_no_error() {
        let dir = std::env::temp_dir().join(format!("koema-comp-journal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("stdout");
        let listener = UnixListener::bind(&socket).unwrap();
        let file = std::fs::File::create(dir.join("log")).unwrap();
        // a file: nothing is connected, so nothing is accepted
        listener.set_nonblocking(true).unwrap();
        attach(&socket, "koema-comp", &[file.as_raw_fd()]);
        assert!(listener.accept().is_err());
        let mut text = String::new();
        std::fs::File::open(dir.join("log"))
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert!(text.is_empty());
        // no journal at all
        attach(&dir.join("absent"), "koema-comp", &[file.as_raw_fd()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
