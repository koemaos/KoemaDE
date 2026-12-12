//! Both built-in Temas in Vidro Líquido over a light, a dark and a colourful
//! papel de parede, with the Ilha, the bar, the Menu Iniciar and the calendar, at the high and the
//! low quality level; and the contrast of their text and icons against the glass behind them,
//! measured in the pictures. Each picture is taken twice, the second time under a copy of the Tema
//! whose text and icons are transparent: what differs between the two is the text, and the second
//! is the glass behind it.

use super::*;
use koema_config::koemawm::Level;

/// The pictures' and the measure's names, and the built-in Tema each `color_scheme` puts in force,
/// with its Menu Iniciar symbol.
pub(crate) const TEMAS: [(&str, &str, &str, &str); 2] = [
    (
        "escuro",
        "dark",
        include_str!("../../themes/koema-escuro.css"),
        "koema-escuro-start.svg",
    ),
    (
        "claro",
        "light",
        include_str!("../../themes/koema-claro.css"),
        "koema-claro-start.svg",
    ),
];

const LEVELS: [(Level, &str); 2] = [(Level::High, "alto"), (Level::Low, "baixo")];

/// A Tema with the same layout and glass as `css`, its text and symbolic icons (which take the
/// text's colour) transparent. The apps' own icons and the Koema symbol stay, and are not
/// measured: they are pictures and a logo, not text.
pub(crate) fn without_text(css: &str, symbol: &str) -> String {
    let lines = css.lines().map(|line| {
        if line.trim_start().starts_with("color:") {
            "  color: transparent;"
        } else {
            line
        }
    });
    let text = css[css.find("\n.taskbar {").unwrap()..]
        .split_once("\n  color: ")
        .unwrap()
        .1
        .split_once(';')
        .unwrap()
        .0;
    // the apps' icons and the Koema symbol take the text's colour too; they are not measured
    lines.collect::<Vec<_>>().join("\n")
        + &format!(
            "\n.taskbar-app image, .start-menu-app image, .taskbar-start-button {{ color: {text}; }}\n\
             .taskbar-start-button {{ -koema-start-symbol: url(\"{}/themes/{symbol}\"); }}\n",
            env!("CARGO_MANIFEST_DIR")
        )
}

/// A sunset over hills with flowers, with film grain: saturated colours, a bright sun and dark
/// ground, sharp edges and fine detail, as a photo has; deterministic.
fn colourful(size: (i32, i32)) -> Vec<u8> {
    let (w, h) = (size.0 as usize, size.1 as usize);
    let mix = |a: [f64; 3], b: [f64; 3], t: f64| -> [f64; 3] {
        let t = t.clamp(0.0, 1.0);
        [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
    };
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let (fx, fy) = (x as f64, y as f64);
            let sky = fy / (h as f64 * 0.6);
            let mut c = if sky < 0.5 {
                mix([58.0, 36.0, 118.0], [214.0, 84.0, 110.0], sky * 2.0)
            } else {
                mix([214.0, 84.0, 110.0], [252.0, 196.0, 96.0], (sky - 0.5) * 2.0)
            };
            // the sun behind where the calendar opens, with its glow
            let sun = ((fx - 1100.0).powi(2) + (fy - 330.0).powi(2)).sqrt();
            c = mix(c, [255.0, 250.0, 228.0], 1.0 - (sun - 60.0) / 90.0);
            let far = h as f64 * 0.62 + 40.0 * (fx / 130.0).sin() + 25.0 * (fx / 47.0 + 1.0).sin();
            if fy > far {
                c = mix([46.0, 104.0, 82.0], [16.0, 52.0, 40.0], (fy - far) / 120.0);
            }
            let near = h as f64 * 0.8 + 30.0 * (fx / 90.0 + 2.0).sin();
            if fy > near {
                c = mix([22.0, 40.0, 26.0], [6.0, 14.0, 10.0], (fy - near) / 100.0);
                // flowers, every 37 px, of three colours
                let (cx, cy) = (
                    (fx / 37.0).round() * 37.0,
                    near + 30.0 + 13.0 * (fx / 37.0).round().sin(),
                );
                if (fx - cx).powi(2) + (fy - cy).powi(2) < 49.0 {
                    c = [[236.0, 40.0, 60.0], [250.0, 220.0, 40.0], [232.0, 70.0, 220.0]]
                        [(cx / 37.0) as usize % 3];
                }
            }
            let mut hash = (x as u32).wrapping_mul(0x9e37_79b9) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
            hash ^= hash >> 15;
            hash = hash.wrapping_mul(0x2c1b_3c6d);
            hash ^= hash >> 12;
            let grain = f64::from(hash % 25) - 12.0;
            rgb.extend(c.map(|v| (v + grain).clamp(0.0, 255.0) as u8));
        }
    }
    rgb
}

