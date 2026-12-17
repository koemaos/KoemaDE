//! Test AppImages, built here from harmless bytes: an ELF header made by hand, a squashfs written by
//! backhand's writer. None is downloaded, and none is ever run by the library.
#![allow(dead_code)]

pub mod server;

use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

use backhand::{FilesystemCompressor, FilesystemWriter, NodeHeader, compression::Compressor};
use koema_appimage::icon::crc32;

// not set when the Loja's tests build the same made-up files
pub const READER: &str = match option_env!("CARGO_BIN_EXE_koema-appimage-leitor") {
    Some(path) => path,
    None => "",
};

/// A fresh folder in the build folder's tmp (never `/tmp`, never `$HOME`).
pub fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("koema-appimage")
        .join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn header() -> NodeHeader {
    NodeHeader::new(0o644, 0, 0, 0)
}

pub fn dir_header() -> NodeHeader {
    NodeHeader::new(0o755, 0, 0, 0)
}

pub const DESKTOP: &str = "[Desktop Entry]\nType=Application\nName=Harmless App\nExec=harmless\nIcon=harmless\nCategories=Utility;Network;NotAKnownOne;\nX-AppImage-Version=1.2.3\nMimeType=x-scheme-handler/https;text/html;\n";

/// A 1x1 PNG, or one that says it is `w` x `h` (the pixels are not decoded by anything here).
pub fn png(w: u32, h: u32) -> Vec<u8> {
    let raw = [0u8, 255, 0, 0, 255];
    let mut z = vec![0x78, 0x01, 1, raw.len() as u8, 0, !(raw.len() as u8), 0xff];
    z.extend_from_slice(&raw);
    let (mut a, mut b) = (1u32, 0u32);
    for x in raw {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&(b << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    for (kind, data) in [
        (&b"IHDR"[..], ihdr),
        (b"tEXt", b"Comment\0hostile".to_vec()),
        (b"IDAT", z),
        (b"IEND", vec![]),
    ] {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(&data);
        out.extend_from_slice(&crc32(&[kind, &data]).to_be_bytes());
    }
    out
}

pub fn writer(compressor: Compressor) -> FilesystemWriter<'static, 'static, 'static> {
    let mut w = FilesystemWriter::default();
    w.set_compressor(FilesystemCompressor::new(compressor, None).unwrap());
    w
}

pub fn finish(mut w: FilesystemWriter) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    w.write(&mut out).unwrap_or_else(|e| panic!("{e:?}"));
    out.into_inner()
}

fn parents(w: &mut FilesystemWriter, path: &str) {
    let parent = Path::new(path).parent().unwrap();
    if parent != Path::new("/") {
        w.push_dir_all(parent, dir_header()).unwrap();
    }
}

pub fn file(w: &mut FilesystemWriter, path: &str, bytes: &[u8]) {
    parents(w, path);
    w.push_file(Cursor::new(bytes.to_vec()), path, header()).unwrap();
}

pub fn big_file<'a>(w: &mut FilesystemWriter<'a, 'a, 'a>, path: &str, reader: impl Read + 'a) {
    parents(w, path);
    w.push_file(reader, path, header()).unwrap();
}

pub fn link(w: &mut FilesystemWriter, path: &str, target: &str) {
    w.push_symlink(target, path, header()).unwrap();
}

/// The usual image: the `.desktop`, the icon it names and `.DirIcon`.
pub fn plain_squashfs(compressor: Compressor) -> Vec<u8> {
    let mut w = writer(compressor);
    file(&mut w, "/harmless.desktop", DESKTOP.as_bytes());
    file(&mut w, "/harmless.png", &png(1, 1));
    link(&mut w, "/.DirIcon", "harmless.png");
    finish(w)
}

