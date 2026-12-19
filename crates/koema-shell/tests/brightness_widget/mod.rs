//! The Ilha's brightness Widget and the Painel it opens, in the real shell on a headless Koema Comp.
//! The screen is a folder of backlights of the test's own and a fake logind on a private system
//! bus, which is what the real one is asked to write; the luz noturna is the `koema-comp.toml` of the
//! test's own configuration folder. No test reads or changes the brightness of the computer it
//! runs on.

use std::path::PathBuf;

use smithay::{
    backend::input::{Axis, AxisSource},
    input::pointer::AxisFrame,
};

use super::{
    private_logind::Logind,
    seen::{Node, Screen},
    *,
};

const KEY_ESC: u32 = 1;
const KEY_TAB: u32 = 15;
const KEY_RIGHT: u32 = 106;

/// What the machine has.
pub struct Machine {
    /// A system bus with logind on it.
    pub logind: bool,
    /// The backlight of the screen the system dims, as the kernel counts: its step and its most.
    pub backlight: Option<(u32, u32)>,
}

impl Machine {
    /// A notebook: 30% of a screen of 400 steps, and logind.
    pub fn notebook() -> Self {
        Self {
            logind: true,
            backlight: Some((120, 400)),
        }
    }
}

pub struct World {
    pub seen: Seen,
    pub koema_comp: KoemaComp,
    pub shell: ShellSupervisor,
    pub bar: Rectangle<i32, Logical>,
    pub runtime_dir: PathBuf,
    pub logind: Option<Logind>,
    _system: Option<Bus>,
}

