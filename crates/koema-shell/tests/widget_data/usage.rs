//! The processor and the memory: what `/proc/stat` and `/proc/meminfo` say, as the text the
//! kernel writes, in; the percentages and the history the Painel draws, out. No translation is
//! installed, so the texts are the pt-BR ones.

use std::time::Duration;

use koema_shell::usage::{
    Cpu, HISTORY, History, INTERVAL, MIN_INTERVAL, Memory, Readings, Sampler, Ticks, bytes_pair, bytes_text,
    cpu_model, interval_from,
    network::{Rate, Wanted, link},
    parse_meminfo, parse_stat, percent_text,
};

/// The processors of a machine with two cores, as a recent kernel writes them: ten counters,
/// `guest` and `guest_nice` already counted in `user` and `nice`.
fn stat(all: [u64; 10], cores: &[[u64; 10]]) -> String {
    let line = |name: String, c: [u64; 10]| {
        format!(
            "{name} {} {} {} {} {} {} {} {} {} {}\n",
            c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7], c[8], c[9]
        )
    };
    let mut text = line("cpu ".into(), all);
    for (number, core) in cores.iter().enumerate() {
        text += &line(format!("cpu{number}"), *core);
    }
    text + "intr 1234 5 6\nctxt 99\nbtime 1700000000\nprocesses 4000\nprocs_running 1\n"
}

#[test]
fn the_ticks_count_every_state_but_the_guests_and_the_idle_is_idle_plus_iowait() {
    // user nice system idle iowait irq softirq steal guest guest_nice
    let text = stat([100, 10, 50, 700, 40, 5, 5, 20, 80, 8], &[]);
    let read = parse_stat(&text).unwrap();
    // 100+10+50+700+40+5+5+20: the guests are inside user and nice already
    assert_eq!(
        read.all,
        Ticks {
            total: 930,
            idle: 740
        }
    );
    assert!(read.cores.is_empty());
}

#[test]
fn a_machine_that_does_not_know_some_counters_still_reads() {
    // a 2.4 kernel: user nice system idle only
    let read = parse_stat("cpu  10 0 20 70\ncpu0 10 0 20 70\n").unwrap();
    assert_eq!(read.all, Ticks { total: 100, idle: 70 });
    // up to the steal: no guest columns (2.6.11 to 2.6.24)
    let read = parse_stat("cpu  10 0 20 60 10 0 0 0\n").unwrap();
    assert_eq!(read.all, Ticks { total: 100, idle: 70 });
}

#[test]
fn a_newer_kernel_with_more_columns_is_read_as_before() {
    let read = parse_stat("cpu  10 0 20 60 10 0 0 0 0 0 7 7 7\ncpu1 5 0 5 30 5 0 0 0 0 0 1 1 1\n").unwrap();
    assert_eq!(read.all, Ticks { total: 100, idle: 70 });
    assert_eq!(read.cores[&1], Ticks { total: 45, idle: 35 });
}

#[test]
fn what_is_not_a_reading_of_the_processors_is_not_read() {
    assert_eq!(parse_stat(""), None);
    assert_eq!(parse_stat("intr 1 2 3\n"), None);
    // no aggregate line
    assert_eq!(parse_stat("cpu0 1 2 3 4\n"), None);
    // fewer than the four counters every kernel has, or one that is not a number
    assert_eq!(parse_stat("cpu  1 2 3\n"), None);
    assert_eq!(parse_stat("cpu  1 2 x 4 5\n"), None);
    // a core that cannot be read is left out, not the whole reading
    let read = parse_stat("cpu  10 0 10 80\ncpu0 1 2\ncpu1 5 0 5 40\ncpuX 1 1 1 1\n").unwrap();
    assert_eq!(read.cores.keys().copied().collect::<Vec<_>>(), [1]);
}

#[test]
fn the_cores_are_told_by_their_number_not_by_their_place() {
    // core 1 went offline between the readings: core 2 is still core 2
    let before = stat([0; 10], &[[0; 10], [0; 10], [0; 10]]);
    let mut cpu = Cpu::default();
    cpu.sample(&before);
    let mut after = stat([0, 0, 0, 100, 0, 0, 0, 0, 0, 0], &[]);
    after += "cpu0 50 0 0 50 0 0 0 0 0 0\ncpu2 0 0 0 100 0 0 0 0 0 0\n";
    cpu.sample(&after);
    assert_eq!(cpu.cores, [50.0, 0.0]);
}

