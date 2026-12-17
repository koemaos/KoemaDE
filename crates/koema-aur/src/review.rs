//! What the person is shown before accepting: the findings of `scan`, what the AUR says about the
//! package, and, when an earlier recipe was accepted, what changed.
//!
//! Nothing here says "safe". The findings are what a text reader could see; a recipe with none is a
//! recipe the reader saw nothing in, and `Review::CAVEAT` is for the interface to show next to it.

use gettextrs::gettext;

use crate::{
    Aur,
    error::Error,
    marks::visible,
    recipe::{Recipe, export},
    rpc::Package,
    sandbox::{ARCHIVE_LIMITS, Job, Limits, Work, run},
    scan::{Finding, scan},
    store::Accepted,
};

pub use crate::scan::Severity;

const DIFF: &str = "/usr/bin/diff";
const MAX_DIFF_LINES: usize = 2000;
const DAY: i64 = 86400;

#[derive(Debug)]
pub struct Review {
    /// Most serious first.
    pub findings: Vec<Finding>,
    /// Where the sources come from.
    pub hosts: Vec<String>,
    /// Files that run on the machine (install scriptlets, scripts): read them first.
    pub runs: Vec<String>,
    /// Against the recipe accepted before, when there is one.
    pub change: Option<Change>,
}

#[derive(Debug)]
pub struct Change {
    pub from_version: String,
    pub to_version: String,
    /// The maintainer is not the one who was there when the earlier recipe was accepted.
    pub maintainer_changed: bool,
    /// `diff -ruN`, through `marks::visible` and cut at `MAX_DIFF_LINES`; empty when nothing changed.
    pub diff: String,
    pub identical: bool,
}

impl Review {
    /// To be shown wherever the findings are, whether there are none or many.
    pub fn caveat() -> String {
        gettext(
            "Isto é o que uma leitura automática do texto pôde ver. Não ver nada não quer dizer que a receita seja segura: o código baixado na montagem, o que se monta por variáveis e o que está nas fontes ficam fora da vista.",
        )
    }
}

fn metadata(info: &Package, previous: Option<&Accepted>, now: i64, out: &mut Vec<Finding>) -> bool {
    let mut add = |id, severity, title: String, detail: String| {
        out.push(Finding { id, severity, file: String::new(), line: 0, title, detail, excerpt: String::new() })
    };
    let age = (info.first_submitted > 0).then(|| (now - info.first_submitted) / DAY);
    let hours = (info.last_modified > 0).then(|| (now - info.last_modified) / 3600);
    let mut changed = false;
    match (&info.maintainer, previous.and_then(|p| p.record.maintainer.as_ref())) {
        (None, _) => add("orphaned", Severity::Warning, gettext("Ninguém mantém este pacote"),
            gettext("Pacotes sem dono podem ser adotados por qualquer pessoa, e ninguém vigia problemas.")),
        (Some(now_m), Some(was)) if now_m != was => {
            changed = true;
            add("maintainer-changed", Severity::Warning, gettext("O mantenedor mudou"),
                gettext("Era {}, agora é {}. Assumir um pacote abandonado é um jeito conhecido de colocar código mau.").replacen("{}", was, 1).replacen("{}", now_m, 1));
        }
        _ => {}
    }
    if previous.is_some() && info.maintainer.is_none() && previous.is_some_and(|p| p.record.maintainer.is_some()) {
        changed = true;
    }
    if age.is_some_and(|d| d < 30) {
        add("new-package", Severity::Warning, gettext("Este pacote é muito novo"),
            gettext("Foi enviado há menos de 30 dias; poucas pessoas o viram."));
    }
    if hours.is_some_and(|h| h < 72) && age.is_none_or(|d| d >= 30) {
        add("recent-change", Severity::Info, gettext("Este pacote mudou há muito pouco tempo"),
            gettext("A última mudança tem menos de 3 dias. Atualizações maliciosas costumam ser achadas e removidas em dias."));
    }
    if info.votes < 3 && info.popularity < 0.05 {
        add("few-users", Severity::Info, gettext("Quase ninguém usa este pacote"),
            gettext("Tem menos de 3 votos. Problemas em pacotes pouco usados demoram mais a ser notados."));
    }
    if info.out_of_date.is_some() {
        add("out-of-date", Severity::Info, gettext("Marcado como desatualizado"),
            gettext("Alguém avisou que há versão nova do projeto; a receita ainda não a acompanha."));
    }
    changed
}

impl Aur {
    /// `info` is what the AUR says now (for the maintainer, the dates and the votes), `previous` the
    /// recipe the person accepted before, `now` seconds since 1970.
    pub fn review(&self, recipe: &Recipe, info: Option<&Package>, previous: Option<&Accepted>, now: i64) -> Result<Review, Error> {
        let scanned = scan(recipe);
        let mut findings = scanned.findings;
        let maintainer_changed = info.is_some_and(|i| metadata(i, previous, now, &mut findings));
        findings.sort_by_key(|f| std::cmp::Reverse(f.severity));
        let change = match previous {
            Some(p) => {
                let identical = p.recipe.digest == recipe.digest;
                Some(Change {
                    from_version: p.record.version.clone(),
                    to_version: recipe.srcinfo.version.clone(),
                    maintainer_changed,
                    diff: if identical { String::new() } else { self.diff(&p.recipe, recipe)? },
                    identical,
                })
            }
            None => None,
        };
        Ok(Review { findings, hosts: scanned.hosts, runs: scanned.runs, change })
    }

    /// `diff -ruN old new`, run on its own in the sandbox, with no network and no way to write outside its folder.
    fn diff(&self, old: &Recipe, new: &Recipe) -> Result<String, Error> {
        let work = Work::new(&self.work)?;
        export(&old.files, &work.dir.join("old"))?;
        export(&new.files, &work.dir.join("new"))?;
        let job = Job {
            network: false,
            build_env: None,
            binds: vec![(work.dir.join("old"), "/d/old".into(), false), (work.dir.join("new"), "/d/new".into(), false)],
            chdir: "/d".into(),
            env: Vec::new(),
            argv: [DIFF, "-ruN", "-U3", "old", "new"].map(String::from).to_vec(),
            watch: None,
        };
        let limits = Limits { flood: 4 * 1024 * 1024, ..ARCHIVE_LIMITS };
        let mut lines: Vec<String> = Vec::new();
        let ran = run(&job, &limits, &gio::Cancellable::new(), &mut |l| {
            if lines.len() <= MAX_DIFF_LINES {
                lines.push(visible(l));
            }
        });
        // more output than the sandbox allows is only a cut diff
        if let Err(e) = &ran
            && !matches!(e, Error::TooMuchOutput)
        {
            return ran.map(|_| String::new());
        }
        let cut = lines.len() > MAX_DIFF_LINES;
        lines.truncate(MAX_DIFF_LINES);
        let mut text = lines.join("\n");
        if cut || ran.is_err() {
            text += &format!("\n{}", gettext("[a diferença foi cortada aqui]"));
        }
        Ok(text)
    }
}
