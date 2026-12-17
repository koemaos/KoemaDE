//! What `permissions` says of five well-known Flathub apps, from their public metadata (Flathub's
//! website API, `/api/v2/summary/<id>`, rebuilt as the `metadata` file the app carries; read on
//! 2026-12-16, nothing installed). The point is that the whole list comes out in plain words, in the
//! order of what matters, and that the app's own bus name is not taken for a danger.
use koema_flatpak::{Severity, permissions};

const APPS: &[(&str, &str)] = &[
    ("org.mozilla.firefox", "[Application]\nname=org.mozilla.firefox\nruntime=org.freedesktop.Platform/x86_64/25.08\ncommand=firefox\n\n[Context]\nshared=network;ipc;\nsockets=x11;wayland;pulseaudio;fallback-x11;pcsc;cups;\ndevices=all;\nfilesystems=xdg-config/gtk-3.0:ro;xdg-download;/run/.heim_org.h5l.kcm-socket;/run/udev:ro;xdg-run/speech-dispatcher:ro;\n\n[Session Bus Policy]\norg.mozilla.firefox.*=own\norg.mpris.MediaPlayer2.firefox.*=own\norg.gtk.vfs.*=talk\norg.a11y.Bus=talk\norg.freedesktop.FileManager1=talk\n\n"),
    ("org.videolan.VLC", "[Application]\nname=org.videolan.VLC\nruntime=org.kde.Platform/x86_64/5.15-25.08\ncommand=vlc\n\n[Context]\nshared=ipc;network;\nsockets=pulseaudio;x11;\ndevices=all;\nfilesystems=xdg-config/kdeglobals:ro;host;xdg-run/gvfs;\n\n[Session Bus Policy]\norg.mpris.MediaPlayer2.vlc=own\norg.kde.kwalletd5=talk\norg.kde.kwalletd=talk\norg.freedesktop.secrets=talk\norg.freedesktop.PowerManagement=talk\norg.kde.StatusNotifierWatcher=talk\norg.kde.KGlobalSettings=talk\norg.freedesktop.ScreenSaver=talk\ncom.canonical.AppMenu.Registrar=talk\norg.kde.kconfig.notify=talk\norg.mpris.MediaPlayer2.Player=talk\n\n"),
    ("com.valvesoftware.Steam", "[Application]\nname=com.valvesoftware.Steam\nruntime=org.freedesktop.Platform/x86_64/26.08\ncommand=steam\n\n[Context]\nshared=ipc;network;\nsockets=pulseaudio;wayland;x11;\ndevices=all;\nfilesystems=xdg-config/MangoHud:ro;/mnt;xdg-pictures:ro;xdg-run/app/com.discordapp.Discord:create;/run/udev:ro;xdg-run/speech-dispatcher:ro;/run/media;xdg-music:ro;/media;xdg-run/pipewire-0:ro;\n\n[Session Bus Policy]\ncom.steampowered.*=own\norg.kde.StatusNotifierWatcher=talk\norg.freedesktop.Notifications=talk\norg.freedesktop.ScreenSaver=talk\norg.freedesktop.PowerManagement=talk\norg.gnome.SessionManager=talk\n\n"),
    ("com.discordapp.Discord", "[Application]\nname=com.discordapp.Discord\nruntime=org.freedesktop.Platform/x86_64/26.08\ncommand=com.discordapp.Discord\n\n[Context]\nshared=ipc;network;\nsockets=pcsc;pulseaudio;wayland;x11;\ndevices=all;\nfilesystems=xdg-run/pipewire-0;\n\n[Session Bus Policy]\norg.kde.StatusNotifierWatcher=talk\ncom.canonical.AppMenu.Registrar=talk\norg.freedesktop.ScreenSaver=talk\ncom.canonical.indicator.application=talk\ncom.canonical.Unity=talk\n\n"),
    ("org.gnome.Calculator", "[Application]\nname=org.gnome.Calculator\nruntime=org.gnome.Platform/x86_64/51\ncommand=gnome-calculator\n\n[Context]\nshared=ipc;network;\nsockets=fallback-x11;wayland;\ndevices=dri;\n\n"),
];

fn review(id: &str) -> koema_flatpak::Review {
    permissions::review(APPS.iter().find(|(i, _)| *i == id).unwrap().1)
}

fn has(r: &koema_flatpak::Review, key: &str, severity: Severity) -> bool {
    r.items.iter().any(|p| p.key == key && p.severity == severity)
}

#[test]
fn five_known_apps_in_plain_words() {
    for (id, _) in APPS {
        let r = review(id);
        println!("== {id}\n{}", r.overall);
        for p in &r.items {
            println!("  [{:?}] {} | {}", p.severity, p.sentence, p.key);
        }
        assert!(r.items.iter().all(|p| p.severity != Severity::Unknown), "{id}: something this Flatpak version documents came out unknown");
        let severities: Vec<_> = r.items.iter().map(|p| p.severity).collect();
        assert!(severities.windows(2).all(|w| w[0] <= w[1]));
    }
    // the calculator asks for the least: the internet, the screen, the graphics card
    let calc = review("org.gnome.Calculator");
    assert!(calc.items.iter().all(|p| p.severity == Severity::Low || p.severity == Severity::Medium) && calc.items.len() == 5);
    assert!(calc.overall.contains("Pede alguns acessos além do básico"), "{}", calc.overall);
    // the video player and the game store see the whole disk or all the devices
    assert!(has(&review("org.videolan.VLC"), "filesystems=host", Severity::High));
    assert!(has(&review("org.videolan.VLC"), "session-bus=org.freedesktop.secrets=talk", Severity::High));
    assert!(has(&review("com.valvesoftware.Steam"), "devices=all", Severity::High));
    assert!(has(&review("org.mozilla.firefox"), "sockets=x11", Severity::High));
    // its own names are not a danger
    assert!(has(&review("org.mozilla.firefox"), "session-bus=org.mozilla.firefox.*=own", Severity::Low));
    assert!(has(&review("org.mozilla.firefox"), "session-bus=org.mpris.MediaPlayer2.firefox.*=own", Severity::Low));
    assert!(has(&review("org.videolan.VLC"), "session-bus=org.kde.kwalletd=talk", Severity::High), "the wallet, with or without its number");
    assert!(has(&review("com.valvesoftware.Steam"), "session-bus=com.steampowered.*=own", Severity::Medium), "another name than its own id is not assumed to be its own");
    for (id, _) in APPS {
        assert!(!review(id).overall.to_lowercase().contains("seguro"));
    }
}
