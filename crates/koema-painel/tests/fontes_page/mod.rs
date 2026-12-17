//! The Atualizações page with Flatpak and the AppImages on: the sections, "Atualizar tudo", the
//! new permissions waiting for a yes, a failure in the middle, `store.toml` followed, and leaving
//! the page. Each against the headless Koema Comp, by the accessibility tree and the keyboard.
//!
//! Nothing here reaches this machine. Flatpak is a script of the test that speaks the helper's
//! protocol (`KOEMA_PAINEL_FLATPAK`); the forges and the files are a server on this machine's
//! loopback (`KOEMA_PAINEL_REDE_LOCAL`); the kept AppImages are in the test's `XDG_DATA_HOME`; the
//! processes are a folder of the test's (`KOEMA_PAINEL_PROC`); PackageKit is the fake on a private
//! bus. Those variables, and the build that reads them (`test-server`), are the only way in.
use super::*;

use std::os::unix::fs::PermissionsExt;

use serde_json::{Value, json};

#[path = "../../../koema-appimage/tests/common/server.rs"]
mod server;
use server::{Resp, Server};

use koema_appimage::{Forge, Info, Origin, Placement, Provenance, Store};

const T1: &str = "2026-01-01T00:00:00Z";
const T2: &str = "2026-02-01T00:00:00Z";

/// `store.toml` of a runtime folder's config.
fn store_toml(runtime_dir: &Path, text: &str) {
    let config = runtime_dir.join("config/koema");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("store.toml"), text).unwrap();
}

const FLATPAK_ON: &str = "[sources]\nflatpak = true\n";
const APPIMAGE_ON: &str = "[sources]\nappimage = true\n[appimages]\nupdate_in_painel = true\n";

/// The fake `koema-flatpak-ajudante` and what it answers, in a folder of the runtime folder. The
/// script answers each job from files the test writes: `state.json`, `plan-all.json` and
/// `plan-<id>.json`; a run goes on only when `hold` is gone, fails when `fail` is there, and then
/// puts a `state.json.after` and a `plan-all.json.after`, if the test wrote them, in their place.
/// Everything it is asked is in `asked.log`, the runs in `ran.log`.
struct Flatpak {
    dir: PathBuf,
}

impl Flatpak {
    fn new(runtime_dir: &Path) -> Self {
        let dir = runtime_dir.join("flatpak-data");
        std::fs::create_dir_all(&dir).unwrap();
        let script = format!(
            r#"#!/bin/sh
D='{dir}'
read line
printf '%s\n' "$line" >> "$D/asked.log"
echo $$ > "$D/pid"
while [ -f "$D/hold-look" ]; do sleep 0.05; done
id=$(printf '%s' "$line" | sed -n 's/.*"Update":{{"id":"\([^"]*\)".*/\1/p')
case "$line" in
  '"State"') cat "$D/state.json" ;;
  '{{"Plan":'*) if [ -z "$id" ]; then cat "$D/plan-all.json"; else cat "$D/plan-$id.json"; fi ;;
  '{{"Run":'*)
    printf '%s\n' "$line" >> "$D/ran.log"
    printf '{{"Progress":{{"index":0,"phase":"working","percent":40}}}}\n'
    while [ -f "$D/hold" ]; do sleep 0.05; done
    if [ -f "$D/fail" ]; then
      printf '{{"Failed":{{"failure":"Offline","detail":""}}}}\n'
    else
      for f in state plan-all; do [ -f "$D/$f.json.after" ] && mv "$D/$f.json.after" "$D/$f.json"; done
      printf '"Ran"\n'
    fi ;;
esac
"#,
            dir = dir.display()
        );
        let helper = runtime_dir.join("flatpak-ajudante");
        std::fs::write(&helper, script).unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { dir }
    }

    fn write(&self, file: &str, json: Value) {
        std::fs::write(self.dir.join(file), format!("{json}\n")).unwrap();
    }

    fn log(&self, file: &str) -> Vec<Value> {
        let text = std::fs::read_to_string(self.dir.join(file)).unwrap_or_default();
        text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }

    /// The ids the runs went over, in order.
    fn ran(&self) -> Vec<String> {
        self.log("ran.log")
            .iter()
            .map(|run| run["Run"]["request"]["Update"]["id"].as_str().unwrap_or("todos").to_owned())
            .collect()
    }

    fn state(&self, installed: Vec<Value>) {
        let state = json!({"State": {"flatpak": true, "version": "1.16.0", "path": "/var/lib/flatpak", "remotes": [], "installed": installed}});
        self.write("state.json", state);
    }

    fn plan(&self, file: &str, operations: Vec<Value>) {
        self.write(file, json!({"Planned": operations}));
    }
}