#[test]
fn the_percentage_is_what_was_not_idle_between_two_readings() {
    let mut cpu = Cpu::default();
    // the first reading has nothing to be compared with
    cpu.sample(&stat(
        [100, 0, 100, 800, 0, 0, 0, 0, 0, 0],
        &[[50, 0, 50, 400, 0, 0, 0, 0, 0, 0]],
    ));
    assert_eq!(cpu.percent, None);
    assert_eq!(cpu.cores, Vec::<f64>::new());
    // 100 ticks went by: 25 user and 5 softirq busy, 60 idle and 10 waiting for the disk
    cpu.sample(&stat(
        [125, 0, 100, 860, 10, 0, 5, 0, 0, 0],
        &[[75, 0, 50, 440, 10, 0, 5, 0, 0, 0]],
    ));
    assert_eq!(cpu.percent, Some(30.0));
    assert_eq!(cpu.cores, [37.5]);
    assert_eq!(cpu.history.values(), [30.0]);
}

#[test]
fn counters_that_did_not_move_say_nothing_new() {
    let mut cpu = Cpu::default();
    let text = stat([100, 0, 100, 800, 0, 0, 0, 0, 0, 0], &[]);
    cpu.sample(&text);
    cpu.sample(&stat([200, 0, 100, 800, 0, 0, 0, 0, 0, 0], &[]));
    assert_eq!(cpu.percent, Some(100.0));
    // the same text again: no ticks went by, so the last figure stays and no sample is added
    cpu.sample(&stat([200, 0, 100, 800, 0, 0, 0, 0, 0, 0], &[]));
    assert_eq!(cpu.percent, Some(100.0));
    assert_eq!(cpu.history.values(), [100.0]);
}

#[test]
fn counters_that_went_back_start_over_instead_of_showing_a_wrong_number() {
    let mut cpu = Cpu::default();
    cpu.sample(&stat([1000, 0, 0, 9000, 0, 0, 0, 0, 0, 0], &[]));
    // a core taken offline takes its ticks from the total
    cpu.sample(&stat([10, 0, 0, 90, 0, 0, 0, 0, 0, 0], &[]));
    assert_eq!(cpu.percent, None);
    // and the reading it left is the one the next is compared with
    cpu.sample(&stat([60, 0, 0, 140, 0, 0, 0, 0, 0, 0], &[]));
    assert_eq!(cpu.percent, Some(50.0));
    // the idle growing more than the total (the user time stepped back) is never below 0
    cpu.sample(&stat([50, 0, 0, 160, 0, 0, 0, 0, 0, 0], &[]));
    assert_eq!(cpu.percent, Some(0.0));
    // a text that is not stat keeps the last figure and the reading it was compared with
    cpu.sample("garbage");
    assert_eq!(cpu.percent, Some(0.0));
}

/// What a machine with 32 GB and a swap of the same size writes, with the lines a newer kernel
/// adds in the middle.
const MEMINFO: &str = "\
MemTotal:       32674128 kB
MemFree:        18328480 kB
MemAvailable:   21268020 kB
Buffers:           39752 kB
Cached:          3019032 kB
SwapCached:        11000 kB
Active(anon):    4000000 kB
Hugepagesize:       2048 kB
SwapTotal:      32673788 kB
SwapFree:       27357884 kB
Zswap:                 0 kB
";

#[test]
fn the_memory_in_use_is_the_total_less_what_is_available() {
    let memory = parse_meminfo(MEMINFO).unwrap();
    assert_eq!(
        memory,
        Memory {
            total: 32_674_128 * 1024,
            used: (32_674_128 - 21_268_020) * 1024,
            swap_total: 32_673_788 * 1024,
            swap_used: (32_673_788 - 27_357_884) * 1024,
        }
    );
    assert_eq!(memory.percent().round(), 35.0);
    assert_eq!(memory.swap_percent().round(), 16.0);
    assert_eq!(percent_text(memory.percent()), "35%");
}

