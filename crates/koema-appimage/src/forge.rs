//! Where an AppImage comes from and where its new versions come from: GitHub, GitLab and
//! Codeberg, by their APIs (one request per project), or any other site, by the file's own link.
//!
//! The answer of a forge is data: a release is believed only for its tag, its date and its files'
//! names and addresses, and every address that comes out of it is judged by `net` like any other.

use std::collections::HashMap;

use gio::prelude::*;

use crate::{
    answer::MAX_VERSION_CHARS,
    desktop::clean_text,
    error::Error,
    net::{Client, Opened},
    store::{Forge, Origin, Record, Store},
};

/// A file somebody offers: where it is, what it is called, and what is known of it before it is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub file_name: String,
    /// The address to download from (the one asked for; redirects are followed again).
    pub url: String,
    /// The site the bytes REALLY come from, after the redirects (empty if not looked at).
    pub site: String,
    pub size: Option<u64>,
    pub version: Option<String>,
    pub origin: Option<Origin>,
    /// Lowercase hexadecimal SHA-256 the forge gave for the file.
    pub digest: Option<String>,
    pub tag: Option<String>,
    /// Seconds since 1970.
    pub published: Option<i64>,
}

/// What `look` found: one file, or several equal candidates for the person to pick from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Looked {
    One(Offer),
    Choose(Vec<Offer>),
}

#[derive(Debug, Clone)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: Option<u64>,
    pub digest: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Release {
    pub tag: String,
    pub published: Option<i64>,
    pub assets: Vec<Asset>,
}

/// What `updates` says of one app: its id, and the update, nothing new, or why not.
pub type Checked = (String, Result<Option<Update>, Error>);

/// An app with a newer release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub id: String,
    pub current_tag: Option<String>,
    pub offer: Offer,
}

fn contains_any(tokens: &[&str], list: &[&str]) -> bool {
    tokens.iter().any(|t| list.contains(t))
}

/// Whether `name` is an AppImage a x86-64 machine can use: it names no other processor.
pub fn fits_cpu(name: &str) -> bool {
    let lower = name
        .to_ascii_lowercase()
        .replace("x86_64", "amd64")
        .replace("x86-64", "amd64");
    let tokens: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    if contains_any(&tokens, &["amd64", "x64"]) {
        return true;
    }
    !contains_any(
        &tokens,
        &[
            "arm", "arm64", "aarch64", "armv7", "armv7l", "armv6", "armhf", "armel", "i386", "i686", "i486",
            "386", "686", "ia32", "x86", "riscv", "riscv64", "ppc", "ppc64", "ppc64le", "s390x", "mips",
            "mips64", "loong64",
        ],
    )
}

pub fn is_appimage_name(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".appimage")
}

/// `*` matches any run of characters.
pub fn glob(pattern: &str, text: &str) -> bool {
    let parts: Vec<&str> = pattern.split('*').collect();
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if parts.len() == 1 {
        return pattern == text;
    }
    if !text.starts_with(first)
        || !text[first.len()..].ends_with(last)
        || text.len() < first.len() + last.len()
    {
        return false;
    }
    let mut rest = &text[first.len()..text.len() - last.len()];
    for part in &parts[1..parts.len() - 1] {
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

/// The shape of a file name across versions: runs that look like a version become `*`
/// (`App-1.2.3-x86_64.AppImage` is `App-*-x86_64.AppImage`).
pub fn shape(name: &str) -> String {
    let protected = ["x86_64", "x86-64"];
    let mut keep = name.to_string();
    for (i, p) in protected.iter().enumerate() {
        keep = keep.replace(p, &format!("\u{1}{i}\u{1}"));
    }
    let chars: Vec<char> = keep.chars().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < chars.len() {
        let start = i;
        if chars[i] == 'v' && chars.get(i + 1).is_some_and(char::is_ascii_digit) {
            i += 1;
        }
        let digits = i;
        while i < chars.len()
            && (chars[i].is_ascii_alphanumeric() || ".+~".contains(chars[i]))
            && chars[digits].is_ascii_digit()
        {
            i += 1;
        }
        let run: String = chars[start..i].iter().collect();
        if i > digits && run.contains('.') && run.chars().any(|c| c.is_ascii_digit()) {
            out.push('*');
        } else {
            i = start + 1;
            out.push(chars[start]);
        }
    }
    for (i, p) in protected.iter().enumerate() {
        out = out.replace(&format!("\u{1}{i}\u{1}"), p);
    }
    out
}

/// The Origem an AppImage's `.upd_info` proposes, with the pattern of the files of its releases.
/// Only the forms that name a forge and `latest`; a plain `zsync|` address proposes none.
pub fn propose_origin(update_info: &str) -> Option<(Origin, String)> {
    let parts: Vec<&str> = update_info.split('|').collect();
    let forge = match *parts.first()? {
        "gh-releases-zsync" => Forge::Github,
        "gl-releases-zsync" => Forge::Gitlab,
        _ => return None,
    };
    if parts.len() != 5 || parts[3] != "latest" {
        return None;
    }
    let origin = Origin {
        forge,
        project: format!("{}/{}", parts[1], parts[2]),
    };
    let pattern = parts[4].strip_suffix(".zsync").unwrap_or(parts[4]).to_string();
    origin.valid().then_some((origin, pattern))
}

fn unix(time: Option<&serde_json::Value>) -> Option<i64> {
    let text = time?.as_str().filter(|t| !t.contains('\0'))?;
    glib::DateTime::from_iso8601(text, None).ok().map(|t| t.to_unix())
}

fn sha_of(digest: Option<&serde_json::Value>) -> Option<String> {
    let hex = digest?.as_str()?.strip_prefix("sha256:")?.to_ascii_lowercase();
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())).then_some(hex)
}