fn installed(id: &str, name: &str, kind: &str, version: &str, eol: Option<&str>, masked: bool) -> Value {
    json!({"id": id, "name": name, "kind": kind, "arch": "x86_64", "branch": "stable", "version": version, "size": 1,
           "remote": "flathub", "commit": "00", "eol": eol, "eol_rebase": null, "pinned": false, "masked": masked})
}

fn operation(id: &str, kind: &str, action: &str, commit: &str, download: u64, old: &str, new: &str) -> Value {
    json!({"action": action, "kind": kind, "id": id, "arch": "x86_64", "branch": "stable", "remote": "flathub", "commit": commit,
           "download": download, "on_disk": download * 2, "eol": null, "eol_rebase": null, "metadata": new, "old_metadata": old})
}

const CALM: &str = "org.a.Calm";
const CAMERA: &str = "org.b.Camera";
const PLATFORM: &str = "org.freedesktop.Platform";

/// Two apps with an update (one asks for the camera and the rest), a runtime that comes along, one
/// that is not maintained and one that is masked.
fn flatpak_world(fake: &Flatpak) {
    fake.state(vec![
        installed(CALM, "Calmo", "app", "1.0", None, false),
        installed(CAMERA, "Câmera", "app", "2.0", None, false),
        installed(PLATFORM, "Plataforma", "runtime", "23.08", None, false),
        installed("org.d.Old", "Velho", "app", "0.3", Some("trocado pelo Novo"), false),
        installed("org.m.Held", "Preso", "app", "4.0", None, true),
    ]);
    let calm = operation(CALM, "app", "update", "a1", 10_000_000, "[Context]\nsockets=x11;\n", "[Context]\nsockets=x11;\n");
    let camera = operation(CAMERA, "app", "update", "b1", 5_000_000, "[Context]\nsockets=x11;\n", "[Context]\nsockets=x11;\ndevices=all;\n");
    let platform = operation(PLATFORM, "runtime", "update", "c1", 100_000_000, "", "");
    fake.plan("plan-all.json", vec![calm.clone(), camera.clone(), platform.clone()]);
    fake.plan(&format!("plan-{CALM}.json"), vec![calm]);
    fake.plan(&format!("plan-{CAMERA}.json"), vec![camera]);
    fake.plan(&format!("plan-{PLATFORM}.json"), vec![platform]);
}

/// The Fontes' files of a test, as [`open_updates_with`] prepares them.
fn prepare(name: &str, toml: &'static str, world: impl FnOnce(&Flatpak)) -> impl FnOnce(&Path) {
    let _ = name;
    move |runtime_dir: &Path| {
        let fake = Flatpak::new(runtime_dir);
        world(&fake);
        if !toml.is_empty() {
            store_toml(runtime_dir, toml);
        }
    }
}

fn flatpak_of(runtime_dir: &Path) -> Flatpak {
    Flatpak { dir: runtime_dir.join("flatpak-data") }
}

fn runtime_of(config: &Path) -> PathBuf {
    config.parent().unwrap().parent().unwrap().to_owned()
}

fn bar_fraction(page: &seen::Screen, seen: &Seen, name: &str) -> Option<f64> {
    page.find("progress bar", name).map(|bar| seen.value(bar))
}

/// With every Fonte off the page is the system's section and nothing else, and nothing of
/// Flatpak or of the AppImages is asked.
#[test]
fn with_every_fonte_off_the_page_is_as_it_was_and_asks_nothing() {
    let (mut koema_comp, mut painel, config, seen, _fake) = open_updates_with(
        "fontes-desligadas",
        Some(two_updates()),
        prepare("fontes-desligadas", "", flatpak_world),
    );
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the list", |page| page.says("2 atualizações · 120 MB"));
    assert!(page.find("button", "Atualizar tudo").is_some_and(|b| b.sensitive), "{}", page.dump());
    for absent in ["Atualizar o sistema", "Atualizar o Flatpak", "Atualizar os AppImages"] {
        assert!(page.find("button", absent).is_none(), "{absent}: {}", page.dump());
    }
    for absent in ["Tudo de uma vez", "Atualizações do Flatpak", "Atualizações dos AppImages", "O Flatpak está atualizado."] {
        assert!(!page.says(absent), "{absent}: {}", page.dump());
    }
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    assert!(flatpak_of(&runtime_of(&config)).log("asked.log").is_empty(), "the helper was never asked");
    assert_eq!(painel.ended, None);
}

