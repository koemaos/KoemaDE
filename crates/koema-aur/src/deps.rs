//! Dependencies: which are in the repositories (the caller installs them with PackageKit, in a
//! transaction of their own, signatures checked) and which are in the AUR (each of those needs its
//! own fetch, review and acceptance before it is built). When several packages could answer a need
//! and the person gave no answer, the walk picks one by a fixed rule and records it as a `Choice`
//! (the person may change it); an AUR pick still has its recipe shown and accepted before it is
//! built. The walk is bounded in depth and in count, and cycles are named, not followed.

use std::cmp::Ordering;

use crate::{
    Aur, Error,
    recipe::{Recipe, dep_name},
    rpc::valid_name,
    updates::vercmp,
};

pub const MAX_DEPTH: usize = 8;
pub const MAX_BASES: usize = 50;

/// A package installed on the machine, or a name it provides (with the version it provides; an empty
/// version is a provided name whose version is not known, which satisfies only a need with no
/// version constraint).
/// The version of an `Installed` that pacman itself said satisfies the need as it was written.
pub const ANY_VERSION: &str = "*";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Where {
    Repo,
    Aur { base: String, votes: u32, out_of_date: bool },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub name: String,
    pub from: Where,
}

/// Several packages could answer `need`: `picked` is the person's answer, or else the walk's pick
/// (the first of the repositories, pacman's own pick; in the AUR the most voted of those not
/// flagged out of date). `options` are in the order of the rule, the pick first when it was not answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub need: String,
    pub picked: String,
    pub options: Vec<Candidate>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AurNeed {
    pub base: String,
    pub name: String,
    /// The person already accepted a recipe of this base (and its own needs are in the list).
    pub accepted: bool,
}

#[derive(Debug, Default)]
pub struct Needs {
    /// Repository packages to install first.
    pub repo: Vec<String>,
    /// AUR bases, the ones others need before the ones that need them. Those not `accepted` have to
    /// be fetched, reviewed and accepted, and this asked again: their own needs are not known yet.
    pub aur: Vec<AurNeed>,
    /// The needs that several packages answer, each with the pick made.
    pub choices: Vec<Choice>,
    /// Needs that nothing in the repositories or the AUR answers.
    pub missing: Vec<String>,
    /// Bases that need each other.
    pub cycles: Vec<Vec<String>>,
    /// The walk stopped at `MAX_DEPTH` or `MAX_BASES`.
    pub truncated: bool,
}

/// Whether `have`, a version, satisfies the constraint of `constraint` (`name>=1.2`; none: always).
/// `ANY_VERSION` satisfies whatever the constraint says.
pub fn satisfies(have: &str, constraint: &str) -> bool {
    let Some(at) = constraint.find(['<', '>', '=']) else { return true };
    if have == ANY_VERSION {
        return true;
    }
    if have.is_empty() {
        return false;
    }
    let rest = &constraint[at..];
    let op: String = rest.chars().take_while(|c| "<>=".contains(*c)).collect();
    let want = &rest[op.len()..];
    let Ok(ord) = vercmp(have, want) else { return false };
    match op.as_str() {
        ">=" => ord != Ordering::Less,
        "<=" => ord != Ordering::Greater,
        ">" => ord == Ordering::Greater,
        "<" => ord == Ordering::Less,
        "=" => ord == Ordering::Equal,
        _ => false,
    }
}

impl Aur {
    /// What `recipe` needs to be built and installed. `installed` is what PackageKit says is on the
    /// machine (with provided names), `repo(dep)` the repository packages that answer a dependency as
    /// written (`name>=1.2`; pacman's pick first, then the others in order), and
    /// `answers` the person's choices so far (`need`, `package`).
    pub fn dependencies(
        &self,
        recipe: &Recipe,
        installed: &[Installed],
        repo: &dyn Fn(&str) -> Vec<String>,
        answers: &[(&str, &str)],
        cancel: &gio::Cancellable,
    ) -> Result<Needs, Error> {
        let mut needs = Needs::default();
        let mut path = vec![recipe.base.clone()];
        let mut seen = vec![recipe.base.clone()];
        self.walk(recipe, 1, installed, repo, answers, cancel, &mut needs, &mut path, &mut seen)?;
        Ok(needs)
    }

