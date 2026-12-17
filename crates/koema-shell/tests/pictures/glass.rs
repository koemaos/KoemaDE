//! Both built-in Temas in Vidro Líquido over a light, a dark and a colourful
//! papel de parede, with the Ilha, the bar, the Menu Iniciar and the calendar, at each
//! quality level; and the contrast of their text and icons against the glass behind them,
//! measured in the pictures. Each picture is taken twice, the second time under a copy of the Tema
//! whose text and icons are transparent: what differs between the two is the text, and the second
//! is the glass behind it. A control that is disabled is dimmed on purpose, and is not measured: the
//! marks on one are left out of the table and listed apart, in `contraste-controles-desativados.txt`.

use super::*;
use koema_config::koema_comp::Level;

/// The pictures' and the measure's names, and the built-in Tema each claro ou escuro (`scheme`) chooses,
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

const LEVELS: [(Level, &str); 3] = [
    (Level::High, "alto"),
    (Level::Medium, "medio"),
    (Level::Low, "baixo"),
];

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
            "\n.taskbar-app image, .start-menu-app image, .start-menu-cell image, .start-menu-result image,\n\
             .taskbar-start-button {{ color: {text}; }}\n\
             .taskbar-start-button {{ -koema-start-symbol: url(\"{}/themes/{symbol}\"); }}\n",
            env!("CARGO_MANIFEST_DIR")
        )
}

