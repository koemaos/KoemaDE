#!/bin/sh
# Usage: scripts/conferir-dependencias.sh [--offline]
# Checks the Rust libraries of Cargo.lock against deny.toml with cargo-deny. Fails on a known flaw, on a
# licence that does not fit the GPL-3, and on a list of flaws more than 30 days old; only warns of a
# version its author withdrew and of a library nobody looks after. scripts/build-iso.sh runs it first.
# It fetches the list of flaws (RustSec, github.com/RustSec/advisory-db) and sends nothing; with no
# internet, or with --offline, the copy of this machine is used and its date is said.
# It does not see what is not a Rust library: GTK, the system's packages, the site.
set -eu
case "${1:-}" in
    "") offline= ;;
    --offline) offline=1 ;;
    *) echo "usage: scripts/conferir-dependencias.sh [--offline]" >&2; exit 2 ;;
esac
cd "$(dirname "$0")/.."
command -v cargo-deny > /dev/null || { echo "conferir-dependencias: cargo-deny is not installed" >&2; exit 1; }

if [ -n "$offline" ] || ! cargo-deny fetch db; then
    last=$(ls -t "${CARGO_HOME:-$HOME/.cargo}"/advisory-dbs/*/.git/FETCH_HEAD 2> /dev/null | head -n 1)
    when=$([ -z "$last" ] && echo "no date: there is none" || date -r "$last" +%F)
    echo "conferir-dependencias: the list of flaws was not fetched now; the copy here is of $when"
fi
exec cargo-deny --offline --locked check --hide-inclusion-graph -W unmaintained advisories licenses