/// Flatpak alone: the apps, the runtime as one line, what is held said, the app that asks for new
/// permissions waiting for its yes while the others go on, then that one by the keyboard.
#[test]
fn the_flatpak_section_waits_for_the_yes_of_an_update_that_asks_for_new_permissions() {
    let (mut koema_comp, mut painel, config, seen, _fake) = open_updates_with(
        "fontes-flatpak",
        Some(vec![]),
        prepare("fontes-flatpak", FLATPAK_ON, |fake| {
            flatpak_world(fake);
            std::fs::write(fake.dir.join("hold"), "").unwrap();
        }),
    );
    let fake = flatpak_of(&runtime_of(&config));
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the Flatpak list", |page| page.says("2 atualizações · 115 MB"));
    for text in [
        "Atualizações do Flatpak",
        "Calmo",
        "Versão instalada: 1.0 · 10 MB para baixar",
        "Câmera",
        "Pede permissões novas: Usa todos os dispositivos do computador.",
        "E mais 1 componente que os aplicativos usam, atualizado junto.",
        "Velho não é mais mantido e não recebe atualizações (trocado pelo Novo).",
        "Preso está travado e não se atualiza.",
    ] {
        assert!(page.says(text), "{text}: {}", page.dump());
    }
    // the runtime is a line and not a row; the held ones have no button of their own
    assert!(!page.says("Plataforma") && !page.says("Velho") && !page.says("Preso"), "{}", page.dump());
    assert_eq!(page.all("button").iter().filter(|b| b.name == "Aceitar e atualizar").count(), 1);
    // one thing to update: no "Atualizar tudo", and the system, which is up to date, has no button either
    assert!(page.find("button", "Atualizar tudo").is_none() && page.find("button", "Atualizar o sistema").is_none(), "{}", page.dump());
    // nothing was updated by itself
    assert!(fake.ran().is_empty());

    seen.click(page.find("button", "Atualizar o Flatpak").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "running", |page| {
        page.find("progress bar", "Andamento do Flatpak").is_some() && page.says("Atualizando · Calmo")
    });
    assert!(bar_fraction(&page, &seen, "Andamento do Flatpak").is_some_and(|f| f > 0.0 && f < 1.0), "{}", page.dump());
    // the buttons wait while it runs
    for button in ["Atualizar o Flatpak", "Aceitar e atualizar"] {
        assert!(page.find("button", button).is_some_and(|b| !b.sensitive), "{button}: {}", page.dump());
    }
    std::fs::write(
        fake.dir.join("plan-all.json.after"),
        format!("{}\n", json!({"Planned": [operation(CAMERA, "app", "update", "b1", 5_000_000, "[Context]\nsockets=x11;\n", "[Context]\nsockets=x11;\ndevices=all;\n")]})),
    )
    .unwrap();
    std::fs::remove_file(fake.dir.join("hold")).unwrap();
    let page = koema_comp.until(&mut painel, &seen, "the others updated", |page| {
        // with only the one that waits left, there is nothing for the section's own button to do
        page.says("Atualizado, menos o que pede permissões novas: esse espera a sua resposta.")
            && page.says("1 atualização · 5,0 MB")
            && page.find("progress bar", "Andamento do Flatpak").is_none()
            && page.find("button", "Atualizar o Flatpak").is_none()
    });
    // the ones that did not ask went one by one, each with a plan of its own; the camera did not
    assert_eq!(fake.ran(), [CALM, PLATFORM], "{}", page.dump());
    let planned = &fake.log("ran.log")[0]["Run"]["planned"];
    assert_eq!(planned[0]["reference"], "app/org.a.Calm/x86_64/stable", "what runs is what was planned: {planned}");
    assert!(page.says("Pede permissões novas: Usa todos os dispositivos do computador."));

    // the yes of that one, by the keyboard: Tab to its button and Enter
    std::fs::write(fake.dir.join("plan-all.json.after"), format!("{}\n", json!({"Planned": []}))).unwrap();
    koema_comp.tab_to(&mut painel, &seen, "button", "Aceitar e atualizar");
    koema_comp.type_key(&mut painel, ENTER);
    koema_comp.until(&mut painel, &seen, "the camera updated", |page| {
        page.says("O Flatpak está atualizado.") && page.says("Atualizado.")
    });
    assert_eq!(fake.ran(), [CALM, PLATFORM, CAMERA]);
    assert_eq!(painel.ended, None);
}

