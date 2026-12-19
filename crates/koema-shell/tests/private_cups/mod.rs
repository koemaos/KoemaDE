//! A fake CUPS on a unix socket of the test: the IPP operations the Impressoras page uses, over
//! HTTP, with a world the test can change and ask what was sent (never this machine's CUPS).

use std::{
    io::{Read, Write},
    os::unix::net::UnixListener,
    path::Path,
    sync::{Arc, Mutex},
    thread,
};

use koema_shell::printers::ipp;

#[derive(Default)]
pub struct World {
    /// (name, state, reasons, temporary)
    pub printers: Vec<(String, i32, Vec<&'static str>, bool)>,
    pub default: Option<String>,
    /// (id, printer, name, state)
    pub jobs: Vec<(i32, String, String, i32)>,
    /// What `job-state-reasons` says of a job, by id (`none` when not here).
    pub reasons: Vec<(i32, &'static str)>,
    /// The jobs (by id) that belong to another user, "bob": `my-jobs` is not honoured by this fake.
    pub others: Vec<i32>,
    /// The jobs (by id) whose `job-name` the fake sends as a `nameWithLanguage`, with the language
    /// of the user, as IPP lets a server do with any name.
    pub languaged: Vec<i32>,
    /// The jobs (by id) that a list of jobs leaves without a `job-name`, as CUPS does for a job it
    /// no longer has in memory; the job's own attributes still have it.
    pub nameless: Vec<i32>,
    /// The printers `cups-browsed` made (device `implicitclass://`).
    pub browsed: Vec<String>,
    pub admin_needs_auth: bool,
    pub chunked: bool,
    pub seen: Vec<(String, ipp::Message, Vec<u8>)>,
    /// The `Authorization` header of each request (empty when it had none).
    pub auth: Vec<String>,
}

/// `name` as a `nameWithLanguage` value: the language's length, the language, the name's length,
/// the name; both lengths are small, so each is one char.
fn with_language(name: &str) -> String {
    format!("\0{}pt-br\0{}{name}", '\u{5}', char::from(name.len() as u8))
}

fn answer(world: &mut World, op: u16, message: &ipp::Message) -> Result<ipp::Request, u16> {
    let mut out = ipp::Request::new(0, message.request_id);
    let uri = |name: &str| {
        let text = message.find(ipp::GROUP_OPERATION, name)?.str()?.to_owned();
        Some(text.rsplit('/').next()?.to_owned())
    };
    match op {
        ipp::OP_GET_PRINTERS => {
            // like the real CUPS: no queue at all is "not found", not an empty list
            if world.printers.is_empty() {
                return Err(0x0406);
            }
            for (name, state, reasons, temp) in &world.printers {
                out.group(ipp::GROUP_PRINTER);
                out.string(ipp::TAG_NAME, "printer-name", name);
                out.string(ipp::TAG_TEXT, "printer-info", &format!("Info {name}"));
                out.string(
                    ipp::TAG_URI,
                    "device-uri",
                    &if world.browsed.contains(name) {
                        format!("implicitclass://{name}/")
                    } else {
                        format!("ipp://{name}.local/ipp/print")
                    },
                );
                out.int(ipp::TAG_ENUM, "printer-state", *state);
                out.keywords("printer-state-reasons", reasons);
                out.bool("printer-is-accepting-jobs", true);
                out.bool("printer-is-temporary", *temp);
            }
        }
        ipp::OP_GET_DEFAULT => {
            let Some(name) = world.default.clone() else {
                return Err(0x0406);
            };
            out.group(ipp::GROUP_PRINTER);
            out.string(ipp::TAG_NAME, "printer-name", &name);
        }
        ipp::OP_GET_JOBS => {
            // "ipp://localhost/" (no queue) is every queue's jobs
            let printer = uri("printer-uri").unwrap();
            let which = message
                .find(ipp::GROUP_OPERATION, "which-jobs")
                .and_then(|a| a.str())
                .unwrap_or("not-completed");
            for (id, on, name, state) in &world.jobs {
                let done = matches!(state, 7..=9);
                if (which == "completed") != done || !(printer.is_empty() || *on == printer) {
                    continue;
                }
                out.group(ipp::GROUP_JOB);
                out.int(ipp::TAG_INTEGER, "job-id", *id);
                if world.nameless.contains(id) {
                    // no name in the list
                } else if world.languaged.contains(id) {
                    out.string(ipp::TAG_NAME_LANGUAGE, "job-name", &with_language(name));
                } else {
                    out.string(ipp::TAG_NAME, "job-name", name);
                }
                out.int(ipp::TAG_ENUM, "job-state", *state);
                let owner = if world.others.contains(id) { "bob" } else { "ana" };
                out.string(ipp::TAG_NAME, "job-originating-user-name", owner);
                out.string(
                    ipp::TAG_URI,
                    "job-printer-uri",
                    &format!("ipp://localhost/printers/{on}"),
                );
                let reasons: Vec<&str> = (world.reasons.iter())
                    .filter(|(job, _)| job == id)
                    .map(|(_, r)| *r)
                    .collect();
                out.keywords(
                    "job-state-reasons",
                    if reasons.is_empty() { &["none"] } else { &reasons },
                );
            }
        }
        ipp::OP_GET_JOB_ATTRIBUTES => {
            let id = message
                .find(ipp::GROUP_OPERATION, "job-id")
                .and_then(|a| a.int())
                .unwrap();
            let Some((_, _, name, _)) = world.jobs.iter().find(|job| job.0 == id) else {
                return Err(0x0406);
            };
            out.group(ipp::GROUP_JOB);
            out.int(ipp::TAG_INTEGER, "job-id", id);
            if world.languaged.contains(&id) {
                out.string(ipp::TAG_NAME_LANGUAGE, "job-name", &with_language(name));
            } else {
                out.string(ipp::TAG_NAME, "job-name", name);
            }
        }
        ipp::OP_CANCEL_JOB => {
            let id = message
                .find(ipp::GROUP_OPERATION, "job-id")
                .and_then(|a| a.int())
                .unwrap();
            let before = world.jobs.len();
            world.jobs.retain(|j| j.0 != id);
            if world.jobs.len() == before {
                return Err(0x0406);
            }
        }
        ipp::OP_ADD_MODIFY_PRINTER => {
            let name = uri("printer-uri").unwrap();
            world.printers.push((name, 3, vec!["none"], false));
        }
        ipp::OP_DELETE_PRINTER => {
            let name = uri("printer-uri").unwrap();
            let before = world.printers.len();
            world.printers.retain(|p| p.0 != name);
            if world.printers.len() == before {
                return Err(0x0406);
            }
        }
        ipp::OP_PRINT_JOB => {
            let id = 100 + world.jobs.len() as i32;
            world
                .jobs
                .push((id, uri("printer-uri").unwrap(), "test".into(), 3));
            out.group(ipp::GROUP_JOB);
            out.int(ipp::TAG_INTEGER, "job-id", id);
        }
        _ => return Err(0x0501),
    }
    Ok(out)
}

pub fn serve(socket: &Path, world: Arc<Mutex<World>>) {
    let _ = std::fs::remove_file(socket);
    let listener = UnixListener::bind(socket).unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut data = Vec::new();
            let (mut head_end, mut length) = (None, 0);
            let mut buf = [0u8; 4096];
            loop {
                let n = stream.read(&mut buf).unwrap();
                data.extend(&buf[..n]);
                if head_end.is_none() {
                    head_end = data.windows(4).position(|w| w == b"\r\n\r\n").map(|p| p + 4);
                    if let Some(end) = head_end {
                        let head = String::from_utf8_lossy(&data[..end]).to_lowercase();
                        length = head
                            .split("content-length: ")
                            .nth(1)
                            .unwrap()
                            .split("\r\n")
                            .next()
                            .unwrap()
                            .parse()
                            .unwrap();
                    }
                }
                if head_end.is_some_and(|end| data.len() >= end + length) || n == 0 {
                    break;
                }
            }
            let end = head_end.unwrap();
            let path = String::from_utf8_lossy(&data[..end])
                .split_whitespace()
                .nth(1)
                .unwrap()
                .to_owned();
            let (message, document) = ipp::decode(&data[end..]).unwrap();
            let auth = String::from_utf8_lossy(&data[..end])
                .lines()
                .find_map(|line| line.strip_prefix("Authorization: "))
                .unwrap_or_default()
                .to_owned();
            let mut world = world.lock().unwrap();
            world.auth.push(auth);
            world
                .seen
                .push((path.clone(), message.clone(), document.to_vec()));
            if world.admin_needs_auth
                && matches!(message.code, ipp::OP_ADD_MODIFY_PRINTER | ipp::OP_DELETE_PRINTER)
            {
                stream
                    .write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .unwrap();
                continue;
            }
            let mut out = match answer(&mut world, message.code, &message) {
                Ok(out) => out,
                Err(status) => {
                    let mut out = ipp::Request::new(0, message.request_id);
                    out.string(ipp::TAG_TEXT, "status-message", "nao existe");
                    let mut bytes = out.finish(&[]).unwrap();
                    bytes[2..4].copy_from_slice(&status.to_be_bytes());
                    reply(&mut stream, &bytes, world.chunked);
                    continue;
                }
            };
            let _ = &mut out;
            reply(&mut stream, &out.finish(&[]).unwrap(), world.chunked);
        }
    });
}

