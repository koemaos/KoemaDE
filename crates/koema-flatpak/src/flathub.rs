//! Flathub, as the Loja knows it: the address and the signing key are in the code, so that nothing
//! a catalogue, a file or the machine's configuration says can make another repository pass for it.
//!
//! The key is `flathub-key.base64` (2844 bytes of OpenPGP once decoded), the `GPGKey=` of
//! `https://dl.flathub.org/repo/flathub.flatpakrepo`; the same text is in the `flathub.flatpakrepo`
//! the `flatpak` package ships. Check it with
//! `base64 -d src/flathub-key.base64 | gpg --show-keys --with-fingerprint`: the primary key must be
//! `6E5C 05D9 79C7 6DAF 93C0 8135 4184 DD4D 907A 7CAE` ("Flathub Repo Signing Key", RSA 4096, made in
//! 2017, expires on 2027-06-14: the key will have to be renewed here before that day).

use glib::{Checksum, ChecksumType};

pub const NAME: &str = "flathub";
pub const URL: &str = "https://dl.flathub.org/repo/";
pub const TITLE: &str = "Flathub";
const KEY_TEXT: &str = include_str!("flathub-key.base64");
pub const FINGERPRINT: &str = "6E5C05D979C76DAF93C081354184DD4D907A7CAE";

/// The key, as bytes.
pub fn key() -> Vec<u8> {
    glib::base64_decode(&KEY_TEXT.split_whitespace().collect::<String>())
}

/// The fingerprints of the primary keys of an OpenPGP keyring (version 4 keys; any other kind of
/// key, or a keyring that does not parse to its end, gives `None`: it is not a keyring we know).
pub fn fingerprints(keyring: &[u8]) -> Option<Vec<String>> {
    let (mut at, mut found) = (0usize, Vec::new());
    while at < keyring.len() {
        let head = *keyring.get(at)?;
        if head & 0x80 == 0 {
            return None;
        }
        at += 1;
        let (tag, len) = if head & 0x40 != 0 {
            let first = *keyring.get(at)? as usize;
            at += 1;
            let len = match first {
                0..=191 => first,
                192..=223 => {
                    let second = *keyring.get(at)? as usize;
                    at += 1;
                    ((first - 192) << 8) + second + 192
                }
                255 => {
                    let n = u32::from_be_bytes(keyring.get(at..at + 4)?.try_into().ok()?) as usize;
                    at += 4;
                    n
                }
                _ => return None,
            };
            (head & 0x3f, len)
        } else {
            let width = match head & 3 {
                0 => 1,
                1 => 2,
                2 => 4,
                _ => return None,
            };
            let len = keyring.get(at..at + width)?.iter().fold(0usize, |n, b| (n << 8) | *b as usize);
            at += width;
            ((head >> 2) & 0x0f, len)
        };
        let body = keyring.get(at..at.checked_add(len)?)?;
        at += len;
        if tag == 6 {
            if body.first() != Some(&4) || len > 0xffff {
                return None;
            }
            let mut sum = Checksum::new(ChecksumType::Sha1)?;
            sum.update(&[0x99, (len >> 8) as u8, len as u8]);
            sum.update(body);
            found.push(sum.string()?.to_uppercase());
        }
    }
    Some(found)
}

/// Whether the keyring is exactly Flathub's key: one primary key, with this fingerprint.
pub fn is_flathub_key(keyring: &[u8]) -> bool {
    fingerprints(keyring).is_some_and(|f| f.len() == 1 && f[0] == FINGERPRINT)
}

/// Whether a remote is the real Flathub: its address, signatures checked, and its keyring.
pub fn is_real(url: &str, gpg_verify: bool, keyring: &[u8]) -> bool {
    url == URL && gpg_verify && is_flathub_key(keyring)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_in_the_code_is_the_one_whose_fingerprint_is_in_the_code() {
        let key = key();
        assert_eq!(key.len(), 2844);
        assert!(is_flathub_key(&key));
        assert!(!is_flathub_key(&key[..key.len() - 1]));
        assert!(!is_flathub_key(&[key.clone(), key].concat()));
        assert!(!is_flathub_key(b""));
    }
}
