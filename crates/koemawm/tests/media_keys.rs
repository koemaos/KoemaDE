//! "koemaWM sem tela": the volume, microphone, brightness and media keys,
//! which koemaWM takes as shortcuts alone and tells the Koema Shell through `koema_shell_v1`.

mod common;

use koema_protocol::client::koema_shell_v1::{KoemaShellV1, MediaKey};
use smithay::input::keyboard::Keycode;

use common::*;

// evdev codes of the keys, plus 8 for xkb
const VOLUME_UP: Keycode = Keycode::new(115 + 8);
const VOLUME_DOWN: Keycode = Keycode::new(114 + 8);
const MUTE: Keycode = Keycode::new(113 + 8);
const MIC_MUTE: Keycode = Keycode::new(248 + 8);
const BRIGHTNESS_UP: Keycode = Keycode::new(225 + 8);
const BRIGHTNESS_DOWN: Keycode = Keycode::new(224 + 8);
const PLAY_PAUSE: Keycode = Keycode::new(164 + 8);
const NEXT: Keycode = Keycode::new(163 + 8);
const PREVIOUS: Keycode = Keycode::new(165 + 8);
const STOP: Keycode = Keycode::new(166 + 8);

#[test]
fn each_key_tells_the_shell_what_it_asks_and_no_app_gets_the_key() {
    let mut koemawm = Headless::new();
    koemawm.add_output(OUTPUT_SIZE);
    let (mut shell, _) = koemawm.connect_shell_with_outputs_at(13);
    let mut app = koemawm.open_app(200, 100);
    let keys = [
        (VOLUME_UP, MediaKey::VolumeUp),
        (VOLUME_DOWN, MediaKey::VolumeDown),
        (MUTE, MediaKey::VolumeMute),
        (MIC_MUTE, MediaKey::MicrophoneMute),
        (BRIGHTNESS_UP, MediaKey::BrightnessUp),
        (BRIGHTNESS_DOWN, MediaKey::BrightnessDown),
        (PLAY_PAUSE, MediaKey::PlayPause),
        (NEXT, MediaKey::Next),
        (PREVIOUS, MediaKey::Previous),
        (STOP, MediaKey::Stop),
    ];
    for (key, _) in keys {
        koemawm.chord(&[key]);
    }
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        shell.events.media_keys,
        keys.map(|(_, told)| told),
        "each key, once, in order"
    );
    koemawm.sync(&mut [&mut app]);
    assert!(
        app.client.events.keys.is_empty(),
        "the focused app never got them"
    );
}

#[test]
fn a_key_the_file_gives_another_action_or_none_tells_nothing_and_an_old_session_is_not_told() {
    let mut koemawm = Headless::new();
    koemawm.add_output(OUTPUT_SIZE);
    let (mut shell, _) = koemawm.connect_shell_with_outputs_at(13);
    koemawm.configure(
        "media-keys-changed",
        "[shortcuts]\nvolume_up = \"Mod+F9\"\nvolume_mute = \"\"\n",
    );
    koemawm.chord(&[VOLUME_UP, MUTE]);
    koemawm.chord(&[KEY_LEFTALT, Keycode::new(67 + 8)]);
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        shell.events.media_keys,
        [MediaKey::VolumeUp],
        "only the one with new keys"
    );
    drop(shell);

    let mut old = koemawm.connect_shell();
    let _: KoemaShellV1 = old.bind(12);
    let _ = old.bind_output(0);
    koemawm.roundtrip(&mut old);
    koemawm.chord(&[BRIGHTNESS_UP]);
    koemawm.roundtrip(&mut old);
    assert!(
        old.events.media_keys.is_empty(),
        "an older Koema Shell is not told"
    );
    drop(old);

    let (mut shell, _) = koemawm.connect_shell_with_outputs_at(13);
    let _lock = koemawm.lock_session();
    koemawm.chord(&[BRIGHTNESS_UP]);
    koemawm.chord(&[VOLUME_DOWN]);
    koemawm.chord(&[PLAY_PAUSE]);
    koemawm.roundtrip(&mut shell);
    assert_eq!(
        shell.events.media_keys,
        [MediaKey::BrightnessUp, MediaKey::VolumeDown],
        "locked: the volume and the brightness, not the player"
    );
}