/// A sunset over hills with flowers, with film grain: saturated colours, a bright sun and dark
/// ground, sharp edges and fine detail, as a photo has; deterministic.
pub(crate) fn colourful(size: (i32, i32)) -> Vec<u8> {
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

pub(crate) fn write_png(path: &std::path::Path, size: (i32, i32), rgb: &[u8]) {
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
pub(crate) fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// A text or an icon found in a picture, and its contrast against the glass behind it.
pub(crate) struct Mark {
    pub(crate) surface: &'static str,
    /// x, y, width, height on the monitor.
    pub(crate) bbox: (usize, usize, usize, usize),
    /// Its colour: its pixel farthest in contrast from the glass under it.
    pub(crate) colour: [u8; 3],
    /// Of its colour against each pixel of the glass under it and 2 px around it.
    pub(crate) min: f64,
    pub(crate) p10: f64,
    pub(crate) median: f64,
    /// The fewest px between it and its surface's edge: the lit ones (top and left, the default
    /// light) and any.
    pub(crate) lit_edge: i32,
    pub(crate) edge: i32,
}

/// The marks of `with` (a picture) over `without` (the same without text and icons), each on the
/// surface of `surfaces` its middle is on.
pub(crate) fn marks(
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

impl KoemaComp {
    /// The buttons of the Menu Iniciar that do nothing now (what the shell dims), each with its
    /// name and where it is on the first monitor, a little larger than the button, as the
    /// accessibility tree gives its place. The shell is read while Koema Comp keeps running.
    fn disabled_in_the_menu(
        &mut self,
        shell: &mut ShellSupervisor,
        seen: &Seen,
    ) -> Vec<(String, Rectangle<i32, Logical>)> {
        let menu = self.panels(shell)[0].geometry;
        let screen = self
            .read_screen(shell, seen)
            .window("Menu Iniciar do monitor headless-1");
        (screen.nodes().iter())
            .filter(|node| node.role == "button" && !node.sensitive)
            .filter_map(|node| {
                let (x, y, w, h) = seen.place(node)?;
                // the tree leaves out the foot's padding and border: room for them
                let rect = Rectangle::new(
                    (menu.loc.x + x - 12, menu.loc.y + y - 12).into(),
                    (w + 24, h + 24).into(),
                );
                Some((format!("{} (desativado)", node.name), rect))
            })
            .collect()
    }

    /// Each surface pictured with glass, on the first monitor, asserting Koema Comp has the glass of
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
        config.join("koema-comp.toml"),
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
    // the Menu Iniciar with the apps a system has and a user to name, never this machine's
    super::menu::install_apps(&runtime_dir);
    let system = Bus::system(&runtime_dir);
    let _logind = crate::private_logind::Logind::start(&system.address);
    let icons = runtime_dir.join("icons");
    std::fs::create_dir_all(&icons).unwrap();
    let uid = rustix::process::getuid().as_raw();
    let _accounts = crate::private_accounts::Accounts::start(
        &system.address,
        uid,
        "maria",
        "Maria Exemplo",
        false,
        &icons,
    );
    let data_dirs = format!(
        "XDG_DATA_DIRS={}",
        system_data_without_apps(&runtime_dir).display()
    );
    let command = [data_dirs.as_str(), env!("CARGO_BIN_EXE_koema-shell")];
    let mut koema_comp = KoemaComp::new();
    koema_comp.state.load_config(&config);
    assert_eq!(koema_comp.state.config_errors, vec![]);
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = started_as_the_shell(&runtime_dir, None, Some(&bus), Some(&seen), &command);
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let title = "Relatório trimestral de vendas";
    let mut app = TestWindow::open(&mut koema_comp, &mut shell, "org.koemaos.TestApp", title);
    let window = koema_comp.state.space.elements().next().unwrap().clone();
    koema_comp.state.space.map_element(window, (40, 90), false);
    app.sync(&mut koema_comp, &mut shell);
    let bar = || island_window(&seen.screen(), "main", "headless-1");
    let everything = |_: &KoemaComp, _: &ShellSupervisor| {
        let bar = bar();
        // the factory Ilha has no title of the window
        bar.all("toggle button").len() == 3
            && bar.find("button", "br").is_some()
            && bar.find("button", "Pausar").is_some()
    };
    koema_comp.run_until(&mut shell, "every Widget", |k, s| everything(k, s).then_some(()));
    // the Menu Iniciar's button, the first of the centre group: the Áreas' three buttons and the
    // open window's icon come after it, so it is 96 px left of the centre
    let start = (f64::from(SIZE.0) / 2.0 - 96.0, f64::from(SIZE.1) - 24.0);
    let clock = (f64::from(SIZE.0) - 30.0, f64::from(SIZE.1) - 24.0);
    let away = (f64::from(SIZE.0) - 20.0, 300.0);

    let mut details = String::from(
        "imagem | superfície | mínimo | 10º pct | mediana | cor | caixa | px da borda iluminada | px de qualquer borda\n",
    );
    // the marks on a control that is disabled (the lock of a Koema Comp that cannot lock): dimmed, not measured
    let mut skipped = String::from(
        "imagem | superfície | mínimo | cor | caixa | controle desativado, que não entra na medida\n",
    );
    let mut table = String::from(
        "tema | fundo | cena | nível | superfície | pior mínimo | 10º pct | mediana | cor | caixa | px da borda iluminada | px de qualquer borda\n",
    );
    for (background, image) in &backgrounds {
        for (tema, scheme, css, symbol) in TEMAS {
            choose_scheme(&config, scheme);
            std::fs::write(
                config.join("appearance.toml"),
                format!("[wallpaper]\nimage = \"{}\"\n", image.display()),
            )
            .unwrap();
            koema_comp.state.load_config(&config);
            std::fs::write(themes.join("sem-texto.css"), without_text(css, symbol)).unwrap();
            let mut pictures = std::collections::HashMap::new();
            for hidden in [false, true] {
                let shell_toml = if hidden { "theme = \"sem-texto.css\"\n" } else { "" };
                std::fs::write(config.join("shell.toml"), with_scheme(scheme, shell_toml)).unwrap();
                // a new shell, with new buffers: one changed in place keeps the ink GTK drew past a
                // label's box, which the Tema without text would show
                drop(shell);
                shell = started_as_the_shell(&runtime_dir, None, Some(&bus), Some(&seen), &command);
                koema_comp.run_until(&mut shell, "the new shell's wallpaper", |k, s| {
                    k.wallpapers_over(s, &[SIZE])
                });
                koema_comp.run_until(&mut shell, "every Widget again", |k, s| {
                    everything(k, s).then_some(())
                });
                koema_comp.idle(&mut shell);
                for scene in ["barra-e-ilha", "menu-iniciar", "menu-busca", "calendario"] {
                    let opened = match scene {
                        "menu-iniciar" | "menu-busca" => Some(start),
                        "calendario" => Some(clock),
                        _ => None,
                    };
                    if let Some(at) = opened {
                        koema_comp.press_and_release(at);
                        koema_comp.run_until(&mut shell, scene, |k, s| k.panel_with_the_keyboard(s));
                        // the apps found, the first of them chosen
                        if scene == "menu-busca" {
                            koema_comp.type_text("ed");
                        }
                        let time = koema_comp.time();
                        koema_comp.state.pointer_motion(away.into(), time);
                        koema_comp.idle(&mut shell);
                    }
                    let surfaces = koema_comp.glass_surfaces(&shell, scene);
                    let disabled = match opened.is_some() && scene != "calendario" {
                        true => koema_comp.disabled_in_the_menu(&mut shell, &seen),
                        false => Vec::new(),
                    };
                    for (level, level_name) in LEVELS {
                        koema_comp.state.quality = level;
                        let suffix = if hidden { "-sem-texto" } else { "" };
                        let name = format!("{tema}-{background}-{scene}-{level_name}{suffix}");
                        let rgba = camera.take(&mut koema_comp.state, &output, &name);
                        let key = (scene, level_name);
                        if !hidden {
                            let (w, h, zoomed) = corners(&rgba, SIZE, &surfaces);
                            write_png(&folder.join(format!("{name}-cantos-x4.png")), (w, h), &zoomed);
                            pictures.insert(key, rgba);
                            continue;
                        }
                        let found = marks(&pictures[&key], &rgba, SIZE, &surfaces);
                        assert!(found.len() > 5, "{name}: the text hidden by the Tema without it");
                        let (found, left_out): (Vec<_>, Vec<_>) = found.into_iter().partition(|mark| {
                            let (x, y, w, h) = mark.bbox;
                            let middle = ((x + w / 2) as i32, (y + h / 2) as i32);
                            !disabled.iter().any(|(_, rect)| rect.contains(middle))
                        });
                        for m in &left_out {
                            let on = disabled.iter().find(|(_, rect)| {
                                rect.contains((
                                    (m.bbox.0 + m.bbox.2 / 2) as i32,
                                    (m.bbox.1 + m.bbox.3 / 2) as i32,
                                ))
                            });
                            skipped += &format!(
                                "{name} | {} | {:.2} | {:?} | {:?} | {}\n",
                                m.surface,
                                m.min,
                                m.colour,
                                m.bbox,
                                on.map_or("", |(what, _)| what.as_str())
                            );
                        }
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
                    koema_comp.state.quality = Level::High;
                    if opened.is_some() {
                        koema_comp.chord(&[KEY_ESC]);
                        // with something typed, the first Esc only empties the search
                        if scene == "menu-busca" {
                            koema_comp.chord(&[KEY_ESC]);
                        }
                        koema_comp.run_until(&mut shell, "the Painel closed", |k, s| {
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
    std::fs::write(folder.join("contraste-controles-desativados.txt"), skipped).unwrap();
}

/// A Tema with the same layout and glass as `css` and no tone for the Desfoque: its text and
/// symbols stay as they are. What a Tema without `-koema-blur-luminance`,
/// `-koema-blur-luminance-strength` and `-koema-blur-saturation` draws, the one of before they
/// existed.
pub(crate) fn without_tone(css: &str, symbol: &str) -> String {
    let lines = css.lines().filter(|line| {
        let line = line.trim_start();
        !(line.starts_with("-koema-blur-luminance") || line.starts_with("-koema-blur-saturation"))
    });
    lines.collect::<Vec<_>>().join("\n")
        + &format!(
            "\n.taskbar-start-button {{ -koema-start-symbol: url(\"{}/themes/{symbol}\"); }}\n",
            env!("CARGO_MANIFEST_DIR")
        )
}

/// The Ajustes rápidos opened from the Ilha's button, below it, in each Tema over each papel de
/// parede, at the high and the low quality level, with the Tema as it is and with no tone:
/// `<tema>-<papel>-ajustes-<nível>[-sem-tom]`.
#[test]
#[ignore]
fn pictures_of_the_ajustes_rapidos_with_and_without_the_tone() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-ajustes-tom");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"clock\", \"volume\", \"quick_settings\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    let themes = config.join("themes");
    std::fs::create_dir_all(&themes).unwrap();
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let sound =
        private_sound::Sound::start("runtime-fotos-ajustes-tom", &["saida"]).expect("a private sound server");
    sound.pactl(&["set-sink-volume", "saida", "35%"]);
    let seen = Seen::start("fotos-ajustes-tom");
    let mut koema_comp = KoemaComp::new();
    koema_comp.add_monitor("1", SIZE);
    let open = |k: &KoemaComp, s: &ShellSupervisor| k.panel_with_the_keyboard(s).is_some();
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    for (plumagem, image) in [
        ("plumagem-clara", "koema-plumagem-claro-3840x2160.png"),
        ("plumagem-escura", "koema-plumagem-escuro-3840x2160.png"),
    ] {
        for (tema, scheme, css, symbol) in TEMAS {
            choose_scheme(&config, scheme);
            std::fs::write(
                config.join("appearance.toml"),
                format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
            )
            .unwrap();
            koema_comp.state.load_config(&config);
            std::fs::write(themes.join("sem-tom.css"), without_tone(css, symbol)).unwrap();
            for toned in [true, false] {
                let shell_toml = if toned { "" } else { "theme = \"sem-tom.css\"\n" };
                std::fs::write(config.join("shell.toml"), with_scheme(scheme, shell_toml)).unwrap();
                drop(shell);
                shell = real_shell(&runtime_dir, None, None, Some(&seen));
                koema_comp.run_until(&mut shell, "the new shell's wallpaper", |k, s| {
                    k.wallpapers_over(s, &[SIZE])
                });
                koema_comp.idle(&mut shell);
                let button = koema_comp.run_until(&mut shell, "the Ilha's button", |_, _| {
                    let bar = island_window(&seen.screen(), "main", "headless-1");
                    bar.find("button", "Ajustes rápidos").cloned()
                });
                seen.click(&button);
                koema_comp.run_until(&mut shell, "the Painel", |k, s| k.panel_with_the_keyboard(s));
                koema_comp.idle(&mut shell);
                for (level, level_name) in LEVELS {
                    koema_comp.state.quality = level;
                    let suffix = if toned { "" } else { "-sem-tom" };
                    let name = format!("{tema}-{plumagem}-ajustes-{level_name}{suffix}");
                    koema_comp.picture(&mut shell, &mut camera, &name, open);
                }
                koema_comp.state.quality = Level::High;
                koema_comp.type_key(1); // Esc
                koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
            }
        }
    }
}

/// The Ajustes rápidos opening from the Ilha's button, 13 frames from 0 to 333 ms, in each Tema:
/// `ilha-abre-<tema>-<ms>.png`, the part of the screen the Painel grows in. The Painel is the
/// shell's own, with its text and its controls, drawn at its natural size and revealed by the
/// shape that grows from the Widget. The closing is the same way back, in 167 ms:
/// `ilha-fecha-<tema>-<ms>.png`.
#[test]
#[ignore]
fn pictures_of_the_ajustes_rapidos_opening_from_the_ilha() {
    const KEY_ESC: u32 = 1;
    let Some(folder) = std::env::var_os("KOEMA_PICTURES").map(std::path::PathBuf::from) else {
        return;
    };
    std::fs::create_dir_all(&folder).unwrap();
    let runtime_dir = runtime_dir("fotos-ilha-abre");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"clock\", \"volume\", \"quick_settings\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let sound =
        private_sound::Sound::start("runtime-fotos-ilha-abre", &["saida"]).expect("a private sound server");
    sound.pactl(&["set-sink-volume", "saida", "35%"]);
    let seen = Seen::start("fotos-ilha-abre");
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let mut screen = camera::Screen::new(&output);
    // the part of the screen the Painel grows in
    let part = Rectangle::<i32, Logical>::new((440, 0).into(), (600, 300).into());
    let save = |name: String, frame: &[u8]| {
        let image = crop(frame, SIZE.0, part);
        camera::save(
            &folder.join(format!("{name}.png")),
            (part.size.w, part.size.h),
            &image,
        );
    };
    for (tema, scheme, image) in [
        ("escuro", "dark", "koema-plumagem-claro-3840x2160.png"),
        ("claro", "light", "koema-plumagem-escuro-3840x2160.png"),
    ] {
        choose_scheme(&config, scheme);
        std::fs::write(
            config.join("appearance.toml"),
            format!("[wallpaper]\nimage = \"{}\"\n", wallpapers.join(image).display()),
        )
        .unwrap();
        koema_comp.state.load_config(&config);
        // a new shell, so the papel de parede of this Tema is the one behind
        drop(shell);
        shell = real_shell(&runtime_dir, None, None, Some(&seen));
        koema_comp.run_until(&mut shell, "the new shell's wallpaper", |k, s| {
            k.wallpapers_over(s, &[SIZE])
        });
        koema_comp.idle(&mut shell);
        let button = koema_comp.run_until(&mut shell, "the Ilha's button", |_, _| {
            let bar = island_window(&seen.screen(), "main", "headless-1");
            bar.find("button", "Ajustes rápidos").cloned()
        });
        let shown_at = Duration::from_secs(1000);
        koema_comp.state.clock = animation::Clock::Fixed(shown_at);
        screen.frame(&mut koema_comp.state, true);
        seen.click(&button);
        koema_comp.run_until(&mut shell, "the Painel's first buffer", |k, s| {
            k.origin_when_shown(s)?;
            k.panels(s).pop()
        });
        // nothing more from the shell until the frames are drawn: they show its first buffer
        for t in [0, 17, 33, 50, 67, 83, 100, 133, 167, 200, 250, 300, 333] {
            koema_comp.state.clock = animation::Clock::Fixed(shown_at + ms(t));
            let frame = screen.frame(&mut koema_comp.state, false);
            save(format!("ilha-abre-{tema}-{t:03}"), &frame);
        }
        // settled: let the shell go on, then close it with Esc and picture the way back
        koema_comp.state.clock = animation::Clock::Fixed(shown_at + ms(1000));
        koema_comp.idle(&mut shell);
        screen.frame(&mut koema_comp.state, false);
        let hidden_at = shown_at + ms(2000);
        koema_comp.state.clock = animation::Clock::Fixed(hidden_at);
        koema_comp.type_key(KEY_ESC);
        koema_comp.run_until(&mut shell, "Esc closes it", |k, s| k.no_panel(s, None));
        let mut last = Vec::new();
        for t in [0, 17, 33, 50, 83, 117, 150, 167] {
            koema_comp.state.clock = animation::Clock::Fixed(hidden_at + ms(t));
            last = screen.frame(&mut koema_comp.state, false);
            save(format!("ilha-fecha-{tema}-{t:03}"), &last);
        }
        koema_comp.state.clock = animation::Clock::Fixed(hidden_at + ms(400));
        let settled = screen.frame(&mut koema_comp.state, false);
        // the closing is recorded to its end: the last frame is the one where nothing of the
        // Painel is left, the same as long after it
        assert!(
            crop(&last, SIZE.0, part) == crop(&settled, SIZE.0, part),
            "ilha-fecha-{tema}: the last frame still has something of the Painel"
        );
        koema_comp.turn(&mut shell);
    }
}

/// The bar and the Ilha with the Desfoque turned down, as a person turns it: `blur_strength = 0` in
/// `shell.toml` (the glass stays, clear) and the alto contraste (the built-in Temas go opaque, with no
/// Desfoque), each with the tone and, for the first, with none:
/// `<tema>-<papel>-desfoque-<forca-0|alto-contraste>[-sem-tom]`.
#[test]
#[ignore]
fn pictures_of_the_bar_with_the_desfoque_turned_down() {
    let Some(mut camera) = Camera::new() else { return };
    let runtime_dir = runtime_dir("fotos-sem-desfoque");
    pin(&runtime_dir, &[]);
    let config = runtime_dir.join("config/koema");
    std::fs::remove_file(config.join("island.toml")).unwrap();
    let themes = config.join("themes");
    std::fs::create_dir_all(&themes).unwrap();
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let seen = Seen::start("fotos-sem-desfoque");
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    for (plumagem, image) in [
        ("plumagem-clara", "koema-plumagem-claro-3840x2160.png"),
        ("plumagem-escura", "koema-plumagem-escuro-3840x2160.png"),
    ] {
        for (tema, scheme, css, symbol) in TEMAS {
            std::fs::write(themes.join("sem-tom.css"), without_tone(css, symbol)).unwrap();
            for (how, accessibility, shell_toml, toned) in [
                ("forca-0", "", "blur_strength = 0\n", true),
                (
                    "forca-0",
                    "",
                    "theme = \"sem-tom.css\"\nblur_strength = 0\n",
                    false,
                ),
                (
                    "alto-contraste",
                    "\n[accessibility]\nhigh_contrast = true\n",
                    "",
                    true,
                ),
            ] {
                choose_scheme(&config, scheme);
                std::fs::write(
                    config.join("appearance.toml"),
                    format!(
                        "[wallpaper]\nimage = \"{}\"\n{accessibility}",
                        wallpapers.join(image).display()
                    ),
                )
                .unwrap();
                std::fs::write(config.join("shell.toml"), with_scheme(scheme, shell_toml)).unwrap();
                koema_comp.state.load_config(&config);
                drop(shell);
                shell = real_shell(&runtime_dir, None, None, Some(&seen));
                koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
                koema_comp.idle(&mut shell);
                let suffix = if toned { "" } else { "-sem-tom" };
                camera.take(
                    &mut koema_comp.state,
                    &output,
                    &format!("{tema}-{plumagem}-desfoque-{how}{suffix}"),
                );
            }
        }
    }
}