/// ELF64 header, the runtime's bytes (`prefix`: at least the header), `.shstrtab`, `.upd_info`, the
/// section header table, then the squashfs, as `appimagetool` lays them out.
pub fn elf_with(magic: &[u8; 3], prefix: &[u8], upd_info: Option<&str>, squashfs: &[u8]) -> Vec<u8> {
    let names = b"\0.shstrtab\0.upd_info\0";
    let mut out = prefix.to_vec();
    out.resize(out.len().max(64), 0);
    let names_at = out.len() as u64;
    out.extend_from_slice(names);
    let upd_at = out.len() as u64;
    let mut upd = upd_info.unwrap_or("").as_bytes().to_vec();
    upd.resize(1024, 0);
    out.extend_from_slice(&upd);
    let shoff = out.len() as u64;
    let section = |name: u32, kind: u32, at: u64, size: u64| {
        let mut s = vec![0u8; 64];
        s[0..4].copy_from_slice(&name.to_le_bytes());
        s[4..8].copy_from_slice(&kind.to_le_bytes());
        s[24..32].copy_from_slice(&at.to_le_bytes());
        s[32..40].copy_from_slice(&size.to_le_bytes());
        s
    };
    out.extend_from_slice(&[0u8; 64]);
    out.extend_from_slice(&section(1, 3, names_at, names.len() as u64));
    out.extend_from_slice(&section(11, 1, upd_at, 1024));
    out[0..4].copy_from_slice(b"\x7fELF");
    out[4] = 2;
    out[5] = 1;
    out[6] = 1;
    out[8..11].copy_from_slice(magic);
    out[0x28..0x30].copy_from_slice(&shoff.to_le_bytes());
    out[0x3a..0x3c].copy_from_slice(&64u16.to_le_bytes());
    out[0x3c..0x3e].copy_from_slice(&3u16.to_le_bytes());
    out[0x3e..0x40].copy_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(squashfs);
    out
}

pub fn appimage(squashfs: &[u8]) -> Vec<u8> {
    elf_with(b"\x41\x49\x02", &[], None, squashfs)
}

/// A real x86-64 program that creates `sentinel` when run, laid out as the prefix of an AppImage:
/// ELF header with one program header, then the code, then the path. Its section header fields
/// are filled by `elf_with`; the kernel ignores them.
pub fn armed_runtime(sentinel: &Path) -> Vec<u8> {
    let path = format!("{}\0", sentinel.display());
    let code_at = 64 + 56;
    let code_len = 5 + 5 + 5 + 5 + 2 + 5 + 2 + 2;
    let path_vaddr = 0x40_0000u32 + (code_at + code_len) as u32;
    let mut code = vec![0xb8, 2, 0, 0, 0, 0xbf];
    code.extend_from_slice(&path_vaddr.to_le_bytes());
    code.extend_from_slice(&[
        0xbe, 0x41, 0, 0, 0, 0xba, 0xa4, 1, 0, 0, 0x0f, 0x05, 0xb8, 0x3c, 0, 0, 0, 0x31, 0xff, 0x0f, 0x05,
    ]);
    assert_eq!(code.len(), code_len);
    let total = (code_at + code_len + path.len()) as u64;
    let mut out = vec![0u8; 64];
    out[16..18].copy_from_slice(&2u16.to_le_bytes());
    out[18..20].copy_from_slice(&62u16.to_le_bytes());
    out[20..24].copy_from_slice(&1u32.to_le_bytes());
    out[24..32].copy_from_slice(&(0x40_0000u64 + code_at as u64).to_le_bytes());
    out[32..40].copy_from_slice(&64u64.to_le_bytes());
    out[52..54].copy_from_slice(&64u16.to_le_bytes());
    out[54..56].copy_from_slice(&56u16.to_le_bytes());
    out[56..58].copy_from_slice(&1u16.to_le_bytes());
    let mut ph = vec![0u8; 56];
    ph[0..4].copy_from_slice(&1u32.to_le_bytes());
    ph[4..8].copy_from_slice(&5u32.to_le_bytes());
    ph[16..24].copy_from_slice(&0x40_0000u64.to_le_bytes());
    ph[32..40].copy_from_slice(&total.to_le_bytes());
    ph[40..48].copy_from_slice(&total.to_le_bytes());
    ph[48..56].copy_from_slice(&0x1000u64.to_le_bytes());
    out.extend_from_slice(&ph);
    out.extend_from_slice(&code);
    out.extend_from_slice(path.as_bytes());
    out
}

