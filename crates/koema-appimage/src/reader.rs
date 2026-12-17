//! Reading an AppImage of type 2 without running it: the ELF header gives where the squashfs starts
//! (the end of the section header table, as the runtime itself counts it), backhand reads the
//! root `.desktop`, the icon and the `.upd_info` section. Every number the file gives is checked
//! against the file's real size and the limits in `answer` before it is used. This runs only inside
//! the `koema-appimage-leitor` program, in the sandbox `confine` builds.

use std::{
    collections::HashMap,
    ffi::OsString,
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

use backhand::{FilesystemReader, InnerNode, Node, SquashfsFileReader};

use crate::{
    answer::*,
    desktop::{self, Entry},
    icon,
};

const ELF_HEADER: u64 = 64;
const SUPERBLOCK: usize = 96;

type Nodes<'a> = HashMap<&'a Path, &'a Node<SquashfsFileReader>>;

struct Elf {
    wide: bool,
    shoff: u64,
    shentsize: u64,
    shnum: u64,
    shstrndx: u64,
}

fn le(bytes: &[u8]) -> u64 {
    bytes.iter().rev().fold(0, |n, b| n << 8 | *b as u64)
}

fn read_at(file: &mut File, pos: u64, len: u64) -> Result<Vec<u8>, Reason> {
    let mut buf = vec![0; len as usize];
    file.seek(SeekFrom::Start(pos)).map_err(|_| Reason::Io)?;
    file.read_exact(&mut buf).map_err(|_| Reason::Damaged)?;
    Ok(buf)
}

fn parse_elf(head: &[u8], file_len: u64) -> Result<Elf, Reason> {
    if head.len() < ELF_HEADER as usize || &head[..4] != b"\x7fELF" || head[8..10] != [0x41, 0x49] {
        return Err(Reason::NotAppImage);
    }
    match head[10] {
        2 => {}
        1 => return Err(Reason::Type1),
        _ => return Err(Reason::NotAppImage),
    }
    let wide = match head[4] {
        1 => false,
        2 => true,
        _ => return Err(Reason::Damaged),
    };
    if head[5] != 1 {
        return Err(Reason::Damaged);
    }
    let (shoff, shentsize, shnum, shstrndx) = if wide {
        (
            le(&head[0x28..0x30]),
            le(&head[0x3a..0x3c]),
            le(&head[0x3c..0x3e]),
            le(&head[0x3e..0x40]),
        )
    } else {
        (
            le(&head[0x20..0x24]),
            le(&head[0x2e..0x30]),
            le(&head[0x30..0x32]),
            le(&head[0x32..0x34]),
        )
    };
    if shentsize != if wide { 64 } else { 40 } || shnum == 0 || shoff < ELF_HEADER || shoff > file_len {
        return Err(Reason::Damaged);
    }
    Ok(Elf {
        wide,
        shoff,
        shentsize,
        shnum,
        shstrndx,
    })
}

impl Elf {
    /// Where the section header table ends, which is where the squashfs starts.
    fn squashfs_offset(&self, file: &mut File, file_len: u64) -> Result<u64, Reason> {
        // the runtime takes the larger of the end of the table and the end of the last section
        // that has bytes in the file (not SHT_NOBITS)
        let table_end = self
            .shentsize
            .checked_mul(self.shnum)
            .and_then(|table| table.checked_add(self.shoff))
            .filter(|end| *end <= file_len)
            .ok_or(Reason::Damaged)?;
        if self.shnum as usize > MAX_ELF_SECTIONS {
            return Err(Reason::Damaged);
        }
        let table = read_at(file, self.shoff, table_end - self.shoff)?;
        let mut end = table_end;
        for i in 0..self.shnum {
            let h = &table[(i * self.shentsize) as usize..];
            if le(&h[4..8]) == 8 {
                continue;
            }
            let (at, size, _) = self.section(&table, i);
            end = end.max(at.checked_add(size).ok_or(Reason::Damaged)?);
        }
        Some(end)
            .filter(|end| end.checked_add(SUPERBLOCK as u64).is_some_and(|n| n <= file_len))
            .ok_or(Reason::Damaged)
    }

    /// `(offset, size)` of a section header, and its name's index in the name table.
    fn section(&self, table: &[u8], i: u64) -> (u64, u64, u64) {
        let h = &table[(i * self.shentsize) as usize..((i + 1) * self.shentsize) as usize];
        if self.wide {
            (le(&h[24..32]), le(&h[32..40]), le(&h[0..4]))
        } else {
            (le(&h[16..20]), le(&h[20..24]), le(&h[0..4]))
        }
    }
}

pub fn valid_update_info(info: &str) -> bool {
    info.len() <= MAX_UPDATE_INFO
        && ["gh-releases-zsync|", "gl-releases-zsync|", "zsync|"]
            .iter()
            .any(|p| info.starts_with(p))
        && info.chars().all(|c| c.is_ascii_graphic())
}

/// The `.upd_info` section, if there is one and it looks like update information.
fn update_info(file: &mut File, elf: &Elf, file_len: u64) -> Option<String> {
    if elf.shnum as usize > MAX_ELF_SECTIONS || elf.shstrndx >= elf.shnum {
        return None;
    }
    let table = read_at(file, elf.shoff, elf.shnum * elf.shentsize).ok()?;
    let (names_at, names_size, _) = elf.section(&table, elf.shstrndx);
    if names_size > MAX_SECTION_NAMES || names_at.checked_add(names_size)? > file_len {
        return None;
    }
    let names = read_at(file, names_at, names_size).ok()?;
    for i in 0..elf.shnum {
        let (at, size, name) = elf.section(&table, i);
        let name = names.get(name as usize..)?.split(|b| *b == 0).next()?;
        if name != b".upd_info" {
            continue;
        }
        let size = size.min(MAX_UPDATE_INFO as u64);
        if at.checked_add(size)? > file_len {
            return None;
        }
        let raw = read_at(file, at, size).ok()?;
        let text = std::str::from_utf8(raw.split(|b| *b == 0).next()?).ok()?.trim();
        return Some(text.to_string()).filter(|t| valid_update_info(t));
    }
    None
}

fn check_superblock(sb: &[u8], available: u64) -> Result<(), Reason> {
    if &sb[..4] != b"hsqs" {
        return Err(if sb.starts_with(b"DWARFS") {
            Reason::DwarFs
        } else {
            Reason::NoSquashfs
        });
    }
    if le(&sb[28..30]) != 4 || le(&sb[30..32]) != 0 {
        return Err(Reason::NoSquashfs);
    }
    // gzip, xz and zstd are the ones backhand was built with
    if ![1, 4, 6].contains(&le(&sb[20..22])) {
        return Err(Reason::UnknownCompression);
    }
    let block = le(&sb[12..16]);
    if !(4096..=1 << 20).contains(&block)
        || !block.is_power_of_two()
        || u32::try_from(le(&sb[22..24]))
            .ok()
            .and_then(|bits| 1u64.checked_shl(bits))
            != Some(block)
    {
        return Err(Reason::Damaged);
    }
    if le(&sb[4..8]) > MAX_INODES as u64 || le(&sb[16..20]) > MAX_INODES as u64 {
        return Err(Reason::TooBig);
    }
    let used = le(&sb[40..48]);
    let (inodes, dirs) = (le(&sb[64..72]), le(&sb[72..80]));
    if used > available || inodes >= used || dirs > used || inodes > dirs {
        return Err(Reason::Damaged);
    }
    // where the other tables start: inside the bytes the image says it uses, or (the three that
    // may be absent: xattr, fragments, export) the all-ones mark; backhand adds each of them to the
    // offset of the image, and one near the top of the range overflows
    for (at, may_be_absent) in [(48, false), (56, true), (80, true), (88, true)] {
        let start = le(&sb[at..at + 8]);
        if start >= used && !(may_be_absent && start == u64::MAX) {
            return Err(Reason::Damaged);
        }
    }
    if dirs - inodes > MAX_METADATA_BYTES {
        return Err(Reason::TooBig);
    }
    Ok(())
}

fn node_path(parts: &[OsString]) -> PathBuf {
    parts.iter().fold(PathBuf::from("/"), |p, part| p.join(part))
}

fn components(path: &Path, into: &mut Vec<OsString>) {
    // pushed backwards: the caller pops from the end
    for c in path.components().rev() {
        match c {
            Component::Normal(n) => into.push(n.to_os_string()),
            Component::ParentDir => into.push("..".into()),
            _ => {}
        }
    }
}

/// The file at `path` in the image, following symbolic links as if the image root were `/`.
/// `Err` when a link climbs out of the root or there are too many; `Ok(None)` when it is not there.
fn resolve<'a>(nodes: &Nodes<'a>, path: &Path) -> Result<Option<&'a SquashfsFileReader>, Reason> {
    let (mut pending, mut current, mut hops) = (Vec::new(), Vec::<OsString>::new(), 0);
    components(path, &mut pending);
    while let Some(part) = pending.pop() {
        if part == ".." {
            current.pop().ok_or(Reason::Damaged)?;
            continue;
        }
        current.push(part);
        let Some(node) = nodes.get(node_path(&current).as_path()) else {
            return Ok(None);
        };
        match &node.inner {
            InnerNode::Dir(_) => {}
            InnerNode::File(file) => return Ok(pending.is_empty().then_some(file)),
            InnerNode::Symlink(link) => {
                hops += 1;
                if hops > MAX_SYMLINK_HOPS {
                    return Err(Reason::Damaged);
                }
                current.pop();
                if link.link.is_absolute() {
                    current.clear();
                }
                components(&link.link, &mut pending);
            }
            _ => return Ok(None),
        }
    }
    Ok(None)
}

