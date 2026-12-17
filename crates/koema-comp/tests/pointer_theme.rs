//! The drawn pointer takes its shapes from the system's cursor theme ("imagem renderizada").
//! A file of its own: the theme is found through environment variables, which only a test
//! binary with a single test may set.

mod common;

use koema_comp::render::BackgroundEffects;
use smithay::input::pointer::CursorIcon;

use common::*;

const GREEN: [u8; 4] = [0, 255, 0, 255];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const YELLOW: [u8; 4] = [255, 255, 0, 255];

/// An Xcursor file of square single-colour images: (nominal size, side, hotspot, colour as
/// RGBA).
fn xcursor(images: &[(u32, u32, u32, [u8; 4])]) -> Vec<u8> {
    let le = |n: u32| n.to_le_bytes();
    let mut file = [*b"Xcur", le(16), le(0x1_0000), le(images.len() as u32)].concat();
    let mut position = 16 + 12 * images.len() as u32;
    for &(size, side, _, _) in images {
        file.extend([le(0xfffd_0002), le(size), le(position)].concat());
        position += 36 + 4 * side * side;
    }
    for &(size, side, hot, [r, g, b, a]) in images {
        let header = [36, 0xfffd_0002, size, 1, side, side, hot, hot, 0];
        file.extend(header.into_iter().flat_map(le));
        // pixels are ARGB numbers, little-endian: [B, G, R, A] in memory
        file.extend([b, g, r, a].repeat((side * side) as usize));
    }
    file
}

/// RGBA of pixel (x, y) of a rendered image.
fn px(image: &[u8], x: i32, y: i32) -> [u8; 4] {
    let i = ((y * OUTPUT_SIZE.0 + x) * 4) as usize;
    image[i..i + 4].try_into().unwrap()
}

#[test]
fn named_shapes_come_from_the_system_theme_and_the_built_in_arrow_stands_in_without_one() {
    // a theme whose default pointer (under its legacy name) is red and 6x6 at size 24 with
    // its hotspot at (2, 2), and yellow at size 48; its text pointer is blue with the hotspot
    // at (0, 0)
    let icons = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("pointer-theme");
    let cursors = icons.join("koema-test/cursors");
    std::fs::create_dir_all(&cursors).unwrap();
    std::fs::write(
        cursors.join("left_ptr"),
        xcursor(&[(48, 12, 4, YELLOW), (24, 6, 2, RED)]),
    )
    .unwrap();
    std::fs::write(cursors.join("xterm"), xcursor(&[(24, 6, 0, BLUE)])).unwrap();
    // SAFETY: this binary's only test, so no other thread reads the environment
    unsafe {
        std::env::set_var("XCURSOR_PATH", &icons);
        std::env::set_var("XCURSOR_THEME", "koema-test");
        std::env::set_var("XCURSOR_SIZE", "24");
    }

    let mut renderer = software_renderer();
    let mut koema_comp = Headless::new();
    let mut app = koema_comp.open_app(400, 300);
    koema_comp.place(&app, 100, 100);
    let green = |_, _| [0, 255, 0, 255];
    let buffer = app.client.painted_buffer(&app.shm, 400, 300, Some(green));
    app.surface.attach(Some(&buffer), 0, 0);
    app.surface.commit();
    koema_comp.roundtrip(&mut app.client);
    koema_comp.motion(200.0, 200.0);
    koema_comp.state.cursor.draw_system_theme();
    let mut render =
        |koema_comp: &mut Headless| render(koema_comp, &mut BackgroundEffects::default(), &mut renderer);

    let image = render(&mut koema_comp);
    assert_eq!([px(&image, 198, 198), px(&image, 203, 203)], [RED; 2], "default");
    assert_eq!([px(&image, 197, 197), px(&image, 204, 204)], [GREEN; 2]);

    koema_comp.state.impose_cursor(Some(CursorIcon::Text));
    let image = render(&mut koema_comp);
    assert_eq!([px(&image, 200, 200), px(&image, 205, 205)], [BLUE; 2], "text");
    assert_eq!([px(&image, 199, 199), px(&image, 206, 206)], [GREEN; 2]);

    koema_comp.state.impose_cursor(Some(CursorIcon::Wait));
    let image = render(&mut koema_comp);
    assert_eq!(px(&image, 198, 198), RED, "a shape the theme lacks: its default");

    koema_comp.state.impose_cursor(None);
    koema_comp.state.cursor.draw(Some("koema-no-such-theme"), 24);
    let image = render(&mut koema_comp);
    let white = px(&image, 201, 201);
    assert!(
        white.iter().all(|&c| c > 240),
        "no theme: the built-in arrow's white edge, {white:?}"
    );
    assert_eq!(px(&image, 203, 209), [0, 0, 0, 255]);

    // on a monitor at scale 2 the pointer at (200, 200) is at (400, 400) in its pixels, and
    // takes the theme's size 48 image, pixel for pixel: 12x12 around its hotspot (4, 4)
    let output = koema_comp.output.clone();
    koema_comp.state.set_output_scale(&output, 2.0);
    koema_comp.state.cursor.draw_system_theme();
    let image = render(&mut koema_comp);
    assert_eq!(
        [px(&image, 396, 396), px(&image, 407, 407)],
        [YELLOW; 2],
        "at scale 2"
    );
    assert_eq!([px(&image, 395, 395), px(&image, 408, 408)], [GREEN; 2]);

    // a shape the theme has at size 24 only is stretched to the same size, not halved
    koema_comp.state.impose_cursor(Some(CursorIcon::Text));
    let image = render(&mut koema_comp);
    assert_eq!(
        [px(&image, 400, 400), px(&image, 411, 411)],
        [BLUE; 2],
        "text at scale 2"
    );
    assert_eq!([px(&image, 399, 399), px(&image, 412, 412)], [GREEN; 2]);
}
