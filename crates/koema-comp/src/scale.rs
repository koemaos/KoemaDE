//! Each monitor's scale: steps of 0.25 between 1 and 3, chosen by Koema Comp from what the monitor
//! says of itself unless the user chose one.

use smithay::utils::{Physical, Raw, Size};

pub const MIN: f64 = 1.0;
pub const MAX: f64 = 3.0;

/// Pixels per inch shown at scale 1.
// shortcut: one density for every monitor, a taste value; tell laptops (seen closer) from
// desktop monitors when the configuration of monitors exists
const DPI_AT_SCALE_1: f64 = 110.0;

/// Whether the user may choose `scale`: a step of 0.25 between 1 and 3.
pub fn is_valid(scale: f64) -> bool {
    // the same rule as the file's
    koema_config::koema_comp::is_valid_scale(scale)
}

/// The scale Koema Comp picks for a monitor that says it is `size` millimetres big and shows
/// `mode` pixels: about [`DPI_AT_SCALE_1`] pixels per inch per step of scale, to the nearest
/// valid scale. 1 when the size is missing or not believable.
pub fn automatic(size: Size<i32, Raw>, mode: Size<i32, Physical>) -> f64 {
    // under 20 cm wide is most likely an EDID that put its aspect ratio where the size goes
    // (16x9 or 16x10 cm), not a screen Koema Comp runs on
    let believable = size.w >= 200 && size.h >= 100 && mode.w > 0 && mode.h > 0;
    // and the size must have the shape of the picture (square pixels)
    let (wide, tall) = (size.w as f64 * mode.h as f64, mode.w as f64 * size.h as f64);
    if !believable || (wide - tall).abs() > 0.1 * wide {
        return 1.0;
    }
    let dpi = mode.w as f64 / (size.w as f64 / 25.4);
    ((dpi / DPI_AT_SCALE_1 * 4.0).round() / 4.0).clamp(MIN, MAX)
}
