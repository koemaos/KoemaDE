//! A made-up Flatpak for the window's tests: a catalogue of Flathub the test writes, a helper that
//! is a script of the test speaking the protocol of `koema-flatpak-ajudante`, and the folders it
//! works in. Nothing here is this machine's flatpak, Flathub or catalogue: the Loja is pointed at
//! the script by `KOEMA_LOJA_FLATPAK_AJUDANTE` (a test build without it finds no helper at all),
//! and every call the script gets is written to `calls.log`, so that a test can say what the Loja
//! asked of Flatpak, and that with the Fonte off it asked nothing.
#![allow(dead_code)]

use std::{
    fs,
    path::{Path, PathBuf},
};

use koema_flatpak::{Action, Installed, Kind, Operation, Remote, State, protocol::Reply};

/// How the `flathub` remote of the made-up machine is.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Hub {
    #[default]
    Absent,
    Real,
    /// A remote called `flathub` that is not Flathub's.
    Wrong,
}

/// An app of the made-up Flathub.
#[derive(Clone)]
pub struct HubApp {
    pub id: &'static str,
    pub name: &'static str,
    pub summary: &'static str,
    pub version: &'static str,
    /// Extra markup of the component (`<custom>` of the mark, a licence...).
    pub extra: &'static str,
}

impl HubApp {
    pub fn new(id: &'static str, name: &'static str) -> Self {
        Self { id, name, summary: "Um aplicativo do Flathub", version: "2.0", extra: "" }
    }
}

pub const VERIFIED: &str = "<custom><value key=\"flathub::verification::verified\">true</value>\
    <value key=\"flathub::verification::method\">website</value>\
    <value key=\"flathub::verification::website\">faisca.invalid</value></custom>";

#[derive(Clone, Default)]
pub struct Inst {
    pub id: &'static str,
    pub name: &'static str,
    pub size: u64,
    pub eol: Option<&'static str>,
}

