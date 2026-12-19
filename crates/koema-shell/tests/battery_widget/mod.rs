//! The Ilha's battery Widget and the Painel it opens, in the real shell on a headless Koema Comp.
//! The machine is a fake UPower and a fake power-profiles daemon on a private system bus of the
//! test's own: no test reads the battery or changes the power plan of the computer it runs on.

use std::path::PathBuf;

use super::{
    private_power::{Battery, Daemon, Ppd, Upower},
    seen::{Node, Screen},
    *,
};

const KEY_ESC: u32 = 1;
const KEY_TAB: u32 = 15;

/// A battery of UPower's, `state` as it numbers them: 1 charging, 2 discharging, 3 empty, 4 full.
pub fn battery(percentage: f64, state: u32, time_to_empty: i64, time_to_full: i64) -> Battery {
    Battery {
        kind: 2,
        state,
        percentage,
        time_to_empty,
        time_to_full,
    }
}

/// What the machine has on its system bus.
pub struct Machine {
    /// A system bus at all.
    pub bus: bool,
    /// UPower, with `Some` battery or none: a machine of mesa.
    pub upower: Option<Option<Battery>>,
    /// The daemon's name, the plans it lists and the one in force.
    pub daemon: Option<(Daemon, &'static [&'static str], &'static str)>,
}

impl Machine {
    /// A notebook: UPower with a charging battery and the daemon with its three plans.
    pub fn notebook() -> Self {
        Self {
            bus: true,
            upower: Some(Some(battery(73.0, 1, 0, 4800))),
            daemon: Some((
                Daemon::Upower,
                &["power-saver", "balanced", "performance"],
                "balanced",
            )),
        }
    }
}

pub struct World {
    pub seen: Seen,
    pub koema_comp: KoemaComp,
    pub shell: ShellSupervisor,
    pub bar: Rectangle<i32, Logical>,
    pub runtime_dir: PathBuf,
    pub upower: Option<Upower>,
    pub ppd: Option<Ppd>,
    _system: Option<Bus>,
}