#[test]
fn a_missing_line_leaves_out_only_what_it_says() {
    // no MemAvailable (a kernel before 3.14): the memory in use is not known
    let old = MEMINFO.replace("MemAvailable:   21268020 kB\n", "");
    assert_eq!(parse_meminfo(&old), None);
    assert_eq!(
        parse_meminfo(&MEMINFO.replace("MemTotal:       32674128 kB\n", "")),
        None
    );
    assert_eq!(parse_meminfo("MemTotal: 0 kB\nMemAvailable: 0 kB\n"), None);
    // no swap lines: no swap, not an error
    let text = "MemTotal: 1000 kB\nMemAvailable: 400 kB\n";
    let memory = parse_meminfo(text).unwrap();
    assert_eq!(
        (memory.used, memory.swap_total, memory.swap_used),
        (600 * 1024, 0, 0)
    );
    assert_eq!(memory.swap_percent(), 0.0);
    // a number that is not one
    assert_eq!(parse_meminfo("MemTotal: many kB\nMemAvailable: 400 kB\n"), None);
    assert_eq!(parse_meminfo(""), None);
}

#[test]
fn a_container_that_reports_more_available_than_total_uses_nothing() {
    let memory =
        parse_meminfo("MemTotal: 1000 kB\nMemAvailable: 1500 kB\nSwapTotal: 10 kB\nSwapFree: 20 kB\n")
            .unwrap();
    assert_eq!((memory.used, memory.swap_used), (0, 0));
}

#[test]
fn the_history_keeps_the_last_sixty_samples_oldest_first() {
    let mut history = History::default();
    assert_eq!(history.values(), Vec::<f64>::new());
    for sample in 0..HISTORY + 5 {
        history.push(sample as f64);
    }
    let values = history.values();
    assert_eq!(values.len(), 60);
    assert_eq!((values[0], values[59]), (5.0, 64.0));
}

#[test]
fn the_percentage_reads_as_a_whole_number_between_0_and_100() {
    assert_eq!(percent_text(0.0), "0%");
    assert_eq!(percent_text(7.49), "7%");
    assert_eq!(percent_text(7.5), "8%");
    assert_eq!(percent_text(99.6), "100%");
    assert_eq!(percent_text(100.4), "100%");
    assert_eq!(percent_text(-3.0), "0%");
    assert_eq!(percent_text(f64::NAN), "0%");
}

#[test]
fn the_memory_in_bytes_reads_in_decimal_units_with_three_digits() {
    assert_eq!(bytes_text(0), "0 B");
    assert_eq!(bytes_text(950), "950 B");
    assert_eq!(bytes_text(1_500), "1,5 kB");
    assert_eq!(bytes_text(9_960), "10 kB", "rounded first: not 10,0");
    assert_eq!(bytes_text(999_600), "1,0 MB", "rounded first: not 1000 kB");
    assert_eq!(bytes_text(112_000_000), "112 MB");
    assert_eq!(bytes_text(32_674_128 * 1024), "33 GB");
    assert_eq!(bytes_text(8_000_000_000), "8,0 GB");
}

#[test]
fn a_used_and_a_total_that_would_read_the_same_get_one_more_place_each() {
    let pair = |used, total| bytes_pair(used, total);
    let said = |used: &str, total: &str| (used.to_owned(), total.to_owned());
    // different already: three digits at most, as `bytes_text` says them
    assert_eq!(pair(0, 8_200_000_000), said("0 B", "8,2 GB"));
    assert_eq!(pair(4_100_000_000, 8_200_000_000), said("4,1 GB", "8,2 GB"));
    assert_eq!(pair(950, 16_384_000_000), said("950 B", "16 GB"));
    // nearly full under ten units: one place more on each, so that the difference shows
    assert_eq!(pair(8_180_000_000, 8_200_000_000), said("8,18 GB", "8,20 GB"));
    // from ten units on the place more is the tenth
    assert_eq!(pair(15_564_800_000, 16_384_000_000), said("15,6 GB", "16,4 GB"));
    assert_eq!(pair(15_940_000_000, 16_384_000_000), said("15,9 GB", "16,4 GB"));
    // over a hundred
    assert_eq!(
        pair(133_900_000_000, 134_200_000_000),
        said("133,9 GB", "134,2 GB")
    );
    // a smaller unit
    assert_eq!(pair(511_600_000, 512_000_000), said("511,6 MB", "512,0 MB"));
    // across the unit's edge: 999,7 MB reads "1,0 GB" like the 1,05 GB it is a part of
    assert_eq!(pair(999_700_000, 1_049_000_000), said("1,00 GB", "1,05 GB"));
}