pub fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, bytes).unwrap();
    path
}

/// A small xorshift: bytes that do not compress, for a file of a real size.
pub struct Noise(pub u64);
impl Read for Noise {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        for b in buf.iter_mut() {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            *b = self.0 as u8;
        }
        Ok(buf.len())
    }
}

pub fn info(name: &str) -> koema_appimage::Info {
    koema_appimage::Info {
        name: name.to_string(),
        comment: Some("A comment".to_string()),
        categories: vec!["Utility".to_string()],
        terminal: false,
        version: Some("1.0".to_string()),
        wm_class: None,
        icon: Some(png(1, 1)),
        update_info: None,
        unread: None,
        icon_note: None,
    }
}

/// A store in a fresh folder, with an empty "system" folder of its own.
pub fn store(name: &str) -> (koema_appimage::Store, PathBuf) {
    let dir = scratch(name);
    let store = koema_appimage::Store::new(dir.join("data"), vec![dir.join("system")]);
    (store, dir)
}

/// Keeps a small harmless file as `name`.
pub fn keep(store: &koema_appimage::Store, dir: &Path, name: &str) -> koema_appimage::Record {
    let source = write(
        dir,
        "source.AppImage",
        format!("harmless bytes of {name}").as_bytes(),
    );
    store.keep(&source, &info(name), "a test", None).unwrap()
}

/// An ELF whose section header table comes first and whose last section's data comes after it:
/// the squashfs starts where that data ends, not where the table does.
pub fn elf_data_after_table(squashfs: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; 64];
    let shoff = 64u64;
    let data_at = shoff + 2 * 64;
    let mut table = vec![0u8; 2 * 64];
    table[64 + 4..64 + 8].copy_from_slice(&1u32.to_le_bytes());
    table[64 + 24..64 + 32].copy_from_slice(&data_at.to_le_bytes());
    table[64 + 32..64 + 40].copy_from_slice(&512u64.to_le_bytes());
    out[0..4].copy_from_slice(b"\x7fELF");
    out[4] = 2;
    out[5] = 1;
    out[8..11].copy_from_slice(b"\x41\x49\x02");
    out[0x28..0x30].copy_from_slice(&shoff.to_le_bytes());
    out[0x3a..0x3c].copy_from_slice(&64u16.to_le_bytes());
    out[0x3c..0x3e].copy_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&table);
    out.extend_from_slice(&[0u8; 512]);
    out.extend_from_slice(squashfs);
    out
}

pub fn sha256(bytes: &[u8]) -> String {
    let mut sum = glib::Checksum::new(glib::ChecksumType::Sha256).unwrap();
    sum.update(bytes);
    sum.string().unwrap().to_string()
}

/// A harmless script standing in for an app; `tag` tells the versions apart.
pub fn app(tag: &str, body: &str) -> Vec<u8> {
    format!("#!/usr/bin/bash\n# {tag}\n{body}\n").into_bytes()
}

/// The first bytes of an AppImage (ELF, with the mark of type 2): what `look` wants to see.
pub fn elfy(tag: &str) -> Vec<u8> {
    let mut b = vec![0u8; 64];
    b[0..4].copy_from_slice(b"\x7fELF");
    b[8..11].copy_from_slice(b"\x41\x49\x02");
    b.extend_from_slice(tag.as_bytes());
    b
}

pub mod world {
    use super::server::{Resp, Server};
    use super::*;
    use koema_appimage::{Client, Forge, Origin, Placement, Provenance, Record, Store};
    use serde_json::json;

