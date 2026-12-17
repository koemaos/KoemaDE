//! A measurement, not a check: how long from the key to the results on the screen in
//! the Menu's search, and what the Shell's memory is, with and without an index of 10 000
//! made-up apps. By hand, in the same build profile each time:
//! `cargo test -p koema-shell --test with_koema_comp -- --ignored --nocapture medir` (and
//! `KOEMA_MEDIR_INDICE=1` for the run with the index). It reads nothing but its own files.

use super::*;

const KEY_BACKSPACE: u32 = 14;
const KEY_X: u32 = 45;
const APPS: usize = 10_000;
const SAMPLES: usize = 25;

/// The catalogue's folder and an index of `APPS` made-up apps, written as the Loja writes it (the
/// format is the file's own; this test does not link the code that reads it).
fn made_up_index(runtime_dir: &std::path::Path) {
    let catalogo = runtime_dir.join("catalogo");
    std::fs::create_dir_all(catalogo.join("xml")).unwrap();
    let file = catalogo.join("xml/a.xml.gz");
    std::fs::write(&file, b"x").unwrap();
    let stamp = std::fs::metadata(&file).unwrap().modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let mut text = format!("koema-loja-indice\t1\t\t{stamp}\n");
    let syllables = ["ba", "ce", "di", "fo", "gu", "ha", "je", "ki", "lo", "mu", "ne", "pa", "qui", "ro", "sa", "tu", "vi", "xo", "ze"];
    for n in 0..APPS {
        let (a, b, c) = (syllables[n % 19], syllables[(n / 19) % 19], syllables[(n / 361) % 19]);
        let name = if n % 400 == 7 { format!("Terminal {a}{b}{c} {n}") } else { format!("{}{b}{c} {n}", a.to_uppercase()) };
        let summary = format!("Um aplicativo inventado para medir a busca, número {n}");
        let words = format!("{} aplicativo inventado medir busca numero {n}", name.to_lowercase());
        text += &format!("org.exemplo.App{n}\tapp{n}\t{name}\t{summary}\t{words}\t\tapplication-x-executable\t0\t-\n");
    }
    let index = runtime_dir.join("loja-indice.tsv");
    std::fs::write(&index, text).unwrap();
    let bin = runtime_dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    executable_file::write_executable(bin.join("koema-loja"), "#!/bin/sh\nexit 0\n".to_owned());
}

fn rss_kb(pid: Option<u32>) -> u64 {
    let status = std::fs::read_to_string(format!("/proc/{}/status", pid.unwrap())).unwrap();
    status.lines().find_map(|l| l.strip_prefix("VmRSS:")).unwrap().trim().trim_end_matches(" kB").trim().parse().unwrap()
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v[v.len() / 2]
}

#[test]
#[ignore]
fn medir_a_busca_do_menu() {
    let indexed = std::env::var_os("KOEMA_MEDIR_INDICE").is_some();
    let mut menu = Session::start_with(
        if indexed { "medir-indice" } else { "medir-sem-indice" },
        (1280, 720),
        "Maria",
        "",
        "bar = []\n",
        |runtime| {
            if indexed {
                made_up_index(runtime);
            }
        },
    );
    let pid = menu.shell.pid();
    let (before_open, _) = (rss_kb(pid), ());
    menu.open();
    menu.koema_comp.type_text("terminalx");
    let Session { shell, koema_comp, seen, .. } = &mut menu;
    koema_comp.run_until(shell, "nothing found", |_, _| seen.screen().window(MENU).says("Nenhum aplicativo encontrado").then_some(()));
    // the index is read once; let it be
    let until = Instant::now() + Duration::from_millis(2500);
    while Instant::now() < until {
        koema_comp.idle(shell);
    }
    let after_search = rss_kb(pid);
    let (mut installed, mut group) = (Vec::new(), Vec::new());
    for _ in 0..SAMPLES {
        let start = Instant::now();
        koema_comp.type_key(KEY_BACKSPACE);
        koema_comp.run_until(shell, "the installed app", |_, _| seen.screen().window(MENU).find("list item", "Terminal").map(|_| ()));
        installed.push(start.elapsed().as_secs_f64() * 1000.0);
        if indexed {
            koema_comp.run_until(shell, "the group", |_, _| seen.screen().window(MENU).find("heading", "Na Loja").map(|_| ()));
            group.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        koema_comp.type_key(KEY_X);
        koema_comp.run_until(shell, "nothing found", |_, _| seen.screen().window(MENU).says("Nenhum aplicativo encontrado").then_some(()));
        let until = Instant::now() + Duration::from_millis(150);
        while Instant::now() < until {
            koema_comp.idle(shell);
        }
    }
    let spread = |v: &[f64]| (v.iter().cloned().fold(f64::MAX, f64::min), v.iter().cloned().fold(0.0, f64::max));
    eprintln!(
        "MEDIDA indice={indexed} apps={APPS} amostras={SAMPLES}: chave->resultados instalados: mediana {:.1} ms (min {:.1}, max {:.1}); chave->grupo: {}; VmRSS do Shell: antes de abrir {before_open} kB, depois da busca {after_search} kB",
        median(installed.clone()),
        spread(&installed).0,
        spread(&installed).1,
        if group.is_empty() { "-".to_owned() } else { format!("mediana {:.1} ms (min {:.1}, max {:.1})", median(group.clone()), spread(&group).0, spread(&group).1) },
    );
}
