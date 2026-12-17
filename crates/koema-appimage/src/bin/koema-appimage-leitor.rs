//! Reads the AppImage on its standard input (already open, read-only) and writes one JSON answer.
//! It runs only inside the sandbox `koema_appimage::confine` builds; it never runs the file.

use std::{
    fs::File,
    io::{self, Write},
    os::fd::AsFd,
};

use koema_appimage::{answer::Answer, reader};

fn main() {
    let file = io::stdin()
        .as_fd()
        .try_clone_to_owned()
        .map(File::from)
        .unwrap_or_else(|_| std::process::exit(2));
    let answer = match reader::read(file) {
        Ok(reading) => Answer::Read(reading),
        Err(reason) => Answer::Refused(reason),
    };
    let json = serde_json::to_vec(&answer).unwrap_or_else(|_| std::process::exit(2));
    if io::stdout().write_all(&json).is_err() {
        std::process::exit(2);
    }
}