#[derive(Clone, Default)]
pub struct FlatSetup {
    /// The Flatpak library is on the machine.
    pub present: bool,
    pub hub: Hub,
    /// Flathub's catalogue is on disk, with these apps.
    pub apps: Vec<HubApp>,
    pub installed: Vec<Inst>,
    /// The catalogue was last refreshed more than a day ago.
    pub stale: bool,
    /// The address of the server of the statistics.
    pub stats: Option<String>,
    /// More components of the repositories' catalogue (their own file, from an Arch repository).
    pub repo_extra: Vec<String>,
    /// The data folders of these apps exist, with a file in each.
    pub data: Vec<&'static str>,
    /// A measurement by hand: the catalogue of Flathub is this folder of the machine (read, never
    /// written), linked in place of the made-up one.
    pub real_catalogue: Option<PathBuf>,
    /// More files for the helper's folder (`fail-Refresh`, `delay-State`...).
    pub files: Vec<(&'static str, String)>,
}

/// A desktop application of a repository.
pub fn repo_app(id: &str, name: &str, package: &str, extra: &str) -> String {
    format!(
        "<component type=\"desktop-application\"><id>{id}</id><pkgname>{package}</pkgname><name>{name}</name>\
         <summary>Resumo de {name}</summary><categories><category>Utility</category></categories>{extra}</component>"
    )
}

fn esc(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn component(app: &HubApp) -> String {
    format!(
        "<component type=\"desktop-application\"><id>{id}</id><name>{name}</name><summary>{summary}</summary>\
         <categories><category>Utility</category></categories>\
         <icon type=\"cached\" width=\"128\" height=\"128\">{id}.png</icon>\
         <releases><release version=\"{version}\" date=\"2026-11-02\"/></releases>{extra}\
         <bundle type=\"flatpak\" runtime=\"org.x.Platform/x86_64/1\">app/{id}/x86_64/stable</bundle></component>",
        id = app.id,
        name = esc(app.name),
        summary = esc(app.summary),
        version = app.version,
        extra = app.extra,
    )
}

/// The remote as the helper reports it.
fn remote(real: bool) -> Remote {
    Remote { name: "flathub".into(), title: "Flathub".into(), url: "https://dl.flathub.org/repo/".into(), gpg_verify: real, disabled: false, real_flathub: real }
}

pub fn state(path: &Path, present: bool, hub: Hub, installed: &[Inst]) -> State {
    State {
        flatpak: present,
        version: present.then(|| "1.16.1".to_owned()),
        path: present.then(|| path.to_owned()),
        remotes: match hub {
            Hub::Absent => Vec::new(),
            Hub::Real => vec![remote(true)],
            Hub::Wrong => vec![remote(false)],
        },
        installed: installed
            .iter()
            .map(|app| Installed {
                id: app.id.into(),
                name: app.name.into(),
                kind: Kind::App,
                arch: "x86_64".into(),
                branch: "stable".into(),
                version: Some("1.0".into()),
                size: app.size,
                remote: "flathub".into(),
                commit: "aa".into(),
                eol: app.eol.map(str::to_owned),
                eol_rebase: None,
                pinned: false,
                masked: false,
            })
            .collect(),
    }
}

pub fn state_json(path: &Path, present: bool, hub: Hub, installed: &[Inst]) -> String {
    serde_json::to_string(&Reply::State(state(path, present, hub, installed))).unwrap()
}

/// What a plan lists: the app, and a runtime that comes along.
pub fn operations(id: &str, action: Action, metadata: &str, with_runtime: bool) -> Vec<Operation> {
    let op = |kind, id: &str, download: u64, on_disk: u64, metadata: &str| Operation {
        action,
        kind,
        id: id.into(),
        arch: "x86_64".into(),
        branch: "stable".into(),
        remote: "flathub".into(),
        commit: "ab".into(),
        download,
        on_disk,
        eol: None,
        eol_rebase: None,
        metadata: metadata.into(),
        old_metadata: String::new(),
    };
    let mut ops = Vec::new();
    if with_runtime {
        ops.push(op(Kind::Runtime, "org.x.Platform", 320_000_000, 900_000_000, "[Runtime]\nname=org.x.Platform\n"));
    }
    ops.push(op(Kind::App, id, 120_000_000, 400_000_000, metadata));
    ops
}

pub fn plan_json(ops: Vec<Operation>) -> String {
    serde_json::to_string(&Reply::Planned(ops)).unwrap()
}

/// What a typical app asks for: the network, the display, the home folder.
pub const METADATA: &str = "[Application]\nname=org.lagoa.Faisca\nruntime=org.x.Platform/x86_64/1\n\n\
    [Context]\nshared=network;\nsockets=x11;\nfilesystems=home;\n";

/// Writes the made-up world of Flatpak under `dir/flat`, and the catalogue of the repositories'
/// extra file in `catalog`. Returns `dir/flat`.
pub fn build(dir: &Path, cache: &Path, catalog: &Path, setup: &FlatSetup) -> PathBuf {
    let flat = dir.join("flat");
    // the installation: its path, and the catalogue of Flathub where Flatpak keeps it
    let inst = flat.join("installation");
    let active = inst.join("appstream/flathub/x86_64/active");
    fs::create_dir_all(&active).unwrap();
    fs::create_dir_all(flat.join("exports/share/applications")).unwrap();
    fs::create_dir_all(flat.join("var-app")).unwrap();
    for id in &setup.data {
        let folder = flat.join("var-app").join(id);
        fs::create_dir_all(folder.join("config")).unwrap();
        fs::write(folder.join("config/settings"), vec![b'x'; 2048]).unwrap();
    }
    if let Some(real) = &setup.real_catalogue {
        fs::remove_dir_all(&active).unwrap();
        std::os::unix::fs::symlink(real, &active).unwrap();
    } else if !setup.apps.is_empty() {
        let xml = format!(
            "<?xml version=\"1.0\"?>\n<components version=\"0.8\" origin=\"flatpak\">\n{}\n</components>",
            setup.apps.iter().map(component).collect::<String>()
        );
        crate::fixture::write_gz(&active.join("appstream.xml.gz"), &xml);
        for app in &setup.apps {
            crate::fixture::draw_icon(&active.join("icons/128x128").join(format!("{}.png", app.id)), app.name);
        }
    }
    if !setup.repo_extra.is_empty() {
        let xml = format!(
            "<?xml version=\"1.0\"?>\n<components version=\"1.0\" origin=\"archlinux-arch-extra\">\n{}\n</components>",
            setup.repo_extra.concat()
        );
        crate::fixture::write_gz(&catalog.join("xml/archlinux-arch-extra.xml.gz"), &xml);
    }
    fs::write(flat.join("state.json"), state_json(&inst, setup.present, setup.hub, &setup.installed)).unwrap();
    fs::write(flat.join("reply-refresh.json"), serde_json::to_string(&Reply::Refreshed(koema_flatpak::Catalogue { changed: false, dir: active })).unwrap()).unwrap();
    fs::write(flat.join("plan-install.json"), plan_json(operations("org.lagoa.Faisca", Action::Install, METADATA, true))).unwrap();
    fs::write(flat.join("plan-remove.json"), plan_json(operations("org.lagoa.Chama", Action::Remove, METADATA, true))).unwrap();
    fs::write(flat.join("helper"), HELPER).unwrap();
    for (name, text) in &setup.files {
        fs::write(flat.join(name), text).unwrap();
    }
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(flat.join("helper"), fs::Permissions::from_mode(0o755)).unwrap();
    }
    // the day of the last refresh
    let stamp = cache.join("koema-loja/flathub-refreshed");
    fs::create_dir_all(stamp.parent().unwrap()).unwrap();
    fs::write(&stamp, b"").unwrap();
    if setup.stale {
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 24 * 3600);
        fs::File::options().write(true).open(&stamp).unwrap().set_modified(old).unwrap();
    }
    flat
}

