//! What the pages learn of koemaWM: a socket answering as the canal de consultas does
//! (`docs/canal-de-consultas.md`) goes in, what koemaWM is running comes out.

use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixListener,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use koema_config::{
    koemawm::{Level, Quality},
    shortcuts::Modifier,
};
use koema_painel::query::{self, Running};

use super::config_dir;

/// A socket that answers each request with the line given for its query, as koemaWM would, and
/// a query not given with an error, as an older koemaWM does.
fn koemawm(name: &str, answers: &'static [(&'static str, &'static str)]) -> PathBuf {
    koemawm_counting(name, answers).0
}

/// [`koemawm`], and how many connections it took.
fn koemawm_counting(
    name: &str,
    answers: &'static [(&'static str, &'static str)],
) -> (PathBuf, Arc<AtomicUsize>) {
    let socket = config_dir(name).join("koemawm.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let connections = Arc::new(AtomicUsize::new(0));
    let counted = connections.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let stream = stream.unwrap();
            counted.fetch_add(1, Ordering::SeqCst);
            let mut writer = stream.try_clone().unwrap();
            for request in BufReader::new(stream).lines() {
                let request = request.unwrap();
                let answer = answers
                    .iter()
                    .find(|(query, _)| request.contains(&format!("\"{query}\"")))
                    .map_or(r#"{"version":1,"error":"unknown query"}"#, |(_, answer)| answer);
                writeln!(writer, "{answer}").unwrap();
            }
        }
    });
    (socket, connections)
}

#[test]
fn the_real_session_answers_its_mode_its_touchpads_and_its_layouts() {
    let socket = koemawm(
        "query-real",
        &[
            (
                "session",
                r#"{"version":1,"ok":{"mode":"real-session","modifier":"super"}}"#,
            ),
            (
                "input-devices",
                r#"{"version":1,"ok":{"keyboards":1,"mice":1,"touchpads":0}}"#,
            ),
            (
                "keyboard",
                r#"{"version":1,"ok":{"layouts":[{"layout":"br","variant":"","name":"Portuguese (Brazil)"},{"layout":"us","variant":"intl","name":"English (US, intl., with dead keys)"}],"active":1}}"#,
            ),
        ],
    );
    assert_eq!(
        query::running_at(&socket),
        Some(Running {
            window_mode: false,
            modifier: Some(Modifier::Super),
            touchpads: Some(0),
            layouts: vec![
                "Portuguese (Brazil)".into(),
                "English (US, intl., with dead keys)".into()
            ],
            ..Running::default()
        })
    );
}

#[test]
fn in_window_mode_the_touchpads_are_not_known() {
    let socket = koemawm(
        "query-window",
        &[
            (
                "session",
                r#"{"version":1,"ok":{"mode":"window","modifier":"alt"}}"#,
            ),
            ("input-devices", r#"{"version":1,"ok":null}"#),
            (
                "keyboard",
                r#"{"version":1,"ok":{"layouts":[{"layout":null,"variant":null,"name":"English (US)"}],"active":0}}"#,
            ),
        ],
    );
    assert_eq!(
        query::running_at(&socket),
        Some(Running {
            window_mode: true,
            modifier: Some(Modifier::Alt),
            touchpads: None,
            layouts: vec!["English (US)".into()],
            ..Running::default()
        })
    );
}

#[test]
fn no_socket_or_a_socket_nobody_answers_is_outside_koemawm() {
    let dir = config_dir("query-none");
    assert_eq!(query::running_at(&dir.join("gone.sock")), None);
    // a file left behind by a koemaWM that is gone
    std::fs::write(dir.join("stale.sock"), "").unwrap();
    assert_eq!(query::running_at(&dir.join("stale.sock")), None);
    // an answer that is not the canal's
    let socket = koemawm(
        "query-wrong",
        &[
            ("session", r#"{"version":1,"error":"unknown query"}"#),
            ("input-devices", "not json"),
            ("keyboard", "{}"),
        ],
    );
    assert_eq!(query::running_at(&socket), None);
}

/// Review, item 13: what the pages learn of koemaWM is asked on one connection, the run mode's
/// modifier with it, as the window waits for the answers.
#[test]
fn the_pages_ask_koemawm_once() {
    let (socket, connections) = koemawm_counting(
        "query-once",
        &[
            (
                "session",
                r#"{"version":1,"ok":{"mode":"window","modifier":"alt"}}"#,
            ),
            ("input-devices", r#"{"version":1,"ok":null}"#),
            ("keyboard", r#"{"version":1,"ok":{"layouts":[],"active":0}}"#),
        ],
    );
    let running = query::running_at(&socket).unwrap();
    assert_eq!(running.modifier, Some(Modifier::Alt));
    assert_eq!(connections.load(Ordering::SeqCst), 1);
}

/// The quality koemaWM read in the file, the level it draws at and its renderer, for
/// the Efeitos de Fundo page; a koemaWM without the query still answers the rest.
#[test]
fn the_effects_answer_says_the_quality_read_the_level_in_force_and_the_renderer() {
    let socket = koemawm(
        "query-effects",
        &[
            (
                "session",
                r#"{"version":1,"ok":{"mode":"real-session","modifier":"super"}}"#,
            ),
            ("input-devices", r#"{"version":1,"ok":null}"#),
            ("keyboard", r#"{"version":1,"ok":{"layouts":[],"active":0}}"#),
            (
                "effects",
                r#"{"version":1,"ok":{"quality":"auto","in_force":"low","renderer":"llvmpipe (LLVM 21.1.8, 256 bits)"}}"#,
            ),
        ],
    );
    let running = query::running_at(&socket).unwrap();
    assert_eq!(
        (running.quality, running.in_force, running.renderer.as_deref()),
        (
            Some(Quality::Auto),
            Some(Level::Low),
            Some("llvmpipe (LLVM 21.1.8, 256 bits)")
        )
    );

    let older = koemawm(
        "query-effects-older",
        &[
            (
                "session",
                r#"{"version":1,"ok":{"mode":"window","modifier":"alt"}}"#,
            ),
            ("input-devices", r#"{"version":1,"ok":null}"#),
            ("keyboard", r#"{"version":1,"ok":{"layouts":[],"active":0}}"#),
        ],
    );
    let running = query::running_at(&older).expect("the rest answered");
    assert!(running.window_mode);
    assert_eq!(
        (running.quality, running.in_force, running.renderer),
        (None, None, None)
    );
}