fn reply(stream: &mut impl Write, ipp: &[u8], chunked: bool) {
    if chunked {
        let (a, b) = ipp.split_at(ipp.len() / 2);
        let body = format!("{:x}\r\n", a.len())
            .into_bytes()
            .into_iter()
            .chain(a.iter().copied())
            .chain(*b"\r\n");
        let rest = format!("{:x}\r\n", b.len())
            .into_bytes()
            .into_iter()
            .chain(b.iter().copied())
            .chain(*b"\r\n0\r\n\r\n");
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n")
            .unwrap();
        stream.write_all(&body.chain(rest).collect::<Vec<u8>>()).unwrap();
    } else {
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/ipp\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", ipp.len()).unwrap();
        stream.write_all(ipp).unwrap();
    }
}

/// The fake on `socket`, with three printers (one idle, one printing and temporary, one stopped
/// with no paper), two jobs on the first and a server default.
pub fn start(socket: &Path) -> Arc<Mutex<World>> {
    let world = Arc::new(Mutex::new(World {
        printers: vec![
            ("Sala".into(), 3, vec!["none"], false),
            ("Fundos".into(), 4, vec!["toner-low-report"], true),
            (
                "Velha".into(),
                5,
                vec!["media-empty-error", "toner-low-warning"],
                false,
            ),
        ],
        default: Some("Fundos".into()),
        jobs: vec![
            (7, "Sala".into(), "relatorio.pdf".into(), 5),
            (6, "Sala".into(), "foto.png".into(), 3),
        ],
        ..World::default()
    }));
    serve(socket, world.clone());
    world
}
