//! The network speed: the bytes each interface has carried, as `/proc/net/dev` writes them, in; the
//! rate of the interface in use and its history, out. Time is the test's: the seconds it says
//! went by. No translation is installed, so the texts are the pt-BR ones.

use std::time::Duration;

use koema_shell::{
    network::Primary,
    usage::network::{
        Counters, Link, RATE_WIDTH, Rate, Speed, Wanted, is_virtual, link, parse_net_dev, rate_text,
    },
};

/// `/proc/net/dev` with these interfaces, the way a kernel writes it: two header lines, then one
/// line each, the name before a colon, the bytes of what came in, 7 more counters, the bytes of what
/// went out, 7 more.
fn net_dev(interfaces: &[(&str, u64, u64)]) -> String {
    let mut text = "Inter-|   Receive                                                |  Transmit\n \
         face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n"
        .to_owned();
    for (name, received, sent) in interfaces {
        text += &format!("{name:>6}: {received} 10 0 0 0 0 0 0 {sent} 10 0 0 0 0 0 0\n");
    }
    text
}

fn counters(interfaces: &[(&str, u64, u64)]) -> Vec<Counters> {
    parse_net_dev(&net_dev(interfaces))
}

/// What this machine's `/sys/class/net` says: a wired and a wireless card, and the interfaces
/// programs make.
fn links() -> Vec<Link> {
    [
        ("lo", false, false),
        ("enp4s0", true, false),
        ("wlan0", true, true),
        ("virbr0", false, false),
        ("docker0", false, false),
        ("vethf4f6277", false, false),
    ]
    .map(|(name, device, wireless)| link(name, device, wireless))
    .to_vec()
}

fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

#[test]
fn the_interfaces_are_read_with_their_bytes_in_and_out() {
    let text = net_dev(&[
        ("lo", 1_811_727_235, 1_811_727_235),
        ("enp4s0", 57_696_340_118, 4_075_152_819),
    ]);
    assert_eq!(
        parse_net_dev(&text),
        [
            Counters {
                name: "lo".into(),
                received: 1_811_727_235,
                sent: 1_811_727_235
            },
            Counters {
                name: "enp4s0".into(),
                received: 57_696_340_118,
                sent: 4_075_152_819
            },
        ]
    );
}

#[test]
fn a_name_as_long_as_the_kernel_allows_touches_its_first_number() {
    let text = "Inter-|   Receive\n face |bytes\nlongestname123:1234 1 0 0 0 0 0 0 5678 1 0 0 0 0 0 0\n";
    assert_eq!(
        parse_net_dev(text),
        [Counters {
            name: "longestname123".into(),
            received: 1234,
            sent: 5678
        }]
    );
}

#[test]
fn a_line_that_is_not_an_interface_is_left_out() {
    let text = "garbage\n eth0: 1 2 3\n eth1: x 0 0 0 0 0 0 0 5 0 0 0 0 0 0 0\n eth2: 7 0 0 0 0 0 0 0 9 0 0 0 0 0 0 0\n";
    assert_eq!(
        parse_net_dev(text),
        [Counters {
            name: "eth2".into(),
            received: 7,
            sent: 9
        }]
    );
    assert_eq!(parse_net_dev(""), Vec::<Counters>::new());
}

#[test]
fn what_programs_make_is_not_a_physical_interface() {
    for name in [
        "lo",
        "docker0",
        "vethf4f6277",
        "virbr0",
        "br-e6484b375284",
        "tun0",
        "tap1",
    ] {
        assert!(is_virtual(name), "{name}");
        // not even when the kernel shows a device behind it
        assert!(!link(name, true, false).physical, "{name}");
    }
    for name in ["enp4s0", "wlan0", "wlp3s0", "eno1", "usb0", "enx00e04c680001"] {
        assert!(!is_virtual(name), "{name}");
    }
    // a physical card has a device behind it; a made one (a VPN's) does not
    assert!(link("enp4s0", true, false).physical);
    assert!(!link("wg0", false, false).physical);
    assert!(link("wlan0", true, true).wireless);
}

#[test]
fn the_connection_in_use_says_which_interfaces_are_counted() {
    assert_eq!(Wanted::of(Primary::Wired), Wanted::Wired);
    assert_eq!(Wanted::of(Primary::Wifi), Wanted::Wifi);
    // a bridge, a modem, a VPN, or no connection at all: the cards
    assert_eq!(Wanted::of(Primary::Other), Wanted::Physical);
    assert_eq!(Wanted::of(Primary::None), Wanted::Physical);
}

