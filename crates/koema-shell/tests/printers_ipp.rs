//! The CUPS client against a fake IPP server on a private unix socket (never this machine's CUPS).

use std::{
    os::unix::net::UnixListener,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use koema_shell::printers::{
    Client, Error, JobState, Printer, State, effective_default, ipp, parse_address, set_user_default,
    user_default,
};

#[allow(dead_code)]
mod private_cups;
use private_cups::World;

fn tmp(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn setup(name: &str) -> (Client, Arc<Mutex<World>>, PathBuf) {
    let dir = tmp(name);
    let socket = dir.join("cups.sock");
    let world = private_cups::start(&socket);
    (Client::new(&socket, "ana"), world, dir)
}

#[test]
fn lists_printers_with_state_reasons_and_the_server_default() {
    let (client, world, _) = setup("printers-list");
    for chunked in [false, true] {
        world.lock().unwrap().chunked = chunked;
        let printers = client.printers().unwrap();
        let names: Vec<_> = printers.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Sala", "Fundos", "Velha"], "chunked {chunked}");
        assert_eq!(printers[0].state, State::Idle);
        assert_eq!(printers[0].status_text(), "Pronta");
        assert_eq!(printers[0].info, "Info Sala");
        assert_eq!(printers[1].state, State::Processing);
        assert_eq!(printers[1].reasons, ["toner-low-report"]);
        assert_eq!(printers[1].status_text(), "Pouca tinta ou toner");
        assert!(printers[1].temporary && !printers[1].removable());
        assert_eq!(printers[2].status_text(), "Sem papel");
        assert_eq!(client.server_default().unwrap().as_deref(), Some("Fundos"));
    }
    world.lock().unwrap().default = None;
    assert_eq!(client.server_default().unwrap(), None);
}

#[test]
fn the_queue_lists_the_jobs_not_done_oldest_first_and_cancel_removes_one() {
    let (client, world, _) = setup("printers-jobs");
    let jobs = client.jobs("Sala").unwrap();
    assert_eq!(jobs.iter().map(|j| j.id).collect::<Vec<_>>(), [6, 7]);
    assert_eq!(jobs[1].state, JobState::Processing);
    assert_eq!(jobs[0].user, "ana");
    assert_eq!(client.jobs("Fundos").unwrap(), []);
    client.cancel("Sala", 6).unwrap();
    assert_eq!(client.jobs("Sala").unwrap().len(), 1);
    assert!(matches!(client.cancel("Sala", 6), Err(Error::Refused(why)) if why == "nao existe"));
    let seen = world.lock().unwrap();
    let (path, message, _) = seen
        .seen
        .iter()
        .find(|(_, m, _)| m.code == ipp::OP_CANCEL_JOB)
        .unwrap();
    assert_eq!(path, "/printers/Sala");
    assert_eq!(
        message
            .find(ipp::GROUP_OPERATION, "requesting-user-name")
            .unwrap()
            .str(),
        Some("ana")
    );
}

#[test]
fn add_by_address_and_remove() {
    let (client, world, _) = setup("printers-add");
    assert_eq!(client.add("192.168.0.20").unwrap(), "192_168_0_20");
    assert_eq!(client.add("ipp://hp.local:631/ipp/print").unwrap(), "hp_local");
    {
        let seen = world.lock().unwrap();
        let (path, message, _) = seen
            .seen
            .iter()
            .find(|(_, m, _)| m.code == ipp::OP_ADD_MODIFY_PRINTER)
            .unwrap();
        assert_eq!(path, "/admin/");
        assert_eq!(
            message.find(ipp::GROUP_OPERATION, "ppd-name").unwrap().str(),
            Some("everywhere")
        );
        assert_eq!(
            message.find(ipp::GROUP_PRINTER, "device-uri").unwrap().str(),
            Some("ipp://192.168.0.20/ipp/print")
        );
    }
    let names = |c: &Client| {
        c.printers()
            .unwrap()
            .into_iter()
            .map(|p: Printer| p.name)
            .collect::<Vec<_>>()
    };
    assert!(names(&client).contains(&"hp_local".to_owned()));
    client.remove("hp_local").unwrap();
    assert!(!names(&client).contains(&"hp_local".to_owned()));
    assert!(matches!(client.remove("hp_local"), Err(Error::Refused(_))));
    assert!(matches!(client.add("ftp://x"), Err(Error::Refused(_))));
    assert!(matches!(client.add("a b"), Err(Error::Refused(_))));
}

#[test]
fn a_test_page_is_a_job_with_the_document() {
    let (client, world, dir) = setup("printers-test-page");
    let file = dir.join("default-testpage.pdf");
    std::fs::write(&file, b"%PDF test").unwrap();
    let id = client.test_page("Sala", &file).unwrap();
    assert!(id >= 100);
    // without CUPS' file a plain text page goes instead
    client.test_page("Sala", &dir.join("missing")).unwrap();
    let seen = world.lock().unwrap();
    let prints: Vec<_> = seen
        .seen
        .iter()
        .filter(|(_, m, _)| m.code == ipp::OP_PRINT_JOB)
        .collect();
    assert_eq!(prints[0].2, b"%PDF test");
    assert_eq!(
        prints[0]
            .1
            .find(ipp::GROUP_OPERATION, "document-format")
            .unwrap()
            .str(),
        Some("application/pdf")
    );
    assert_eq!(
        prints[1]
            .1
            .find(ipp::GROUP_OPERATION, "document-format")
            .unwrap()
            .str(),
        Some("text/plain")
    );
}

#[test]
fn no_printer_at_all_is_an_empty_list_not_a_refusal() {
    // the real CUPS answers 0x0406 ("No destinations added.") to Get-Printers with no queue
    let (client, world, _) = setup("printers-none");
    world.lock().unwrap().printers.clear();
    assert_eq!(client.printers(), Ok(Vec::new()));
}

#[test]
fn errors_are_told_apart() {
    let (client, world, dir) = setup("printers-errors");
    world.lock().unwrap().admin_needs_auth = true;
    assert_eq!(client.add("10.0.0.5"), Err(Error::NotAuthorized));
    assert_eq!(client.remove("Sala"), Err(Error::NotAuthorized));
    // reading and cancelling are not administration
    assert!(client.printers().is_ok());
    // nothing listens: CUPS is not running
    let absent = Client::new(dir.join("nobody-here.sock"), "ana");
    assert_eq!(absent.printers(), Err(Error::Absent));
    assert!(absent.printers().unwrap_err().text().contains("não está rodando"));
    // a stale socket file with no listener
    let stale = dir.join("stale.sock");
    drop(UnixListener::bind(&stale).unwrap());
    assert_eq!(Client::new(&stale, "ana").printers(), Err(Error::Absent));
}

#[test]
fn addresses_are_parsed() {
    assert_eq!(
        parse_address(" 10.0.0.5 ").unwrap(),
        ("ipp://10.0.0.5/ipp/print".into(), "10_0_0_5".into())
    );
    assert_eq!(
        parse_address("impressora.local").unwrap().0,
        "ipp://impressora.local/ipp/print"
    );
    assert_eq!(
        parse_address("ipps://hp:443/ipp/print").unwrap().0,
        "ipps://hp:443/ipp/print"
    );
    assert_eq!(parse_address("ipp://hp.local").unwrap().1, "hp_local");
    for bad in ["", "ftp://x", "http://x", "a b", "ipp://", "x;rm"] {
        assert!(parse_address(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn the_users_default_is_an_lpoptions_line_and_wins_over_the_servers() {
    let dir = tmp("printers-lpoptions");
    let file = dir.join(".cups").join("lpoptions");
    assert_eq!(user_default(&file), None);
    set_user_default(&file, "Sala").unwrap();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Default Sala\n");
    // options of other queues are kept; the old default becomes a plain Dest line
    std::fs::write(&file, "Default Sala Duplex=None\nDest Velha PageSize=A4\n").unwrap();
    set_user_default(&file, "Velha").unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "Dest Sala Duplex=None\nDefault Velha PageSize=A4\n"
    );
    assert_eq!(user_default(&file).as_deref(), Some("Velha"));

    let (client, _, _) = setup("printers-lpoptions-server");
    let printers = client.printers().unwrap();
    assert_eq!(
        effective_default(&printers, Some("Velha"), Some("Fundos")),
        Some("Velha")
    );
    assert_eq!(
        effective_default(&printers, Some("Gone"), Some("Fundos")),
        Some("Fundos")
    );
    // nobody chose and CUPS has none (`lpstat -d`: no system default destination): no queue is the
    // default for being the first
    assert_eq!(effective_default(&printers, None, None), None);
    assert_eq!(effective_default(&printers, Some("Gone"), None), None);
}

#[test]
fn the_snapshot_has_a_default_only_when_someone_chose_one() {
    let (client, world, dir) = setup("printers-snapshot-default");
    let lpoptions = dir.join("lpoptions");
    // the server's
    assert_eq!(
        client.snapshot(&lpoptions).unwrap().default.as_deref(),
        Some("Fundos")
    );
    // CUPS with none: what CUPS answers (not found) is no default, and the first queue is not one
    world.lock().unwrap().default = None;
    assert_eq!(client.snapshot(&lpoptions).unwrap().default, None);
    // the user's own, once they chose
    set_user_default(&lpoptions, "Velha").unwrap();
    assert_eq!(
        client.snapshot(&lpoptions).unwrap().default.as_deref(),
        Some("Velha")
    );
    // a choice of a queue that is gone is none either
    set_user_default(&lpoptions, "Gone").unwrap();
    assert_eq!(client.snapshot(&lpoptions).unwrap().default, None);
}

#[test]
fn hostile_and_short_input_never_panics() {
    let header = [1u8, 1, 0, 0, 0, 0, 0, 1];
    let with = |rest: &[u8]| [&header[..], rest].concat();
    // (what, bytes, whether decode is expected to work)
    let cases: Vec<(&str, Vec<u8>, bool)> = vec![
        ("empty", vec![], false),
        ("short header", vec![1, 1, 0], false),
        ("no end tag", with(&[0x01]), false),
        ("end tag only", with(&[0x03]), true),
        (
            "attribute before any group",
            with(&[0x45, 0, 1, b'a', 0, 1, b'b', 0x03]),
            false,
        ),
        (
            "name length beyond the buffer",
            with(&[0x01, 0x45, 0xff, 0xff, b'a']),
            false,
        ),
        (
            "value length beyond the buffer",
            with(&[0x01, 0x45, 0, 1, b'a', 0xff, 0xff, b'b']),
            false,
        ),
        (
            "cut before the value length",
            with(&[0x01, 0x45, 0, 1, b'a']),
            false,
        ),
        (
            "integer of the wrong size",
            with(&[0x01, 0x21, 0, 1, b'a', 0, 2, 0, 1, 0x03]),
            true,
        ),
        (
            "a value with no name before any attribute",
            with(&[0x01, 0x45, 0, 0, 0, 1, b'b', 0x03]),
            true,
        ),
        (
            "text that is not UTF-8",
            with(&[0x01, 0x41, 0, 1, b'a', 0, 2, 0xff, 0xfe, 0x03]),
            true,
        ),
    ];
    for (what, bytes, ok) in cases {
        assert_eq!(ipp::decode(&bytes).is_ok(), ok, "{what}");
    }
    // every prefix of a good message either decodes or says why, never panics
    let mut good = ipp::Request::new(ipp::OP_GET_PRINTERS, 1);
    good.group(ipp::GROUP_PRINTER);
    good.keywords("requested-attributes", &["a", "b"]);
    let good = good.finish(b"doc").unwrap();
    for n in 0..good.len() {
        let _ = ipp::decode(&good[..n]);
    }
    assert!(ipp::decode(&good).is_ok());
}

#[test]
fn hostile_http_answers_never_panic() {
    let chunked = |chunks: &str| format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{chunks}");
    let broken = |what: &str| Err(ipp::Failure::Broken(what.into()));
    type Case = (&'static str, String, Result<Vec<u8>, ipp::Failure>);
    let cases: Vec<Case> = vec![
        (
            "plain",
            "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabc".into(),
            Ok(b"abc".to_vec()),
        ),
        (
            "headers with no body",
            "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\n".into(),
            Ok(vec![]),
        ),
        (
            "no end of headers",
            "HTTP/1.1 200 OK\r\nContent-Length: 3".into(),
            broken("no HTTP answer"),
        ),
        ("no status", "\r\n\r\nabc".into(), broken("no HTTP status")),
        (
            "garbage status",
            "HTTP/1.1 abc\r\n\r\n".into(),
            broken("no HTTP status"),
        ),
        (
            "401",
            "HTTP/1.1 401 Unauthorized\r\n\r\n".into(),
            Err(ipp::Failure::Unauthorized),
        ),
        (
            "403",
            "HTTP/1.1 403 Forbidden\r\n\r\n".into(),
            Err(ipp::Failure::Unauthorized),
        ),
        ("500", "HTTP/1.1 500 Oops\r\n\r\n".into(), broken("HTTP 500")),
        (
            "chunks",
            chunked("2\r\nab\r\n1\r\nc\r\n0\r\n\r\n"),
            Ok(b"abc".to_vec()),
        ),
        (
            "chunk size with an extension",
            chunked("3;x=y\r\nabc\r\n0\r\n\r\n"),
            Ok(b"abc".to_vec()),
        ),
        ("bad chunk size", chunked("zz\r\nab\r\n"), broken("bad chunk")),
        ("empty chunk size", chunked("\r\nab\r\n"), broken("bad chunk")),
        (
            "huge chunk size",
            chunked("ffffffffffffffff\r\nab\r\n"),
            broken("answer cut short"),
        ),
        (
            "too huge for usize",
            chunked("fffffffffffffffffff\r\nab\r\n"),
            broken("bad chunk"),
        ),
        (
            "chunk longer than the body",
            chunked("10\r\nab\r\n"),
            broken("answer cut short"),
        ),
        ("no chunk line end", chunked("2"), broken("bad chunk")),
        (
            "chunked, never ended",
            chunked("2\r\nab\r\n"),
            broken("bad chunk"),
        ),
    ];
    for (what, answer, expected) in cases {
        assert_eq!(ipp::split_http(answer.as_bytes()), expected, "{what}");
    }
}

#[test]
fn a_value_over_what_ipp_holds_is_refused_not_cut() {
    let mut request = ipp::Request::new(ipp::OP_GET_JOBS, 1);
    request.string(ipp::TAG_TEXT, "x", &"a".repeat(70_000));
    assert!(request.finish(&[]).is_err());
    let mut request = ipp::Request::new(ipp::OP_GET_JOBS, 1);
    request.string(ipp::TAG_TEXT, "x", &"a".repeat(65_535));
    assert!(request.finish(&[]).is_ok());
}

fn free(taken: &[&str], base: &str) -> String {
    koema_shell::printers::free_name(base, taken.iter().copied())
}

#[test]
fn adding_never_replaces_a_queue_and_names_stay_within_what_cups_takes() {
    let (client, _world, _) = setup("printers-add-collisions");
    // the same printer again: said, not added
    let again = client.add("Sala.local").unwrap_err();
    assert!(
        matches!(&again, Error::Refused(why) if why.contains("já existe")),
        "{again:?}"
    );
    // the same host on another port and path: queues of their own, none replaced
    assert_eq!(client.add("10.0.0.9").unwrap(), "10_0_0_9");
    assert_eq!(client.add("ipp://10.0.0.9:632/ipp/print").unwrap(), "10_0_0_9_2");
    assert_eq!(client.add("ipp://10.0.0.9:633/other").unwrap(), "10_0_0_9_3");
    // a name typed that is a queue already
    assert_eq!(client.add("Velha").unwrap(), "Velha_2");
    assert_eq!(client.printers().unwrap().len(), 3 + 4);
    // the case does not matter to CUPS
    assert_eq!(free(&["Sala"], "sala"), "sala_2");
    // 127 characters at most, suffix included
    let (_, name) = parse_address(&format!("{}.local", "a".repeat(200))).unwrap();
    assert_eq!(name.len(), 127);
    assert_eq!(free(&[&name], &name).len(), 127);
    assert!(free(&[&name], &name).ends_with("_2"));
}

#[test]
fn names_are_never_cut_and_are_escaped_in_uris() {
    let (client, world, _) = setup("printers-long-names");
    let long = "x".repeat(300);
    world
        .lock()
        .unwrap()
        .printers
        .push((long.clone(), 3, vec!["none"], false));
    let printers = client.printers().unwrap();
    assert!(printers.iter().any(|p| p.name == long), "the whole name");
    let _ = client.cancel("Sala 2/é", 1);
    let seen = world.lock().unwrap();
    let (path, message, _) = seen
        .seen
        .iter()
        .find(|(_, m, _)| m.code == ipp::OP_CANCEL_JOB)
        .unwrap();
    assert_eq!(path, "/printers/Sala%202%2F%C3%A9");
    assert_eq!(
        message.find(ipp::GROUP_OPERATION, "printer-uri").unwrap().str(),
        Some("ipp://localhost/printers/Sala%202%2F%C3%A9")
    );
}

#[test]
fn lpoptions_is_written_whole_and_read_with_any_blanks() {
    let dir = tmp("printers-lpoptions-blanks");
    let file = dir.join("lpoptions");
    std::fs::write(
        &file,
        "Default\tSala\tDuplex=None\nDest  Velha   PageSize=A4\n# a comment\n",
    )
    .unwrap();
    assert_eq!(user_default(&file).as_deref(), Some("Sala"));
    set_user_default(&file, "Velha").unwrap();
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "Dest Sala Duplex=None\nDefault Velha PageSize=A4\n# a comment\n"
    );
    // the same again changes nothing, and no temporary file is left
    set_user_default(&file, "Velha").unwrap();
    assert_eq!(user_default(&file).as_deref(), Some("Velha"));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn every_request_says_who_asks_so_cups_can_take_the_peer_for_a_system_group_user() {
    let (client, world, socket) = {
        let (_, world, dir) = setup("printers-peercred");
        let socket = dir.join("cups.sock");
        (Client::new(&socket, "ana"), world, socket)
    };
    client.printers().unwrap();
    client.remove("Sala").unwrap();
    // a name that cannot sit in a header is left out, not sent broken
    Client::new(&socket, "a\r\nb c").printers().unwrap();
    assert_eq!(world.lock().unwrap().auth, ["PeerCred ana", "PeerCred ana", ""]);
}

#[test]
fn a_queue_cups_browsed_keeps_cannot_be_removed() {
    let (client, world, _) = setup("printers-browsed");
    world.lock().unwrap().browsed = vec!["Sala".into()];
    let printers = client.printers().unwrap();
    assert!(
        printers[0].browsed && !printers[0].removable(),
        "it would be made again"
    );
    assert!(!printers[1].browsed && !printers[2].browsed);
    assert!(printers[2].removable(), "one added by hand can");
}

#[test]
fn the_users_jobs_of_every_queue_are_read_with_their_queue_and_reasons() {
    let (client, world, _) = setup("printers-user-jobs");
    {
        let mut world = world.lock().unwrap();
        world.jobs = vec![
            (3, "Sala".into(), "a.pdf".into(), 9),
            (4, "Fundos".into(), "b.pdf".into(), 7),
            (5, "Sala".into(), "c.pdf".into(), 5),
        ];
        world.reasons = vec![(4, "job-canceled-at-device")];
    }
    let done = client.user_jobs("completed", 50).unwrap();
    let ids: Vec<_> = done.iter().map(|j| (j.id, j.printer.as_str())).collect();
    assert_eq!(ids, [(3, "Sala"), (4, "Fundos")]);
    assert_eq!(done[1].reasons, ["job-canceled-at-device"]);
    assert_eq!(done[0].reasons, Vec::<String>::new());
    let waiting = client.user_jobs("not-completed", 50).unwrap();
    assert_eq!(waiting.iter().map(|j| j.id).collect::<Vec<_>>(), [5]);
    assert_eq!(waiting[0].state, JobState::Processing);
    let seen = world.lock().unwrap();
    let (path, message, _) = seen
        .seen
        .iter()
        .find(|(_, m, _)| m.code == ipp::OP_GET_JOBS)
        .unwrap();
    assert_eq!(path, "/");
    assert_eq!(
        message.find(ipp::GROUP_OPERATION, "my-jobs").unwrap().bool(),
        Some(true)
    );
}
