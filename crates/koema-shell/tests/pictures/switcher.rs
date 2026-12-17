//! The alternador de janelas (Alt+Tab held) in both built-in Temas over the light and the dark
//! Plumagem, to see what separates its box from the papel de parede.
//!
//! Pictures are `alternador-<tema>-<plumagem>.png`.

use super::ilha_sem_titulo::{LOOKS, dress};
use super::*;

const TITLES: [&str; 3] = ["Primeira", "Segunda", "Terceira"];

/// Alt+Tab held with three windows open, one picture in each Tema over each Plumagem.
#[test]
#[ignore]
fn pictures_of_the_alternador_de_janelas_in_both_temas_over_both_papeis_de_parede() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-alternador");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    let seen = Seen::start("fotos-alternador");
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let _windows: Vec<_> = TITLES
        .iter()
        .zip([(640, 400), (420, 520), (300, 200)])
        .map(|(title, size)| {
            TestWindow::open_sized(&mut koema_comp, &mut shell, "org.koemaos.TestApp", title, size)
        })
        .collect();
    let mut screen = camera::Screen::new(&output);
    let drawn = |k: &KoemaComp| k.layers().iter().flatten().any(|name| name == "koema-switcher");
    for (tema, scheme, background, image) in LOOKS {
        dress(&mut koema_comp, &mut shell, &config, (scheme, image), "");
        for code in [KEY_ALT, KEY_CTRL, KEY_TAB] {
            let time = koema_comp.time();
            koema_comp.state.key(Keycode::new(code + 8), KeyState::Pressed, time);
        }
        // drawn with every entry, then a while for the pictures of the windows to come
        let deadline = Instant::now() + TIMEOUT;
        let mut since = None;
        while since.is_none_or(|since: Instant| since.elapsed() < Duration::from_millis(1500)) {
            koema_comp.turn(&mut shell);
            screen.frame(&mut koema_comp.state, false);
            let entries = seen.screen().window(SWITCHER);
            if drawn(&koema_comp) && TITLES.iter().all(|title| entries.says(title)) {
                since.get_or_insert_with(Instant::now);
            }
            assert!(Instant::now() < deadline, "the alternador not drawn");
            thread::sleep(Duration::from_millis(5));
        }
        camera.take(&mut koema_comp.state, &output, &format!("alternador-{tema}-{background}"));
        for code in [KEY_TAB, KEY_CTRL, KEY_ALT] {
            let time = koema_comp.time();
            koema_comp.state.key(Keycode::new(code + 8), KeyState::Released, time);
        }
        let deadline = Instant::now() + TIMEOUT;
        while drawn(&koema_comp) {
            koema_comp.turn(&mut shell);
            screen.frame(&mut koema_comp.state, false);
            assert!(Instant::now() < deadline, "the alternador not gone");
            thread::sleep(Duration::from_millis(5));
        }
    }
}
