//! The permissions in plain words, from the app's `metadata`: the order, what an update adds, what is
//! not known, and what hostile metadata does.
use koema_flatpak::{Permission, Severity, permissions};

fn md(context: &str) -> String {
    format!("[Application]\nname=org.test.App\nruntime=org.test.Platform/x86_64/1\ncommand=test\n\n[Context]\n{context}\n")
}

fn keys(items: &[Permission]) -> Vec<&str> {
    items.iter().map(|p| p.key.as_str()).collect()
}

fn find<'a>(items: &'a [Permission], key: &str) -> &'a Permission {
    items.iter().find(|p| p.key == key).unwrap_or_else(|| panic!("{key} in {:?}", keys(items)))
}

#[test]
fn each_permission_has_a_sentence_a_severity_and_a_reason() {
    let review = permissions::review(&md("shared=network;ipc;\nsockets=x11;wayland;pulseaudio;ssh-auth;\ndevices=dri;all;\nfilesystems=home;xdg-download:ro;/opt/x;~/.ssh;host:ro;\nfeatures=devel;bluetooth;"));
    let item = |key: &str| find(&review.items, key);
    assert_eq!(item("shared=network").sentence, "Usa a internet");
    assert_eq!(item("sockets=x11").sentence, "Vê tudo o que você digita em aplicativos antigos");
    assert_eq!(item("sockets=x11").severity, Severity::High);
    assert_eq!(item("filesystems=home").sentence, "Lê e altera todos os seus arquivos pessoais");
    assert_eq!(item("filesystems=host:ro").sentence, "Lê todos os arquivos do computador");
    assert_eq!(item("filesystems=xdg-download:ro").sentence, "Lê a sua pasta Downloads");
    assert_eq!(item("filesystems=xdg-download:ro").severity, Severity::Medium);
    assert_eq!(item("filesystems=/opt/x").sentence, "Lê e altera a pasta /opt/x");
    assert_eq!(item("filesystems=~/.ssh").severity, Severity::High, "keys and passwords are worse than a folder");
    assert_eq!(item("devices=all").severity, Severity::High);
    assert_eq!(item("devices=dri").severity, Severity::Low);
    assert_eq!(item("sockets=pulseaudio").severity, Severity::Medium);
    assert_eq!(item("features=devel").severity, Severity::Medium);
    assert!(review.items.iter().all(|p| !p.sentence.is_empty() && !p.reason.is_empty() && !p.key.is_empty()));
    // in the order of what matters
    let severities: Vec<_> = review.items.iter().map(|p| p.severity).collect();
    assert!(severities.windows(2).all(|w| w[0] <= w[1]), "{severities:?}");
    assert_eq!(severities[0], Severity::High);
    assert_eq!(*severities.last().unwrap(), Severity::Low);
    assert!(review.overall.contains("acessos muito amplos"));
}

#[test]
fn the_buses_and_the_other_groups() {
    let text = format!(
        "{}\n[Session Bus Policy]\norg.freedesktop.secrets=talk\norg.freedesktop.Notifications=talk\norg.test.App.*=own\norg.gnome.Foo=see\norg.x.Hidden=none\n\n[System Bus Policy]\norg.freedesktop.NetworkManager=talk\n\n[Environment]\nFOO=bar\n\n[Extra Data]\nname=x\nuri=https://example.invalid/x\n",
        md("sockets=session-bus;system-bus;")
    );
    let items = permissions::read(&text);
    assert_eq!(find(&items, "sockets=session-bus").severity, Severity::High);
    assert_eq!(find(&items, "session-bus=org.freedesktop.secrets=talk").severity, Severity::High);
    assert_eq!(find(&items, "session-bus=org.freedesktop.Notifications=talk").severity, Severity::Low);
    assert_eq!(find(&items, "session-bus=org.test.App.*=own").severity, Severity::Low, "its own name");
    assert_eq!(find(&items, "session-bus=org.gnome.Foo=see").severity, Severity::Low);
    assert!(!keys(&items).iter().any(|k| k.contains("Hidden")), "none is no access");
    assert_eq!(find(&items, "system-bus=org.freedesktop.NetworkManager=talk").severity, Severity::Medium);
    assert_eq!(find(&items, "extra-data").severity, Severity::Medium);
    assert!(items.iter().any(|p| p.key == "environment" && p.severity == Severity::Low));
}

#[test]
fn what_is_not_known_is_said_and_never_left_out() {
    let text = format!(
        "{}\n[Policy Wayland]\nfoo=bar\n\n[Weird Group]\nx=y\n",
        md("sockets=x11;holodeck;\nwarp=9;\nfilesystems=weird-place;\nfeatures=time-travel;\nshared=telepathy;\ndevices=hologram;")
    );
    let review = permissions::review(&text);
    let unknown: Vec<_> = review.items.iter().filter(|p| p.severity == Severity::Unknown).map(|p| p.key.as_str()).collect();
    for expected in ["sockets=holodeck", "Context.warp", "filesystems=weird-place", "features=time-travel", "shared=telepathy", "devices=hologram", "group=Policy Wayland", "group=Weird Group"] {
        assert!(unknown.contains(&expected), "{expected} in {unknown:?}");
    }
    assert!(review.items.iter().filter(|p| p.severity == Severity::Unknown).all(|p| p.sentence.contains("não reconhece")));
    // after the medium ones and before the low ones
    let at = |s: Severity| review.items.iter().position(|p| p.severity == s);
    assert!(at(Severity::High) < at(Severity::Unknown) && at(Severity::Unknown) < at(Severity::Low) || at(Severity::Low).is_none());
    // and it is in the line at the top even when nothing is worse
    let only = permissions::review(&md("sockets=holodeck;"));
    assert!(only.overall.contains("não reconhece"), "{}", only.overall);
}