impl World {
    /// A shell on one monitor whose Ilha has `widgets` in its middle, on `machine`. The program the
    /// foot of the Painel starts is one of the test's own, which writes what it was asked.
    pub fn start(name: &str, widgets: &str, machine: &Machine) -> Self {
        let runtime_dir = runtime_dir(name);
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            &format!("[[bar]]\nname = \"main\"\ncenter = [{widgets}]\n"),
        );
        let bin = runtime_dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        executable_file::write_executable(
            bin.join("koema-painel"),
            format!(
                "#!/bin/sh\necho \"$@\" > \"{}\"\n",
                runtime_dir.join("painel-asked").display()
            ),
        );
        let device = runtime_dir.join("backlight/intel_backlight");
        if let Some((value, max)) = machine.backlight {
            std::fs::create_dir_all(&device).unwrap();
            std::fs::write(device.join("type"), "raw\n").unwrap();
            std::fs::write(device.join("max_brightness"), format!("{max}\n")).unwrap();
            std::fs::write(device.join("brightness"), format!("{value}\n")).unwrap();
        }
        let system = machine.logind.then(|| Bus::system(&runtime_dir));
        let logind = system.as_ref().map(|bus| {
            let logind = Logind::start(&bus.address);
            logind.script.lock().unwrap().backlights = Some(runtime_dir.join("backlight"));
            logind
        });
        let seen = Seen::start(&format!("shell-{name}"));
        let mut koema_comp = KoemaComp::new();
        koema_comp.add_monitor("1", (1280, 720));
        let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
        let bars = koema_comp.run_until(&mut shell, "the bar of the Ilha", |k, s| k.islands(s, 1));
        let bar = bars[0][0].geometry;
        Self {
            seen,
            koema_comp,
            shell,
            bar,
            runtime_dir,
            logind,
            _system: system,
        }
    }

    pub fn ilha(&self) -> Screen {
        island_window(&self.seen.screen(), "main", "headless-1")
    }

    /// The Widget called `name`, once its description starts with `says`.
    pub fn widget(&mut self, name: &str, says: &str) -> Node {
        let seen = &self.seen;
        self.koema_comp
            .run_until(&mut self.shell, &format!("the Widget {name} saying {says:?}"), |_, _| {
                let ilha = island_window(&seen.screen(), "main", "headless-1");
                let node = ilha.find("button", name)?;
                seen.description(node).starts_with(says).then(|| node.clone())
            })
    }

    /// Where the pointer goes to be over `node`.
    pub fn on(&self, node: &Node) -> (f64, f64) {
        let (x, y, width, height) = self.seen.extents(node);
        (
            f64::from(self.bar.loc.x + x + width / 2),
            f64::from(self.bar.loc.y + y + height / 2),
        )
    }

    /// The Painel of the Widget `title`, as the screen reader has it.
    pub fn painel(&self, title: &str) -> Screen {
        self.seen
            .screen()
            .window(&format!("{title} do monitor headless-1"))
    }

    /// Opens the Painel of `button` with a click and waits for it to say `ready`.
    pub fn open(&mut self, button: &Node, title: &str, ready: &str) -> Panel {
        let at = self.on(button);
        self.koema_comp.press_and_release(at);
        let open = self
            .koema_comp
            .run_until(&mut self.shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
        let seen = &self.seen;
        self.koema_comp
            .run_until(&mut self.shell, &format!("{title} says {ready}"), |_, _| {
                seen.screen()
                    .window(&format!("{title} do monitor headless-1"))
                    .says(ready)
                    .then_some(())
            });
        // a rule of the Tema that GTK does not know would be on the screen as a faixa de erros
        assert!(
            self.koema_comp.no_error_strip(),
            "no faixa de erros with the Painel open"
        );
        open
    }

    pub fn close(&mut self) {
        self.koema_comp.type_key(KEY_ESC);
        self.koema_comp
            .run_until(&mut self.shell, "the Painel closed", |k, s| k.no_panel(s, None));
    }

    /// A notch of the wheel over `at`: `v120` as libinput sends it, 120 a whole notch, down
    /// positive.
    pub fn wheel(&mut self, at: (f64, f64), v120: i32) {
        let time = self.koema_comp.time();
        self.koema_comp.state.pointer_motion(at.into(), time);
        let frame = AxisFrame::new(time)
            .source(AxisSource::Wheel)
            .value(Axis::Vertical, f64::from(v120) * 15.0 / 120.0)
            .v120(Axis::Vertical, v120);
        self.koema_comp.state.pointer_axis(frame);
    }

    /// What logind was asked to set the backlight to, the last time.
    pub fn asked(&self) -> Option<u32> {
        asked(&self.logind)
    }

    /// The step the kernel's file says now.
    pub fn step(&self) -> u32 {
        std::fs::read_to_string(self.runtime_dir.join("backlight/intel_backlight/brightness"))
            .unwrap()
            .trim()
            .parse()
            .unwrap()
    }

    pub fn wait(&mut self, millis: u64) {
        let until = Instant::now() + Duration::from_millis(millis);
        while Instant::now() < until {
            self.koema_comp.turn(&mut self.shell);
            thread::sleep(Duration::from_millis(5));
        }
    }
}

/// What `logind` was asked to set the backlight to, the last time.
fn asked(logind: &Option<Logind>) -> Option<u32> {
    logind.as_ref()?.dimmed().last().map(|(_, _, step)| *step)
}