fn read_file(
    fs: &FilesystemReader,
    file: &SquashfsFileReader,
    limit: u64,
    budget: &mut u64,
) -> Result<Vec<u8>, Reason> {
    let declared = file.file_len() as u64;
    if declared > limit || declared > *budget {
        return Err(Reason::TooBig);
    }
    let mut data = Vec::new();
    let mut reader = fs
        .file(file)
        .reader_checked()
        .map_err(|_| Reason::Damaged)?
        .take(declared + 1);
    reader.read_to_end(&mut data).map_err(|_| Reason::Damaged)?;
    if data.len() as u64 > declared {
        return Err(Reason::Damaged);
    }
    *budget -= data.len() as u64;
    Ok(data)
}

fn find_icon(
    fs: &FilesystemReader,
    nodes: &Nodes,
    entry: &Entry,
    budget: &mut u64,
) -> (Option<Vec<u8>>, Option<IconNote>) {
    let mut candidates = Vec::new();
    if let Some(name) = &entry.icon {
        candidates.push(format!("{name}.png"));
    }
    candidates.push(".DirIcon".to_string());
    if let Some(name) = &entry.icon {
        candidates.push(name.clone());
        candidates.push(format!("{name}.svg"));
    }
    let mut note = None;
    for candidate in candidates {
        let found = match resolve(nodes, Path::new(&candidate)) {
            Ok(Some(file)) => read_file(fs, file, MAX_ICON_BYTES, budget).map_err(|r| match r {
                Reason::TooBig => IconNote::TooBig,
                _ => IconNote::Damaged,
            }),
            Ok(None) => continue,
            Err(_) => Err(IconNote::Damaged),
        };
        match found.and_then(|bytes| icon::clean_png(&bytes).or_else(|why| draw_svg(&bytes, why))) {
            Ok(png) => return (Some(png), None),
            Err(why) => note = note.or(Some(why)),
        }
    }
    (None, Some(note.unwrap_or(IconNote::Missing)))
}

