//! The Atualizações page, in the Sistema group after Usuários: the system's updates, which are
//! PackageKit's (its `alpm` backend, on Arch). It has no option cards and no file: the model is
//! [`koema_shell::updates`], and the view of its own is `src/atualizacoes_view.rs`. What is of a
//! system service is read and changed in the service, nothing is written to `~/.config/koema/`
//! (ADR 0008).
//!
//! There is no choosing a package: the system is only updated whole, because a partial upgrade is
//! not supported on Arch (and the backend upgrades everything whatever it is given).

use gettextrs::gettext;

use crate::Page;

pub const ID: &str = "atualizacoes";

pub fn page() -> Page {
    Page {
        id: ID,
        group: gettext("Sistema"),
        icon: "software-update-available-symbolic",
        name: gettext("Atualizações"),
        about: gettext("Procura e instala as atualizações do sistema e dos aplicativos."),
        settings: Vec::new(),
        preview: None,
        tiling: None,
    }
}

/// The `pacman.conf` the page reads for the packages it holds back: `KOEMA_PACMAN_CONF` names
/// another (the tests' own), else the system's.
pub fn pacman_conf() -> std::path::PathBuf {
    std::env::var_os("KOEMA_PACMAN_CONF")
        .unwrap_or_else(|| koema_shell::updates::PACMAN_CONF.into())
        .into()
}

/// Whether this is the live session of the image: archiso's folder is there, the sign the installer
/// goes by too. `KOEMA_LIVE_SESSION` names another (the tests' own).
pub fn live_session() -> bool {
    let folder = std::env::var_os("KOEMA_LIVE_SESSION").unwrap_or_else(|| "/run/archiso".into());
    std::path::Path::new(&folder).is_dir()
}

/// Why there is no "Atualizar tudo" in the live session: the installer copies the image, not what is
/// running, and what is written there takes memory.
pub fn live_text() -> String {
    gettext("Na sessão ao vivo não há o que atualizar; instale o KoemaOS primeiro.")
}

// What the page adds for the Fontes of the Loja besides the system: one small model
// for what the three have in common, and one for what each of Flatpak and the AppImages shows.
// Nothing here touches a file, the network or a window: the view asks the libraries and hands the
// answers over.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use koema_appimage as appimage;
use koema_flatpak as flatpak;

/// A Fonte with a section of its own, in the order "Atualizar tudo" goes through them: the system
/// first, because the others may need what it brings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Fonte {
    Sistema,
    Flatpak,
    AppImage,
}

impl Fonte {
    pub fn name(self) -> String {
        match self {
            Self::Sistema => gettext("Sistema"),
            Self::Flatpak => gettext("Flatpak"),
            Self::AppImage => gettext("AppImages"),
        }
    }
}

/// Where one Fonte is in a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Waiting,
    Running,
    Done,
    /// What went wrong, in plain words.
    Failed(String),
    /// Cancelled before its turn.
    NotRun,
}

/// "Atualizar tudo", or the button of one section: the Fontes with something to update, one at a
/// time and in order. One that fails does not stop the others.
#[derive(Debug, Clone, Default)]
pub struct Sequence {
    steps: Vec<(Fonte, Step)>,
}

impl Sequence {
    /// A run over `fontes` (each once, in the order of [`Fonte`]); those with nothing to update are
    /// not given.
    pub fn new(fontes: impl IntoIterator<Item = Fonte>) -> Self {
        let mut fontes: Vec<Fonte> = fontes.into_iter().collect();
        fontes.sort();
        fontes.dedup();
        Self { steps: fontes.into_iter().map(|f| (f, Step::Waiting)).collect() }
    }

    /// The Fonte whose turn it is, now running; `None` while one runs and when none is left.
    pub fn next(&mut self) -> Option<Fonte> {
        if self.steps.iter().any(|(_, step)| *step == Step::Running) {
            return None;
        }
        let (fonte, step) = self.steps.iter_mut().find(|(_, step)| *step == Step::Waiting)?;
        *step = Step::Running;
        Some(*fonte)
    }

    /// The running Fonte ended, well or not (`Err` has the words for the person).
    pub fn finish(&mut self, fonte: Fonte, result: Result<(), String>) {
        if let Some((_, step)) = self.steps.iter_mut().find(|(f, step)| *f == fonte && *step == Step::Running) {
            *step = result.map_or_else(Step::Failed, |()| Step::Done);
        }
    }

    /// Nobody else gets a turn; the one that runs is told to stop by whoever runs it.
    pub fn cancel(&mut self) {
        for (_, step) in &mut self.steps {
            if *step == Step::Waiting {
                *step = Step::NotRun;
            }
        }
    }

    pub fn is_over(&self) -> bool {
        !self.steps.iter().any(|(_, step)| matches!(step, Step::Waiting | Step::Running))
    }

    pub fn is_running(&self) -> bool {
        !self.is_over()
    }

    pub fn steps(&self) -> &[(Fonte, Step)] {
        &self.steps
    }

