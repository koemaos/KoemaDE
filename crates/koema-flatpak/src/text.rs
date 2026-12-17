//! Text that came from outside, made fit to be shown: one line, no control characters, none that
//! draws nothing or turns the text around, cut at a size.

/// A character that draws nothing or turns the text around (zero-width spaces and joiners, the marks
/// and overrides of the direction, the byte-order mark).
fn invisible(c: char) -> bool {
    matches!(c as u32, 0x00AD | 0x034F | 0x061C | 0x115F | 0x1160 | 0x180E | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x2064 | 0x2066..=0x206F | 0x3164 | 0xFEFF | 0xFFA0)
}

pub fn plain(text: &str, max: usize) -> String {
    // what draws nothing goes first, so that the blanks around it collapse with the others
    let shown: String = text.chars().filter(|&c| c.is_whitespace() || !(c.is_control() || invisible(c))).collect();
    let mut line = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > max {
        line = line.chars().take(max.saturating_sub(1)).collect::<String>().trim_end().to_owned() + "…";
    }
    line
}
