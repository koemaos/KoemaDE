//! The helper's file editing, on temporary files and fake `passwd`, `shells` and `login.defs`: the
//! machine's own files are never read or written.

use std::{
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
};

use koema_autologin::{Action, Error, System, apply, current_user, edit, parse_args, valid_login};

const FILE: &str = "# the login screen\n[terminal]\nvt = 1\n\n[default_session]\ncommand = \"koema-comp --login -c koema-login\"\nuser = \"greeter\"\n";
const ON_MARIA: &str = "[initial_session]\ncommand = \"koema-comp --real-session\"\nuser = \"maria\"\n";

fn folder(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("autologin-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A system with maria (1000, bash), joao (60001, bash: out of range), root (0), daemon (1001,
/// nologin), ghost (1002, a shell that /etc/shells does not list), and `UID_MIN` 1000.
fn system(dir: &Path) -> System {
    std::fs::write(
        dir.join("passwd"),
        "root:x:0:0::/root:/bin/bash\nmaria:x:1000:1000::/home/maria:/bin/bash\njoao:x:60001:60001::/home/joao:/bin/bash\n\
         daemon:x:1001:1001::/:/usr/bin/nologin\nghost:x:1002:1002::/home/ghost:/opt/odd\n\
         pedro:x:1003:1003::/home/pedro:/bin/bash\n",
    )
    .unwrap();
    // maria's password is set; pedro's is expired (last change 0: "set on first login")
    std::fs::write(
        dir.join("shadow"),
        "maria:$6$x:20000:0:99999:7:::\npedro::0:0:99999:7:::\n",
    )
    .unwrap();
    std::fs::write(dir.join("shells"), "# shells\n/bin/bash\n/usr/bin/nologin\n").unwrap();
    std::fs::write(
        dir.join("login.defs"),
        "# UID_MIN 5\nUID_MIN\t1000\nUID_MAX 60000\n",
    )
    .unwrap();
    System {
        passwd: dir.join("passwd"),
        shells: dir.join("shells"),
        login_defs: dir.join("login.defs"),
        shadow: dir.join("shadow"),
    }
}

#[test]
fn an_expired_password_is_refused_and_nothing_is_written() {
    let dir = folder("expired");
    let system = system(&dir);
    assert!(system.is_normal("pedro") && system.password_expired("pedro"));
    assert!(!system.password_expired("maria") && !system.password_expired("nobody"));
    let target = dir.join("koemaos.toml");
    std::fs::write(&target, FILE).unwrap();
    assert_eq!(apply(&target, &on("pedro"), &system), Err(Error::Expired));
    assert_eq!(Error::Expired.code(), 8);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), FILE);
}

fn on(user: &str) -> Action {
    Action::On(user.to_owned())
}

#[test]
fn a_section_is_added_at_the_end_and_removed_again() {
    let added = edit(FILE, Some("maria"));
    assert_eq!(added, format!("{FILE}\n{ON_MARIA}"));
    assert_eq!(current_user(&added).as_deref(), Some("maria"));
    assert_eq!(
        edit(&added, None),
        FILE,
        "the blank line edit put goes with the section"
    );
    // a file that had blank lines of its own at the end keeps them
    let own = format!("{FILE}\n\n");
    assert_eq!(edit(&edit(&own, Some("maria")), None), own);
    assert_eq!(current_user(FILE), None);
    // a file without the final newline, and an empty one
    assert_eq!(
        edit("[a]\nx = 1", Some("maria")),
        format!("[a]\nx = 1\n\n{ON_MARIA}")
    );
    assert_eq!(edit("", Some("maria")), ON_MARIA);
    assert_eq!(edit("", None), "");
}

#[test]
fn a_section_is_replaced_in_place_and_the_rest_is_kept() {
    let text = format!("# top\n[initial_session]\n# who\ncommand = \"x\"\nuser = \"joao\"\n\n{FILE}");
    let replaced = edit(&text, Some("maria"));
    assert_eq!(replaced, format!("# top\n{ON_MARIA}# who\n\n{FILE}"));
    assert_eq!(current_user(&replaced).as_deref(), Some("maria"));
    // doing it twice changes nothing more, and neither does turning off what is off
    assert_eq!(edit(&replaced, Some("maria")), replaced);
    assert_eq!(edit(FILE, None), FILE);
    // off: the section's keys go, its comment and blank lines and the other sections stay
    assert_eq!(edit(&text, None), format!("# top\n# who\n\n{FILE}"));
    // the section last in the file, and a header with spaces, a comment, and other tables near
    let spaced = "[a]\n  [ initial_session ]  # c\nuser = \"x\"\n[[b]]\nz = 2\n";
    assert_eq!(edit(spaced, None), "[a]\n[[b]]\nz = 2\n");
    assert_eq!(current_user(spaced).as_deref(), Some("x"));
    assert_eq!(
        current_user("[a]\nuser = \"x\"\n"),
        None,
        "a user of another section"
    );
}