#[test]
fn the_widget_shows_the_brightness_and_the_wheel_changes_it_by_the_rule_of_the_keys() {
    let mut world = World::start("brightness-wheel", "\"brightness\"", &Machine::notebook());
    let widget = world.widget("Brilho", "Brilho: 30%");
    assert_eq!(
        world.seen.description(&widget),
        "Brilho: 30%. A roda do mouse muda o brilho."
    );
    assert!(world.ilha().says("30%"));
    let at = world.on(&widget);
    // up (negative) is brighter: 5% of 400 steps a notch
    world.wheel(at, -120);
    let logind = &world.logind;
    world.koema_comp.run_until(&mut world.shell, "35% asked", |_, _| {
        (asked(logind) == Some(140)).then_some(())
    });
    world.widget("Brilho", "Brilho: 35%");
    assert_eq!(world.step(), 140);
    // down, two notches in one event: 5% each
    world.wheel(at, 240);
    world.widget("Brilho", "Brilho: 25%");
    assert_eq!(world.step(), 100);
    // never below the floor of 5%, never 0
    for _ in 0..8 {
        world.wheel(at, 120);
        world.wait(150);
    }
    world.widget("Brilho", "Brilho: 5%");
    assert_eq!(world.step(), 20);
    world.wheel(at, 120);
    world.wait(300);
    assert_eq!(world.step(), 20);
    // up to the top, and no further
    for _ in 0..24 {
        world.wheel(at, -120);
        world.wait(100);
    }
    world.widget("Brilho", "Brilho: 100%");
    assert_eq!(world.step(), 400);
    world.wheel(at, -120);
    world.wait(300);
    assert_eq!(world.step(), 400);
    // the notebook's own keys, which tell nobody: the Widget reads the file
    std::fs::write(
        world.runtime_dir.join("backlight/intel_backlight/brightness"),
        "200\n",
    )
    .unwrap();
    world.widget("Brilho", "Brilho: 50%");
    assert!(world.ilha().says("50%"));
}

#[test]
fn the_widget_keeps_its_width_whatever_the_brightness_and_with_no_screen() {
    let width = |world: &World| {
        world
            .seen
            .extents(world.ilha().find("button", "Brilho").unwrap())
            .2
    };
    let mut world = World::start("brightness-width", "\"brightness\"", &Machine::notebook());
    world.widget("Brilho", "Brilho: 30%");
    let widest = width(&world);
    let device = world.runtime_dir.join("backlight/intel_backlight/brightness");
    for (step, says) in [(400, "Brilho: 100%"), (20, "Brilho: 5%"), (200, "Brilho: 50%")] {
        std::fs::write(&device, format!("{step}\n")).unwrap();
        world.widget("Brilho", says);
        assert_eq!(width(&world), widest, "{says}");
    }
    drop(world);
    // no screen: dimmed, no number, and the same width
    let machine = Machine {
        backlight: None,
        ..Machine::notebook()
    };
    let mut world = World::start("brightness-width-none", "\"brightness\"", &machine);
    world.widget("Brilho", "Nenhuma tela com brilho regulável pelo sistema");
    assert_eq!(width(&world), widest);
}

#[test]
fn without_a_screen_the_widget_is_dimmed_the_wheel_does_nothing_and_the_painel_says_why() {
    let machine = Machine {
        backlight: None,
        ..Machine::notebook()
    };
    let mut world = World::start("brightness-none", "\"brightness\"", &machine);
    let widget = world.widget("Brilho", "Nenhuma tela com brilho regulável pelo sistema");
    assert_eq!(
        world.seen.description(&widget),
        "Nenhuma tela com brilho regulável pelo sistema"
    );
    // the wheel asks nothing of logind
    let at = world.on(&widget);
    world.wheel(at, -120);
    world.wheel(at, 120);
    world.wait(400);
    assert!(world.logind.as_ref().unwrap().dimmed().is_empty());
    // the click still opens the Painel, which says why in place of the slider, and the luz
    // noturna is there all the same
    world.open(&widget, "Brilho", "Configurações da luz noturna");
    let says = world.painel("Brilho");
    let why = "Nenhuma tela com brilho regulável pelo sistema. Os monitores externos, quando respondem, \
               ficam nos Ajustes rápidos.";
    assert!(says.says(why), "{}", says.dump());
    assert!(says.find("slider", "Brilho").is_none() || !says.find("slider", "Brilho").unwrap().sensitive);
    for mode in ["Desligada", "Ligada", "Agendada"] {
        assert!(
            says.find("toggle button", mode).is_some(),
            "{mode}: {}",
            says.dump()
        );
    }
}