/// A failure of Flatpak is said in the library's words and the list stays for another try.
#[test]
fn a_failed_flatpak_update_says_why_and_stays() {
    let (mut koema_comp, mut painel, config, seen, _fake) = open_updates_with(
        "fontes-flatpak-falha",
        Some(vec![]),
        prepare("fontes-flatpak-falha", FLATPAK_ON, |fake| {
            flatpak_world(fake);
            // nothing asks for anything: the whole plan, as it was shown
            fake.plan("plan-all.json", vec![operation(CALM, "app", "update", "a1", 10_000_000, "", "")]);
            std::fs::write(fake.dir.join("fail"), "").unwrap();
        }),
    );
    let fake = flatpak_of(&runtime_of(&config));
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the list", |page| page.says("1 atualização · 10 MB"));
    seen.click(page.find("button", "Atualizar o Flatpak").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "the failure", |page| {
        page.says("Sem conexão com a internet, ou o Flathub não respondeu. Confira a rede e tente de novo.")
    });
    assert_eq!(fake.ran(), ["todos"], "the whole plan, once");
    assert!(page.says("Calmo") && page.find("button", "Atualizar o Flatpak").is_some_and(|b| b.sensitive), "{}", page.dump());
}

/// Leaving the page stops what is looking for updates: the helper is gone, and the page that is
/// opened again looks again.
#[test]
fn leaving_the_page_cancels_the_looking() {
    let (mut koema_comp, mut painel, config, seen, _fake) = open_updates_with(
        "fontes-sair",
        Some(vec![]),
        prepare("fontes-sair", FLATPAK_ON, |fake| {
            flatpak_world(fake);
            std::fs::write(fake.dir.join("hold-look"), "").unwrap();
        }),
    );
    let fake = flatpak_of(&runtime_of(&config));
    koema_comp.atualizacoes(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "looking", |page| page.says("Procurando atualizações do Flatpak."));
    let pid = loop {
        if let Ok(pid) = std::fs::read_to_string(fake.dir.join("pid")) {
            break pid.trim().to_owned();
        }
        koema_comp.wait(&mut painel, Duration::from_millis(50));
    };
    koema_comp.go(&mut painel, &seen, "rede");
    koema_comp.until(&mut painel, &seen, "the helper stopped", |_| !Path::new(&format!("/proc/{pid}")).exists());
    // back: it looks again (the first ask was cancelled, the page is not left with it)
    std::fs::remove_file(fake.dir.join("hold-look")).unwrap();
    koema_comp.atualizacoes(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the list", |page| page.says("2 atualizações · 115 MB"));
    assert_eq!(painel.ended, None);
}

/// `store.toml` saved while the page is open: the sections follow it.
#[test]
fn the_sections_follow_store_toml_while_the_page_is_open() {
    let (mut koema_comp, mut painel, config, seen, _fake) = open_updates_with(
        "fontes-store-toml",
        Some(vec![]),
        prepare("fontes-store-toml", "", flatpak_world),
    );
    let fake = flatpak_of(&runtime_of(&config));
    koema_comp.atualizacoes(&mut painel, &seen);
    koema_comp.until(&mut painel, &seen, "the system", |page| page.says("O sistema está atualizado"));
    assert!(fake.log("asked.log").is_empty());
    std::fs::write(config.join("store.toml"), FLATPAK_ON).unwrap();
    koema_comp.until(&mut painel, &seen, "Flatpak on", |page| page.says("2 atualizações · 115 MB"));
    std::fs::write(config.join("store.toml"), "").unwrap();
    let page = koema_comp.until(&mut painel, &seen, "Flatpak off", |page| !page.says("Atualizações do Flatpak"));
    assert!(!page.says("O Flatpak está atualizado."), "{}", page.dump());
    // the AppImages only while the Painel is to update them
    std::fs::write(config.join("store.toml"), "[sources]\nappimage = true\n").unwrap();
    koema_comp.wait(&mut painel, Duration::from_secs(1));
    let page = koema_comp.read(&mut painel, &seen);
    assert!(!page.says("Os AppImages estão atualizados.") && !page.says("Atualizações dos AppImages"), "{}", page.dump());
    std::fs::write(config.join("store.toml"), APPIMAGE_ON).unwrap();
    koema_comp.until(&mut painel, &seen, "the AppImages are looked at", |page| page.says("Os AppImages estão atualizados."));
}

/// The AppImages kept, with a world of the test's own: a server standing for GitHub, a store in the
/// runtime folder's data, a folder for the processes.
struct AppImages {
    server: Server,
    store: Store,
    proc: PathBuf,
}

fn unix(time: &str) -> i64 {
    glib::DateTime::from_iso8601(time, None).unwrap().to_unix()
}

impl AppImages {
    /// Before the Painel starts: the server, which it is told the port of (the variable is set
    /// by the harness's `painel` below through `rede_local`).
    fn new(runtime_dir: &Path) -> Self {
        let server = Server::start();
        std::fs::write(runtime_dir.join("rede-local"), server.port.to_string()).unwrap();
        let proc = runtime_dir.join("proc");
        std::fs::create_dir_all(&proc).unwrap();
        let store = Store::new(runtime_dir.join("data"), vec![]);
        Self { server, store, proc }
    }

    /// Keeps a harmless file as `name`, from `project` of GitHub at `tag`.
    fn keep(&self, runtime_dir: &Path, name: &str, project: Option<&str>, tag: &str, published: &str) -> String {
        let file = runtime_dir.join(format!("{name}.AppImage"));
        std::fs::write(&file, format!("harmless bytes of {name} {tag}")).unwrap();
        let info = Info {
            name: name.into(),
            comment: None,
            categories: Vec::new(),
            terminal: false,
            version: None,
            wm_class: None,
            icon: None,
            update_info: None,
            unread: None,
            icon_note: None,
        };
        let provenance = Provenance {
            came_from: "a test".into(),
            origin: project.map(|p| Origin { forge: Forge::Github, project: p.into() }),
            tag: project.map(|_| tag.to_owned()),
            published: project.map(|_| unix(published)),
            asset: Some(format!("{name}-1.0-x86_64.AppImage")),
        };
        let record = self.store.keep_with(&file, Placement::Copy, &info, provenance).unwrap();
        self.store.confirm_executable(&record.id).unwrap();
        record.id
    }

    /// The latest release of `project`: a new file served on a site of its own.
    fn release(&self, project: &str, name: &str, tag: &str, published: &str, size: usize) {
        let bytes = vec![b'x'; size];
        let sum = glib::compute_checksum_for_data(glib::ChecksumType::Sha256, &bytes).unwrap();
        let file = format!("{name}-2.0-x86_64.AppImage");
        self.server.set(&format!("/dl/{file}"), Resp::ok(bytes));
        let release = json!({"tag_name": tag, "published_at": published, "draft": false, "prerelease": false,
            "assets": [{"name": file, "size": size, "browser_download_url": self.server.url(4, &format!("/dl/{file}")), "digest": format!("sha256:{sum}")}]});
        self.server.set(&format!("/api/gh/repos/{project}/releases/latest"), Resp::json(release));
    }

    /// The file of an app, as a process would run it.
    fn run(&self, id: &str, pid: u32) {
        let file = self.store.folder(id).join("app.AppImage");
        std::fs::create_dir_all(self.proc.join(pid.to_string())).unwrap();
        std::os::unix::fs::symlink(file, self.proc.join(pid.to_string()).join("exe")).unwrap();
    }
}

#[test]
fn the_appimages_section_shows_each_origem_says_the_limits_and_updates_with_a_way_back() {
    let mut world = None;
    let (mut koema_comp, mut painel, _config, seen, _fake) = open_updates_with("fontes-appimage", Some(vec![]), |runtime_dir| {
        store_toml(runtime_dir, APPIMAGE_ON);
        let apps = AppImages::new(runtime_dir);
        let tool = apps.keep(runtime_dir, "Tool", Some("dono/tool"), "v1.0", T1);
        apps.keep(runtime_dir, "Limitado", Some("dono/limit"), "v1.0", T1);
        apps.keep(runtime_dir, "Solto", None, "", T1);
        apps.release("dono/tool", "Tool", "v2.0", T2, 3_000_000);
        apps.server.set("/api/gh/repos/dono/limit/releases/latest", Resp::status(429).header("Retry-After", "3600"));
        apps.run(&tool, 777);
        world = Some((apps, tool));
    });
    let (apps, tool) = world.unwrap();
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "the AppImages", |page| page.says("1 atualização · 3,0 MB"));
    for text in [
        "Atualizações dos AppImages",
        "Tool",
        "GitHub · dono/tool",
        "Versão 1.0 → 2.0 · 3,0 MB para baixar",
        "Está aberto agora. A versão nova já fica no lugar, mas o aplicativo só passa a usá-la quando você fechá-lo e abri-lo de novo.",
        "1 AppImage não se atualiza",
    ] {
        assert!(page.says(text), "{text}: {}", page.dump());
    }
    // the limit of the forge, as the library says it (the hour is the machine's)
    let limit = page.nodes().iter().find(|n| n.role == "label" && n.name.starts_with("O site limitou os pedidos; tente de novo às "));
    assert!(limit.is_some_and(|n| n.name.len() == "O site limitou os pedidos; tente de novo às 15:40.".len()), "{}", page.dump());
    // the ones that do not update are folded in a line, their names a click away
    assert!(!page.says("Solto"));
    seen.click(page.find("toggle button", "Mostrar quais").or(page.find("button", "Mostrar quais")).unwrap());
    koema_comp.until(&mut painel, &seen, "the names", |page| page.says("Solto"));
    assert!(page.find("button", "Voltar à versão anterior").is_none());
    assert!(apps.server.hits().iter().all(|path| !path.starts_with("/dl/")), "nothing was downloaded by itself");

    seen.click(page.find("button", "Atualizar os AppImages").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "updated", |page| {
        page.says("Atualizado.") && page.find("button", "Voltar à versão anterior").is_some()
    });
    assert!(page.says("A versão anterior fica guardada até a nova abrir uma vez."), "{}", page.dump());
    let record = apps.store.record(&tool).unwrap();
    assert_eq!((record.tag.as_deref(), record.previous.is_some()), (Some("v2.0"), true));
    // and the way back
    seen.click(page.find("button", "Voltar à versão anterior").unwrap());
    let page = koema_comp.until(&mut painel, &seen, "back", |page| {
        page.says("Voltou à versão anterior.") && page.says("Versão 1.0 → 2.0 · 3,0 MB para baixar")
    });
    assert_eq!(apps.store.record(&tool).unwrap().tag.as_deref(), Some("v1.0"), "{}", page.dump());
    assert_eq!(painel.ended, None);
}