#[test]
fn the_arguments_are_exactly_on_user_or_off() {
    let args = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
    assert_eq!(parse_args(&args(&["off"])), Ok(Action::Off));
    assert_eq!(parse_args(&args(&["on", "maria"])), Ok(on("maria")));
    for bad in [
        &[][..],
        &["on"],
        &["off", "maria"],
        &["on", "maria", "x"],
        &["ON", "maria"],
        &["--help"],
        &["on", ""],
    ] {
        assert!(
            matches!(parse_args(&args(bad)), Err(Error::Usage | Error::BadName)),
            "{bad:?}"
        );
    }
    for bad in [
        "Maria",
        "1abc",
        "-a",
        "a b",
        "a\"b",
        "a\nb",
        "a/b",
        "../etc",
        &"a".repeat(33),
    ] {
        assert_eq!(parse_args(&args(&["on", bad])), Err(Error::BadName), "{bad:?}");
        assert!(!valid_login(bad));
    }
    assert!(valid_login("maria_2-x") && valid_login("_a") && valid_login(&"a".repeat(32)));
}

#[test]
fn only_a_normal_account_is_taken() {
    let dir = folder("normal");
    let system = system(&dir);
    assert!(system.is_normal("maria"));
    for not in ["root", "joao", "daemon", "ghost", "nobody", "mari"] {
        assert!(!system.is_normal(not), "{not}");
    }
    let target = dir.join("koemaos.toml");
    std::fs::write(&target, FILE).unwrap();
    for not in ["root", "joao", "daemon", "ghost", "nobody"] {
        assert_eq!(apply(&target, &on(not), &system), Err(Error::NotNormal), "{not}");
    }
    assert_eq!(apply(&target, &on("Maria"), &system), Err(Error::BadName));
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        FILE,
        "nothing was written"
    );
}

#[test]
fn the_file_is_written_whole_with_its_mode_and_nothing_left_behind() {
    let dir = folder("write");
    let system = system(&dir);
    let target = dir.join("koemaos.toml");
    std::fs::write(&target, FILE).unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
    let before = std::fs::metadata(&target).unwrap();
    apply(&target, &on("maria"), &system).unwrap();
    assert_eq!(
        std::fs::read_to_string(&target).unwrap(),
        format!("{FILE}\n{ON_MARIA}")
    );
    let after = std::fs::metadata(&target).unwrap();
    assert_eq!(after.mode() & 0o7777, 0o640);
    assert_eq!((after.uid(), after.gid()), (before.uid(), before.gid()));
    assert_ne!(after.ino(), before.ino(), "renamed over, not written in place");
    apply(&target, &Action::Off, &system).unwrap();
    assert_eq!(std::fs::read_to_string(&target).unwrap(), FILE);
    assert_eq!(std::fs::metadata(&target).unwrap().mode() & 0o7777, 0o640);
    let mut left: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    left.sort();
    assert_eq!(left, ["koemaos.toml", "login.defs", "passwd", "shadow", "shells"]);
}

#[test]
fn a_link_a_missing_file_and_a_folder_are_refused() {
    let dir = folder("refuse");
    let system = system(&dir);
    let real = dir.join("real.toml");
    std::fs::write(&real, FILE).unwrap();
    let link = dir.join("koemaos.toml");
    symlink(&real, &link).unwrap();
    assert_eq!(apply(&link, &on("maria"), &system), Err(Error::NotRegular));
    assert_eq!(apply(&link, &Action::Off, &system), Err(Error::NotRegular));
    assert_eq!(
        std::fs::read_to_string(&real).unwrap(),
        FILE,
        "the file behind the link is untouched"
    );
    assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    // a link that leads nowhere is a link too
    let dangling = dir.join("dangling.toml");
    symlink(dir.join("nowhere"), &dangling).unwrap();
    assert_eq!(apply(&dangling, &on("maria"), &system), Err(Error::NotRegular));
    assert_eq!(
        apply(&dir.join("absent.toml"), &on("maria"), &system),
        Err(Error::NoFile)
    );
    assert_eq!(apply(&dir, &on("maria"), &system), Err(Error::NotRegular));
    assert_eq!(Error::NoFile.code(), 5);
}

mod round_trip {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        // on and off, once or ten times, gives the same bytes back
        #[test]
        fn on_and_off_gives_the_file_back(
            body in "([a-z#=\\[\\]\" ]{0,12}\n){0,6}",
            blanks in 0usize..4,
            times in 1usize..10,
        ) {
            prop_assume!(current_user(&body).is_none() && !body.contains("initial_session"));
            let file = format!("{body}{}", "\n".repeat(blanks));
            let mut text = file.clone();
            for _ in 0..times {
                text = edit(&edit(&text, Some("maria")), None);
            }
            prop_assert_eq!(text, file);
        }
    }
}