#[test]
fn what_is_full_to_the_last_place_shown_reads_the_same_on_both_sides() {
    let same = |used, total| bytes_pair(used, total);
    let said = |text: &str| (text.to_owned(), text.to_owned());
    // all of it in use
    assert_eq!(same(8_200_000_000, 8_200_000_000), said("8,2 GB"));
    assert_eq!(same(16_000_000_000, 16_000_000_000), said("16 GB"));
    // so near it that one more place does not tell them apart
    assert_eq!(same(8_199_900_000, 8_200_000_000), said("8,2 GB"));
    assert_eq!(same(15_960_000_000, 16_000_000_000), said("16 GB"));
    // nothing in use, in bytes: nothing finer to say
    assert_eq!(same(0, 0), said("0 B"));
    assert_eq!(same(999, 999), said("999 B"));
}

#[test]
fn the_sampling_interval_never_goes_under_fifty_milliseconds() {
    let millis = Duration::from_millis;
    assert_eq!(MIN_INTERVAL, millis(50));
    // not given, or not a number: the Shell's own
    assert_eq!(interval_from(None), INTERVAL);
    assert_eq!(interval_from(Some("")), INTERVAL);
    assert_eq!(interval_from(Some("soon")), INTERVAL);
    assert_eq!(interval_from(Some("-5")), INTERVAL);
    // a loop that would read at every turn is held to the floor
    assert_eq!(interval_from(Some("0")), MIN_INTERVAL);
    assert_eq!(interval_from(Some("1")), MIN_INTERVAL);
    assert_eq!(interval_from(Some("49")), MIN_INTERVAL);
    // from the floor up, what was asked
    assert_eq!(interval_from(Some("50")), millis(50));
    assert_eq!(interval_from(Some(" 250\n")), millis(250));
    assert_eq!(interval_from(Some("60000")), millis(60_000));
}

#[test]
fn the_processor_model_is_the_first_model_name_with_its_spaces_gathered() {
    let intel = "processor\t: 0\nvendor_id\t: TestVendor\nmodel name\t: Koema Testchip(R) 9000 CPU @ 3.00GHz\ncpu MHz\t\t: 3000.000\n\nprocessor\t: 1\nmodel name\t: Another one\n";
    assert_eq!(
        cpu_model(intel).as_deref(),
        Some("Koema Testchip(R) 9000 CPU @ 3.00GHz")
    );
    // some makers pad the name
    let padded = "model name\t: Koema Pad 8-Core Processor            \n";
    assert_eq!(cpu_model(padded).as_deref(), Some("Koema Pad 8-Core Processor"));
    // a board that writes other keys, an empty name, an empty file
    assert_eq!(
        cpu_model("processor : 0\nBogoMIPS : 108.00\nCPU part : 0xd08\n"),
        None
    );
    assert_eq!(cpu_model("model name\t:   \n"), None);
    assert_eq!(cpu_model(""), None);
    // a key that only ends like it is not it
    assert_eq!(cpu_model("cpu model name x: nope\n"), None);
}