/// "Atualizar tudo": the system first, then Flatpak (which fails), then the AppImages, which still
/// go; and at the end what went and what did not.
#[test]
fn atualizar_tudo_goes_in_order_and_a_failure_does_not_stop_the_others() {
    let mut world = None;
    let (mut koema_comp, mut painel, config, seen, fake) = open_updates_with("fontes-tudo", Some(two_updates()), |runtime_dir| {
        store_toml(runtime_dir, &format!("{FLATPAK_ON}{}", &APPIMAGE_ON.replace("[sources]\n", "")));
        let flatpak = Flatpak::new(runtime_dir);
        flatpak_world(&flatpak);
        flatpak.plan("plan-all.json", vec![operation(CALM, "app", "update", "a1", 10_000_000, "", "")]);
        std::fs::write(flatpak.dir.join("fail"), "").unwrap();
        let apps = AppImages::new(runtime_dir);
        apps.keep(runtime_dir, "Tool", Some("dono/tool"), "v1.0", T1);
        apps.release("dono/tool", "Tool", "v2.0", T2, 1_000);
        world = Some(apps);
    });
    let apps = world.unwrap();
    let flatpak = flatpak_of(&runtime_of(&config));
    let pk = fake.packagekit.as_ref().unwrap();
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "everything is looked at", |page| {
        page.says("2 atualizações · 120 MB") && page.says("1 atualização · 10 MB") && page.says("1 atualização · 1,0 kB")
    });
    // with other Fontes the system's button says what it does, and the whole is above it
    assert!(page.find("button", "Atualizar o sistema").is_some() && page.find("button", "Atualizar tudo").is_some(), "{}", page.dump());
    assert!(page.says("Atualiza o sistema, o Flatpak e os AppImages, um depois do outro, e diz no fim o que deu certo e o que não. Nada se atualiza sem o seu clique."));
    assert!(flatpak.ran().is_empty() && !apps.server.hits().iter().any(|p| p.starts_with("/dl/")));

    seen.click(page.find("button", "Atualizar tudo").unwrap());
    koema_comp.until(&mut painel, &seen, "the system asked", |_| pk.updating());
    // while the system runs nothing else does, and nothing can be pressed
    let page = koema_comp.read(&mut painel, &seen);
    for button in ["Atualizar tudo", "Atualizar o sistema", "Atualizar o Flatpak", "Atualizar os AppImages"] {
        assert!(page.find("button", button).is_some_and(|b| !b.sensitive), "{button}: {}", page.dump());
    }
    assert!(flatpak.ran().is_empty());
    pk.finish();
    koema_comp.until(&mut painel, &seen, "all done", |page| page.says("Sistema: atualizado\nFlatpak: não foi atualizado (Sem conexão com a internet, ou o Flathub não respondeu. Confira a rede e tente de novo.)\nAppImages: atualizado"));
    assert_eq!(flatpak.ran(), ["todos"]);
    assert!(apps.server.hits().iter().any(|path| path.starts_with("/dl/")), "the AppImages went on after the failure");
    assert_eq!(apps.store.record(&apps.store.list().unwrap()[0].id).unwrap().tag.as_deref(), Some("v2.0"));
    assert_eq!(painel.ended, None);
}