#[test]
fn the_painel_has_the_slider_of_the_screen_and_the_slider_asks_logind() {
    let mut world = World::start("brightness-slider", "\"brightness\"", &Machine::notebook());
    let widget = world.widget("Brilho", "Brilho: 30%");
    let below = world.bar.loc.y + world.bar.size.h + 8;
    let open = world.open(&widget, "Brilho", "Configurações da luz noturna");
    assert_eq!(open.geometry.loc.y, below, "{open:?}");
    // as wide as the Painel do volume and the ones that came after it
    assert_eq!(open.geometry.size.w, 360, "{open:?}");
    assert!(open.from_the_top, "{open:?}");
    let slider = || world_slider(&world.seen);
    assert!(slider().is_some_and(|slider| slider.sensitive));
    assert!(world.painel("Brilho").says("30%"));
    assert!(world.ilha().find("button", "Brilho").unwrap().expanded);
    // Tab reaches the slider, an arrow asks logind for the next step, never less than the floor
    let deadline = Instant::now() + TIMEOUT;
    while !slider().is_some_and(|slider| slider.focused) {
        assert!(Instant::now() < deadline, "Tab reaches the slider");
        world.koema_comp.type_key(KEY_TAB);
        world.koema_comp.idle(&mut world.shell);
    }
    world.koema_comp.type_key(KEY_RIGHT);
    let seen = &world.seen;
    world.koema_comp.run_until(&mut world.shell, "35%", |_, _| {
        seen.screen()
            .window("Brilho do monitor headless-1")
            .says("35%")
            .then_some(())
    });
    assert_eq!(world.asked(), Some(140));
    // the Widget under it says it too
    world.widget("Brilho", "Brilho: 35%");
    // outside changes are followed with the Painel open
    std::fs::write(
        world.runtime_dir.join("backlight/intel_backlight/brightness"),
        "200\n",
    )
    .unwrap();
    let seen = &world.seen;
    world
        .koema_comp
        .run_until(&mut world.shell, "50%, read from outside", |_, _| {
            let slider = world_slider(seen)?;
            (seen.screen().window("Brilho do monitor headless-1").says("50%") && seen.value(&slider) == 50.0)
                .then_some(())
        });
    world.close();
}

/// The slider of the Painel do brilho, if it is on the screen.
fn world_slider(seen: &Seen) -> Option<Node> {
    seen.screen()
        .window("Brilho do monitor headless-1")
        .find("slider", "Brilho")
        .cloned()
}

#[test]
fn a_screen_logind_refuses_shows_its_level_and_says_why_in_the_widget_and_the_painel() {
    let mut world = World::start("brightness-refused", "\"brightness\"", &Machine::notebook());
    let widget = world.widget("Brilho", "Brilho: 30%");
    // another session in front: logind refuses the first change
    world
        .logind
        .as_ref()
        .unwrap()
        .script
        .lock()
        .unwrap()
        .in_foreground = false;
    let at = world.on(&widget);
    world.wheel(at, -120);
    let widget = world.widget(
        "Brilho",
        "Brilho: 30%. O sistema não deixou mudar o brilho desta tela",
    );
    assert!(widget.sensitive);
    assert_eq!(world.step(), 120, "nothing was written");
    world.open(&widget, "Brilho", "Configurações da luz noturna");
    let says = world.painel("Brilho");
    assert!(
        says.says("O sistema não deixou mudar o brilho desta tela"),
        "{}",
        says.dump()
    );
    assert!(says.says("30%"));
    assert!(!world_slider(&world.seen).unwrap().sensitive);
}

