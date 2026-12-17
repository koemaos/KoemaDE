//! How tall each Painel that a Widget of the Ilha opens is, against what is left of the monitor
//! between the Ilha and the Barra de Tarefas, with the text at its normal size and 1,5 times
//! larger: a survey for a person to read (`#[ignore]`d, it prints a table), the real shell on a
//! headless Koema Comp with fake services of the test's own.
use super::*;
use crate::usage_widgets::{Machine, usual};
use fake_player::{FakePlayer, State, song};

/// The Widgets whose Painel is measured, in the order of the bar.
const WIDGETS: &str = "\"media\", \"cpu_memory\", \"network_speed\", \"volume\", \"calendar\", \
                       \"timer\", \"notifications\", \"quick_settings\", \"tiling\"";

/// A survey line: what was clicked, how tall the Painel got and the room it had.
struct Line {
    widget: String,
    height: i32,
    room: i32,
}

/// Opens the Painel of each Widget of the Ilha, one after the other, on a monitor of `monitor`.
fn survey(name: &str, monitor: (i32, i32), text_scale: &str) -> Vec<Line> {
    const KEY_ESC: u32 = 1;
    let runtime_dir = runtime_dir(name);
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        &format!("[[bar]]\nname = \"main\"\nleft = [\"workspaces\"]\nright = [{WIDGETS}]\n"),
    );
    let config = runtime_dir.join("config/koema");
    std::fs::write(
        config.join("appearance.toml"),
        format!("[accessibility]\ntext_scale = {text_scale}\n"),
    )
    .unwrap();
    Machine::new().write(&runtime_dir, &usual());
    let sound =
        private_sound::Sound::start(&format!("runtime-{name}"), &["saida"]).expect("a private sound server");
    sound.pactl(&["set-sink-volume", "saida", "65%"]);
    let bus = Bus::start(&format!("{name}-sessao"));
    let _player = FakePlayer::start(
        &bus.address,
        "org.mpris.MediaPlayer2.fake",
        State {
            can_go_previous: false,
            ..song("Águas de Março", &["Elis Regina", "Tom Jobim"], "Playing")
        },
    );
    let seen = Seen::start(name);
    let mut koema_comp = KoemaComp::new();
    koema_comp.state.load_config(&config);
    koema_comp.add_monitor("1", monitor);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    let ilha = |seen: &Seen| island_window(&seen.screen(), "main", "headless-1");
    koema_comp.run_until(&mut shell, "the Ilha", |k, s| {
        let ilha = ilha(&seen);
        ilha.find("button", "Pausar")?;
        ilha.find("button", "Volume")
            .map(|_| ())
            .filter(|_| k.islands(s, 1).is_some())
    });
    koema_comp.idle(&mut shell);
    let buttons: Vec<String> = ilha(&seen)
        .all("button")
        .into_iter()
        .map(|node| node.name.clone())
        .collect();
    eprintln!("the buttons of the Ilha: {buttons:?}");
    let mut lines = Vec::new();
    // the player's own buttons act on the player: its title is the one that opens its Painel
    let transport = ["Anterior", "Pausar", "Continuar", "Próxima"];
    for button in buttons.iter().filter(|name| !transport.contains(&name.as_str())) {
        let node = ilha(&seen).find("button", button).cloned().unwrap();
        seen.click(&node);
        koema_comp.run_until(&mut shell, button, |k, s| k.panel_with_the_keyboard(s));
        koema_comp.idle(&mut shell);
        let panel = koema_comp.run_until(&mut shell, button, |k, s| k.panel_with_the_keyboard(s));
        let usable = koema_comp.state.usable_area(&koema_comp.outputs[0]);
        lines.push(Line {
            widget: button.clone(),
            height: panel.geometry.size.h,
            room: usable.loc.y + usable.size.h - panel.geometry.loc.y,
        });
        koema_comp.type_key(KEY_ESC);
        koema_comp.run_until(&mut shell, "the Painel closed", |k, s| {
            k.panels(s).is_empty().then_some(())
        });
    }
    lines
}

#[test]
#[ignore]
fn the_painels_of_the_ilha_against_the_room_between_the_ilha_and_the_barra() {
    for (monitor, text_scale) in [((1280, 720), "1.0"), ((1280, 720), "1.5"), ((1024, 768), "1.5")] {
        let lines = survey(
            &format!("painel-cabe-{}-{text_scale}", monitor.0),
            monitor,
            text_scale,
        );
        eprintln!("PAINEIS {}x{} text {text_scale}", monitor.0, monitor.1);
        for line in lines {
            eprintln!(
                "PAINEIS   {:<28} {:>4} px of {:>4}{}",
                line.widget,
                line.height,
                line.room,
                if line.height > line.room { "  PASSA" } else { "" }
            );
        }
    }
}