fn write_png(path: &std::path::Path, size: (i32, i32), rgb: &[u8]) {
    let file = std::fs::File::create(path).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), size.0 as u32, size.1 as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(rgb).unwrap();
}

/// Each corner of each of `surfaces` in `rgba`, 32 px around it, 4 times bigger and pixel by
/// pixel: a row of four corners (top left, top right, bottom left, bottom right) per surface, for
/// the rim and the corner the Tema draws to be compared.
fn corners(
    rgba: &[u8],
    size: (i32, i32),
    surfaces: &[(&str, Rectangle<i32, Logical>)],
) -> (i32, i32, Vec<u8>) {
    const TILE: i32 = 32;
    const ZOOM: i32 = 4;
    let (w, h) = (4 * TILE * ZOOM, surfaces.len() as i32 * TILE * ZOOM);
    let mut out = vec![0; (w * h * 3) as usize];
    for (row, (_, rect)) in surfaces.iter().enumerate() {
        let (x0, y0) = (rect.loc.x, rect.loc.y);
        let (x1, y1) = (x0 + rect.size.w, y0 + rect.size.h);
        for (column, (cx, cy)) in [(x0, y0), (x1, y0), (x0, y1), (x1, y1)].into_iter().enumerate() {
            for y in 0..TILE * ZOOM {
                for x in 0..TILE * ZOOM {
                    let sx = (cx - TILE / 2 + x / ZOOM).clamp(0, size.0 - 1);
                    let sy = (cy - TILE / 2 + y / ZOOM).clamp(0, size.1 - 1);
                    let from = ((sy * size.0 + sx) * 4) as usize;
                    let to =
                        (((row as i32 * TILE * ZOOM + y) * w + column as i32 * TILE * ZOOM + x) * 3) as usize;
                    out[to..to + 3].copy_from_slice(&rgba[from..from + 3]);
                }
            }
        }
    }
    (w, h, out)
}

/// WCAG 2's relative luminance of an sRGB colour.
fn luminance(c: [u8; 3]) -> f64 {
    let lin = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
}

/// WCAG 2's contrast ratio, from 1 to 21.
fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// A text or an icon found in a picture, and its contrast against the glass behind it.
struct Mark {
    surface: &'static str,
    /// x, y, width, height on the monitor.
    bbox: (usize, usize, usize, usize),
    /// Its colour: its pixel farthest in contrast from the glass under it.
    colour: [u8; 3],
    /// Of its colour against each pixel of the glass under it and 2 px around it.
    min: f64,
    p10: f64,
    median: f64,
    /// The fewest px between it and its surface's edge: the lit ones (top and left, the default
    /// light) and any.
    lit_edge: i32,
    edge: i32,
}

