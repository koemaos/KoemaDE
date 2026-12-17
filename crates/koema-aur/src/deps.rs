//! Dependencies: which are in the repositories (the caller installs them with PackageKit, in a
//! transaction of their own, signatures checked) and which are in the AUR (each of those needs its
//! own fetch, review and acceptance before it is built). A provider is never picked silently: when
//! several packages could answer a need, it is a `Choice` for the person. The walk is bounded in
//! depth and in count, and cycles are named, not followed.

use std::cmp::Ordering;

use crate::{
    Aur, Error,
    recipe::{Recipe, dep_name},
    rpc::valid_name,
    updates::vercmp,
};

pub const MAX_DEPTH: usize = 8;
pub const MAX_BASES: usize = 50;

/// A package installed on the machine, or a name it provides (with the version it provides).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Where {
    Repo,
    Aur { base: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub name: String,
    pub from: Where,
}

/// Several packages could answer `need`: the person picks one, and the caller asks again with the answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub need: String,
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
    pub choices: Vec<Choice>,
    /// Needs that nothing in the repositories or the AUR answers.
    pub missing: Vec<String>,
    /// Bases that need each other.
    pub cycles: Vec<Vec<String>>,
    /// The walk stopped at `MAX_DEPTH` or `MAX_BASES`.
    pub truncated: bool,
}

fn satisfies(have: &str, constraint: &str) -> bool {
    let Some(at) = constraint.find(['<', '>', '=']) else { return true };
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
    /// machine (with provided names), `repo(name)` the repository packages that provide a name, and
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
            // 1. the repositories
            let mut repos = repo(name);
            repos.retain(|p| valid_name(p));
            if repos.contains(&name.to_string()) {
                repos = vec![name.to_string()];
            }
            if !repos.is_empty() {
                let pick = match (repos.len(), answer) {
                    (1, _) => Some(repos[0].clone()),
                    (_, Some(a)) if repos.iter().any(|r| r == a) => Some(a.to_string()),
                    _ => None,
                };
                match pick {
                    Some(p) if !needs.repo.contains(&p) => needs.repo.push(p),
                    Some(_) => {}
                    None => needs.choices.push(Choice {
                        need: name.to_string(),
                        options: repos.into_iter().map(|name| Candidate { name, from: Where::Repo }).collect(),
                    }),
                }
                continue;
            }
            // 2. the AUR: the package of that name, else whatever says it provides the name
            let mut found = self.info(&[name], cancel)?;
            if found.is_empty() {
                found = self.providers(name, cancel)?;
            }
            let pick = match (found.len(), answer) {
                (0, _) => {
                    needs.missing.push(dep.clone());
                    continue;
                }
                (1, _) => Some(found[0].clone()),
                (_, Some(a)) => found.iter().find(|p| p.name == a).cloned(),
                _ => None,
            };
            let Some(pkg) = pick else {
                needs.choices.push(Choice {
                    need: name.to_string(),
                    options: found.into_iter().map(|p| Candidate { name: p.name, from: Where::Aur { base: p.base } }).collect(),
                });
                continue;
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
