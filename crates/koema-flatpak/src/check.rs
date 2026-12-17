//! What the helper says is checked again here, as if it were any file: ids, branches and names must
//! be valid, texts become plain, sizes are bounded. One thing wrong and the whole answer is nonsense.

use std::path::{Component, Path};

use crate::{Catalogue, Error, Installed, Operation, State, text::plain, validate};

const MAX_METADATA: usize = 256 * 1024;
const MAX_ITEMS: usize = 20_000;

fn commit(text: &str) -> bool {
    text.len() <= 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn remote_name(text: &str) -> bool {
    text.is_empty() || validate::remote(text)
}

fn path(p: &Path) -> bool {
    p.is_absolute() && p.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_)))
}

pub(crate) fn state(mut state: State) -> Result<State, Error> {
    if state.remotes.len() > MAX_ITEMS || state.installed.len() > MAX_ITEMS || state.path.as_deref().is_some_and(|p| !path(p)) {
        return Err(Error::HelperNonsense);
    }
    for r in &mut state.remotes {
        if !validate::remote(&r.name) {
            return Err(Error::HelperNonsense);
        }
        r.title = plain(&r.title, 120);
        r.url = plain(&r.url, 500);
    }
    for i in &mut state.installed {
        installed(i)?;
    }
    state.version = state.version.map(|v| plain(&v, 32));
    Ok(state)
}

fn installed(i: &mut Installed) -> Result<(), Error> {
    if !validate::id(&i.id) || !validate::branch(&i.branch) || !validate::arch(&i.arch) || !remote_name(&i.remote) || !commit(&i.commit) {
        return Err(Error::HelperNonsense);
    }
    i.name = plain(&i.name, 120);
    i.version = i.version.take().map(|v| plain(&v, 64));
    i.eol = i.eol.take().map(|v| plain(&v, 200));
    i.eol_rebase = i.eol_rebase.take().filter(|v| validate::id(v));
    Ok(())
}

pub(crate) fn operations(mut operations: Vec<Operation>) -> Result<Vec<Operation>, Error> {
    if operations.len() > MAX_ITEMS {
        return Err(Error::HelperNonsense);
    }
    for o in &mut operations {
        if !validate::id(&o.id)
            || !validate::branch(&o.branch)
            || !validate::arch(&o.arch)
            || !remote_name(&o.remote)
            || !commit(&o.commit)
            || o.metadata.len() > MAX_METADATA
            || o.old_metadata.len() > MAX_METADATA
        {
            return Err(Error::HelperNonsense);
        }
        o.eol = o.eol.take().map(|v| plain(&v, 200));
        o.eol_rebase = o.eol_rebase.take().filter(|v| validate::id(v));
    }
    Ok(operations)
}

pub(crate) fn catalogue(c: Catalogue) -> Result<Catalogue, Error> {
    path(&c.dir).then_some(c).ok_or(Error::HelperNonsense)
}

