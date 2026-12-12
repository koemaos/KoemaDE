//! The papel de parede: which image is in force after each read of `appearance.toml`, with a
//! simulated decoder standing for GTK's: the files it opens, in the order asked.

use std::{
    cell::RefCell,
    path::{Path, PathBuf},
};

use gtk4::{gdk, glib, prelude::*};
use koema_config::appearance::{ColorScheme, Mode, Wallpaper};
use koema_shell::wallpaper::{InForce, Source, plumagem};

const DIR: &str = "/home/eu/.config/koema";
const DARK: ColorScheme = ColorScheme::Dark;

fn chosen(image: &str) -> Wallpaper {
    Wallpaper {
        image: Some(image.into()),
        ..Wallpaper::default()
    }
}

fn file(name: &str) -> Source {
    Source::File(PathBuf::from(DIR).join(name))
}

/// Opens every file but those named `broken*`, as the file's name, and the Plumagem as
/// `plumagem-dark` or `plumagem-light`; records what it opened.
#[derive(Default)]
struct Decoder(RefCell<Vec<Source>>);

impl Decoder {
    fn decode(&self) -> impl FnOnce(&Source) -> Result<String, String> + '_ {
        |source| {
            self.0.borrow_mut().push(source.clone());
            let name = match source {
                Source::File(path) => path.file_name().unwrap().to_string_lossy().into_owned(),
                Source::Plumagem(scheme) => format!("plumagem-{scheme:?}").to_lowercase(),
            };
            if name.starts_with("broken") {
                Err("formato desconhecido".into())
            } else {
                Ok(name)
            }
        }
    }

    fn opened(&self) -> Vec<Source> {
        self.0.take()
    }
}

/// Decided by the user on 2026-11-26: the Plumagem is the default papel de parede.
#[test]
fn without_an_image_key_the_plumagem_of_the_scheme_in_force_is_shown_and_follows_light_and_dark() {
    let (mut wallpaper, decoder) = (InForce::default(), Decoder::default());
    let default = Wallpaper::default();
    assert_eq!(
        wallpaper.follow(Path::new(DIR), &default, DARK, decoder.decode()),
        Ok(())
    );
    assert_eq!(wallpaper.image(), Some(&"plumagem-dark".to_owned()));
    assert_eq!(decoder.opened(), [Source::Plumagem(DARK)]);
    // read again with nothing changed: not opened again
    let _ = wallpaper.follow(Path::new(DIR), &default, DARK, decoder.decode());
    assert_eq!(decoder.opened(), []);

    let light = ColorScheme::Light;
    assert_eq!(
        wallpaper.follow(Path::new(DIR), &default, light, decoder.decode()),
        Ok(())
    );
    assert_eq!(wallpaper.image(), Some(&"plumagem-light".to_owned()));
    assert_eq!(
        decoder.opened(),
        [Source::Plumagem(light)],
        "only the one in force"
    );

    // an image chosen that does not open leaves the Plumagem, as any image before
    assert!(
        wallpaper
            .follow(Path::new(DIR), &chosen("broken.jpg"), light, decoder.decode())
            .is_err()
    );
    assert_eq!(wallpaper.image(), Some(&"plumagem-light".to_owned()));
}

#[test]
fn an_empty_image_is_the_colour_alone() {
    let (mut wallpaper, decoder) = (InForce::default(), Decoder::default());
    let _ = wallpaper.follow(Path::new(DIR), &Wallpaper::default(), DARK, decoder.decode());
    decoder.opened();
    assert_eq!(
        wallpaper.follow(Path::new(DIR), &chosen(""), DARK, decoder.decode()),
        Ok(())
    );
    assert_eq!(wallpaper.image(), None);
    assert_eq!(decoder.opened(), []);
}

#[test]
fn an_image_chosen_wins_over_the_plumagem_in_light_and_in_dark() {
    let (mut wallpaper, decoder) = (InForce::default(), Decoder::default());
    let _ = wallpaper.follow(Path::new(DIR), &chosen("praia.jpg"), DARK, decoder.decode());
    let _ = wallpaper.follow(
        Path::new(DIR),
        &chosen("praia.jpg"),
        ColorScheme::Light,
        decoder.decode(),
    );
    assert_eq!(decoder.opened(), [file("praia.jpg")], "opened once");
    assert_eq!(wallpaper.image(), Some(&"praia.jpg".to_owned()));
}

