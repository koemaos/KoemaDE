//! What the Widgets of the processor and memory and of the network speed, and their Painéis, say:
//! the sampler's numbers as text, the warning that does not blink, the calm of a machine with no
//! network, and the arithmetic of the graph. No screen; no translation is installed, so the texts
//! are the pt-BR ones.

use std::time::Duration;

use koema_shell::{
    network::Primary,
    usage::{
        HISTORY, INTERVAL, Readings, Sampler,
        graph::{Point, curve, eased, points},
        network::{Wanted, link},
        shown::{
            ALARM, ALARM_OFF, ALARM_SAMPLES, MIN_CEILING, NO_FIGURE, alarming, ceiling, cpu_memory,
            cpu_panel, interface, memory_panel, network_panel, network_speed,
        },
    },
};

fn at(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

/// A machine as the files of `/proc` and `/sys` tell it at one sample.
struct Machine {
    /// Ticks of work and of rest since the start, of all the cores and of each.
    busy: u64,
    idle: u64,
    cores: u32,
    memory_total_kib: u64,
    memory_available_kib: u64,
    swap_total_kib: u64,
    swap_free_kib: u64,
    /// The bytes the interfaces have carried, by name.
    carried: Vec<(&'static str, u64, u64)>,
    /// The interfaces: name, a card, wireless.
    links: Vec<(&'static str, bool, bool)>,
}

impl Machine {
    /// Sixteen gigabytes with a quarter in use, no swap, a cable and a wireless card, nothing moving.
    fn new() -> Self {
        Self {
            busy: 0,
            idle: 1000,
            cores: 4,
            memory_total_kib: 16_000_000,
            memory_available_kib: 12_000_000,
            swap_total_kib: 0,
            swap_free_kib: 0,
            carried: vec![("enp3s0", 0, 0), ("wlan0", 0, 0)],
            links: vec![
                ("enp3s0", true, false),
                ("wlan0", true, true),
                ("lo", false, false),
            ],
        }
    }

    fn sample(&self, sampler: &mut Sampler, now: u64) {
        let ticks = |busy: u64, idle: u64| format!(" {busy} 0 0 {idle} 0 0 0 0 0 0\n");
        let mut stat = format!(
            "cpu{}",
            ticks(
                self.busy * u64::from(self.cores),
                self.idle * u64::from(self.cores)
            )
        );
        for core in 0..self.cores {
            stat += &format!("cpu{core}{}", ticks(self.busy, self.idle));
        }
        let meminfo = format!(
            "MemTotal: {} kB\nMemAvailable: {} kB\nSwapTotal: {} kB\nSwapFree: {} kB\n",
            self.memory_total_kib, self.memory_available_kib, self.swap_total_kib, self.swap_free_kib
        );
        let net_dev: String = (self.carried.iter())
            .map(|(name, received, sent)| format!("{name}: {received} 1 0 0 0 0 0 0 {sent} 1 0 0 0 0 0 0\n"))
            .collect();
        let links: Vec<_> = (self.links.iter())
            .map(|(name, card, wireless)| link(name, *card, *wireless))
            .collect();
        sampler.sample(
            at(now),
            &Readings {
                stat: &stat,
                meminfo: &meminfo,
                net_dev: &net_dev,
                links: &links,
            },
        );
    }
}

/// A sampler somebody looks at, wanting `wanted`.
fn sampler(wanted: Wanted) -> Sampler {
    let mut sampler = Sampler::new(INTERVAL);
    sampler.set_wanted(wanted);
    sampler.acquire(at(0));
    sampler
}

/// Samples `machine` twice, two seconds apart, with `busy` of each 100 ticks of work and `bytes` carried by
/// the cable in between.
fn two_samples(sampler: &mut Sampler, machine: &mut Machine, busy: u64, bytes: u64) {
    machine.sample(sampler, 0);
    machine.busy += busy;
    machine.idle += 100 - busy;
    for carried in &mut machine.carried {
        if carried.0 == "enp3s0" {
            carried.1 += bytes;
            carried.2 += bytes / 10;
        }
    }
    machine.sample(sampler, 2);
}

// -- the warning

#[test]
fn a_figure_turns_to_warning_only_after_it_holds_high_for_a_few_samples() {
    assert_eq!((ALARM, ALARM_OFF, ALARM_SAMPLES), (90.0, 80.0, 3));
    assert!(!alarming(&[], false));
    assert!(!alarming(&[95.0, 95.0], false), "two samples are not enough");
    assert!(alarming(&[10.0, 95.0, 95.0, 95.0], false));
    assert!(
        !alarming(&[95.0, 95.0, 89.0], false),
        "one under the limit ends the run"
    );
    assert!(!alarming(&[95.0, 40.0, 95.0, 95.0], false));
}

#[test]
fn a_figure_in_warning_does_not_blink_around_the_limit() {
    // it was in warning: 85% is under the limit that turned it on, and still over the one that
    // turns it off
    assert!(alarming(&[95.0, 95.0, 95.0, 85.0], true));
    assert!(alarming(&[95.0, 95.0, 95.0, 85.0, 91.0, 85.0], true));
    assert!(!alarming(&[95.0, 95.0, 95.0, 79.0], true));
    // and one that was calm needs the whole run again, not one high sample
    assert!(!alarming(&[85.0, 85.0, 91.0], false));
}

// -- the processor and memory Widget

#[test]
fn the_widget_shows_a_dash_until_the_first_figure() {
    let mut sampler = sampler(Wanted::Physical);
    let shown = cpu_memory(&sampler, (false, false));
    assert_eq!(
        (shown.cpu.as_str(), shown.memory.as_str()),
        (NO_FIGURE, NO_FIGURE)
    );
    assert_eq!(shown.tooltip, "Medindo o uso do processador e da memória");
    // the first sample has the memory, but no processor: that needs two
    Machine::new().sample(&mut sampler, 0);
    let shown = cpu_memory(&sampler, (false, false));
    assert_eq!((shown.cpu.as_str(), shown.memory.as_str()), (NO_FIGURE, "25%"));
}

#[test]
fn the_widget_says_the_processor_and_the_memory_in_percent_and_in_words() {
    let mut sampler = sampler(Wanted::Physical);
    let mut machine = Machine::new();
    two_samples(&mut sampler, &mut machine, 23, 0);
    let shown = cpu_memory(&sampler, (false, false));
    assert_eq!((shown.cpu.as_str(), shown.memory.as_str()), ("23%", "25%"));
    assert_eq!(
        shown.tooltip, "Processador 23%, memória 25% (4,1 GB de 16 GB)",
        "a reader is told the figures"
    );
    assert!(!shown.cpu_alarm && !shown.memory_alarm);
}

#[test]
fn the_widget_is_as_wide_at_nine_percent_as_at_a_hundred_so_its_text_is_always_short() {
    for busy in [9, 100] {
        let mut sampler = sampler(Wanted::Physical);
        let mut machine = Machine::new();
        two_samples(&mut sampler, &mut machine, busy, 0);
        let shown = cpu_memory(&sampler, (false, false));
        assert!(shown.cpu.chars().count() <= 4, "{}", shown.cpu);
    }
}

#[test]
fn a_busy_processor_and_a_full_memory_turn_to_warning_after_three_samples() {
    let mut sampler = sampler(Wanted::Physical);
    let mut machine = Machine::new();
    machine.memory_available_kib = 800_000;
    let mut was = (false, false);
    let mut seen = vec![];
    machine.sample(&mut sampler, 0);
    for second in 1..=4 {
        machine.busy += 95;
        machine.idle += 5;
        machine.sample(&mut sampler, second * 2);
        let shown = cpu_memory(&sampler, was);
        was = (shown.cpu_alarm, shown.memory_alarm);
        seen.push(was);
    }
    // the memory has been high since the first sample (it needs three); the processor since the
    // second figure
    assert_eq!(seen, [(false, false), (false, true), (true, true), (true, true)]);
    assert!(cpu_memory(&sampler, was).tooltip.ends_with("Uso alto."));
}

// -- the network speed Widget

#[test]
fn the_network_widget_measures_before_it_says_anything() {
    let mut sampler = sampler(Wanted::Wired);
    // not sampled at all: not "no network"
    let shown = network_speed(&sampler, Some(Primary::Wired));
    assert!(!shown.calm);
    assert_eq!((shown.down.as_str(), shown.up.as_str()), (NO_FIGURE, NO_FIGURE));
    Machine::new().sample(&mut sampler, 0);
    // an interface is counted, and its first rate needs a second sample
    let shown = network_speed(&sampler, Some(Primary::Wired));
    assert!(!shown.calm, "the cable is counted, only not measured yet");
    assert_eq!(shown.tooltip, "Medindo a velocidade da rede");
}

#[test]
fn the_network_widget_says_the_two_rates_with_the_interface() {
    let mut sampler = sampler(Wanted::of(Primary::Wired));
    let mut machine = Machine::new();
    // 3 000 000 bytes in two seconds: 1,5 MB/s down, 150 kB/s up
    two_samples(&mut sampler, &mut machine, 0, 3_000_000);
    let shown = network_speed(&sampler, Some(Primary::Wired));
    assert!(!shown.calm);
    assert_eq!((shown.down.as_str(), shown.up.as_str()), ("1,5 MB/s", "150 kB/s"));
    assert_eq!(shown.tooltip, "Descida 1,5 MB/s, subida 150 kB/s (enp3s0)");
}

#[test]
fn the_network_widget_is_calm_with_no_network_in_use_and_never_shows_zeros() {
    // no connection at all, as NetworkManager says it, though the cards are there and read 0 B/s
    let mut sampler = sampler(Wanted::of(Primary::None));
    let mut machine = Machine::new();
    two_samples(&mut sampler, &mut machine, 0, 0);
    assert!(sampler.network.rate.is_some(), "the cards read a rate of 0");
    let shown = network_speed(&sampler, Some(Primary::None));
    assert!(shown.calm);
    assert_eq!(shown.tooltip, "Sem rede em uso");
    // a machine with no card at all, and nobody to say what the primary connection is
    let mut sampler = self::sampler(Wanted::Physical);
    let mut machine = Machine::new();
    machine.carried.clear();
    two_samples(&mut sampler, &mut machine, 0, 0);
    assert!(network_speed(&sampler, None).calm);
    // the cable goes: the rate of a moment ago is not shown any more
    let mut sampler = self::sampler(Wanted::Wired);
    let mut machine = Machine::new();
    two_samples(&mut sampler, &mut machine, 0, 3_000_000);
    assert!(!network_speed(&sampler, Some(Primary::Wired)).calm);
    machine.carried.retain(|(name, ..)| *name != "enp3s0");
    machine.sample(&mut sampler, 4);
    assert!(network_speed(&sampler, Some(Primary::Wired)).calm);
}

#[test]
fn a_network_the_manager_cannot_name_counts_every_card() {
    let mut sampler = sampler(Wanted::of(Primary::Other));
    let mut machine = Machine::new();
    two_samples(&mut sampler, &mut machine, 0, 2_000);
    let shown = network_speed(&sampler, Some(Primary::Other));
    assert!(!shown.calm);
    assert!(shown.tooltip.ends_with("(enp3s0, wlan0)"), "{}", shown.tooltip);
}

// -- the interface

#[test]
fn the_interface_in_use_is_told_by_its_name_and_kind() {
    let wired = link("enp3s0", true, false);
    let wireless = link("wlan0", true, true);
    assert_eq!(interface(&[]), None);
    let one = interface(std::slice::from_ref(&wired)).unwrap();
    assert_eq!(
        (one.name.as_str(), one.kind.as_str(), one.wireless),
        ("enp3s0", "Cabo", false)
    );
    let one = interface(std::slice::from_ref(&wireless)).unwrap();
    assert_eq!(
        (one.name.as_str(), one.kind.as_str(), one.wireless),
        ("wlan0", "Wi-Fi", true)
    );
    let both = interface(&[wired, wireless]).unwrap();
    assert_eq!(
        (both.name.as_str(), both.kind.as_str(), both.wireless),
        ("enp3s0, wlan0", "Cabo e Wi-Fi", false)
    );
}

#[test]
fn the_sampler_remembers_which_interfaces_it_counted() {
    let mut sampler = sampler(Wanted::Wifi);
    let mut machine = Machine::new();
    two_samples(&mut sampler, &mut machine, 0, 0);
    let names: Vec<_> = sampler
        .network
        .interfaces
        .iter()
        .map(|link| link.name.as_str())
        .collect();
    assert_eq!(names, ["wlan0"]);
    assert!(sampler.network.interfaces[0].wireless);
    assert!(sampler.sampled);
    // a named interface the kernel does not list is counted all the same, as a plain card
    let mut sampler = self::sampler(Wanted::Named("enp3s0".into()));
    machine.links.clear();
    two_samples(&mut sampler, &mut machine, 0, 0);
    assert_eq!(sampler.network.interfaces.len(), 1);
    assert_eq!(sampler.network.interfaces[0].name, "enp3s0");
}

// -- the Painéis

#[test]
fn the_processor_painel_has_the_figure_the_cores_and_the_last_samples() {
    let mut sampler = sampler(Wanted::Physical);
    let mut machine = Machine::new();
    machine.sample(&mut sampler, 0);
    assert_eq!(cpu_panel(&sampler).percent, NO_FIGURE);
    assert_eq!(cpu_panel(&sampler).cores, "");
    let loads = [10, 20, 30, 40];
    for (n, busy) in loads.into_iter().enumerate() {
        machine.busy += busy;
        machine.idle += 100 - busy;
        machine.sample(&mut sampler, 2 * (n as u64 + 1));
    }
    let panel = cpu_panel(&sampler);
    assert_eq!(panel.percent, "40%");
    assert_eq!(panel.cores, "4 núcleos");
    assert_eq!(panel.history, [10.0, 20.0, 30.0, 40.0]);
    let mut sampler = self::sampler(Wanted::Physical);
    let mut machine = Machine::new();
    machine.cores = 1;
    two_samples(&mut sampler, &mut machine, 10, 0);
    assert_eq!(cpu_panel(&sampler).cores, "1 núcleo", "one core is not plural");
}

#[test]
fn the_processor_painel_hands_the_graph_the_window_of_sixty_samples() {
    let mut sampler = sampler(Wanted::Physical);
    let mut machine = Machine::new();
    machine.sample(&mut sampler, 0);
    for n in 1..=(HISTORY as u64 + 20) {
        machine.busy += n % 100;
        machine.idle += 100 - n % 100;
        machine.sample(&mut sampler, 2 * n);
    }
    let history = cpu_panel(&sampler).history;
    assert_eq!(history.len(), HISTORY);
    assert_eq!(history.last(), Some(&((HISTORY as f64 + 20.0) % 100.0)));
    assert_eq!(history.first(), Some(&21.0), "the oldest 20 are gone");
}

#[test]
fn the_memory_painel_has_the_bar_the_amounts_and_the_swap_if_there_is_one() {
    let mut sampler = sampler(Wanted::Physical);
    assert_eq!(memory_panel(&sampler), None, "nothing read yet");
    let mut machine = Machine::new();
    machine.sample(&mut sampler, 0);
    let panel = memory_panel(&sampler).unwrap();
    assert_eq!(panel.percent, "25%");
    assert_eq!(panel.fraction, 0.25);
    assert_eq!(panel.used, "4,1 GB de 16 GB");
    assert_eq!(panel.swap, None, "no swap, no line for it");
    machine.swap_total_kib = 4_000_000;
    machine.swap_free_kib = 3_500_000;
    machine.sample(&mut sampler, 2);
    let swap = memory_panel(&sampler).unwrap().swap.unwrap();
    assert_eq!((swap.fraction, swap.used.as_str()), (0.125, "512 MB de 4,1 GB"));
    // nearly all in use: "16 GB de 16 GB" would say nothing, so both get the tenth
    machine.memory_available_kib = 800_000;
    (machine.busy, machine.idle) = (machine.busy + 10, machine.idle + 90);
    machine.sample(&mut sampler, 4);
    assert_eq!(memory_panel(&sampler).unwrap().used, "15,6 GB de 16,4 GB");
    // the Widget's hint and what a screen reader says carry the same amounts
    assert!(
        cpu_memory(&sampler, (false, false))
            .tooltip
            .contains("(15,6 GB de 16,4 GB)"),
        "the hint says what the Painel says"
    );
    // a machine of 8,2 GB with nearly all of it in use: the two would both say "8,2 GB"
    machine.memory_total_kib = 8_007_813;
    machine.memory_available_kib = 17_000;
    machine.sample(&mut sampler, 6);
    assert_eq!(memory_panel(&sampler).unwrap().used, "8,18 GB de 8,20 GB");
    // and with the last of it gone they read the same, which is true
    machine.memory_available_kib = 0;
    machine.sample(&mut sampler, 8);
    assert_eq!(memory_panel(&sampler).unwrap().used, "8,2 GB de 8,2 GB");
}

#[test]
fn the_network_painel_has_both_series_the_top_of_the_graph_and_the_interface() {
    let mut sampler = sampler(Wanted::of(Primary::Wifi));
    let mut machine = Machine::new();
    machine.carried = vec![("wlan0", 0, 0)];
    machine.sample(&mut sampler, 0);
    for (n, bytes) in [200_000, 3_000_000, 1_000_000].into_iter().enumerate() {
        machine.carried[0].1 += bytes;
        machine.carried[0].2 += bytes / 4;
        machine.sample(&mut sampler, 2 * (n as u64 + 1));
    }
    let panel = network_panel(&sampler, Some(Primary::Wifi));
    assert_eq!(panel.down_history, [100_000.0, 1_500_000.0, 500_000.0]);
    assert_eq!(panel.up_history, [25_000.0, 375_000.0, 125_000.0]);
    assert_eq!((panel.down.as_str(), panel.up.as_str()), ("500 kB/s", "125 kB/s"));
    // the peak is 1,5 MB/s: the top has room over it
    assert_eq!(
        (panel.ceiling, panel.ceiling_text.as_str()),
        (2_000_000.0, "2,0 MB/s")
    );
    let interface = panel.interface.unwrap();
    assert_eq!(
        (interface.name.as_str(), interface.kind.as_str()),
        ("wlan0", "Wi-Fi")
    );
    assert!(!panel.calm);
}

#[test]
fn the_top_of_the_network_graph_is_one_two_or_five_with_room_over_the_peak() {
    assert_eq!(MIN_CEILING, 100_000.0);
    assert_eq!(ceiling(0.0), MIN_CEILING, "a quiet line does not fill the graph");
    assert_eq!(ceiling(20_000.0), MIN_CEILING);
    assert_eq!(ceiling(90_000.0), MIN_CEILING);
    assert_eq!(ceiling(95_000.0), 200_000.0, "a tenth of room over the peak");
    assert_eq!(ceiling(150_000.0), 200_000.0);
    assert_eq!(ceiling(250_000.0), 500_000.0);
    assert_eq!(ceiling(600_000.0), 1_000_000.0);
    assert_eq!(ceiling(1_500_000.0), 2_000_000.0);
    assert_eq!(ceiling(4_800_000.0), 10_000_000.0);
    assert_eq!(ceiling(12_000_000_000.0), 20_000_000_000.0);
}

// -- the graph

#[test]
fn the_newest_sample_is_at_the_right_edge_and_each_older_one_a_step_to_the_left() {
    let step = 590.0 / (HISTORY - 1) as f64;
    let plotted = points(&[0.0, 50.0, 100.0], 100.0, 590.0, 60.0);
    assert_eq!(plotted.len(), 3);
    assert_eq!(plotted[2], (590.0, 0.0), "the top for the ceiling");
    assert!((plotted[1].0 - (590.0 - step)).abs() < 1e-9 && plotted[1].1 == 30.0);
    assert!((plotted[0].0 - (590.0 - 2.0 * step)).abs() < 1e-9 && plotted[0].1 == 60.0);
}

#[test]
fn a_full_window_spans_the_whole_width() {
    let values: Vec<f64> = (0..HISTORY).map(|n| n as f64).collect();
    let plotted = points(&values, 100.0, 590.0, 60.0);
    assert_eq!(plotted.first().map(|p| p.0), Some(0.0));
    assert_eq!(plotted.last().map(|p| p.0), Some(590.0));
}

#[test]
fn a_value_over_the_top_or_under_zero_stays_inside_the_drawing() {
    let plotted = points(&[-5.0, 250.0], 100.0, 590.0, 60.0);
    assert_eq!((plotted[0].1, plotted[1].1), (60.0, 0.0));
    assert!(points(&[], 100.0, 590.0, 60.0).is_empty());
    // a ceiling of nothing is not a division by zero
    assert!(points(&[3.0], 0.0, 590.0, 60.0)[0].1.is_finite());
}

#[test]
fn the_curve_never_goes_past_the_points_it_joins() {
    let spiky: Vec<Point> = [10.0, 10.0, 55.0, 12.0, 12.0, 40.0, 38.0, 0.0, 0.0]
        .iter()
        .enumerate()
        .map(|(n, y)| (n as f64 * 10.0, *y))
        .collect();
    let segments = curve(&spiky);
    assert_eq!(segments.len(), spiky.len() - 1);
    for (segment, pair) in segments.iter().zip(spiky.windows(2)) {
        let (low, high) = (pair[0].1.min(pair[1].1), pair[0].1.max(pair[1].1));
        for control in [segment.first, segment.second] {
            assert!(
                (low..=high).contains(&control.1),
                "{control:?} leaves {pair:?}: a peak would round past itself"
            );
            assert!((pair[0].0..=pair[1].0).contains(&control.0));
        }
        assert_eq!(segment.to, pair[1]);
    }
    assert!(curve(&spiky[..1]).is_empty());
    // a flat run is flat
    let flat: Vec<Point> = (0..4).map(|n| (n as f64 * 10.0, 7.0)).collect();
    assert!(curve(&flat).iter().all(|s| s.first.1 == 7.0 && s.second.1 == 7.0));
}

#[test]
fn a_slide_starts_at_once_and_comes_to_rest_without_passing_it() {
    let curve = koema_config::movement::CURVE;
    assert!(eased(0.0, curve).abs() < 1e-6);
    assert!((eased(1.0, curve) - 1.0).abs() < 1e-6);
    let mut before = 0.0;
    for step in 1..=20 {
        let now = eased(f64::from(step) / 20.0, curve);
        assert!(now >= before && now <= 1.0 + 1e-9);
        before = now;
    }
    assert!(
        eased(0.2, curve) > 0.6,
        "the curve of the identity is quick at the start"
    );
}