/// The marks of `with` (a picture) over `without` (the same without text and icons), each on the
/// surface of `surfaces` its middle is on.
fn marks(
    with: &[u8],
    without: &[u8],
    size: (i32, i32),
    surfaces: &[(&'static str, Rectangle<i32, Logical>)],
) -> Vec<Mark> {
    let (w, h) = (size.0 as usize, size.1 as usize);
    let px = |img: &[u8], i: usize| [img[i * 4], img[i * 4 + 1], img[i * 4 + 2]];
    let ink: Vec<bool> = (0..w * h)
        .map(|i| (0..3).any(|c| with[i * 4 + c].abs_diff(without[i * 4 + c]) > 16))
        .collect();
    // a word's letters and an icon's parts in one mark, with the glass right around them
    let mut near = vec![false; w * h];
    for i in (0..w * h).filter(|&i| ink[i]) {
        let (x, y) = (i % w, i / w);
        for ny in y.saturating_sub(2)..(y + 3).min(h) {
            for nx in x.saturating_sub(2)..(x + 3).min(w) {
                near[ny * w + nx] = true;
            }
        }
    }
    let mut seen = vec![false; w * h];
    let mut found = Vec::new();
    for start in 0..w * h {
        if !near[start] || seen[start] {
            continue;
        }
        seen[start] = true;
        let mut todo = vec![start];
        let mut region = Vec::new();
        while let Some(i) = todo.pop() {
            region.push(i);
            let (x, y) = ((i % w) as i64, (i / w) as i64);
            for (dx, dy) in [
                (-1, -1),
                (0, -1),
                (1, -1),
                (-1, 0),
                (1, 0),
                (-1, 1),
                (0, 1),
                (1, 1),
            ] {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                    continue;
                }
                let n = ny as usize * w + nx as usize;
                if near[n] && !seen[n] {
                    seen[n] = true;
                    todo.push(n);
                }
            }
        }
        let inked: Vec<usize> = region.iter().copied().filter(|&i| ink[i]).collect();
        let colour = inked
            .iter()
            .map(|&i| (contrast(px(with, i), px(without, i)), px(with, i)))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .unwrap()
            .1;
        let mut ratios: Vec<f64> = region.iter().map(|&i| contrast(colour, px(without, i))).collect();
        ratios.sort_by(f64::total_cmp);
        let xs = inked.iter().map(|&i| (i % w) as i32);
        let ys = inked.iter().map(|&i| (i / w) as i32);
        let (x0, x1) = (xs.clone().min().unwrap(), xs.max().unwrap());
        let (y0, y1) = (ys.clone().min().unwrap(), ys.max().unwrap());
        let middle = ((x0 + x1) / 2, (y0 + y1) / 2);
        let (surface, rect) = surfaces
            .iter()
            .find(|(_, rect)| rect.contains(middle))
            .copied()
            .unwrap_or(("fora", Rectangle::from_size(size.into())));
        let (top, left) = (y0 - rect.loc.y, x0 - rect.loc.x);
        let (bottom, right) = (
            rect.loc.y + rect.size.h - 1 - y1,
            rect.loc.x + rect.size.w - 1 - x1,
        );
        found.push(Mark {
            surface,
            bbox: (
                x0 as usize,
                y0 as usize,
                (x1 - x0 + 1) as usize,
                (y1 - y0 + 1) as usize,
            ),
            colour,
            min: ratios[0],
            p10: ratios[ratios.len() / 10],
            median: ratios[ratios.len() / 2],
            lit_edge: top.min(left),
            edge: top.min(left).min(bottom).min(right),
        });
    }
    found
}

impl Koemawm {
    /// Each surface pictured with glass, on the first monitor, asserting koemaWM has the glass of
    /// each: the bar, the Ilha's bar and the open Painel.
    fn glass_surfaces(
        &self,
        shell: &ShellSupervisor,
        panel: &'static str,
    ) -> Vec<(&'static str, Rectangle<i32, Logical>)> {
        let output = &self.outputs[0];
        let bar = self.bar(shell, output).unwrap();
        assert!(
            bar.glass.is_some_and(|g| g.shadow == 0),
            "the bar's glass, without shadow"
        );
        let island = &self.islands(shell, 1).unwrap()[0][0];
        assert!(surface_glass(&island.surface).is_some(), "the Ilha's glass");
        let mut surfaces = vec![("barra", bar.geometry), ("ilha", island.geometry)];
        for open in self.panels(shell) {
            assert!(open.glass.is_some(), "the Painel's glass");
            surfaces.push((panel, open.geometry));
        }
        surfaces
    }
}

#[test]
#[ignore]
fn pictures_of_the_builtin_temas_in_glass() {
    use fake_player::{FakePlayer, song};
    const KEY_ESC: u32 = 1;
    let Some(mut camera) = Camera::new() else { return };
    let folder = std::path::PathBuf::from(std::env::var_os("KOEMA_PICTURES").unwrap());
    let runtime_dir = runtime_dir("fotos-vidro");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    std::fs::remove_file(config.join("island.toml")).unwrap();
    std::fs::write(
        config.join("koemawm.toml"),
        "[keyboard]\nlayouts = [{ layout = \"br\", variant = \"abnt2\" }, { layout = \"us\" }]\n\n\
         [workspaces]\ninitial = 3\n",
    )
    .unwrap();
    let themes = config.join("themes");
    std::fs::create_dir_all(&themes).unwrap();
    let colourful_path = runtime_dir.join("colorido.png");
    write_png(&colourful_path, SIZE, &colourful(SIZE));
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let backgrounds = [
        (
            "plumagem-clara",
            wallpapers.join("koema-plumagem-claro-3840x2160.png"),
        ),
        (
            "plumagem-escura",
            wallpapers.join("koema-plumagem-escuro-3840x2160.png"),
        ),
        ("colorido", colourful_path),
    ];
    let sound =
        private_sound::Sound::start("runtime-fotos-vidro", &["saida"]).expect("a private sound server");
    sound.pactl(&["set-sink-volume", "saida", "65%"]);
    let bus = Bus::start("fotos-vidro-sessao");
    let _player = FakePlayer::start(
        &bus.address,
        "org.mpris.MediaPlayer2.fake",
        song("Águas de Março", &["Elis Regina", "Tom Jobim"], "Playing"),
    );
    let seen = Seen::start("fotos-vidro");
    let mut koemawm = Koemawm::new();
    koemawm.state.load_config(&config);
    assert_eq!(koemawm.state.config_errors, vec![]);
    let output = koemawm.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
    koemawm.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let title = "Relatório trimestral de vendas";
    let mut app = TestWindow::open(&mut koemawm, &mut shell, "org.koemaos.TestApp", title);
    let window = koemawm.state.space.elements().next().unwrap().clone();
    koemawm.state.space.map_element(window, (40, 90), false);
    app.sync(&mut koemawm, &mut shell);
    let bar = || island_window(&seen.screen(), "main", "headless-1");
    let everything = |_: &Koemawm, _: &ShellSupervisor| {
        let bar = bar();
        bar.all("toggle button").len() == 3
            && bar
                .names("label")
                .iter()
                .any(|label| label.starts_with("Relatório"))
            && bar.find("button", "br").is_some()
            && bar.find("button", "Pausar").is_some()
    };
    koemawm.run_until(&mut shell, "every Widget", |k, s| everything(k, s).then_some(()));
    let start = (f64::from(SIZE.0) / 2.0 - 12.0, f64::from(SIZE.1) - 24.0);
    let clock = (f64::from(SIZE.0) - 30.0, f64::from(SIZE.1) - 24.0);
    let away = (f64::from(SIZE.0) - 20.0, 300.0);

    let mut details = String::from(
        "imagem | superfície | mínimo | 10º pct | mediana | cor | caixa | px da borda iluminada | px de qualquer borda\n",
    );
    let mut table = String::from(
        "tema | fundo | cena | nível | superfície | pior mínimo | 10º pct | mediana | cor | caixa | px da borda iluminada | px de qualquer borda\n",
    );
    for (background, image) in &backgrounds {
        for (tema, scheme, css, symbol) in TEMAS {
            std::fs::write(
                config.join("appearance.toml"),
                format!(
                    "color_scheme = \"{scheme}\"\n\n[wallpaper]\nimage = \"{}\"\n",
                    image.display()
                ),
            )
            .unwrap();
            koemawm.state.load_config(&config);
            std::fs::write(themes.join("sem-texto.css"), without_text(css, symbol)).unwrap();
            let mut pictures = std::collections::HashMap::new();
            for hidden in [false, true] {
                let shell_toml = if hidden { "theme = \"sem-texto.css\"\n" } else { "" };
                std::fs::write(config.join("shell.toml"), shell_toml).unwrap();
                // a new shell, with new buffers: one changed in place keeps the ink GTK drew past a
                // label's box, which the Tema without text would show
                drop(shell);
                shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
                koemawm.run_until(&mut shell, "the new shell's wallpaper", |k, s| {
                    k.wallpapers_over(s, &[SIZE])
                });
                koemawm.run_until(&mut shell, "every Widget again", |k, s| {
                    everything(k, s).then_some(())
                });
                koemawm.idle(&mut shell);
                for scene in ["barra-e-ilha", "menu-iniciar", "calendario"] {
                    let opened = match scene {
                        "menu-iniciar" => Some(start),
                        "calendario" => Some(clock),
                        _ => None,
                    };
                    if let Some(at) = opened {
                        koemawm.press_and_release(at);
                        koemawm.run_until(&mut shell, scene, |k, s| k.panel_with_the_keyboard(s));
                        let time = koemawm.time();
                        koemawm.state.pointer_motion(away.into(), time);
                        koemawm.idle(&mut shell);
                    }
                    let surfaces = koemawm.glass_surfaces(&shell, scene);
                    for (level, level_name) in LEVELS {
                        koemawm.state.quality = level;
                        let suffix = if hidden { "-sem-texto" } else { "" };
                        let name = format!("{tema}-{background}-{scene}-{level_name}{suffix}");
                        let rgba = camera.take(&mut koemawm.state, &output, &name);
                        let key = (scene, level_name);
                        if !hidden {
                            let (w, h, zoomed) = corners(&rgba, SIZE, &surfaces);
                            write_png(&folder.join(format!("{name}-cantos-x4.png")), (w, h), &zoomed);
                            pictures.insert(key, rgba);
                            continue;
                        }
                        let found = marks(&pictures[&key], &rgba, SIZE, &surfaces);
                        assert!(found.len() > 5, "{name}: the text hidden by the Tema without it");
                        for m in found.iter().filter(|m| m.min < 4.5) {
                            details += &format!(
                                "{name} | {} | {:.2} | {:.2} | {:.2} | {:?} | {:?} | {} | {}\n",
                                m.surface, m.min, m.p10, m.median, m.colour, m.bbox, m.lit_edge, m.edge
                            );
                        }
                        for (surface, _) in &surfaces {
                            let Some(worst) = (found.iter().filter(|m| m.surface == *surface))
                                .min_by(|a, b| a.min.total_cmp(&b.min))
                            else {
                                continue;
                            };
                            let lit = found.iter().filter(|m| m.surface == *surface);
                            let lit_edge = lit.clone().map(|m| m.lit_edge).min().unwrap();
                            let edge = lit.map(|m| m.edge).min().unwrap();
                            table += &format!(
                                "{tema} | {background} | {scene} | {level_name} | {surface} | {:.2} | {:.2} | {:.2} | {:?} | {:?} | {lit_edge} | {edge}\n",
                                worst.min, worst.p10, worst.median, worst.colour, worst.bbox
                            );
                        }
                    }
                    koemawm.state.quality = Level::High;
                    if opened.is_some() {
                        koemawm.chord(&[KEY_ESC]);
                        koemawm.run_until(&mut shell, "the Painel closed", |k, s| {
                            k.panels(s).is_empty().then_some(())
                        });
                    }
                }
            }
        }
    }
    eprintln!("{table}");
    std::fs::write(folder.join("contraste.txt"), table).unwrap();
    std::fs::write(folder.join("contraste-abaixo-de-4.5.txt"), details).unwrap();
}