fn at(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

/// What the three files say: the cores, one gigabyte of memory in use, and `bytes` on the cable.
fn readings(busy: u64, bytes: u64) -> (String, String, String) {
    (
        stat([busy, 0, 0, 1000, 0, 0, 0, 0, 0, 0], &[]),
        "MemTotal: 1000000 kB\nMemAvailable: 750000 kB\n".to_owned(),
        format!("enp4s0: {bytes} 1 0 0 0 0 0 0 {bytes} 1 0 0 0 0 0 0\n"),
    )
}

fn sample(sampler: &mut Sampler, now: u64, busy: u64, bytes: u64) {
    let (stat, meminfo, net_dev) = readings(busy, bytes);
    let links = [link("enp4s0", true, false)];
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

#[test]
fn nobody_looking_means_no_timer() {
    let mut sampler = Sampler::new(INTERVAL);
    assert_eq!(sampler.consumers(), 0);
    assert_eq!(sampler.next(), None);
    // a sample that comes anyway (a timer that was already out) does not ask for another
    sample(&mut sampler, 10, 0, 0);
    assert_eq!(sampler.next(), None);
}

#[test]
fn the_first_to_look_asks_for_a_sample_at_once_and_then_one_every_interval() {
    let mut sampler = Sampler::new(INTERVAL);
    sampler.acquire(at(100));
    assert_eq!(sampler.next(), Some(at(100)));
    sample(&mut sampler, 100, 0, 0);
    assert_eq!(sampler.next(), Some(at(102)));
    sample(&mut sampler, 102, 0, 0);
    assert_eq!(sampler.next(), Some(at(104)));
    assert_eq!(INTERVAL, at(2));
}

#[test]
fn a_clock_that_jumps_gives_one_sample_not_the_ones_it_skipped() {
    let mut sampler = Sampler::new(INTERVAL);
    sampler.acquire(at(0));
    sample(&mut sampler, 0, 0, 0);
    // the machine slept for ten minutes
    sample(&mut sampler, 600, 0, 0);
    assert_eq!(sampler.next(), Some(at(602)));
}

#[test]
fn a_second_one_looking_shares_the_samples_and_the_last_to_leave_turns_them_off() {
    let mut sampler = Sampler::new(INTERVAL);
    sampler.acquire(at(0));
    sample(&mut sampler, 0, 0, 0);
    sample(&mut sampler, 2, 100, 0);
    let percent = sampler.cpu.percent;
    assert_eq!(percent, Some(100.0));
    // the Painel opens with the Widget on a bar: it sees the history and does not move the timer
    sampler.acquire(at(3));
    assert_eq!(sampler.consumers(), 2);
    assert_eq!(sampler.next(), Some(at(4)));
    assert_eq!(sampler.cpu.percent, percent);
    sampler.release();
    assert_eq!(sampler.next(), Some(at(4)));
    sampler.release();
    assert_eq!(sampler.consumers(), 0);
    assert_eq!(sampler.next(), None);
    // one release too many does nothing
    sampler.release();
    assert_eq!(sampler.consumers(), 0);
    sampler.acquire(at(50));
    assert_eq!(sampler.consumers(), 1);
}

#[test]
fn looking_again_starts_from_nothing_and_keeps_which_network_is_wanted() {
    let mut sampler = Sampler::new(INTERVAL);
    sampler.set_wanted(Wanted::Wired);
    sampler.acquire(at(0));
    sample(&mut sampler, 0, 0, 0);
    sample(&mut sampler, 2, 100, 2000);
    assert!(sampler.cpu.percent.is_some() && sampler.network.rate.is_some());
    sampler.release();
    // an hour later: what was measured then says nothing of now
    sampler.acquire(at(3600));
    assert_eq!(sampler.cpu.percent, None);
    assert_eq!(sampler.cpu.history.values(), Vec::<f64>::new());
    assert_eq!((sampler.memory, sampler.memory_history.values()), (None, vec![]));
    assert_eq!(sampler.network.rate, None);
    sample(&mut sampler, 3600, 0, 5_000_000);
    sample(&mut sampler, 3602, 0, 5_002_000);
    assert_eq!(
        sampler.network.rate,
        Some(Rate {
            down: 1000.0,
            up: 1000.0
        }),
        "still the cable"
    );
}

#[test]
fn a_sample_reads_the_processor_the_memory_and_the_network_together() {
    let mut sampler = Sampler::new(INTERVAL);
    sampler.acquire(at(0));
    sample(&mut sampler, 0, 0, 0);
    assert_eq!(sampler.cpu.percent, None);
    assert_eq!(sampler.network.rate, None);
    let memory = sampler.memory.unwrap();
    assert_eq!((memory.total, memory.used), (1_000_000 * 1024, 250_000 * 1024));
    assert_eq!(sampler.memory_history.values(), [25.0]);
    // 200 ticks of which 100 are busy: the idle counter is 1000 in both readings
    sample(&mut sampler, 2, 100, 4000);
    assert_eq!(sampler.cpu.percent, Some(100.0));
    assert_eq!(
        sampler.network.rate,
        Some(Rate {
            down: 2000.0,
            up: 2000.0
        })
    );
    assert_eq!(sampler.memory_history.values(), [25.0, 25.0]);
}

#[test]
fn a_file_that_cannot_be_read_leaves_out_its_figures_only() {
    let mut sampler = Sampler::new(INTERVAL);
    sampler.acquire(at(0));
    sampler.sample(
        at(0),
        &Readings {
            stat: "",
            meminfo: MEMINFO,
            net_dev: "",
            links: &[],
        },
    );
    assert_eq!(sampler.cpu.percent, None);
    assert!(sampler.memory.is_some());
    assert_eq!(sampler.network.rate, None);
}
