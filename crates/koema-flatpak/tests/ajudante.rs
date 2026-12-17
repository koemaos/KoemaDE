//! The helper dying, missing, lying or not listening: with scripts that stand in for it. Whatever it
//! does, it is an error of its own here and never more than that.
mod common;

use std::{fs, path::Path, time::{Duration, Instant}};

use common::{cancel, fake_helper, scratch};
use gio::prelude::CancellableExt;
use koema_flatpak::{Action, Error, Flatpak, Kind, Operation, Plan, Request};

fn flatpak(helper: &Path) -> Flatpak {
    Flatpak::with(helper.into(), Vec::new(), helper.parent().unwrap().join("var-app"))
}

fn one_op_plan() -> Plan {
    let op = Operation {
        action: Action::Install,
        kind: Kind::App,
        id: "org.test.App".into(),
        arch: "x86_64".into(),
        branch: "stable".into(),
        remote: "tr".into(),
        commit: "aa".into(),
        download: 10,
        on_disk: 20,
        eol: None,
        eol_rebase: None,
        metadata: String::new(),
        old_metadata: String::new(),
    };
    Plan { request: Request::Install { remote: "tr".into(), id: "org.test.App".into(), branch: "stable".into() }, operations: vec![op], download: 10, on_disk: 20 }
}

const BAD_STATE: &str = r#"{"State":{"flatpak":true,"version":null,"path":null,"remotes":[],"installed":[{"id":"../x","name":"x","kind":"app","arch":"x86_64","branch":"stable","version":null,"size":1,"remote":"tr","commit":"aa","eol":null,"eol_rebase":null,"pinned":false,"masked":false}]}}"#;

#[test]
fn a_helper_that_is_missing_is_an_error_and_one_without_the_library_is_no_flatpak() {
    let dir = scratch("ajudante-falta");
    assert!(matches!(flatpak(&dir.join("nowhere")).state(&cancel()), Err(Error::HelperMissing)));
    // the dynamic loader's exit code when libflatpak is not there
    let no_lib = fake_helper(&dir, "sem-biblioteca", "exit 127");
    let state = flatpak(&no_lib).state(&cancel()).unwrap();
    assert!(!state.flatpak && state.installed.is_empty() && state.remotes.is_empty());
    assert!(matches!(flatpak(&no_lib).plan(&Request::Update { id: None }, &cancel()), Err(Error::FlatpakMissing)));
    assert!(matches!(flatpak(&no_lib).add_flathub(&cancel()), Err(Error::FlatpakMissing)));
}