/// Not compared: pictures of the page with the Fontes on, in the dark and light looks, with the text
/// at 1.5 and in alto contraste, wide and narrow: `fontes-<state>-<look>-<larga|estreita>`. Run
/// with the folder for the PNGs in `KOEMA_PICTURES`:
///
/// `KOEMA_PICTURES=<folder> cargo test -p koema-painel --test with_koema_comp pictures_of_the_fontes -- --ignored`
fn shoot_looks(koema_comp: &mut KoemaComp, painel: &mut Painel, camera: &mut camera::Camera, config: &Path, state: &str, width: &str) {
    for (look, accessibility, shell) in LOOKS {
        std::fs::write(config.join("appearance.toml"), accessibility).unwrap();
        std::fs::write(config.join("shell.toml"), shell).unwrap();
        koema_comp.wait(painel, Duration::from_secs(2));
        shoot(koema_comp, painel, camera, &format!("fontes-{state}-{look}-{width}"));
        // the window is taller than the monitor on the page with everything: its end too
        koema_comp.scroll_the_page(painel, 10);
        shoot(koema_comp, painel, camera, &format!("fontes-{state}-{look}-{width}-fim"));
        koema_comp.scroll_the_page(painel, -10);
    }
}

fn pictures_of_the_fontes(narrow: bool) {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    let width = if narrow { "estreita" } else { "larga" };
    let name = format!("fotos-fontes-{width}");
    let mut world = None;
    let (mut koema_comp, mut painel, config, seen, fake) = open_updates_with(&name, Some(two_updates()), |runtime_dir| {
        store_toml(runtime_dir, &format!("{FLATPAK_ON}{}", APPIMAGE_ON.replace("[sources]\n", "")));
        let flatpak = Flatpak::new(runtime_dir);
        flatpak_world(&flatpak);
        std::fs::write(flatpak.dir.join("hold"), "").unwrap();
        let apps = AppImages::new(runtime_dir);
        let tool = apps.keep(runtime_dir, "Tool", Some("dono/tool"), "v1.0", T1);
        apps.keep(runtime_dir, "Limitado", Some("dono/limit"), "v1.0", T1);
        apps.keep(runtime_dir, "Solto", None, "", T1);
        apps.keep(runtime_dir, "Outro Solto", None, "", T1);
        apps.release("dono/tool", "Tool", "v2.0", T2, 48_000_000);
        apps.server.set("/api/gh/repos/dono/limit/releases/latest", Resp::status(429).header("Retry-After", "3600"));
        apps.run(&tool, 777);
        world = Some(apps);
    });
    let _apps = world.unwrap();
    let flatpak = flatpak_of(&runtime_of(&config));
    let pk = fake.packagekit.as_ref().unwrap();
    koema_comp.atualizacoes(&mut painel, &seen);
    let page = koema_comp.until(&mut painel, &seen, "everything", |page| {
        page.says("2 atualizações · 115 MB") && page.says("1 atualização · 48 MB") && page.says("2 atualizações · 120 MB")
    });
    if narrow {
        koema_comp.narrow(&mut painel);
    }
    shoot_looks(&mut koema_comp, &mut painel, &mut camera, &config, "tudo", width);
    seen.click(page.find("toggle button", "Mostrar quais").or(page.find("button", "Mostrar quais")).unwrap());
    koema_comp.until(&mut painel, &seen, "names", |page| page.says("Outro Solto, Solto"));
    shoot_looks(&mut koema_comp, &mut painel, &mut camera, &config, "dobrados", width);

    let page = koema_comp.read(&mut painel, &seen);
    seen.click(page.find("button", "Atualizar tudo").unwrap());
    koema_comp.until(&mut painel, &seen, "the system asked", |_| pk.updating());
    pk.progress(8, 40, "linux;6.2.1-1;x86_64;extra");
    koema_comp.until(&mut painel, &seen, "downloading", |page| page.says("Baixando · linux"));
    shoot_looks(&mut koema_comp, &mut painel, &mut camera, &config, "andamento-sistema", width);
    std::fs::write(flatpak.dir.join("fail"), "").unwrap();
    pk.finish();
    koema_comp.until(&mut painel, &seen, "Flatpak runs", |page| page.says("Atualizando · Calmo"));
    shoot_looks(&mut koema_comp, &mut painel, &mut camera, &config, "andamento-flatpak", width);
    std::fs::remove_file(flatpak.dir.join("hold")).unwrap();
    koema_comp.until(&mut painel, &seen, "the round is over", |page| {
        page.nodes().iter().any(|n| n.role == "label" && n.name.starts_with("Sistema: atualizado\nFlatpak: não foi atualizado"))
    });
    shoot_looks(&mut koema_comp, &mut painel, &mut camera, &config, "fim-da-rodada", width);
}