fn parse_release(forge: Forge, json: &serde_json::Value) -> Result<Option<Release>, Error> {
    let object = json.as_object().ok_or(Error::BadAnswer)?;
    let flag = |k: &str| object.get(k).and_then(|v| v.as_bool()).unwrap_or(false);
    if flag("draft") || flag("prerelease") || flag("upcoming_release") {
        return Ok(None);
    }
    let tag = object
        .get("tag_name")
        .and_then(|v| v.as_str())
        .filter(|t| !t.is_empty() && t.len() <= 200);
    let tag = clean_text(tag.ok_or(Error::BadAnswer)?, 200);
    // a tag of nothing but what is not shown is no tag
    if tag.is_empty() {
        return Err(Error::BadAnswer);
    }
    let mut assets = Vec::new();
    if forge == Forge::Gitlab {
        let links = object
            .get("assets")
            .and_then(|a| a.get("links"))
            .and_then(|l| l.as_array());
        for link in links.into_iter().flatten() {
            let url = link
                .get("direct_asset_url")
                .or(link.get("url"))
                .and_then(|u| u.as_str());
            if let (Some(name), Some(url)) = (link.get("name").and_then(|n| n.as_str()), url) {
                assets.push(Asset {
                    name: name.to_string(),
                    url: url.to_string(),
                    size: None,
                    digest: None,
                });
            }
        }
    } else {
        for asset in object
            .get("assets")
            .and_then(|a| a.as_array())
            .into_iter()
            .flatten()
        {
            if let (Some(name), Some(url)) = (
                asset.get("name").and_then(|n| n.as_str()),
                asset.get("browser_download_url").and_then(|u| u.as_str()),
            ) {
                assets.push(Asset {
                    name: name.to_string(),
                    url: url.to_string(),
                    size: asset.get("size").and_then(|s| s.as_u64()),
                    digest: sha_of(asset.get("digest")),
                });
            }
        }
    }
    let published = unix(object.get("published_at").or(object.get("released_at")));
    Ok(Some(Release {
        tag,
        published,
        assets,
    }))
}

/// A release the person asked for by name: a draft or a pre-release is never offered as an update, but
/// it is a file.
fn asked_for(forge: Forge, mut json: serde_json::Value) -> Result<Release, Error> {
    if let Some(o) = json.as_object_mut() {
        for key in ["draft", "prerelease", "upcoming_release"] {
            o.remove(key);
        }
    }
    parse_release(forge, &json)?.ok_or(Error::ProjectGone)
}

