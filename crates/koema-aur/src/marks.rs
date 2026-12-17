//! Characters that make a text lie, and the visible marks the interface shows in their place.
//! A recipe or a build log is shown only through `visible`: a bidi override cannot reorder what the
//! person reads, a `\r` cannot rewrite a line that was already printed, and an escape sequence cannot
//! paint over the screen.

/// What a character does to a reader. `Control` is any other C0 or C1 control character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trick {
    /// Changes the direction of the text (Trojan Source).
    Direction,
    /// Takes no room or looks blank: zero-width, soft hyphen, word joiner, fillers, BOM.
    Invisible,
    CarriageReturn,
    Nul,
    Escape,
    Control,
}

/// `\n` and `\t` are ordinary; everything else that is not printable text is a trick.
pub fn trick(c: char) -> Option<Trick> {
    Some(match c {
        '\n' | '\t' => return None,
        '\r' => Trick::CarriageReturn,
        '\0' => Trick::Nul,
        '\x1b' => Trick::Escape,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' => Trick::Direction,
        '\u{00AD}' | '\u{034F}' | '\u{115F}' | '\u{1160}' | '\u{180E}' | '\u{200B}'..='\u{200D}'
        | '\u{2028}' | '\u{2029}' | '\u{2060}'..='\u{2064}' | '\u{206A}'..='\u{206F}' | '\u{3164}' | '\u{FEFF}' | '\u{FFA0}' => Trick::Invisible,
        c if c.is_control() => Trick::Control,
        _ => return None,
    })
}

/// The text with every trick replaced by a mark that can be seen: `␍` for `\r`, `␀` for NUL, `␛`
/// for ESC and `⟨U+202E⟩` for the others.
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match trick(c) {
            None => out.push(c),
            Some(Trick::CarriageReturn) => out.push('␍'),
            Some(Trick::Nul) => out.push('␀'),
            Some(Trick::Escape) => out.push('␛'),
            Some(_) => out.push_str(&format!("⟨U+{:04X}⟩", c as u32)),
        }
    }
    out
}

/// `visible` for bytes that may not be UTF-8: a byte that is not text shows as `⟨0xFF⟩`.
pub fn visible_bytes(bytes: &[u8]) -> String {
    let mut out = String::new();
    for chunk in bytes.utf8_chunks() {
        out.push_str(&visible(chunk.valid()));
        for b in chunk.invalid() {
            out.push_str(&format!("⟨0x{b:02X}⟩"));
        }
    }
    out
}