const RSVG: &str = "/usr/bin/rsvg-convert";
const SVG_SIDE: &str = "256";
/// How long the drawing of an SVG may take, entity bombs included.
const SVG_TIME: Duration = Duration::from_secs(5);

/// An SVG is drawn by `rsvg-convert` (librsvg, already in the image) into a PNG of at most
/// 256 x 256, and that PNG is what is kept: no SVG is ever handed on. It reads the SVG from its
/// standard input, so it has no base address to load files from, and librsvg does not fetch `http`.
/// Without the program, or when it fails or takes too long, the icon is the generic one.
fn draw_svg(bytes: &[u8], why: IconNote) -> Result<Vec<u8>, IconNote> {
    if why != IconNote::Svg {
        return Err(why);
    }
    let mut child = Command::new(RSVG)
        .args(["-w", SVG_SIDE, "-h", SVG_SIDE, "--keep-aspect-ratio", "-f", "png"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        // not `null()`: the sandbox has no /dev; the reader's own stderr is already the null device
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|_| IconNote::Svg)?;
    let (mut stdin, mut stdout) = (
        child.stdin.take().ok_or(IconNote::Svg)?,
        child.stdout.take().ok_or(IconNote::Svg)?,
    );
    let svg = bytes.to_vec();
    thread::spawn(move || {
        let _ = stdin.write_all(&svg);
    });
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        let mut png = Vec::new();
        let _ = send.send(
            stdout
                .by_ref()
                .take(MAX_ICON_BYTES + 1)
                .read_to_end(&mut png)
                .map(|_| png),
        );
    });
    let png = receive.recv_timeout(SVG_TIME);
    let _ = child.kill();
    let status = child.wait();
    match png {
        Ok(Ok(png)) if status.is_ok_and(|s| s.success() || s.code().is_none()) && !png.is_empty() => {
            icon::clean_png(&png).map_err(|_| IconNote::Svg)
        }
        _ => Err(IconNote::Svg),
    }
}