/// The project's number and the file's name in GitHub's storage address of a release's file. It is
/// where a GitHub download ends, signed and gone in an hour, and all that Firefox gives the Extensão
/// da Loja: the project's own address has to be found from it.
fn storage_asset(uri: &glib::Uri) -> Option<(String, String)> {
    let path = uri.path();
    let mut parts = path.trim_start_matches('/').split('/');
    if !parts.next()?.starts_with("github-production-release-asset") {
        return None;
    }
    let number = parts.next()?;
    if number.is_empty() || number.len() > 20 || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let query = uri.query()?;
    let disposition = query.split('&').find_map(|p| {
        p.strip_prefix("rscd=")
            .or(p.strip_prefix("response-content-disposition="))
    })?;
    let text = glib::Uri::unescape_string(&disposition.replace('+', " "), None)?;
    let file = text
        .split("filename=")
        .nth(1)?
        .split(';')
        .next()?
        .trim()
        .trim_matches('"');
    (!file.is_empty()).then(|| (number.to_string(), file.to_string()))
}

fn escape(text: &str) -> String {
    glib::Uri::escape_string(text, None, false)
        .to_string()
        .replace('/', "%2F")
}

/// The first 11 bytes must be an ELF with the AppImage mark of type 1 or 2: a page, an empty
/// answer or an archive is not a file to offer.
fn require_appimage(opened: &Opened, cancel: &gio::Cancellable) -> Result<(), Error> {
    let mut head = [0u8; 11];
    let (got, _) = opened.stream.read_all(&mut head, Some(cancel)).map_err(|_| {
        if cancel.is_cancelled() {
            Error::Cancelled
        } else {
            Error::Offline
        }
    })?;
    if got < 11 || &head[..4] != b"\x7fELF" || head[8..10] != [0x41, 0x49] || ![1, 2].contains(&head[10]) {
        return Err(Error::NotAppImage);
    }
    Ok(())
}

fn file_name_of(opened: &Opened) -> String {
    let from_header = opened.disposition.as_deref().and_then(|d| {
        let at = d.find("filename=")? + "filename=".len();
        Some(d[at..].split(';').next()?.trim().trim_matches('"').to_string())
    });
    let from_url = glib::Uri::parse(&opened.url, glib::UriFlags::ENCODED)
        .ok()
        .map(|u| {
            glib::Uri::unescape_string(&u.path(), None)
                .map(|s| s.to_string())
                .unwrap_or_default()
        })
        .and_then(|p| p.rsplit('/').next().map(str::to_string));
    let name = from_header.or(from_url).unwrap_or_default();
    last_part(&name)
}

/// A file name as a stranger gave it: the last part only, cleaned, never hidden (no leading dot).
fn last_part(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or("");
    Some(clean_text(name, 120))
        .filter(|n| !n.is_empty() && !n.starts_with('.'))
        .unwrap_or_else(|| "AppImage".into())
}

enum Kind {
    Latest,
    Tag(String),
    File(String, String),
}

fn classify(forge: Forge, path: &str) -> Option<(String, Kind)> {
    let segments: Vec<String> = path
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| {
            glib::Uri::unescape_string(s, None)
                .map(|u| u.to_string())
                .unwrap_or_default()
        })
        .collect();
    let (project, rest): (Vec<&String>, &[String]) = if forge == Forge::Gitlab {
        let at = segments
            .iter()
            .position(|s| s == "-")
            .unwrap_or(segments.len().min(2));
        (
            segments[..at].iter().collect(),
            &segments[(at + 1).min(segments.len())..],
        )
    } else {
        (
            segments.iter().take(2).collect(),
            segments.get(2..).unwrap_or(&[]),
        )
    };
    if project.len() < 2 {
        return None;
    }
    let project = project.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("/");
    let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
    let kind = match (forge == Forge::Gitlab, rest.as_slice()) {
        (_, []) | (_, ["releases"]) | (_, ["releases", "latest"]) | (_, ["tags"]) => Kind::Latest,
        (false, ["releases", "tag", tag]) | (true, ["releases", tag]) if *tag != "permalink" => {
            Kind::Tag(tag.to_string())
        }
        (false, ["releases", "download", tag, file]) => Kind::File(tag.to_string(), file.to_string()),
        (true, ["releases", tag, "downloads", file]) => Kind::File(tag.to_string(), file.to_string()),
        _ => return None,
    };
    Some((project, kind))
}