#[test]
fn the_rate_is_the_bytes_that_went_by_over_the_time_that_did() {
    let mut speed = Speed::default();
    let links = links();
    // the first reading has nothing to be compared with
    speed.sample(
        secs(100),
        &counters(&[("enp4s0", 1_000_000, 500_000)]),
        &links,
        &Wanted::Wired,
    );
    assert_eq!(speed.rate, None);
    speed.sample(
        secs(102),
        &counters(&[("enp4s0", 1_300_000, 540_000)]),
        &links,
        &Wanted::Wired,
    );
    assert_eq!(
        speed.rate,
        Some(Rate {
            down: 150_000.0,
            up: 20_000.0
        })
    );
    assert_eq!(speed.down.values(), [150_000.0]);
    assert_eq!(speed.up.values(), [20_000.0]);
    // the time is the one measured, not the one asked for: 1 s late is 3 s
    speed.sample(
        secs(105),
        &counters(&[("enp4s0", 1_300_300, 540_000)]),
        &links,
        &Wanted::Wired,
    );
    assert_eq!(speed.rate, Some(Rate { down: 100.0, up: 0.0 }));
    assert_eq!(speed.down.values(), [150_000.0, 100.0]);
}

#[test]
fn every_physical_interface_adds_up_and_the_made_ones_are_left_out() {
    let mut speed = Speed::default();
    let links = links();
    let read = |enp, wlan, other| {
        counters(&[
            ("lo", other, other),
            ("enp4s0", enp, 0),
            ("wlan0", wlan, 0),
            ("virbr0", other, other),
            ("docker0", other, other),
            ("vethf4f6277", other, other),
        ])
    };
    speed.sample(secs(0), &read(0, 0, 0), &links, &Wanted::Physical);
    speed.sample(secs(2), &read(1000, 600, 9_999_999), &links, &Wanted::Physical);
    assert_eq!(speed.rate, Some(Rate { down: 800.0, up: 0.0 }));
    // the one in use alone
    speed.sample(secs(4), &read(3000, 1600, 9_999_999), &links, &Wanted::Wifi);
    assert_eq!(speed.rate, Some(Rate { down: 500.0, up: 0.0 }));
    speed.sample(secs(6), &read(5000, 1600, 9_999_999), &links, &Wanted::Wired);
    assert_eq!(
        speed.rate,
        Some(Rate {
            down: 1000.0,
            up: 0.0
        })
    );
    // by its name, whatever it is
    speed.sample(
        secs(8),
        &read(5000, 1600, 10_001_999),
        &links,
        &Wanted::Named("docker0".into()),
    );
    assert_eq!(
        speed.rate,
        Some(Rate {
            down: 1000.0,
            up: 1000.0
        })
    );
}

#[test]
fn a_counter_that_went_back_throws_the_sample_away_and_starts_over() {
    let mut speed = Speed::default();
    let links = links();
    let at = |enp| counters(&[("enp4s0", enp, enp)]);
    speed.sample(secs(0), &at(5_000_000), &links, &Wanted::Wired);
    speed.sample(secs(2), &at(5_002_000), &links, &Wanted::Wired);
    assert_eq!(
        speed.rate,
        Some(Rate {
            down: 1000.0,
            up: 1000.0
        })
    );
    // the interface restarted: no negative number, no peak from the wrapped subtraction
    speed.sample(secs(4), &at(300), &links, &Wanted::Wired);
    assert_eq!(
        speed.rate,
        Some(Rate {
            down: 1000.0,
            up: 1000.0
        }),
        "the last figure stays"
    );
    assert_eq!(
        speed.down.values(),
        [1000.0],
        "and nothing is added to the history"
    );
    // the reading it left is the base of the next
    speed.sample(secs(6), &at(2300), &links, &Wanted::Wired);
    assert_eq!(
        speed.rate,
        Some(Rate {
            down: 1000.0,
            up: 1000.0
        })
    );
    assert_eq!(speed.down.values(), [1000.0, 1000.0]);
}

#[test]
fn either_direction_going_back_is_a_restart_too() {
    let mut speed = Speed::default();
    let links = links();
    speed.sample(
        secs(0),
        &counters(&[("enp4s0", 100, 100)]),
        &links,
        &Wanted::Wired,
    );
    speed.sample(secs(2), &counters(&[("enp4s0", 300, 50)]), &links, &Wanted::Wired);
    assert_eq!(speed.rate, None);
    assert_eq!(speed.down.values(), Vec::<f64>::new());
}

