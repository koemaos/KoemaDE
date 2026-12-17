//! What the reader says on its standard output, and the limits both sides hold it to. The library
//! checks the answer again: it comes from a process that has just parsed a hostile file.

use serde::{Deserialize, Serialize};

/// Inodes the squashfs may claim. Backhand builds the whole tree in memory.
pub const MAX_INODES: u32 = 300_000;
/// Components of any path in the image.
pub const MAX_DEPTH: usize = 64;
/// Symbolic links followed to reach one file; none may leave the image root.
pub const MAX_SYMLINK_HOPS: u32 = 8;
/// Bytes of the `.desktop` file, as the image declares and as actually read.
pub const MAX_DESKTOP_BYTES: u64 = 64 * 1024;
/// Bytes of an icon file.
pub const MAX_ICON_BYTES: u64 = 2 * 1024 * 1024;
/// Width and height of a raster icon.
pub const MAX_ICON_SIDE: u32 = 1024;
/// Everything decompressed from the image, over all the reads.
pub const MAX_TOTAL_READ: u64 = 8 * 1024 * 1024;
/// Compressed bytes of the inode and directory tables, which backhand decompresses whole.
pub const MAX_METADATA_BYTES: u64 = 32 * 1024 * 1024;
/// Sections of the ELF the reader walks to find `.upd_info`.
pub const MAX_ELF_SECTIONS: usize = 4096;
/// Bytes of the section name table.
pub const MAX_SECTION_NAMES: u64 = 64 * 1024;
/// Bytes of the update information (the section is 1024 bytes, padded with zeros).
pub const MAX_UPDATE_INFO: usize = 1024;
/// Bytes the library accepts from the reader: the icon in base64 plus the texts.
pub const MAX_ANSWER_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_NAME_CHARS: usize = 100;
pub const MAX_COMMENT_CHARS: usize = 300;
pub const MAX_VERSION_CHARS: usize = 64;
pub const MAX_CLASS_CHARS: usize = 64;
pub const MAX_CATEGORIES: usize = 8;

/// Why the reader gave up on the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    NotAppImage,
    Type1,
    DwarFs,
    NoSquashfs,
    UnknownCompression,
    Damaged,
    TooBig,
    NoDesktop,
    Io,
}

/// Why an app has the generic icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IconNote {
    Missing,
    Svg,
    Unsupported,
    Damaged,
    TooBig,
}

/// What the file says about itself. Every text is already cleaned (see `desktop::clean_text`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reading {
    pub name: String,
    pub comment: Option<String>,
    pub categories: Vec<String>,
    pub terminal: bool,
    pub version: Option<String>,
    pub wm_class: Option<String>,
    /// A PNG that went through `icon::clean_png`, in base64.
    pub icon: Option<String>,
    pub icon_note: Option<IconNote>,
    /// The `.upd_info` section: `gh-releases-zsync|...`, `gl-releases-zsync|...` or `zsync|...`.
    pub update_info: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Read(Reading),
    Refused(Reason),
}