impl Client {
    pub fn latest(&self, origin: &Origin, cancel: &gio::Cancellable) -> Result<Release, Error> {
        let api = self.api(origin.forge);
        let release = match origin.forge {
            Forge::Gitlab => {
                let list = self.json(
                    &format!("{api}/projects/{}/releases?per_page=10", escape(&origin.project)),
                    cancel,
                )?;
                let mut found = None;
                for item in list.as_array().ok_or(Error::BadAnswer)? {
                    if let Some(r) = parse_release(origin.forge, item)? {
                        found = Some(r);
                        break;
                    }
                }
                found
            }
            _ => parse_release(
                origin.forge,
                &self.json(&format!("{api}/repos/{}/releases/latest", origin.project), cancel)?,
            )?,
        };
        release.ok_or(Error::ProjectGone)
    }

    pub fn tagged(&self, origin: &Origin, tag: &str, cancel: &gio::Cancellable) -> Result<Release, Error> {
        let api = self.api(origin.forge);
        let url = match origin.forge {
            Forge::Gitlab => format!(
                "{api}/projects/{}/releases/{}",
                escape(&origin.project),
                escape(tag)
            ),
            _ => format!("{api}/repos/{}/releases/tags/{}", origin.project, escape(tag)),
        };
        asked_for(origin.forge, self.json(&url, cancel)?)
    }

    /// The release and the project's own address of a file known only by GitHub's storage address
    /// (see `storage_asset`). The name alone is not enough, since some projects give every version's
    /// file the same one: the size has to agree too. `None` is a file with no Origem.
    fn from_storage(
        &self,
        address: &str,
        (number, file): (String, String),
        cancel: &gio::Cancellable,
    ) -> Result<Option<Offer>, Error> {
        let opened = self.open(address, None, cancel)?;
        let size = opened.length;
        let _ = opened.stream.close(gio::Cancellable::NONE);
        let api = self.api(Forge::Github);
        let project = self.json(&format!("{api}/repositories/{number}"), cancel)?;
        let project = project
            .get("full_name")
            .and_then(|n| n.as_str())
            .unwrap_or_default();
        let origin = Origin {
            forge: Forge::Github,
            project: project.to_string(),
        };
        if !origin.valid() || size.is_none() {
            return Ok(None);
        }
        let list = self.json(&format!("{api}/repos/{project}/releases?per_page=30"), cancel)?;
        let mut list = list.as_array().ok_or(Error::BadAnswer)?.clone();
        // a rolling pre-release may hold the same file as the stable one: the stable one first
        list.sort_by_key(|r| r.get("prerelease").and_then(|p| p.as_bool()).unwrap_or(false));
        for item in list {
            let release = asked_for(origin.forge, item)?;
            if let Some(asset) = release.assets.iter().find(|a| a.name == file && a.size == size) {
                let mut offer = self.offer(Some(&origin), Some(&release), asset);
                self.resolve(&mut offer, cancel)?;
                return Ok(Some(offer));
            }
        }
        Ok(None)
    }

    fn offer(&self, origin: Option<&Origin>, release: Option<&Release>, asset: &Asset) -> Offer {
        let version = release
            .map(|r| r.tag.trim_start_matches('v').to_string())
            .filter(|v| !v.is_empty());
        Offer {
            file_name: last_part(&asset.name),
            url: asset.url.clone(),
            site: String::new(),
            size: asset.size,
            version,
            origin: origin.cloned(),
            digest: asset.digest.clone(),
            tag: release.map(|r| r.tag.clone()),
            published: release.and_then(|r| r.published),
        }
    }

    /// Fills in the real site and the size from the first answer of the file's address.
    fn resolve(&self, offer: &mut Offer, cancel: &gio::Cancellable) -> Result<(), Error> {
        let opened = self.open(&offer.url, None, cancel)?;
        require_appimage(&opened, cancel)?;
        offer.site = opened.site();
        offer.size = opened.length.or(offer.size);
        let _ = opened.stream.close(gio::Cancellable::NONE);
        Ok(())
    }