#[test]
fn an_interface_that_goes_away_says_there_is_nothing_to_measure_and_comes_back_from_zero() {
    let mut speed = Speed::default();
    let links = links();
    let usb = [link("usb0", true, false)];
    let with_usb = |bytes| counters(&[("usb0", bytes, bytes)]);
    speed.sample(secs(0), &with_usb(1000), &usb, &Wanted::Named("usb0".into()));
    speed.sample(secs(2), &with_usb(3000), &usb, &Wanted::Named("usb0".into()));
    assert!(speed.rate.is_some());
    // unplugged
    speed.sample(
        secs(4),
        &counters(&[("enp4s0", 1, 1)]),
        &links,
        &Wanted::Named("usb0".into()),
    );
    assert_eq!(speed.rate, None);
    // plugged again with its counters from zero: the first reading is a base, not a figure
    speed.sample(secs(6), &with_usb(4_000_000), &usb, &Wanted::Named("usb0".into()));
    assert_eq!(speed.rate, None);
    speed.sample(secs(8), &with_usb(4_002_000), &usb, &Wanted::Named("usb0".into()));
    assert_eq!(
        speed.rate,
        Some(Rate {
            down: 1000.0,
            up: 1000.0
        })
    );
}

#[test]
fn a_card_that_appears_among_the_others_adds_only_what_it_carries_from_then_on() {
    let mut speed = Speed::default();
    let mut links = links();
    speed.sample(secs(0), &counters(&[("enp4s0", 0, 0)]), &links, &Wanted::Physical);
    links.push(link("usb0", true, false));
    // the card brings the 800 MB it carried before the shell saw it
    speed.sample(
        secs(2),
        &counters(&[("enp4s0", 2000, 0), ("usb0", 800_000_000, 0)]),
        &links,
        &Wanted::Physical,
    );
    assert_eq!(
        speed.rate,
        Some(Rate {
            down: 1000.0,
            up: 0.0
        })
    );
    speed.sample(
        secs(4),
        &counters(&[("enp4s0", 2000, 0), ("usb0", 800_004_000, 0)]),
        &links,
        &Wanted::Physical,
    );
    assert_eq!(
        speed.rate,
        Some(Rate {
            down: 2000.0,
            up: 0.0
        })
    );
}

#[test]
fn a_reading_with_no_time_between_is_no_reading() {
    let mut speed = Speed::default();
    let links = links();
    speed.sample(secs(10), &counters(&[("enp4s0", 0, 0)]), &links, &Wanted::Wired);
    speed.sample(
        secs(10),
        &counters(&[("enp4s0", 5000, 0)]),
        &links,
        &Wanted::Wired,
    );
    assert_eq!(speed.rate, None);
    // a clock that went back
    speed.sample(secs(8), &counters(&[("enp4s0", 6000, 0)]), &links, &Wanted::Wired);
    assert_eq!(speed.rate, None);
    speed.sample(
        secs(10),
        &counters(&[("enp4s0", 8000, 0)]),
        &links,
        &Wanted::Wired,
    );
    assert_eq!(
        speed.rate,
        Some(Rate {
            down: 1000.0,
            up: 0.0
        })
    );
}

#[test]
fn the_rate_reads_in_decimal_units_with_three_digits_at_most() {
    assert_eq!(rate_text(0.0), "0 B/s");
    assert_eq!(rate_text(7.0), "7 B/s");
    assert_eq!(rate_text(999.0), "999 B/s");
    assert_eq!(rate_text(1_000.0), "1,0 kB/s");
    assert_eq!(rate_text(1_500.0), "1,5 kB/s");
    assert_eq!(rate_text(9_940.0), "9,9 kB/s");
    assert_eq!(rate_text(12_345.0), "12 kB/s");
    assert_eq!(rate_text(123_456.0), "123 kB/s");
    assert_eq!(rate_text(2_345_678.0), "2,3 MB/s");
    assert_eq!(rate_text(112_000_000.0), "112 MB/s");
    assert_eq!(rate_text(1_250_000_000.0), "1,3 GB/s");
    assert_eq!(rate_text(f64::NAN), "0 B/s");
    assert_eq!(rate_text(-5.0), "0 B/s");
}

#[test]
fn a_figure_is_rounded_before_its_unit_is_chosen() {
    assert_eq!(rate_text(999.4), "999 B/s");
    assert_eq!(rate_text(999.5), "1,0 kB/s", "not 1000 B/s");
    assert_eq!(rate_text(9_960.0), "10 kB/s", "not 10,0 kB/s");
    assert_eq!(rate_text(999_499.0), "999 kB/s");
    assert_eq!(rate_text(999_500.0), "1,0 MB/s", "not 1000 kB/s");
    assert_eq!(rate_text(999_600_000.0), "1,0 GB/s");
}

#[test]
fn the_text_never_outgrows_the_width_the_label_is_given() {
    let mut value = 0.0;
    let mut widest = 0;
    while value < 999e9 {
        let text = rate_text(value);
        widest = widest.max(text.chars().count());
        assert!(
            text.chars().filter(char::is_ascii_digit).count() <= 3,
            "{value}: {text}"
        );
        value = if value < 1.0 { 1.0 } else { value * 1.07 };
    }
    assert_eq!(widest, RATE_WIDTH);
}
