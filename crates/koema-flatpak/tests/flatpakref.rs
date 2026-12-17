//! A `.flatpakref` is hostile text: it is read, never run, and only Flathub's is accepted. The names
//! that reach the helper are checked too.
use koema_flatpak::{RefError, Request, flatpakref, flathub, validate};

fn flathub_ref(extra: &str) -> String {
    let key = glib::base64_encode(&flathub::key());
    format!(
        "[Flatpak Ref]\nTitle=Calculator\nName=org.gnome.Calculator\nBranch=stable\nUrl=https://dl.flathub.org/repo/\nIsRuntime=false\nSuggestRemoteName=flathub\n\
         RuntimeRepo=https://dl.flathub.org/repo/flathub.flatpakrepo\nGPGKey={key}\n{extra}"
    )
}

#[test]
fn flathubs_file_gives_the_app_and_a_plain_request() {
    let r = flatpakref::read(&flathub_ref("")).unwrap();
    assert_eq!((r.id.as_str(), r.branch.as_str(), r.title.as_deref()), ("org.gnome.Calculator", "stable", Some("Calculator")));
    assert_eq!(r.request(), Request::Install { remote: "flathub".into(), id: "org.gnome.Calculator".into(), branch: "stable".into() });
    // without a key or a runtime repository, the address is what counts; no branch is master
    let r = flatpakref::read("[Flatpak Ref]\nName=org.gnome.Calculator\nUrl=https://dl.flathub.org/repo\n").unwrap();
    assert_eq!(r.branch, "master");
}

#[test]
fn another_remote_is_refused_with_its_own_error() {
    let cases = [
        "[Flatpak Ref]\nName=org.example.App\nUrl=https://example.invalid/repo/\n".to_string(),
        "[Flatpak Ref]\nName=org.example.App\nUrl=http://dl.flathub.org/repo/\n".to_string(),
        "[Flatpak Ref]\nName=org.example.App\nUrl=https://dl.flathub.org.example.invalid/repo/\n".to_string(),
        "[Flatpak Ref]\nName=org.example.App\nUrl=file:///tmp/repo\n".to_string(),
        // Flathub's address with a key that is not Flathub's
        "[Flatpak Ref]\nName=org.example.App\nUrl=https://dl.flathub.org/repo/\nGPGKey=bWF5YmUgYSBrZXk=\n".to_string(),
        // Flathub's app, the runtimes from somewhere else
        flathub_ref("").replace("https://dl.flathub.org/repo/flathub.flatpakrepo", "https://example.invalid/runtimes.flatpakrepo"),
    ];
    for text in cases {
        match flatpakref::read(&text) {
            Err(RefError::OtherRemote(what)) => assert!(!what.contains('\n') && what.len() < 200, "{what}"),
            other => panic!("{text}: {other:?}"),
        }
    }
    let message = flatpakref::read(&cases_first()).unwrap_err().to_string();
    assert!(message.contains("example.invalid") && message.contains("só instala aplicativos do Flathub"), "{message}");
}

fn cases_first() -> String {
    "[Flatpak Ref]\nName=org.example.App\nUrl=https://example.invalid/repo/\n".into()
}

#[test]
fn hostile_files_are_only_errors() {
    let big = format!("[Flatpak Ref]\nName=org.example.App\nUrl=https://dl.flathub.org/repo/\nJunk={}\n", "a".repeat(70 * 1024));
    assert_eq!(flatpakref::read(&big), Err(RefError::TooBig));
    let invalid = [
        "".to_string(),
        "not a key file".to_string(),
        "[Flatpak Ref".to_string(),
        "[Other]\nName=org.example.App\nUrl=https://dl.flathub.org/repo/\n".to_string(),
        "[Flatpak Ref]\nUrl=https://dl.flathub.org/repo/\n".to_string(),
        "[Flatpak Ref]\nName=org.example.App\n".to_string(),
        "[Flatpak Ref]\nName=--install\nUrl=https://dl.flathub.org/repo/\n".to_string(),
        "[Flatpak Ref]\nName=../../etc/passwd\nUrl=https://dl.flathub.org/repo/\n".to_string(),
        "[Flatpak Ref]\nName=org.example.App\nBranch=-x\nUrl=https://dl.flathub.org/repo/\n".to_string(),
        "[Flatpak Ref]\nName=org.example.App/x\nUrl=https://dl.flathub.org/repo/\n".to_string(),
        "[Flatpak Ref]\nName=org.example.App\u{0}\nUrl=https://dl.flathub.org/repo/\n".to_string(),
        "\u{0}\u{0}".to_string(),
    ];
    for text in invalid {
        assert!(matches!(flatpakref::read(&text), Err(RefError::Invalid)), "{text:?}");
    }
    assert_eq!(flatpakref::read(&flathub_ref("").replace("IsRuntime=false", "IsRuntime=true")), Err(RefError::NotAnApp));
    // what the file says besides what is read is never followed: no key of it becomes an argument
    let r = flatpakref::read(&flathub_ref("Exec=/bin/sh -c evil\nDeploySideloadCollectionID=x\nCollectionID=org.example\n")).unwrap();
    assert_eq!(r.id, "org.gnome.Calculator");
    // a title is plain text
    let r = flatpakref::read(&flathub_ref("").replace("Title=Calculator", "Title=Calc\\nulator\u{202e}")).unwrap();
    assert!(!r.title.unwrap().contains('\u{202e}'));
}

#[test]
fn names_that_could_be_options_or_paths_are_not_names() {
    for good in ["org.gnome.Calculator", "com.github.user.My-App", "io.github.foo._bar", "a.b"] {
        assert!(validate::id(good), "{good}");
    }
    for bad in ["", "-x.y", "--help", "org", "org..x", ".org.x", "org.x.", "org/x.y", "org.1x", "org.x y", "org.x\n", "../x.y", "org.-x", &"a.".repeat(200)] {
        assert!(!validate::id(bad), "{bad:?}");
    }
    for good in ["stable", "23.08", "master", "beta+1", "_x", "1"] {
        assert!(validate::branch(good), "{good}");
    }
    for bad in ["", "-x", ".x", "a/b", "a b", "--branch=x", "a\0"] {
        assert!(!validate::branch(bad), "{bad:?}");
    }
    for good in ["flathub", "my-remote", "r.1", "_r"] {
        assert!(validate::remote(good), "{good}");
    }
    for bad in ["", "-r", ".r", "r/x", "r s", "--remote", "r=1"] {
        assert!(!validate::remote(bad), "{bad:?}");
    }
    assert!(validate::arch("x86_64") && validate::arch("aarch64") && !validate::arch("-x") && !validate::arch("x/y") && !validate::arch(""));
    let (kind, id, arch, branch) = validate::parse_ref("app/org.gnome.Calculator/x86_64/stable").unwrap();
    assert_eq!((kind, id, arch, branch), (validate::Kind::App, "org.gnome.Calculator", "x86_64", "stable"));
    for bad in ["app/org.x.y/x86_64", "app/org.x.y/x86_64/stable/extra", "--app/org.x.y/x86_64/stable", "file/org.x.y/x86_64/stable", "app/-x.y/x86_64/stable", "app/org.x.y/x86_64/-x"] {
        assert!(validate::parse_ref(bad).is_none(), "{bad}");
    }
}