#[test]
#[ignore]
fn pictures_of_the_fontes_wide() {
    pictures_of_the_fontes(false);
}

#[test]
#[ignore]
fn pictures_of_the_fontes_narrow() {
    pictures_of_the_fontes(true);
}

/// The calm page (everything up to date) and the page where Flatpak could not be asked.
#[test]
#[ignore]
fn pictures_of_the_fontes_calm_and_failed() {
    let Some(mut camera) = camera::Camera::new() else {
        return;
    };
    for (state, with_helper) in [("calmo", true), ("falha-na-procura", false)] {
        let (mut koema_comp, mut painel, config, seen, _fake) = open_updates_with(&format!("fotos-fontes-{state}"), Some(vec![]), |runtime_dir| {
            store_toml(runtime_dir, &format!("{FLATPAK_ON}{}", APPIMAGE_ON.replace("[sources]\n", "")));
            if with_helper {
                let flatpak = Flatpak::new(runtime_dir);
                flatpak.state(vec![installed(CALM, "Calmo", "app", "1.0", None, false)]);
                flatpak.plan("plan-all.json", vec![]);
            }
            let apps = AppImages::new(runtime_dir);
            apps.keep(runtime_dir, "Tool", Some("dono/tool"), "v2.0", T2);
            apps.release("dono/tool", "Tool", "v2.0", T2, 1_000);
        });
        koema_comp.atualizacoes(&mut painel, &seen);
        koema_comp.until(&mut painel, &seen, state, |page| {
            page.says("O sistema está atualizado")
                && (page.says("O Flatpak está atualizado. Os AppImages estão atualizados.") || page.says("Não foi possível procurar atualizações do Flatpak."))
        });
        shoot_looks(&mut koema_comp, &mut painel, &mut camera, &config, state, "larga");
    }
}

mod aur;