/// Every call the Loja made to the helper, one JSON line each.
pub fn calls(flat: &Path) -> Vec<String> {
    fs::read_to_string(flat.join("calls.log")).unwrap_or_default().lines().map(str::to_owned).collect()
}

pub fn calls_of(flat: &Path, command: &str) -> Vec<String> {
    calls(flat).into_iter().filter(|line| line.starts_with(&format!("\"{command}\"")) || line.starts_with(&format!("{{\"{command}\""))).collect()
}

/// Makes the file `name` in the helper's folder (the helper looks for these).
pub fn flag(flat: &Path, name: &str) {
    fs::write(flat.join(name), b"").unwrap();
}

pub fn write(flat: &Path, name: &str, text: &str) {
    fs::write(flat.join(name), text).unwrap();
}

/// The helper: one job per run, as `koema-flatpak-ajudante`. What it answers is in the files beside
/// it; `fail-<Command>` holds a reply that replaces the usual one; a `Run` goes on until `finish`
/// is there, and ends as cancelled when its standard input is closed.
const HELPER: &str = r#"#!/bin/bash
D="$(dirname "$0")"
read -r line
printf '%s\n' "$line" >> "$D/calls.log"
case "$line" in
  '"State"') cmd=State;;
  '"AddFlathub"') cmd=AddFlathub;;
  '{"Refresh"'*) cmd=Refresh;;
  '{"Plan"'*) cmd=Plan;;
  '{"Run"'*) cmd=Run;;
esac
kind=other
case "$line" in *'"Install"'*) kind=install;; *'"Remove"'*) kind=remove;; esac
reply() { cat "$1"; echo; }
[ -f "$D/delay-$cmd" ] && sleep "$(cat "$D/delay-$cmd")"
if [ -f "$D/fail-$cmd" ]; then reply "$D/fail-$cmd"; exit 0; fi
case "$cmd" in
  State) reply "$D/state.json";;
  AddFlathub)
    [ -f "$D/state-after-add.json" ] && cp "$D/state-after-add.json" "$D/state.json"
    echo '{"Added":false}';;
  Refresh) reply "$D/reply-refresh.json";;
  Plan) reply "$D/plan-$kind.json";;
  Run)
    if [ -f "$D/plan-changed" ]; then
      rm "$D/plan-changed"
      [ -f "$D/plan-install-2.json" ] && mv "$D/plan-install-2.json" "$D/plan-install.json"
      echo '{"Failed":{"failure":"PlanChanged","detail":""}}'; exit 0
    fi
    echo '{"Progress":{"index":0,"phase":"started","percent":0}}'
    while [ ! -f "$D/finish" ]; do
      p="$(cat "$D/percent" 2>/dev/null || echo 40)"
      echo '{"Progress":{"index":0,"phase":"working","percent":'"$p"'}}'
      read -r -t 0.2 _
      if [ $? -le 128 ] && [ ! -f "$D/finish" ]; then
        # the standard input was closed: the cancel
        touch "$D/cancelled"
        echo '{"Failed":{"failure":"Cancelled","detail":""}}'; exit 0
      fi
    done
    [ -d "$D/after-$kind" ] && cp -r "$D/after-$kind/." "$D/"
    echo '{"Progress":{"index":0,"phase":"finished","percent":100}}'
    echo '"Ran"';;
esac
"#;