    /// What an address leads to. A link to a file of GitHub, GitLab or Codeberg, or to a project
    /// or a release page of theirs, gives the Origem and the right file for this processor; any
    /// other https link is taken as the file itself and has no Origem yet.
    pub fn look(&self, address: &str, cancel: &gio::Cancellable) -> Result<Looked, Error> {
        let uri = self.judge(address)?;
        let host = match (uri.host(), uri.port()) {
            (Some(h), p) if p > 0 => format!("{h}:{p}"),
            (Some(h), _) => h.to_string(),
            _ => return Err(Error::BadAddress),
        };
        let classified = self
            .forge_of(&host)
            .and_then(|forge| classify(forge, &uri.path()).map(|c| (forge, c)));
        let Some((forge, (project, kind))) = classified else {
            if let Some(found) = storage_asset(&uri).filter(|_| self.is_storage(&host)) {
                match self.from_storage(address, found, cancel) {
                    Ok(Some(offer)) => return Ok(Looked::One(offer)),
                    Err(Error::Cancelled) => return Err(Error::Cancelled),
                    // the project cannot be found now: the address is still a file, with no Origem
                    _ => {}
                }
            }
            let opened = self.open(address, None, cancel)?;
            require_appimage(&opened, cancel)?;
            let mut offer = Offer {
                file_name: file_name_of(&opened),
                url: address.to_string(),
                site: opened.site(),
                size: opened.length,
                version: None,
                origin: None,
                digest: None,
                tag: None,
                published: None,
            };
            let _ = opened.stream.close(gio::Cancellable::NONE);
            offer.version = None;
            return Ok(Looked::One(offer));
        };
        let origin = Origin { forge, project };
        let release = match &kind {
            Kind::Latest => self.latest(&origin, cancel)?,
            Kind::Tag(tag) | Kind::File(tag, _) => self.tagged(&origin, tag, cancel)?,
        };
        let chosen: Vec<&Asset> = match &kind {
            Kind::File(_, file) => release.assets.iter().filter(|a| &a.name == file).collect(),
            _ => release
                .assets
                .iter()
                .filter(|a| is_appimage_name(&a.name) && fits_cpu(&a.name))
                .collect(),
        };
        if chosen.is_empty() {
            return Err(if matches!(kind, Kind::File(..)) {
                Error::ProjectGone
            } else {
                Error::NoFileForCpu
            });
        }
        let mut offers = Vec::new();
        for asset in chosen {
            let mut offer = self.offer(Some(&origin), Some(&release), asset);
            self.resolve(&mut offer, cancel)?;
            offers.push(offer);
        }
        Ok(if offers.len() == 1 {
            Looked::One(offers.remove(0))
        } else {
            Looked::Choose(offers)
        })
    }

    /// The file of `release` that continues `record`: by the pattern of its `.upd_info`, else by the
    /// shape of the name we installed, else the only one for this processor.
    fn pick(&self, record: &Record, origin: &Origin, release: &Release) -> Result<Offer, Error> {
        let fits: Vec<&Asset> = release
            .assets
            .iter()
            .filter(|a| is_appimage_name(&a.name) && fits_cpu(&a.name))
            .collect();
        let pattern = record
            .update_info
            .as_deref()
            .and_then(propose_origin)
            .map(|(_, p)| p);
        let by_pattern = pattern.map(|p| {
            fits.iter()
                .copied()
                .filter(|a| glob(&p, &a.name))
                .collect::<Vec<_>>()
        });
        let by_shape = record.asset.as_deref().map(|n| {
            fits.iter()
                .copied()
                .filter(|a| glob(&shape(n), &a.name))
                .collect::<Vec<_>>()
        });
        let mut candidates = [by_pattern, by_shape]
            .into_iter()
            .flatten()
            .find(|c| !c.is_empty())
            .unwrap_or_else(|| fits.clone());
        // `-2.0-x86_64` and its rebuild `-2.0-1-x86_64`: the one named exactly as the kept file was
        if let (Some(name), 2..) = (record.asset.as_deref(), candidates.len()) {
            let same: Vec<&Asset> = candidates.iter().copied().filter(|a| shape(&a.name) == shape(name)).collect();
            if same.len() == 1 {
                candidates = same;
            }
        }
        match candidates.as_slice() {
            [one] => Ok(self.offer(Some(origin), Some(release), one)),
            [] => Err(Error::NoFileForCpu),
            _ => Err(Error::SeveralFiles),
        }
    }