#[test]
fn a_relative_image_is_in_the_configuration_folder_and_an_absolute_one_where_it_says() {
    let (mut wallpaper, decoder) = (InForce::default(), Decoder::default());
    assert_eq!(
        wallpaper.follow(Path::new(DIR), &chosen("praia.jpg"), DARK, decoder.decode()),
        Ok(())
    );
    assert_eq!(wallpaper.image(), Some(&"praia.jpg".to_owned()));
    assert_eq!(decoder.opened(), [file("praia.jpg")]);

    let absolute = chosen("/usr/share/backgrounds/serra.png");
    assert_eq!(
        wallpaper.follow(Path::new(DIR), &absolute, DARK, decoder.decode()),
        Ok(())
    );
    assert_eq!(wallpaper.image(), Some(&"serra.png".to_owned()));
    assert_eq!(
        decoder.opened(),
        [Source::File("/usr/share/backgrounds/serra.png".into())]
    );
}

#[test]
fn the_same_image_is_not_opened_again_when_something_else_is_saved() {
    let (mut wallpaper, decoder) = (InForce::default(), Decoder::default());
    let _ = wallpaper.follow(Path::new(DIR), &chosen("praia.jpg"), DARK, decoder.decode());
    decoder.opened();
    let other_mode = Wallpaper {
        mode: Mode::Center,
        ..chosen("praia.jpg")
    };
    assert_eq!(
        wallpaper.follow(Path::new(DIR), &other_mode, DARK, decoder.decode()),
        Ok(())
    );
    assert_eq!(decoder.opened(), []);
    assert_eq!(wallpaper.image(), Some(&"praia.jpg".to_owned()));
}

#[test]
fn an_image_that_does_not_open_leaves_the_one_before_and_its_error_stands_until_it_opens() {
    let (mut wallpaper, decoder) = (InForce::default(), Decoder::default());
    let _ = wallpaper.follow(Path::new(DIR), &chosen("praia.jpg"), DARK, decoder.decode());

    let error = wallpaper
        .follow(Path::new(DIR), &chosen("broken.jpg"), DARK, decoder.decode())
        .unwrap_err();
    assert_eq!(
        wallpaper.image(),
        Some(&"praia.jpg".to_owned()),
        "the one before stays"
    );
    assert_eq!(
        error.file,
        PathBuf::from(DIR).join("appearance.toml"),
        "the file to fix"
    );
    assert_eq!(
        error.reason,
        "papel de parede: a imagem /home/eu/.config/koema/broken.jpg não abre: formato desconhecido"
    );
    // read again (another key saved, say): tried again, and still an error
    decoder.opened();
    assert_eq!(
        wallpaper.follow(Path::new(DIR), &chosen("broken.jpg"), DARK, decoder.decode()),
        Err(error)
    );
    assert_eq!(decoder.opened(), [file("broken.jpg")]);

    assert_eq!(
        wallpaper.follow(Path::new(DIR), &chosen(""), DARK, decoder.decode()),
        Ok(())
    );
    assert_eq!(wallpaper.image(), None, "the colour alone");
}

/// The colour, not the Plumagem, behind an image chosen that does not open.
#[test]
fn at_startup_an_image_that_does_not_open_leaves_the_colour() {
    let (mut wallpaper, decoder) = (InForce::default(), Decoder::default());
    assert!(
        wallpaper
            .follow(Path::new(DIR), &chosen("broken.png"), DARK, decoder.decode())
            .is_err()
    );
    assert_eq!(wallpaper.image(), None);
}

/// The PNGs the shell carries open in GTK's own decoder, at their full size. Also prints how long
/// each takes: the shell spends it on GTK's thread at its start and at each light/dark change.
#[test]
fn the_built_in_plumagem_opens_in_light_and_in_dark() {
    let brightness = [ColorScheme::Dark, ColorScheme::Light].map(|scheme| {
        let started = std::time::Instant::now();
        let texture = gdk::Texture::from_bytes(&glib::Bytes::from_static(plumagem(scheme))).unwrap();
        eprintln!("Plumagem {scheme:?}: decoded in {:?}", started.elapsed());
        assert_eq!((texture.width(), texture.height()), (3840, 2160));
        let started = std::time::Instant::now();
        let mut pixels = vec![0; 3840 * 2160 * 4];
        texture.download(&mut pixels, 3840 * 4);
        eprintln!("Plumagem {scheme:?}: downloaded in {:?}", started.elapsed());
        pixels.iter().map(|&byte| byte as u64).sum::<u64>() / pixels.len() as u64
    });
    assert!(
        brightness[0] < brightness[1],
        "the escuro is darker than the claro: {brightness:?}"
    );
}