    pub struct World {
        pub server: Server,
        pub client: Client,
        pub store: Store,
        pub dir: PathBuf,
        pub cancel: gio::Cancellable,
    }

    pub const T1: &str = "2026-01-01T00:00:00Z";
    pub const T2: &str = "2026-02-01T00:00:00Z";

    pub fn unix(t: &str) -> i64 {
        glib::DateTime::from_iso8601(t, None).unwrap().to_unix()
    }

    impl World {
        pub fn new(name: &str) -> World {
            let dir = scratch(name);
            let server = Server::start();
            let client = Client::local([
                (&server.host(1), &server.url(1, "/api/gh")),
                (&server.host(2), &server.url(2, "/api/gl")),
                (&server.host(3), &server.url(3, "/api/cb")),
            ]);
            let store = Store::new(dir.join("data"), vec![]);
            World {
                server,
                client,
                store,
                dir,
                cancel: gio::Cancellable::new(),
            }
        }

        /// A file served on a site of its own; the address is returned.
        pub fn serve(&self, name: &str, bytes: &[u8]) -> String {
            self.server.set(&format!("/dl/{name}"), Resp::ok(bytes));
            self.server.url(4, &format!("/dl/{name}"))
        }

        pub fn gh_release(
            &self,
            project: &str,
            tag: &str,
            published: &str,
            assets: &[(&str, &[u8])],
            extra: serde_json::Value,
        ) {
            let list: Vec<_> = assets
                .iter()
                .map(|(name, bytes)| {
                    json!({"name": name, "size": bytes.len(), "browser_download_url": self.serve(name, bytes),
                           "digest": format!("sha256:{}", sha256(bytes))})
                })
                .collect();
            let mut release = json!({"tag_name": tag, "published_at": published, "draft": false, "prerelease": false, "assets": list});
            release
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().cloned().unwrap_or_default());
            self.server.set(
                &format!("/api/gh/repos/{project}/releases/latest"),
                Resp::json(release.clone()),
            );
            self.server.set(
                &format!("/api/gh/repos/{project}/releases/tags/{tag}"),
                Resp::json(release),
            );
        }

        /// Looks at the project, downloads the one file it offers and keeps it, confirmed.
        pub fn install(&self, project: &str, tag: &str, bytes: &[u8]) -> Record {
            // not through `look`: these "apps" are scripts, which `look` would not take for AppImages
            let origin = Origin {
                forge: Forge::Github,
                project: project.to_string(),
            };
            let release = self.client.latest(&origin, &self.cancel).unwrap();
            let asset = &release.assets[0];
            let offer = koema_appimage::Offer {
                file_name: asset.name.clone(),
                url: asset.url.clone(),
                site: String::new(),
                size: asset.size,
                version: Some(tag.trim_start_matches('v').to_string()),
                origin: Some(origin),
                digest: asset.digest.clone(),
                tag: Some(release.tag.clone()),
                published: release.published,
            };
            assert_eq!(offer.tag.as_deref(), Some(tag));
            let down = self
                .client
                .download(&self.store, &offer, &|_, _| {}, &self.cancel)
                .unwrap();
            assert_eq!(down.sha256, sha256(bytes));
            let record = self
                .store
                .keep_with(
                    &down.path,
                    Placement::Move,
                    &info("Tool"),
                    Provenance {
                        came_from: offer.url.clone(),
                        origin: offer.origin.clone(),
                        tag: offer.tag.clone(),
                        published: offer.published,
                        asset: Some(offer.file_name.clone()),
                    },
                )
                .unwrap();
            self.store.confirm_executable(&record.id).unwrap();
            record
        }
    }

    /// A reader that finds a harmless AppImage, saying `update_info` of itself.
    pub fn reader(update_info: Option<&'static str>) -> impl Fn(&Path) -> koema_appimage::Info {
        move |_| {
            let mut i = info("Tool");
            i.update_info = update_info.map(str::to_string);
            i
        }
    }
}