impl World {
    /// A shell on one monitor whose Ilha has `widgets` in its middle, on `machine`; `painel` is
    /// the program that stands for `koema-painel`, which writes what it was asked to a file.
    pub fn start(name: &str, widgets: &str, machine: &Machine) -> Self {
        let runtime_dir = runtime_dir(name);
        pin(&runtime_dir, &[]);
        island(
            &runtime_dir,
            &format!("[[bar]]\nname = \"main\"\ncenter = [{widgets}]\n"),
        );
        // the program the footer of the Painel starts, here one of the test's own
        let bin = runtime_dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        executable_file::write_executable(
            bin.join("koema-painel"),
            format!(
                "#!/bin/sh\necho \"$@\" > \"{}\"\n",
                runtime_dir.join("painel-asked").display()
            ),
        );
        let system = machine.bus.then(|| Bus::system(&runtime_dir));
        let address = system.as_ref().map(|bus| bus.address.clone());
        let upower = machine
            .upower
            .zip(address.as_deref())
            .map(|(battery, address)| Upower::start(address, battery));
        let ppd = machine
            .daemon
            .zip(address.as_deref())
            .map(|((daemon, plans, active), address)| Ppd::start(address, daemon, plans, active));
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
            upower,
            ppd,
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

    /// Where the pointer goes to click `node`. The bar is waited for until it has grown to the
    /// Widget: it was made without it, which is not there until the battery is known, and the
    /// compositor hears of its new size a little after the screen reader does.
    pub fn on(&mut self, node: &Node) -> (f64, f64) {
        let seen = &self.seen;
        let bar = self
            .koema_comp
            .run_until(&mut self.shell, "the bar grown to the Widget", |k, s| {
                let bar = k.islands(s, 1)?[0][0].geometry;
                let (x, _, width, _) = seen.extents(node);
                (bar.size.w >= x + width).then_some(bar)
            });
        let (x, y, width, height) = self.seen.extents(node);
        (
            f64::from(bar.loc.x + x + width / 2),
            f64::from(bar.loc.y + y + height / 2),
        )
    }

    /// The Painel of the Widget `name`, as the screen reader has it.
    pub fn painel(&self, name: &str) -> Screen {
        self.seen
            .screen()
            .window(&format!("{name} do monitor headless-1"))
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

    /// Lets the shell run for `seconds`, for a thing that is not there to have had its time.
    pub fn wait(&mut self, seconds: u64) {
        let until = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < until {
            self.koema_comp.turn(&mut self.shell);
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Waits until the Ilha has no Widget called `name`.
    pub fn gone(&mut self, name: &str) {
        let seen = &self.seen;
        self.koema_comp
            .run_until(&mut self.shell, &format!("{name} gone"), |_, _| {
                island_window(&seen.screen(), "main", "headless-1")
                    .find("button", name)
                    .is_none()
                    .then_some(())
            });
    }
}

#[test]
fn the_widget_is_not_there_without_a_battery_whatever_the_reason() {
    // UPower says the display device is no battery: a desktop's
    let mut machine = Machine::notebook();
    machine.upower = Some(None);
    let mut world = World::start("battery-desktop", "\"battery\", \"clock\"", &machine);
    // the bar is up, and UPower had its time to answer
    world.wait(2);
    assert!(
        world.ilha().find("button", "Bateria").is_none(),
        "{}",
        world.ilha().dump()
    );
    // a battery that comes, and goes: the Widget does too
    world
        .upower
        .as_ref()
        .unwrap()
        .show(Some(battery(55.0, 2, 3600, 0)));
    world.widget("Bateria", "55%");
    world.upower.as_ref().unwrap().show(None);
    world.gone("Bateria");
    // a UPS is a device that is not a battery
    world.upower.as_ref().unwrap().show(Some(Battery {
        kind: 3,
        ..battery(90.0, 2, 0, 0)
    }));
    world.wait(1);
    assert!(world.ilha().find("button", "Bateria").is_none());
    drop(world);

    // no UPower on the bus
    let mut machine = Machine::notebook();
    machine.upower = None;
    let mut world = World::start("battery-no-upower", "\"battery\", \"clock\"", &machine);
    world.wait(2);
    assert!(world.ilha().find("button", "Bateria").is_none());
    drop(world);

    // no system bus at all, and so no daemon either
    let machine = Machine {
        bus: false,
        upower: Some(Some(battery(73.0, 1, 0, 4800))),
        daemon: None,
    };
    let mut world = World::start("battery-no-bus", "\"battery\", \"clock\"", &machine);
    world.wait(2);
    assert!(world.ilha().find("button", "Bateria").is_none());
}

#[test]
fn the_widget_says_every_state_of_the_battery_and_keeps_its_width() {
    let mut world = World::start("battery-states", "\"battery\"", &Machine::notebook());
    let charging = world.widget("Bateria", "73%");
    assert_eq!(
        world.seen.description(&charging),
        "73% · carregando · 1 h 20 min para encher"
    );
    let width = |world: &World, name: &str| world.seen.extents(world.ilha().find("button", name).unwrap()).2;
    let widest = width(&world, "Bateria");
    for (battery, says, said) in [
        (battery(100.0, 4, 0, 0), "Bateria cheia", "Bateria cheia"),
        (
            battery(60.0, 2, 9000, 0),
            "60%",
            "60% · descarregando · 2 h 30 min restantes",
        ),
        (
            battery(18.0, 2, 2700, 0),
            "18%",
            "18% · descarregando · 45 min restantes. Bateria baixa.",
        ),
        (
            battery(6.0, 2, 600, 0),
            "6%",
            "6% · descarregando · 10 min restantes. Bateria crítica.",
        ),
        (battery(0.0, 3, 0, 0), "0%", "0% · vazia. Bateria crítica."),
        // charging with little left is not a warning
        (
            battery(5.0, 1, 0, 3600),
            "5%",
            "5% · carregando · 1 h para encher",
        ),
        // plugged in and not charging yet
        (battery(80.0, 5, 0, 0), "80%", "80% · na tomada, sem carregar"),
        (battery(9.0, 0, 0, 0), "9%", "9%"),
    ] {
        world.upower.as_ref().unwrap().show(Some(battery));
        let node = world.widget("Bateria", says);
        assert_eq!(world.seen.description(&node), said);
        assert_eq!(width(&world, "Bateria"), widest, "the width of {said}");
    }
}

#[test]
fn a_click_opens_the_painel_with_the_charge_the_time_and_the_plans_and_a_plan_is_asked() {
    let mut world = World::start("battery-painel", "\"battery\"", &Machine::notebook());
    let button = world.widget("Bateria", "73%");
    let below = world.bar.loc.y + world.bar.size.h + 8;
    let open = world.open(&button, "Bateria", "Configurações de energia");
    // below the Widget, hanging from the top, as every Painel of the Ilha
    assert_eq!(open.geometry.loc.y, below, "{open:?}");
    assert!(open.from_the_top, "{open:?}");
    // as wide as the Painel do volume and the ones that came after it
    assert_eq!(open.geometry.size.w, 360, "{open:?}");
    let says = world.painel("Bateria");
    for text in [
        "Bateria",
        "73%",
        "carregando",
        "1 h 20 min para encher",
        "Plano de energia",
    ] {
        assert!(says.says(text), "the Painel says {text}: {}", says.dump());
    }
    assert!(world.ilha().find("button", "Bateria").unwrap().expanded);
    // the plans the daemon lists, the one in force marked
    for (plan, chosen) in [("Economia", false), ("Equilibrado", true), ("Desempenho", false)] {
        let node = says
            .find("toggle button", plan)
            .unwrap_or_else(|| panic!("{plan}: {}", says.dump()));
        assert_eq!(node.chosen, chosen, "{plan}");
        assert!(node.sensitive);
    }
    // a click on a plan asks the daemon, interactively (a password may be wanted), and the daemon
    // is the one that says what is in force
    let economia = says.find("toggle button", "Economia").unwrap().clone();
    world.seen.click(&economia);
    {
        let ppd = world.ppd.as_ref().unwrap();
        world
            .koema_comp
            .run_until(&mut world.shell, "the plan asked", |_, _| {
                (ppd.active() == "power-saver").then_some(())
            });
        assert_eq!(ppd.asked_interactively(), [true]);
    }
    let seen = &world.seen;
    world
        .koema_comp
        .run_until(&mut world.shell, "the plan marked", |_, _| {
            let painel = seen.screen().window("Bateria do monitor headless-1");
            (painel.find("toggle button", "Economia")?.chosen
                && !painel.find("toggle button", "Equilibrado")?.chosen)
                .then_some(())
        });
    // another program changes it, and the daemon says it is reduced: the Painel follows
    world.ppd.as_ref().unwrap().set_active("performance");
    world
        .ppd
        .as_ref()
        .unwrap()
        .set_degraded("high-operating-temperature");
    let seen = &world.seen;
    world
        .koema_comp
        .run_until(&mut world.shell, "the plan followed", |_, _| {
            let painel = seen.screen().window("Bateria do monitor headless-1");
            (painel.find("toggle button", "Desempenho")?.chosen
                && painel.says("Desempenho reduzido: a temperatura está alta."))
            .then_some(())
        });
    // the battery follows too, with no time to give
    world.upower.as_ref().unwrap().show(Some(battery(41.0, 2, 0, 0)));
    let seen = &world.seen;
    world
        .koema_comp
        .run_until(&mut world.shell, "the battery followed", |_, _| {
            let painel = seen.screen().window("Bateria do monitor headless-1");
            (painel.says("41%") && painel.says("descarregando") && !painel.says("1 h 20 min para encher"))
                .then_some(())
        });
    // a second click on the Widget closes it
    let at = world.on(&button);
    world.koema_comp.press_and_release(at);
    world
        .koema_comp
        .run_until(&mut world.shell, "closed by its Widget", |k, s| {
            k.no_panel(s, None)
        });
    assert!(!world.ilha().find("button", "Bateria").unwrap().expanded);
}

#[test]
fn the_keyboard_reaches_the_plans_and_the_foot_and_esc_closes() {
    let mut world = World::start("battery-keyboard", "\"battery\"", &Machine::notebook());
    let button = world.widget("Bateria", "73%");
    world.open(&button, "Bateria", "Configurações de energia");
    let focused = |world: &World| {
        let painel = world.painel("Bateria");
        painel
            .all("toggle button")
            .into_iter()
            .chain(painel.all("button"))
            .find(|node| node.focused)
            .map(|node| node.name.clone())
    };
    // Tab goes through the three plans and the foot; each has a name. The Painel gives the
    // keyboard to the first of them when it opens.
    let mut seen_in_order: Vec<String> = focused(&world).into_iter().collect();
    let deadline = Instant::now() + TIMEOUT;
    while seen_in_order.last().map(String::as_str) != Some("Configurações de energia") {
        assert!(
            Instant::now() < deadline,
            "Tab reaches the foot: {seen_in_order:?}"
        );
        world.koema_comp.type_key(KEY_TAB);
        world.koema_comp.idle(&mut world.shell);
        if let Some(name) = focused(&world)
            && seen_in_order.last() != Some(&name)
        {
            seen_in_order.push(name);
        }
    }
    for plan in ["Economia", "Equilibrado", "Desempenho"] {
        assert!(
            seen_in_order.iter().any(|name| name == plan),
            "{plan}: {seen_in_order:?}"
        );
    }
    world.close();
}

#[test]
fn without_the_daemon_the_painel_says_so_in_place_of_the_plans() {
    let mut machine = Machine::notebook();
    machine.daemon = None;
    let mut world = World::start("battery-no-daemon", "\"battery\"", &machine);
    let button = world.widget("Bateria", "73%");
    world.open(&button, "Bateria", "Configurações de energia");
    let says = world.painel("Bateria");
    let sentence = "O serviço de planos de energia não está instalado ou não está rodando.";
    let deadline = Instant::now() + TIMEOUT;
    while !world.painel("Bateria").says(sentence) {
        assert!(Instant::now() < deadline, "the Painel says why: {}", says.dump());
        world.koema_comp.idle(&mut world.shell);
    }
    let says = world.painel("Bateria");
    for plan in ["Economia", "Equilibrado", "Desempenho"] {
        assert!(says.find("toggle button", plan).is_none(), "{plan}");
    }
    // the battery is still there to read
    assert!(says.says("73%"));
}

#[test]
fn a_plan_the_system_refuses_is_said_and_the_plan_in_force_stays_marked() {
    let mut world = World::start("battery-refused", "\"battery\"", &Machine::notebook());
    world.ppd.as_ref().unwrap().script.lock().unwrap().refused = true;
    let button = world.widget("Bateria", "73%");
    world.open(&button, "Bateria", "Configurações de energia");
    let desempenho = world
        .painel("Bateria")
        .find("toggle button", "Desempenho")
        .unwrap()
        .clone();
    world.seen.click(&desempenho);
    let seen = &world.seen;
    world
        .koema_comp
        .run_until(&mut world.shell, "the refusal said", |_, _| {
            let painel = seen.screen().window("Bateria do monitor headless-1");
            let said = (painel.nodes().iter()).any(|node| {
                node.name
                    .starts_with("Não foi possível mudar o plano de energia.")
            });
            (said
                && painel.find("toggle button", "Equilibrado")?.chosen
                && !painel.find("toggle button", "Desempenho")?.chosen)
                .then_some(())
        });
    assert_eq!(world.ppd.as_ref().unwrap().active(), "balanced");
}

#[test]
fn the_foot_opens_the_energia_page_and_the_painel_goes() {
    let mut world = World::start("battery-foot", "\"battery\"", &Machine::notebook());
    let button = world.widget("Bateria", "73%");
    world.open(&button, "Bateria", "Configurações de energia");
    let foot = world
        .painel("Bateria")
        .find("button", "Configurações de energia")
        .unwrap()
        .clone();
    world.seen.click(&foot);
    let asked = world.runtime_dir.join("painel-asked");
    world
        .koema_comp
        .run_until(&mut world.shell, "the page asked for", |_, _| {
            std::fs::read_to_string(&asked)
                .ok()
                .filter(|text| text.trim() == "--pagina energia")
                .map(drop)
        });
    world
        .koema_comp
        .run_until(&mut world.shell, "the Painel gone", |k, s| k.no_panel(s, None));
}
