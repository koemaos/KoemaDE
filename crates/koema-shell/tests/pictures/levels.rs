//! The three Níveis de qualidade side by side, in the real shell: the Ilha and the Ajustes rápidos
//! open under it in each built-in Tema, over four papéis de parede: the two Plumagens, a photograph
//! with film grain and a floor of 16 px squares. What each level draws differs by how much the
//! papel de parede has to blur, so the pictures say little over a smooth one: the table
//! `niveis.txt` (`KOEMA_PICTURES`) counts, for each pair of levels, the pixels of the Painel and of
//! the Ilha that differ, in the middle of the glass and in the band along its edge where what is
//! behind bends (above the low level only).
//!
//! Pictures are `niveis-<fundo>-<tema>-<alto|medio|baixo>.png`. The squares are the one papel de
//! parede that every level must draw differently: that is asserted (some pixel of the Painel is not
//! the same), so a level that does not reach the drawing fails the test. How much it differs is the
//! table's to say: the Temas' acrylic tint and tone leave little of what is behind.

use super::*;
use crate::camera::Camera;
use koema_config::koema_comp::Level;

const SIZE: (i32, i32) = (1280, 720);
/// The width of the band along the edge where the glass bends: the 12 px of `Glass::default`, which
/// the built-in Temas leave as it is.
const BAND: i32 = 12;
/// A channel difference below this is not seen.
const SEEN: u8 = 8;

const LEVELS: [(Level, &str); 3] = [
    (Level::High, "alto"),
    (Level::Medium, "medio"),
    (Level::Low, "baixo"),
];

/// How many pixels of `part` differ between `a` and `b` (RGBA, a whole monitor each) by more than
/// [`SEEN`] in some channel, how many are compared, and the largest difference, for the pixels
/// whose distance in from the edge of `part` `within` accepts.
fn differ(
    a: &[u8],
    b: &[u8],
    part: Rectangle<i32, Logical>,
    within: impl Fn(i32) -> bool,
) -> (usize, usize, u8) {
    let (mut seen, mut all, mut most) = (0, 0, 0);
    for y in part.loc.y..part.loc.y + part.size.h {
        for x in part.loc.x..part.loc.x + part.size.w {
            let inward = (x - part.loc.x)
                .min(part.loc.x + part.size.w - 1 - x)
                .min(y - part.loc.y)
                .min(part.loc.y + part.size.h - 1 - y);
            if !within(inward) {
                continue;
            }
            let i = ((y * SIZE.0 + x) * 4) as usize;
            let diff = (0..3).map(|c| a[i + c].abs_diff(b[i + c])).max().unwrap();
            all += 1;
            seen += usize::from(diff > SEEN);
            most = most.max(diff);
        }
    }
    (seen, all, most)
}

/// 16 px squares, black and white, as RGB.
fn squares() -> Vec<u8> {
    (0..SIZE.1)
        .flat_map(|y| (0..SIZE.0).map(move |x| if (x / 16 + y / 16) % 2 == 0 { 255 } else { 0 }))
        .flat_map(|v| [v, v, v])
        .collect()
}

#[test]
#[ignore]
fn pictures_of_the_levels_over_four_papeis_de_parede() {
    const KEY_ESC: u32 = 1;
    let Some(mut camera) = Camera::new() else { return };
    let folder = std::path::PathBuf::from(std::env::var_os("KOEMA_PICTURES").unwrap());
    let runtime_dir = runtime_dir("fotos-niveis");
    pin(&runtime_dir, &[]);
    island(
        &runtime_dir,
        "[[bar]]\nname = \"main\"\ncenter = [\"workspaces\", \"clock\", \"volume\", \"quick_settings\"]\n",
    );
    let config = runtime_dir.join("config/koema");
    let wallpapers = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wallpapers");
    let (colourful_path, squares_path) = (
        runtime_dir.join("colorido.png"),
        runtime_dir.join("quadrados.png"),
    );
    super::glass::write_png(&colourful_path, SIZE, &super::glass::colourful(SIZE));
    super::glass::write_png(&squares_path, SIZE, &squares());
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
        ("quadrados", squares_path),
    ];
    let sound =
        private_sound::Sound::start("runtime-fotos-niveis", &["saida"]).expect("a private sound server");
    sound.pactl(&["set-sink-volume", "saida", "35%"]);
    let seen = Seen::start("fotos-niveis");
    let mut koema_comp = KoemaComp::new();
    let output = koema_comp.add_monitor("1", SIZE);
    let mut shell = real_shell(&runtime_dir, None, None, Some(&seen));
    koema_comp.run_until(&mut shell, "the wallpaper", |k, s| k.wallpapers_over(s, &[SIZE]));
    let mut table = String::from(
        "fundo | tema | par | superfície | região | px que diferem | de | maior diferença (de 255)\n",
    );
    for (background, image) in &backgrounds {
        for (tema, scheme, ..) in super::glass::TEMAS {
            choose_scheme(&config, scheme);
            std::fs::write(
                config.join("appearance.toml"),
                format!("[wallpaper]\nimage = \"{}\"\n", image.display()),
            )
            .unwrap();
            koema_comp.state.load_config(&config);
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
            let ilha = koema_comp.run_until(&mut shell, "the bar", |k, s| k.islands(s, 1))[0][0].geometry;
            let painel = koema_comp
                .run_until(&mut shell, "the Painel's place", |k, s| {
                    k.panel_with_the_keyboard(s)
                })
                .geometry;
            let pictures: Vec<Vec<u8>> = LEVELS
                .iter()
                .map(|(level, name)| {
                    koema_comp.state.quality = *level;
                    camera.take(
                        &mut koema_comp.state,
                        &output,
                        &format!("niveis-{background}-{tema}-{name}"),
                    )
                })
                .collect();
            koema_comp.state.quality = Level::High;
            for (pair, (a, b)) in [
                ("alto-medio", (0, 1)),
                ("medio-baixo", (1, 2)),
                ("alto-baixo", (0, 2)),
            ] {
                for (surface, part) in [("Painel", painel), ("Ilha", ilha)] {
                    for region in ["meio", "borda"] {
                        // how far in from the edge: the middle of the glass, or the band where it bends
                        let within = |inward: i32| match region {
                            "meio" => inward >= BAND + 2,
                            _ => (1..BAND).contains(&inward),
                        };
                        let (seen_px, all, most) = differ(&pictures[a], &pictures[b], part, within);
                        table += &format!(
                            "{background} | {tema} | {pair} | {surface} | {region} | {seen_px} | {all} | {most}\n"
                        );
                        // over the squares every pair of levels draws something different in the
                        // middle of the Painel, however little the Tema's tint lets through
                        if *background == "quadrados" && surface == "Painel" && region == "meio" {
                            assert!(
                                most > 0,
                                "{background} {tema} {pair}: the levels draw the same, so the level does not reach the drawing"
                            );
                        }
                    }
                }
            }
            koema_comp.type_key(KEY_ESC);
            koema_comp.run_until(&mut shell, "the Painel closed", |k, s| k.no_panel(s, None));
        }
    }
    eprintln!("{table}");
    std::fs::write(folder.join("niveis.txt"), table).unwrap();
}
