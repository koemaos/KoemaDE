#!/bin/sh
# Usage: scripts/testes/conferir-dependencias.sh
# scripts/conferir-dependencias.sh with the project's own deny.toml, on a made-up project with one library and
# a made-up list of flaws: what stops an image, what only warns, and that a fetch that fails is not the end.
# The list is fetched by nobody (the fetch is a stand-in) and nothing leaves the temporary folder.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
fail() { echo "conferir-dependencias: $*" >&2; cat "$dir/out" >&2; exit 1; }

mkdir -p "$dir/scripts" "$dir/src" "$dir/bin"
cp "$root/scripts/conferir-dependencias.sh" "$dir/scripts/"
sed "s|^\[advisories\]|&\ndb-path = \"$dir/db\"|" "$root/deny.toml" > "$dir/deny.toml"
printf '[package]\nname = "prova"\nversion = "0.1.0"\nedition = "2024"\nlicense = "GPL-3.0-or-later"\n[dependencies]\nadler2 = "2"\n' > "$dir/Cargo.toml"
: > "$dir/src/lib.rs"
(cd "$dir" && cargo generate-lockfile --offline --quiet)
real=$(command -v cargo-deny)
printf '#!/bin/sh\n[ "$1" = fetch ] || exec "%s" "$@"\necho fetch >> "%s/fetched"\nexit 1\n' "$real" "$dir" > "$dir/bin/cargo-deny"
chmod +x "$dir/bin/cargo-deny"

# the list has one entry about adler2: $1 is its kind (empty: a flaw), $2 when it was fetched
list() {
    db="$dir/db/advisory-db-3157b0e258782691" # the name cargo-deny gives the RustSec list
    rm -rf "$db"
    mkdir -p "$db/crates/adler2"
    printf '```toml\n[advisory]\nid = "RUSTSEC-2026-9999"\npackage = "adler2"\ndate = "2026-01-01"\n%s\n[versions]\npatched = []\n```\n\n# Made up\n\nMade up.\n' \
        "$1" > "$db/crates/adler2/RUSTSEC-2026-9999.md"
    (cd "$db" && git init -q && git add -A && git -c user.name=t -c user.email=t@koema.invalid commit -qm t)
    touch -d "$2" "$db/.git/FETCH_HEAD"
}
check() { PATH="$dir/bin:$PATH" "$dir/scripts/conferir-dependencias.sh" "$@" > "$dir/out" 2>&1; }

list 'informational = "unmaintained"' now
check || fail "a library nobody looks after must only warn"
grep -q '^warning\[unmaintained\]' "$dir/out" || fail "it did not warn"
grep -q 'the list of flaws was not fetched now' "$dir/out" || fail "it did not say that the list is an old copy"
[ "$(cat "$dir/fetched")" = fetch ] || fail "it did not try to fetch the list once"
check --offline || fail "--offline failed"
[ "$(cat "$dir/fetched")" = fetch ] || fail "--offline tried to fetch"

list 'informational = "unmaintained"' '31 days ago'
check && fail "a list 31 days old was taken"
list '' now
check && fail "a known flaw was let through"
grep -q '^error\[vulnerability\]' "$dir/out" || fail "it stopped for another reason"
list 'informational = "unsound"' now
check && fail "an unsound library was let through"
list 'informational = "unmaintained"' now
sed -i '/^    "\(MIT\|Apache-2.0\|0BSD\)",$/d' "$dir/deny.toml"
check && fail "a licence that is not in the list was let through"
grep -q '^error\[rejected\]' "$dir/out" || fail "it stopped for another reason than the licence"
echo "conferir-dependencias: ok"
