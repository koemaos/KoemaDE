//! Reads this machine's own `/proc` and `/sys` with the code the Widgets of the processor, of the
//! memory and of the network speed use (`koema_shell::usage::system::Source`), and prints what they
//! would show, one line per sample, to be looked at next to `top`, `free` and `ip -s link`. Nothing is
//! changed on the machine.
//!
//!     usage_here [segundos] [cabo|wifi|placas]
//!
//! `segundos`: how long it samples (10 by default). The last argument says which interfaces count
//! as the network in use: `cabo`, `wifi`, or `placas` (every card, the default). At the end it
//! prints how long a sample takes.

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use koema_shell::usage::{
    INTERVAL, Readings, Sampler, bytes_text,
    network::{Wanted, rate_text},
    percent_text,
    system::{Source, links},
};

fn main() {
    let mut args = std::env::args().skip(1);
    let seconds: u64 = args.next().and_then(|seconds| seconds.parse().ok()).unwrap_or(10);
    let wanted = match args.next().as_deref() {
        Some("cabo") => Wanted::Wired,
        Some("wifi") => Wanted::Wifi,
        _ => Wanted::Physical,
    };
    let main = glib::MainLoop::new(None, false);
    let lines = Rc::new(Cell::new(0));
    let source = Source::start("/".into(), INTERVAL, {
        let lines = lines.clone();
        move |source| {
            let sampler = source.sampler();
            let cpu = sampler.cpu.percent.map_or("-".to_owned(), percent_text);
            let cores = (sampler.cpu.cores.iter())
                .map(|core| format!("{core:.0}"))
                .collect::<Vec<_>>()
                .join(" ");
            let memory = sampler.memory.map_or("-".to_owned(), |memory| {
                format!(
                    "{} de {} ({}), troca {} de {}",
                    bytes_text(memory.used),
                    bytes_text(memory.total),
                    percent_text(memory.percent()),
                    bytes_text(memory.swap_used),
                    bytes_text(memory.swap_total),
                )
            });
            let net = sampler.network.rate.map_or("-".to_owned(), |rate| {
                format!("baixa {} · sobe {}", rate_text(rate.down), rate_text(rate.up))
            });
            lines.set(lines.get() + 1);
            println!(
                "{:>3}  cpu {cpu:>4}  [{cores}]  memória {memory}  rede {net}",
                lines.get()
            );
        }
    });
    source.set_wanted(wanted);
    let _watch = source.watch();
    glib::timeout_add_local_once(Duration::from_secs(seconds), {
        let main = main.clone();
        move || main.quit()
    });
    main.run();
    println!(
        "histórico do processador: {:?}",
        source.sampler().cpu.history.values()
    );

    // what a sample costs: the files read, the interfaces listed, the numbers worked out
    let root = std::path::Path::new("/");
    let mut sampler = Sampler::new(INTERVAL);
    let times = 2000;
    let started = Instant::now();
    for step in 0..times {
        let text = |path: &str| std::fs::read_to_string(root.join(path)).unwrap_or_default();
        let (stat, meminfo, net_dev) = (text("proc/stat"), text("proc/meminfo"), text("proc/net/dev"));
        let links = links(&root.join("sys/class/net"));
        let readings = Readings {
            stat: &stat,
            meminfo: &meminfo,
            net_dev: &net_dev,
            links: &links,
        };
        sampler.sample(INTERVAL * step, &readings);
    }
    let cost = started.elapsed() / times;
    println!(
        "uma amostra custa {cost:?} (a cada {INTERVAL:?}: {:.4}% de um núcleo)",
        cost.as_secs_f64() / INTERVAL.as_secs_f64() * 100.0
    );
}