    /// What went and what did not, a line for each Fonte.
    pub fn summary(&self) -> Vec<String> {
        self.steps
            .iter()
            .map(|(fonte, step)| {
                let what = match step {
                    Step::Waiting | Step::Running => return fonte.name(),
                    Step::Done => gettext("atualizado"),
                    Step::Failed(why) => gettext("não foi atualizado ({})").replacen("{}", why, 1),
                    Step::NotRun => gettext("não foi feito"),
                };
                format!("{}: {what}", fonte.name())
            })
            .collect()
    }
}

/// What the page knows of one Fonte's updates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Look {
    Looking,
    UpToDate,
    /// There is something to show: updates, or what cannot be updated and is said.
    Found,
    Failed(String),
}

/// The one quiet line for the Fontes with nothing to show but that they are looked at or up to date,
/// in place of a box each.
pub fn quiet_text(looks: &[(Fonte, Look)]) -> String {
    looks
        .iter()
        .filter_map(|(fonte, look)| match (fonte, look) {
            (Fonte::Flatpak, Look::Looking) => Some(gettext("Procurando atualizações do Flatpak.")),
            (Fonte::AppImage, Look::Looking) => Some(gettext("Procurando atualizações dos AppImages.")),
            (Fonte::Flatpak, Look::UpToDate) => Some(gettext("O Flatpak está atualizado.")),
            (Fonte::AppImage, Look::UpToDate) => Some(gettext("Os AppImages estão atualizados.")),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// An app of Flatpak that has a newer version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlatpakRow {
    pub id: String,
    pub name: String,
    /// The one installed: the library does not know the new one.
    pub version: Option<String>,
    pub download: u64,
    /// What the new version asks for that the old one did not, in the library's sentences. Not
    /// empty: the person confirms this one before it goes.
    pub asks: Vec<String>,
}

/// What Flatpak has to say: the apps with an update, one line for the runtimes that come along,
/// what is not maintained and what the person masked (those two are said and not updated).
#[derive(Debug, Clone)]
pub struct FlatpakPage {
    pub rows: Vec<FlatpakRow>,
    /// Runtimes and extensions that are updated or installed with the apps.
    pub components: usize,
    pub end_of_life: Vec<(String, String)>,
    pub masked: Vec<String>,
    /// What was shown, and what runs is only ever this.
    plan: flatpak::Plan,
    /// Ids of the updates that are not apps (run one by one when the whole plan cannot go).
    runtimes: Vec<String>,
    /// Apps with an update that is held back: not maintained, or masked.
    held: HashSet<String>,
}

impl FlatpakPage {
    pub fn new(updates: &flatpak::Updates, installed: &[flatpak::Installed]) -> Self {
        let app = |kind| kind == flatpak::Kind::App;
        let named = |id: &str| installed.iter().find(|i| i.id == id && app(i.kind));
        let mut page = FlatpakPage {
            rows: Vec::new(),
            components: updates.plan.operations.iter().filter(|o| !app(o.kind) && o.action != flatpak::Action::Remove).count(),
            end_of_life: updates.end_of_life.iter().filter(|i| app(i.kind)).map(|i| (i.name.clone(), i.eol.clone().unwrap_or_default())).collect(),
            masked: updates.masked.iter().filter(|i| app(i.kind)).map(|i| i.name.clone()).collect(),
            plan: updates.plan.clone(),
            runtimes: Vec::new(),
            held: HashSet::new(),
        };
        for update in &updates.available {
            let op = &update.operation;
            if !app(op.kind) {
                page.runtimes.push(op.id.clone());
            } else if update.eol.is_some() || update.masked {
                page.held.insert(op.id.clone());
            } else {
                let found = named(&op.id);
                page.rows.push(FlatpakRow {
                    id: op.id.clone(),
                    name: found.map_or_else(|| op.id.clone(), |i| i.name.clone()),
                    version: found.and_then(|i| i.version.clone()),
                    download: op.download,
                    asks: update.new_permissions.iter().map(|p| p.sentence.clone()).collect(),
                });
            }
        }
        page
    }

    pub fn look(&self) -> Look {
        let nothing = self.rows.is_empty() && self.components == 0 && self.end_of_life.is_empty() && self.masked.is_empty();
        if nothing { Look::UpToDate } else { Look::Found }
    }

    /// Whether there is anything to update (what is only said does not count).
    pub fn has_updates(&self) -> bool {
        !self.rows.is_empty() || !self.runtimes.is_empty()
    }

    /// Whether something can go now: an app that waits for its yes has a button of its own.
    pub fn ready(&self) -> bool {
        !self.runtimes.is_empty() || self.rows.iter().any(|row| row.asks.is_empty())
    }

    /// Whether some app waits for its yes.
    pub fn waits(&self) -> bool {
        self.rows.iter().any(|row| !row.asks.is_empty())
    }

    /// Bytes to download, as the plan says.
    pub fn download(&self) -> u64 {
        self.plan.download
    }

    /// How to run what is shown: `None` is the whole plan, as it was shown. Once an app waits for
    /// its confirmation (or one is held back) the plan is cut app by app: the ids to run, each with a
    /// plan of its own that [`allowed`](Self::allowed) checks.
    pub fn units(&self, confirmed: &HashSet<String>) -> Option<Vec<String>> {
        let waiting = |row: &FlatpakRow| !row.asks.is_empty() && !confirmed.contains(&row.id);
        if self.held.is_empty() && !self.rows.iter().any(waiting) {
            return None;
        }
        let apps = self.rows.iter().filter(|row| !waiting(row)).map(|row| row.id.clone());
        Some(apps.chain(self.runtimes.iter().cloned()).collect())
    }

    /// The plan to run as it was shown.
    pub fn plan(&self) -> &flatpak::Plan {
        &self.plan
    }

    /// Whether a plan made for one id is something that was shown: every step of it was in the plan
    /// the person saw (same commit), and none is of an app that is held back or that still waits
    /// for its confirmation.
    pub fn allowed(&self, steps: &[flatpak::Operation], confirmed: &HashSet<String>) -> bool {
        steps.iter().all(|step| {
            let waiting = self.rows.iter().any(|row| row.id == step.id && !row.asks.is_empty() && !confirmed.contains(&row.id));
            !waiting && !self.held.contains(&step.id) && self.plan.operations.iter().any(|shown| shown.key() == step.key())
        })
    }
}

/// An AppImage that is on the page: it has a newer version, or it was just updated and can still go
/// back, or its Origem could not be asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppImageRow {
    pub id: String,
    pub name: String,
    pub icon: Option<PathBuf>,
    /// "GitHub · dono/projeto".
    pub origin: String,
    pub version: Option<String>,
    pub new_version: Option<String>,
    pub size: Option<u64>,
    /// Opened right now: its file is swapped at once and the new one is used from the next opening.
    pub running: bool,
    /// The library keeps the file it had before, until the new one opens once.
    pub can_revert: bool,
    /// The Origem's answer when it could not be had, in the library's words ("tente às 15:40").
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct AppImagePage {
    pub rows: Vec<AppImageRow>,
    /// Names of the apps with no Origem, which the page says in one folded line.
    pub without_origin: Vec<String>,
    /// How many have an Origem and are on the latest.
    pub up_to_date: usize,
}

impl AppImagePage {
    /// The page of `records` (the store's) and what their Origens answered. `running` and `icon`
    /// are asked of the file system by the caller.
    pub fn new(
        records: &[appimage::Record],
        checked: Vec<appimage::forge::Checked>,
        running: &dyn Fn(&appimage::Record) -> bool,
        icon: &dyn Fn(&appimage::Record) -> Option<PathBuf>,
    ) -> Self {
        let mut page = Self::default();
        for record in records {
            let Some(origin) = &record.origin else {
                page.without_origin.push(record.name.clone());
                continue;
            };
            let answer = checked.iter().find(|(id, _)| *id == record.id).map(|(_, answer)| answer);
            let mut row = AppImageRow {
                id: record.id.clone(),
                name: record.name.clone(),
                icon: icon(record),
                origin: origin_text(origin),
                version: appimage::shown_version(record.version.as_deref(), record.tag.as_deref()),
                new_version: None,
                size: None,
                running: running(record),
                can_revert: record.previous.is_some(),
                problem: None,
            };
            match answer {
                Some(Ok(Some(update))) => {
                    row.new_version = appimage::shown_version(update.offer.version.as_deref(), update.offer.tag.as_deref());
                    row.size = update.offer.size;
                }
                Some(Err(e)) => row.problem = Some(e.to_string()),
                _ if !row.can_revert => {
                    page.up_to_date += 1;
                    continue;
                }
                _ => {}
            }
            page.rows.push(row);
        }
        page
    }

    pub fn updatable(&self) -> impl Iterator<Item = &AppImageRow> {
        self.rows.iter().filter(|row| row.new_version.is_some())
    }

    pub fn has_updates(&self) -> bool {
        self.updatable().next().is_some()
    }

    pub fn look(&self) -> Look {
        if self.rows.is_empty() { Look::UpToDate } else { Look::Found }
    }
}

fn origin_text(origin: &appimage::Origin) -> String {
    let forge = match origin.forge {
        appimage::Forge::Github => "GitHub",
        appimage::Forge::Gitlab => "GitLab",
        appimage::Forge::Codeberg => "Codeberg",
    };
    format!("{forge} · {}", origin.project)
}

/// Whether some process runs `file`: its `exe` under `proc` is the file (or the file after it was
/// swapped for a newer one). A program that runs from inside the AppImage and not from the file is not
/// seen: the swap is safe either way, this only lets the page say that it takes effect at the next opening.
pub fn is_running(proc: &Path, file: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(proc) else { return false };
    entries.flatten().any(|entry| {
        let numbered = entry.file_name().to_str().is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
        numbered
            && std::fs::read_link(entry.path().join("exe")).is_ok_and(|exe| {
                exe == file || exe.to_str().is_some_and(|text| text.strip_suffix(" (deleted)").is_some_and(|s| Path::new(s) == file))
            })
    })
}