    #[allow(clippy::too_many_arguments)]
    fn walk(
        &self,
        recipe: &Recipe,
        depth: usize,
        installed: &[Installed],
        repo: &dyn Fn(&str) -> Vec<String>,
        answers: &[(&str, &str)],
        cancel: &gio::Cancellable,
        needs: &mut Needs,
        path: &mut Vec<String>,
        seen: &mut Vec<String>,
    ) -> Result<(), Error> {
        let info = &recipe.srcinfo;
        let own: Vec<&str> = info.packages.iter().map(|p| p.name.as_str()).collect();
        let mut wanted: Vec<&String> = info.makedepends.iter().collect();
        wanted.extend(info.packages.iter().flat_map(|p| p.depends.iter()));
        for dep in wanted {
            let name = dep_name(dep);
            if !valid_name(name) {
                needs.missing.push(dep.clone());
                continue;
            }
            if own.contains(&name) || installed.iter().any(|i| i.name == name && satisfies(&i.version, dep)) {
                continue;
            }
            let answer = answers.iter().find(|(n, _)| *n == name).map(|(_, a)| *a);
            // 1. the repositories: the package of that name, else the providers in the order given
            let mut repos = repo(dep);
            repos.retain(|p| valid_name(p));
            if repos.contains(&name.to_string()) {
                repos = vec![name.to_string()];
            }
            if !repos.is_empty() {
                let mut pick = repos[0].clone();
                if repos.len() > 1 {
                    pick = answer.filter(|a| repos.iter().any(|r| r == a)).map_or(pick, str::to_owned);
                    let options = repos.into_iter().map(|name| Candidate { name, from: Where::Repo }).collect();
                    if !needs.choices.iter().any(|c| c.need == name) {
                        needs.choices.push(Choice { need: name.to_string(), picked: pick.clone(), options });
                    }
                }
                if !needs.repo.contains(&pick) {
                    needs.repo.push(pick);
                }
                continue;
            }
            // 2. the AUR: the package of that name, else whatever says it provides the name
            let mut found = self.info(&[name], cancel)?;
            if found.is_empty() {
                found = self.providers(name, cancel)?;
            }
            // the rule: not flagged out of date first, then votes, popularity and name
            found.sort_by(|a, b| {
                (a.out_of_date.is_some().cmp(&b.out_of_date.is_some()))
                    .then(b.votes.cmp(&a.votes))
                    .then(b.popularity.partial_cmp(&a.popularity).unwrap_or(Ordering::Equal))
                    .then(a.name.cmp(&b.name))
            });
            let pkg = match found.len() {
                0 => {
                    needs.missing.push(dep.clone());
                    continue;
                }
                1 => found[0].clone(),
                _ => {
                    let pkg = answer.and_then(|a| found.iter().find(|p| p.name == a)).unwrap_or(&found[0]).clone();
                    if !needs.choices.iter().any(|c| c.need == name) {
                        let options = found.iter().map(|p| Candidate {
                            name: p.name.clone(),
                            from: Where::Aur { base: p.base.clone(), votes: p.votes, out_of_date: p.out_of_date.is_some() },
                        });
                        needs.choices.push(Choice { need: name.to_string(), picked: pkg.name.clone(), options: options.collect() });
                    }
                    pkg
                }
            };
            if path.contains(&pkg.base) {
                let from = path.iter().position(|b| *b == pkg.base).unwrap_or(0);
                needs.cycles.push(path[from..].to_vec());
                continue;
            }
            if seen.contains(&pkg.base) {
                continue;
            }
            if depth >= MAX_DEPTH || seen.len() >= MAX_BASES {
                needs.truncated = true;
                continue;
            }
            seen.push(pkg.base.clone());
            match self.accepted(&pkg.base) {
                Ok(Some(ok)) => {
                    path.push(pkg.base.clone());
                    self.walk(&ok.recipe, depth + 1, installed, repo, answers, cancel, needs, path, seen)?;
                    path.pop();
                    needs.aur.push(AurNeed { base: pkg.base, name: pkg.name, accepted: true });
                }
                // not accepted (or a copy that fails its check): it is to be seen again
                Ok(None) | Err(Error::RecipeChanged | Error::RecordInvalid) => {
                    needs.aur.push(AurNeed { base: pkg.base, name: pkg.name, accepted: false });
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}
