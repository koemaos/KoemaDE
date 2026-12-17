//! What an icon from an image may be. There is no image decoder here (no crate for it): a PNG is
//! checked chunk by chunk (signature, every CRC, the size in the header) and rewritten with only the
//! chunks a picture needs, so text, color profiles and animation are gone; the pixels are not
//! decoded, whoever draws the icon does that. Any other format, SVG included, is not accepted: an SVG
//! can carry scripts and references to other files and addresses, and nothing here reads XML.

use crate::answer::{IconNote, MAX_ICON_BYTES, MAX_ICON_SIDE};

const SIGNATURE: [u8; 8] = *b"\x89PNG\r\n\x1a\n";

const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut n = 0;
    while n < 256 {
        let mut c = n as u32;
        let mut k = 0;
        while k < 8 {
            c = if c & 1 != 0 {
                0xedb8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
            k += 1;
        }
        table[n] = c;
        n += 1;
    }
    table
};

pub fn crc32(parts: &[&[u8]]) -> u32 {
    let mut c = !0u32;
    for byte in parts.iter().flat_map(|p| p.iter()) {
        c = CRC_TABLE[((c ^ *byte as u32) & 0xff) as usize] ^ (c >> 8);
    }
    !c
}

pub fn is_png(bytes: &[u8]) -> bool {
    bytes.starts_with(&SIGNATURE)
}

/// Looks like an SVG (or the XML that opens one).
pub fn looks_like_svg(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(1024)];
    let head = String::from_utf8_lossy(head).to_ascii_lowercase();
    head.contains("<svg")
        || head
            .trim_start_matches('\u{feff}')
            .trim_start()
            .starts_with("<?xml")
}

/// The PNG again with only IHDR, PLTE, tRNS, IDAT and IEND, or why it is not accepted.
pub fn clean_png(bytes: &[u8]) -> Result<Vec<u8>, IconNote> {
    if bytes.len() as u64 > MAX_ICON_BYTES {
        return Err(IconNote::TooBig);
    }
    if !is_png(bytes) {
        return Err(if looks_like_svg(bytes) {
            IconNote::Svg
        } else {
            IconNote::Unsupported
        });
    }
    let mut out = SIGNATURE.to_vec();
    let (mut pos, mut first, mut color, mut plte, mut idat) = (8usize, true, 0u8, false, false);
    while pos + 12 <= bytes.len() {
        let length = u32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap()) as usize;
        let end = pos
            .checked_add(12)
            .and_then(|n| n.checked_add(length))
            .filter(|end| *end <= bytes.len())
            .ok_or(IconNote::Damaged)?;
        let kind = &bytes[pos + 4..pos + 8];
        let data = &bytes[pos + 8..end - 4];
        let crc = u32::from_be_bytes(bytes[end - 4..end].try_into().unwrap());
        if crc != crc32(&[kind, data]) || (first && kind != b"IHDR") {
            return Err(IconNote::Damaged);
        }
        match kind {
            b"IHDR" => {
                if !first || length != 13 {
                    return Err(IconNote::Damaged);
                }
                let side = |i: usize| u32::from_be_bytes(data[i..i + 4].try_into().unwrap());
                let (width, height, depth) = (side(0), side(4), data[8]);
                color = data[9];
                if width == 0 || height == 0 {
                    return Err(IconNote::Damaged);
                }
                if width > MAX_ICON_SIDE || height > MAX_ICON_SIDE {
                    return Err(IconNote::TooBig);
                }
                let depth_ok = match color {
                    0 => [1, 2, 4, 8, 16].contains(&depth),
                    3 => [1, 2, 4, 8].contains(&depth),
                    2 | 4 | 6 => [8, 16].contains(&depth),
                    _ => false,
                };
                if !depth_ok || data[10] != 0 || data[11] != 0 || data[12] > 1 {
                    return Err(IconNote::Damaged);
                }
            }
            b"PLTE" => {
                if length == 0 || length > 768 || !length.is_multiple_of(3) {
                    return Err(IconNote::Damaged);
                }
                plte = true;
            }
            b"IDAT" => idat = true,
            b"tRNS" => {}
            b"IEND" => {
                if length != 0 || !idat || (color == 3 && !plte) {
                    return Err(IconNote::Damaged);
                }
                out.extend_from_slice(&bytes[pos..end]);
                return Ok(out);
            }
            // a critical chunk this does not know is not a picture it can vouch for
            k if k[0] & 0x20 == 0 => return Err(IconNote::Unsupported),
            _ => {
                pos = end;
                first = false;
                continue;
            }
        }
        first = false;
        out.extend_from_slice(&bytes[pos..end]);
        pos = end;
    }
    Err(IconNote::Damaged)
}