    /// For each app that has an Origem: the newest stable release if it is newer than the file kept
    /// (a different tag, published after the kept one), or why it could not be found. One request
    /// per project, however many apps share it. `Ok(None)` is an app that is up to date.
    pub fn updates(&self, store: &Store, cancel: &gio::Cancellable) -> Result<Vec<Checked>, Error> {
        let mut releases: HashMap<(Forge, String), Result<Release, Error>> = HashMap::new();
        let mut out = Vec::new();
        for listed in store.list()? {
            let Ok(record) = listed.record else { continue };
            let Some(origin) = record.origin.clone() else {
                continue;
            };
            let key = (origin.forge, origin.project.clone());
            let release = releases
                .entry(key)
                .or_insert_with(|| self.latest(&origin, cancel));
            let result = match release {
                Ok(release) => self.newer(&record, &origin, release).map(|(update, adopt)| {
                    if adopt {
                        let _ = store.adopt_release(&record.id, &release.tag, release.published);
                    }
                    update
                }),
                Err(e) => Err(again(e)),
            };
            out.push((listed.id, result));
        }
        Ok(out)
    }

    /// Whether `release` is newer than what `record` keeps, and whether the kept file turned out
    /// to be this very release (the caller then gives the record its tag and date).
    ///
    /// With the release's date known for the kept file, a different tag published later is new. A
    /// file that came from the disk has no date: the numbers of the two versions are compared (the
    /// person's last year's download is older than the release that is out), and only when either
    /// has no numbers is the date compared with the day the file was kept.
    pub(crate) fn newer(
        &self,
        record: &Record,
        origin: &Origin,
        release: &Release,
    ) -> Result<(Option<Update>, bool), Error> {
        let mut adopt = false;
        let is_new = if record.published.is_some() {
            Some(&release.tag) != record.tag.as_ref()
                && release.published.is_some_and(|p| Some(p) > record.published)
        } else {
            let numbers = |v: Option<&str>| v.and_then(version_numbers);
            match (numbers(Some(&release.tag)), numbers(record.version.as_deref())) {
                (Some(theirs), Some(ours)) => {
                    let width = theirs.len().max(ours.len());
                    let pad = |v: &Vec<u64>| {
                        let mut v = v.clone();
                        v.resize(width, 0);
                        v
                    };
                    let order = pad(&theirs).cmp(&pad(&ours));
                    adopt = order.is_eq() && record.tag.is_none();
                    order.is_gt() && Some(&release.tag) != record.tag.as_ref()
                }
                _ => {
                    Some(&release.tag) != record.tag.as_ref()
                        && release.published.is_some_and(|p| p > record.added as i64)
                }
            }
        };
        if !is_new {
            return Ok((None, adopt));
        }
        let offer = self.pick(record, origin, release)?;
        Ok((
            Some(Update {
                id: record.id.clone(),
                current_tag: record.tag.clone(),
                offer,
            }),
            false,
        ))
    }
}

/// The numbers of a version: dotted numbers after an optional `v`, whatever follows a `-` or `+`
/// ignored. `None` when it is not numbers (`nightly`, `2024.x`).
pub fn version_numbers(version: &str) -> Option<Vec<u64>> {
    let v = version.trim().trim_start_matches(['v', 'V']);
    let v = v.split(['-', '+']).next()?;
    let numbers: Option<Vec<u64>> = v.split('.').map(|p| p.parse().ok()).collect();
    numbers.filter(|n| !n.is_empty())
}

/// The version to show: the file's own when it is numbers, else the release's tag, else whatever the
/// file says (LocalSend's files call themselves `latest`).
pub fn shown_version(file: Option<&str>, tag: Option<&str>) -> Option<String> {
    file.filter(|v| version_numbers(v).is_some())
        .or(tag.map(|t| t.trim_start_matches('v')).filter(|t| !t.is_empty()))
        .or(file)
        .map(|v| clean_text(v, MAX_VERSION_CHARS))
}

/// An error again, for the apps that share the project it came from.
fn again(e: &Error) -> Error {
    match e {
        Error::Cancelled => Error::Cancelled,
        Error::ProjectGone => Error::ProjectGone,
        Error::RateLimited(at) => Error::RateLimited(*at),
        Error::HttpStatus(c) => Error::HttpStatus(*c),
        Error::BadAnswer => Error::BadAnswer,
        Error::PrivateAddress => Error::PrivateAddress,
        _ => Error::Offline,
    }
}
