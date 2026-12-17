//! "Imagem renderizada": rendered images compared with the reference images in
//! `tests/images/`. Regenerate a reference, after checking the change is intended, with
//! `KOEMA_UPDATE_REFERENCE=1 cargo test -p koema-comp --test <file>`.

use std::path::{Path, PathBuf};

/// Largest allowed difference in any channel of any pixel against a reference image.
/// See the manual ("Imagem renderizada") for why this value.
pub const TOLERANCE: u8 = 2;

pub fn max_channel_diff(a: &[u8], b: &[u8]) -> u8 {
    a.iter().zip(b).map(|(a, b)| a.abs_diff(*b)).max().unwrap_or(0)
}

fn reference_path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/images")
        .join(format!("{name}.png"))
}

pub fn write_png(path: &Path, (width, height): (u32, u32), rgba: &[u8]) {
    let file = std::fs::File::create(path).unwrap_or_else(|e| panic!("create {}: {e}", path.display()));
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(rgba).unwrap();
}

fn read_png(path: &Path, size: (u32, u32)) -> Vec<u8> {
    let file = std::fs::File::open(path).unwrap_or_else(|e| {
        panic!(
            "missing reference {}: {e}; generate it with KOEMA_UPDATE_REFERENCE=1",
            path.display()
        )
    });
    let mut reader = png::Decoder::new(std::io::BufReader::new(file))
        .read_info()
        .unwrap();
    let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut rgba).unwrap();
    assert_eq!(
        (info.width, info.height, info.color_type),
        (size.0, size.1, png::ColorType::Rgba)
    );
    rgba
}

/// Compares the RGBA image `actual` of `size` with the reference image `name` under
/// `TOLERANCE`, or rewrites the reference when `KOEMA_UPDATE_REFERENCE` is set. On mismatch
/// the actual image is written next to the test binaries, never beside the reference.
pub fn assert_matches_reference(name: &str, size: (u32, u32), actual: &[u8]) {
    let path = reference_path(name);
    if std::env::var_os("KOEMA_UPDATE_REFERENCE").is_some() {
        write_png(&path, size, actual);
        eprintln!("rewrote {}", path.display());
        return;
    }
    let reference = read_png(&path, size);
    let diff = max_channel_diff(&reference, actual);
    eprintln!("{name}: max channel difference against the reference = {diff}");
    if diff > TOLERANCE {
        let out = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.actual.png"));
        write_png(&out, size, actual);
        panic!(
            "{name}: max channel difference {diff} > tolerance {TOLERANCE}; actual image at {}",
            out.display()
        );
    }
}
