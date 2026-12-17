//! The thumbnail of the wallpaper in force on the Aparência page: what it says for each wallpaper
//! (the Plumagem, an image of the user's, the colour alone, a file that is gone or is no image),
//! and, not compared, its pictures in both Temas.
use super::*;

use std::io::BufWriter;

/// A PNG of `width` x `height` pixels, a gradient, at `file`.
pub(super) fn write_png(file: &Path, width: u32, height: u32) {
    let mut encoder = png::Encoder::new(BufWriter::new(std::fs::File::create(file).unwrap()), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    let row = |y: u32| -> Vec<u8> {
        (0..width)
            .flat_map(|x| [(x * 255 / width) as u8, (y * 255 / height) as u8, 160])
            .collect()
    };
    let mut stream = writer.stream_writer().unwrap();
    for y in 0..height {
        std::io::Write::write_all(&mut stream, &row(y)).unwrap();
    }
    stream.finish().unwrap();
}

fn thumbs<'a>(page: &'a seen::Screen) -> Vec<&'a str> {
    page.names("image")
        .into_iter()
        .filter(|name| name.starts_with("Miniatura do fundo"))
        .collect()
}

#[test]
fn the_aparencia_page_shows_the_wallpaper_in_force_and_says_what_it_is() {
    let (mut koema_comp, mut painel, config, seen) = open_sized("n233-fundo", (1280, 800), |_| {});
    koema_comp.search(&mut painel, &seen, "aparencia");
    let now = |koema_comp: &mut KoemaComp, painel: &mut Painel, name: &str| {
        let name = name.to_owned();
        koema_comp.until(painel, &seen, &name.clone(), move |page| thumbs(page) == [name.as_str()])
    };
    now(&mut koema_comp, &mut painel, "Miniatura do fundo: Plumagem do Koema");

    // an image of the user's, big: read scaled down, off the window's loop
    write_png(&config.join("fundo.png"), 6000, 4000);
    std::fs::write(config.join("appearance.toml"), "[wallpaper]\nimage = \"fundo.png\"\n").unwrap();
    now(&mut koema_comp, &mut painel, "Miniatura do fundo: fundo.png");

    // a file that is gone, and one that is no image: the frame, said so, and the page goes on
    std::fs::write(config.join("appearance.toml"), "[wallpaper]\nimage = \"sumiu.png\"\n").unwrap();
    now(&mut koema_comp, &mut painel, "Miniatura do fundo: sumiu.png (a imagem não abre)");
    std::fs::write(config.join("texto.png"), "not an image").unwrap();
    std::fs::write(config.join("appearance.toml"), "[wallpaper]\nimage = \"texto.png\"\n").unwrap();
    now(&mut koema_comp, &mut painel, "Miniatura do fundo: texto.png (a imagem não abre)");

    // the colour alone
    std::fs::write(config.join("appearance.toml"), "[wallpaper]\nimage = \"\"\n").unwrap();
    now(&mut koema_comp, &mut painel, "Miniatura do fundo: Só a cor");
    assert_eq!(painel.ended, None);
}

/// Not compared: the Aparência page with each wallpaper in both Temas, in the window the Painel
/// opens with on a 1280x800 monitor. Run with the folder for the PNGs in `KOEMA_PICTURES`:
///
/// `KOEMA_PICTURES=<folder> cargo test -p koema-painel --test with_koema_comp pictures_of_the_wallpaper_thumbnail -- --ignored`
#[test]
#[ignore]
fn pictures_of_the_wallpaper_thumbnail() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let (mut koema_comp, mut painel, config, seen) = open_sized("n233-fundo-fotos", (1280, 800), |_| {});
    write_png(&config.join("foto-grande.png"), 6000, 4000);
    std::fs::write(config.join("texto.png"), "not an image").unwrap();
    koema_comp.search(&mut painel, &seen, "aparencia");
    let states = [
        ("fabrica", ""),
        ("imagem-do-usuario", "[wallpaper]\nimage = \"foto-grande.png\"\n"),
        ("so-a-cor", "[wallpaper]\nimage = \"\"\ncolor = \"#3a7bd5\"\n"),
        ("arquivo-sumiu", "[wallpaper]\nimage = \"sumiu.png\"\n"),
        ("arquivo-nao-abre", "[wallpaper]\nimage = \"texto.png\"\n"),
    ];
    for (look, accessibility, shell) in &LOOKS[..2] {
        std::fs::write(config.join("shell.toml"), shell).unwrap();
        for (state, wallpaper) in states {
            std::fs::write(config.join("appearance.toml"), format!("{accessibility}{wallpaper}")).unwrap();
            koema_comp.wait(&mut painel, Duration::from_secs(3));
            let output = koema_comp.outputs[0].clone();
            camera.take(&mut koema_comp.state, &output, &format!("{state}-{look}"));
        }
    }
    assert_eq!(painel.ended, None);
}