#[test]
fn the_painel_switches_the_luz_noturna_by_its_three_modes_and_writes_only_the_mode() {
    let mut world = World::start("brightness-night", "\"brightness\"", &Machine::notebook());
    let config = world.runtime_dir.join("config/koema/koema-comp.toml");
    let text = "# mine\n[night_light]\nmode = \"schedule\" # at night\nfrom = \"21:30\"\nto = \"07:15\"\ntemperature = 3500\n";
    std::fs::write(&config, text).unwrap();
    let widget = world.widget("Brilho", "Brilho: 30%");
    world.open(&widget, "Brilho", "Configurações da luz noturna");
    let mode = |world: &World, name: &str| world.painel("Brilho").find("toggle button", name).cloned();
    // the file's mode is the one marked, with its hours said by it
    let says = world.painel("Brilho");
    assert!(says.says("Luz noturna"), "{}", says.dump());
    assert!(says.says("21:30 às 07:15"), "{}", says.dump());
    assert!(mode(&world, "Agendada").unwrap().chosen);
    assert!(!mode(&world, "Ligada").unwrap().chosen);
    // on: the key changes and nothing else of the file
    world.seen.click(&mode(&world, "Ligada").unwrap());
    let seen = &world.seen;
    world
        .koema_comp
        .run_until(&mut world.shell, "Ligada marked", |_, _| {
            seen.screen()
                .window("Brilho do monitor headless-1")
                .find("toggle button", "Ligada")?
                .chosen
                .then_some(())
        });
    assert_eq!(
        std::fs::read_to_string(&config).unwrap(),
        text.replace("\"schedule\"", "\"on\"")
    );
    // off, and back to the schedule the file kept
    world.seen.click(&mode(&world, "Desligada").unwrap());
    let file = config.clone();
    world
        .koema_comp
        .run_until(&mut world.shell, "off in the file", |_, _| {
            std::fs::read_to_string(&file)
                .ok()?
                .contains("mode = \"off\"")
                .then_some(())
        });
    world.seen.click(&mode(&world, "Agendada").unwrap());
    let file = config.clone();
    world
        .koema_comp
        .run_until(&mut world.shell, "schedule in the file", |_, _| {
            std::fs::read_to_string(&file)
                .ok()?
                .contains("mode = \"schedule\"")
                .then_some(())
        });
    assert_eq!(std::fs::read_to_string(&config).unwrap(), text);
}

#[test]
fn a_file_the_mode_cannot_be_written_to_is_left_alone_and_the_painel_says_why() {
    let mut world = World::start("brightness-night-broken", "\"brightness\"", &Machine::notebook());
    let config = world.runtime_dir.join("config/koema/koema-comp.toml");
    std::fs::write(&config, "[night_light\nmode =").unwrap();
    let widget = world.widget("Brilho", "Brilho: 30%");
    world.open(&widget, "Brilho", "Configurações da luz noturna");
    let ligada = world
        .painel("Brilho")
        .find("toggle button", "Ligada")
        .unwrap()
        .clone();
    world.seen.click(&ligada);
    let seen = &world.seen;
    world
        .koema_comp
        .run_until(&mut world.shell, "the reason", |_, _| {
            let painel = seen.screen().window("Brilho do monitor headless-1");
            painel
                .nodes()
                .iter()
                .any(|node| node.name.starts_with("Não foi possível mudar a luz noturna:"))
                .then_some(())
        });
    assert_eq!(std::fs::read_to_string(&config).unwrap(), "[night_light\nmode =");
    // what is in force stays marked: the default, off
    assert!(
        world
            .painel("Brilho")
            .find("toggle button", "Desligada")
            .unwrap()
            .chosen
    );
}

#[test]
fn the_foot_opens_the_page_of_the_luz_noturna_and_the_painel_goes() {
    let mut world = World::start("brightness-foot", "\"brightness\"", &Machine::notebook());
    let widget = world.widget("Brilho", "Brilho: 30%");
    world.open(&widget, "Brilho", "Configurações da luz noturna");
    let foot = world
        .painel("Brilho")
        .find("button", "Configurações da luz noturna")
        .unwrap()
        .clone();
    world.seen.click(&foot);
    let asked = world.runtime_dir.join("painel-asked");
    world
        .koema_comp
        .run_until(&mut world.shell, "the page asked for", |_, _| {
            std::fs::read_to_string(&asked)
                .ok()
                .filter(|text| text.trim() == "--pagina luz-noturna")
                .map(drop)
        });
    world
        .koema_comp
        .run_until(&mut world.shell, "the Painel gone", |k, s| k.no_panel(s, None));
}