/// The squashfs of the file as a file of its own, from 0: backhand adds the image's offset to every
/// position the image gives, without checking, and a position near the top of the range overflowed.
/// Here a position past the end is just the end.
struct Window {
    file: File,
    start: u64,
    len: u64,
    pos: u64,
}

impl Read for Window {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let room = self.len.saturating_sub(self.pos).min(buf.len() as u64) as usize;
        if room == 0 {
            return Ok(0);
        }
        // `start + pos` is below the file's length: `pos` is below `len`, which ends where the file ends
        let n = std::os::unix::fs::FileExt::read_at(&self.file, &mut buf[..room], self.start + self.pos)?;
        self.pos += n as u64;
        Ok(n)
    }
}

impl Seek for Window {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let wrong = || std::io::Error::new(std::io::ErrorKind::InvalidInput, "a position out of range");
        self.pos = match to {
            SeekFrom::Start(n) => n,
            SeekFrom::Current(d) => self.pos.checked_add_signed(d).ok_or_else(wrong)?,
            SeekFrom::End(d) => self.len.checked_add_signed(d).ok_or_else(wrong)?,
        };
        Ok(self.pos)
    }
}

/// Reads what the file says about itself, or says why it cannot.
pub fn read(mut file: File) -> Result<Reading, Reason> {
    let len = file.metadata().map_err(|_| Reason::Io)?.len();
    let head = read_at(&mut file, 0, len.min(ELF_HEADER))?;
    let elf = parse_elf(&head, len)?;
    let offset = elf.squashfs_offset(&mut file, len)?;
    let superblock = read_at(&mut file, offset, SUPERBLOCK as u64)?;
    check_superblock(&superblock, len - offset)?;
    let update_info = update_info(&mut file, &elf, len);

    let fs = FilesystemReader::from_reader(BufReader::new(Window { file, start: offset, len: len - offset, pos: 0 }))
        .map_err(|_| Reason::Damaged)?;
    let mut nodes = Nodes::new();
    let mut desktops = Vec::new();
    for node in fs.files() {
        let depth = node.fullpath.components().count();
        if depth > MAX_DEPTH + 1 || nodes.len() > MAX_INODES as usize {
            return Err(Reason::TooBig);
        }
        if depth == 2 && node.fullpath.extension().is_some_and(|e| e == "desktop") {
            desktops.push(node.fullpath.clone());
        }
        nodes.insert(node.fullpath.as_path(), node);
    }
    desktops.sort();

    let mut budget = MAX_TOTAL_READ;
    let mut text = None;
    for path in &desktops {
        if let Some(file) = resolve(&nodes, path)? {
            text = Some(read_file(&fs, file, MAX_DESKTOP_BYTES, &mut budget)?);
            break;
        }
    }
    let entry =
        desktop::parse(&String::from_utf8_lossy(&text.ok_or(Reason::NoDesktop)?)).ok_or(Reason::NoDesktop)?;
    let (png, icon_note) = find_icon(&fs, &nodes, &entry, &mut budget);
    Ok(Reading {
        name: entry.name,
        comment: entry.comment,
        categories: entry.categories,
        terminal: entry.terminal,
        version: entry.version,
        wm_class: entry.wm_class,
        icon: png.map(|p| glib::base64_encode(&p).to_string()),
        icon_note,
        update_info,
    })
}