#[test]
fn a_helper_killed_in_the_middle_is_an_error_of_its_own() {
    let dir = scratch("ajudante-morto");
    let h = fake_helper(&dir, "morto", r#"read line; echo '{"Progress":{"index":0,"phase":"started","percent":0}}'; kill -9 $$"#);
    let mut seen = 0;
    let result = flatpak(&h).run(&one_op_plan(), &mut |_| seen += 1, &cancel());
    assert!(matches!(result, Err(Error::HelperDied(None))), "{result:?}");
    assert_eq!(seen, 1, "what it said before dying was heard");
    // ended by itself without an answer
    let h = fake_helper(&dir, "sai", "read line; exit 3");
    assert!(matches!(flatpak(&h).state(&cancel()), Err(Error::HelperDied(Some(3)))));
}

#[test]
fn a_helper_that_writes_nonsense_is_stopped() {
    let dir = scratch("ajudante-lixo");
    let cases = [
        ("texto", "read line; echo 'this is not json'".to_string()),
        ("tipo", r#"read line; echo '{"Planned":[]}'"#.to_string()),
        ("id-ruim", format!("read line; echo '{BAD_STATE}'")),
        ("gigante", "read line; head -c 9000000 /dev/zero | tr '\\0' 'a'; echo".to_string()),
        ("sem-fim", "read line; printf '{\"Ran\"'".to_string()),
    ];
    for (name, body) in cases {
        let h = fake_helper(&dir, name, &body);
        let result = flatpak(&h).state(&cancel());
        match name {
            // it ended in the middle of a line: it died, and what it half said is not taken for an answer
            "sem-fim" => assert!(matches!(result, Err(Error::HelperDied(_))), "{name}: {result:?}"),
            _ => assert!(matches!(result, Err(Error::HelperNonsense)), "{name}: {result:?}"),
        }
    }
    // the same for the answer to a plan and to a run
    let h = fake_helper(&dir, "plano", r#"read line; echo '"Ran"'"#);
    assert!(matches!(flatpak(&h).plan(&Request::Update { id: None }, &cancel()), Err(Error::HelperNonsense)));
    let h = fake_helper(&dir, "execucao", r#"read line; echo '{"Progress":{"index":7,"phase":"working","percent":5}}'; echo '"Ran"'"#);
    assert!(matches!(flatpak(&h).run(&one_op_plan(), &mut |_| {}, &cancel()), Err(Error::HelperNonsense)));
}

#[test]
fn a_failure_the_helper_tells_is_told_in_plain_words() {
    let dir = scratch("ajudante-falha");
    for (json, check) in [
        (r#"{"Failed":{"failure":"Offline","detail":""}}"#, "Sem conexão"),
        (r#"{"Failed":{"failure":"NoSpace","detail":""}}"#, "espaço"),
        (r#"{"Failed":{"failure":"NotAuthorized","detail":""}}"#, "senha foi recusada"),
        (r#"{"Failed":{"failure":{"EndOfLife":"old"},"detail":""}}"#, "não é mais mantido"),
        (r#"{"Failed":{"failure":{"NeedsRemote":"https://x.invalid/repo"},"detail":""}}"#, "precisa do repositório"),
        (r#"{"Failed":{"failure":"AlreadyInstalled","detail":""}}"#, "já está instalado"),
        (r#"{"Failed":{"failure":"PlanChanged","detail":""}}"#, "mudou desde que você viu"),
        (r#"{"Failed":{"failure":"Other","detail":"something odd\nwith a line"}}"#, "something odd with a line"),
    ] {
        let h = fake_helper(&dir, "falha", &format!("read line; echo '{json}'"));
        let error = flatpak(&h).plan(&Request::Update { id: None }, &cancel()).unwrap_err();
        assert!(error.to_string().contains(check), "{error}");
    }
}

#[test]
fn cancelling_closes_the_helpers_input_and_a_helper_that_does_not_listen_is_killed() {
    let dir = scratch("ajudante-cancelar");
    // one that listens: it ends when its standard input does
    let polite = fake_helper(&dir, "educado", "read line; cat > /dev/null");
    let stop = cancel();
    let stopper = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        stopper.cancel();
    });
    let start = Instant::now();
    assert!(matches!(flatpak(&polite).run(&one_op_plan(), &mut |_| {}, &stop), Err(Error::Cancelled)));
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
    // one that does not: it is killed after the grace time
    let deaf = fake_helper(&dir, "surdo", "exec sleep 300");
    let stop = cancel();
    let stopper = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        stopper.cancel();
    });
    let start = Instant::now();
    assert!(matches!(flatpak(&deaf).run(&one_op_plan(), &mut |_| {}, &stop), Err(Error::Cancelled)));
    let took = start.elapsed();
    assert!(took >= koema_flatpak::helper::GRACE && took < koema_flatpak::helper::GRACE + Duration::from_secs(10), "{took:?}");
    // already cancelled: it is not even started
    assert!(matches!(flatpak(&deaf).state(&stop), Err(Error::Cancelled)));
}

#[test]
fn what_it_says_is_checked_a_second_time_names_and_texts() {
    let dir = scratch("ajudante-texto");
    let rlo = '\u{202e}';
    let state = format!(
        r#"{{"State":{{"flatpak":true,"version":"1.18.6","path":"/x/y","remotes":[{{"name":"flathub","title":"Flat{rlo}hub\nTitle","url":"https://a.invalid/","gpg_verify":true,"disabled":false,"real_flathub":false}}],"installed":[]}}}}"#
    );
    let h = fake_helper(&dir, "texto", &format!("read line; echo '{state}'"));
    let state = flatpak(&h).state(&cancel()).unwrap();
    assert_eq!(state.remotes[0].title, "Flathub Title", "the direction override and the line break are gone");
    let h = fake_helper(&dir, "caminho", &format!("read line; echo '{}'", state_with_path("../etc")));
    assert!(matches!(flatpak(&h).state(&cancel()), Err(Error::HelperNonsense)));
}

fn state_with_path(path: &str) -> String {
    format!(r#"{{"State":{{"flatpak":true,"version":null,"path":"{path}","remotes":[],"installed":[]}}}}"#)
}

#[test]
fn the_real_helper_without_the_library_is_no_flatpak() {
    // the real helper in a sandbox where libflatpak is an empty file: what an image without flatpak is
    let dir = scratch("ajudante-sem-biblioteca");
    let lib = fs::canonicalize("/usr/lib/libflatpak.so.0").expect("libflatpak is installed where the tests run");
    let script = fake_helper(
        &dir,
        "sem-flatpak",
        &format!(
            "exec bwrap --bind / / --dev-bind /dev /dev --ro-bind /dev/null '{}' '{}' \"$@\"",
            lib.display(),
            common::HELPER
        ),
    );
    let flatpak = flatpak(&script);
    let state = flatpak.state(&cancel()).unwrap();
    assert!(!state.flatpak && state.installed.is_empty());
    assert!(matches!(flatpak.plan(&Request::Update { id: None }, &cancel()), Err(Error::FlatpakMissing)));
}