#[test]
fn the_groups_that_grant_nothing_are_not_listed_and_an_unknown_one_is_listed_once() {
    let text = format!(
        "{}\n[Build]\nbuilt-by=x\n\n[Instance]\ninstance-id=1\n\n[Extension org.x.Y]\ndirectory=y\n\n[ExtensionOf]\nref=app/x\n\n[Mystery]\na=b\n",
        md("sockets=x11;")
    );
    let review = permissions::review(&text);
    let listed = keys(&review.items);
    assert!(!listed.iter().any(|k| k.starts_with("group=") && *k != "group=Mystery"), "{listed:?}");
    assert_eq!(listed.iter().filter(|k| **k == "group=Mystery").count(), 1);
}

#[test]
fn conditions_and_denials_follow_the_documents_rules() {
    let items = permissions::read(&md("sockets=wayland;if:x11:!has-wayland;!ssh-auth;if:pcsc:false;\nshared=network;!ipc;"));
    assert!(keys(&items).contains(&"sockets=x11"), "a condition that is sometimes true grants it sometimes");
    assert!(find(&items, "sockets=x11").reason.contains("Só quando"));
    assert!(!keys(&items).iter().any(|k| k.contains("ssh-auth") || k.contains("pcsc") || k.contains("ipc")), "{:?}", keys(&items));
    // a plain grant next to a conditional one is a plain grant
    let items = permissions::read(&md("sockets=x11;if:x11:!has-wayland;"));
    assert!(!find(&items, "sockets=x11").reason.contains("Só quando"));
}

#[test]
fn an_update_says_what_it_adds_to_what_was_there() {
    let old = md("shared=network;\nfilesystems=xdg-download:ro;");
    let new = md("shared=network;\nsockets=x11;\nfilesystems=xdg-download;home:ro;\ndevices=dri;");
    let added = permissions::update_adds(&old, &new);
    // read only became read and write: that is another permission
    assert_eq!(keys(&added), ["sockets=x11", "filesystems=home:ro", "filesystems=xdg-download", "devices=dri"]);
    assert!(permissions::update_adds(&new, &old).is_empty(), "less is nothing to say");
    assert!(permissions::update_adds(&old, &old).is_empty());
}

#[test]
fn no_permissions_is_never_said_to_be_safe() {
    for text in [md(""), md("shared=network;"), md("sockets=x11;"), "".to_string(), "garbage".to_string()] {
        let review = permissions::review(&text);
        let all = format!("{} {}", review.overall, review.items.iter().map(|p| format!("{} {}", p.sentence, p.reason)).collect::<Vec<_>>().join(" ")).to_lowercase();
        assert!(!all.contains("seguro") && !all.contains("safe"), "{all}");
    }
    assert!(permissions::review(&md("")).overall.contains("não garante"));
}

#[test]
fn hostile_metadata_comes_out_as_unknown_or_plain_text() {
    // too big, not text, no groups, a line that is not a key file
    for text in ["x".repeat(300 * 1024), "\u{0}\u{1}\u{2}[".into(), "[Context\nsockets=x11".into(), "[Context]\nsockets".into(), "=".into()] {
        let items = permissions::read(&text);
        assert!(items.iter().all(|p| p.severity == Severity::Unknown || p.severity == Severity::High), "{:?}", keys(&items));
    }
    // names that try to look like something else: control characters, a direction override, a huge name
    let long = "a".repeat(5000);
    let text = format!("{}\n[Session Bus Policy]\norg.x.Name\u{202e}evil=talk\n{long}=talk\n", md("filesystems=/tmp/a\u{202e}b;/tmp/line\\nbreak;"));
    for p in permissions::read(&text) {
        assert!(!p.sentence.contains('\u{202e}') && !p.sentence.contains('\n') && p.sentence.chars().count() < 300, "{}", p.sentence);
    }
    // thousands of entries do not turn into thousands of lines of anything but the file's own
    let many = (0..3000).map(|n| format!("/tmp/{n}")).collect::<Vec<_>>().join(";");
    assert_eq!(permissions::read(&md(&format!("filesystems={many};"))).len(), 3000);
    // the same key twice is one permission
    assert_eq!(permissions::read(&md("sockets=x11;x11;x11;")).len(), 1);
}

#[test]
fn the_folders_that_decide_what_the_system_opens_are_high() {
    let items = permissions::read(&md("filesystems=xdg-data/flatpak;xdg-config/autostart:ro;xdg-data/applications/x;xdg-config/foo;xdg-data;"));
    assert_eq!(find(&items, "filesystems=xdg-data/flatpak").severity, Severity::High);
    assert_eq!(find(&items, "filesystems=xdg-data/applications/x").severity, Severity::High);
    assert_eq!(find(&items, "filesystems=xdg-config/autostart:ro").severity, Severity::Medium, "reading is not changing");
    assert_eq!(find(&items, "filesystems=xdg-config/foo").severity, Severity::Medium);
    assert_eq!(find(&items, "filesystems=xdg-data").severity, Severity::High);
}
