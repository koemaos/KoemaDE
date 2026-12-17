#!/bin/sh
# The translation catalogues. The Portuguese text in the code is the gettext msgid; `po/en.po` is
# the one catalogue per language (`po/<language>.po`: en, es), for every program. Each program has its own gettext domain, and a
# library crate's texts are looked up in the domain of the program that links it, so a program's
# strings are those of its own crate and of the crates it links.
#
#   scripts/po.sh pot <dir>     <dir>/<domain>.pot, from the Rust sources (xgettext)
#   scripts/po.sh mo <dir>      <dir>/<language>/LC_MESSAGES/<domain>.mo, for each domain and each
#                               catalogue under po/
#   scripts/po.sh update        adds to every po/<language>.po the texts it lacks (empty msgstr) and
#                               drops the ones the code no longer has; fill the empty ones in
#
# Needs GNU gettext (xgettext, msgmerge, msgfmt): `gettext` in the Arch container and in the
# PKGBUILDs' makedepends. Texts reach xgettext as `gettext("...")`, `ngettext("...", "...", n)`
# and `noop("...")` (koema_config::noop: a text a table holds and `gettext` is called on later).
set -eu
# the tools own messages, and the order of the texts, do not follow the machine language
export LC_ALL=C.UTF-8

root=$(cd "$(dirname "$0")/.." && pwd)
# the output folder is the caller's: a relative one is made absolute before the `cd`
case ${2:-} in /*|"") ;; *) set -- "$1" "$PWD/$2" ;; esac
cd "$root"

# domain: the crates whose texts it holds (its own, then the ones it links)
crates_of() {
    case $1 in
        koema-comp) echo "koema-comp koema-config koema-protocol" ;;
        koema-shell) echo "koema-shell koema-config koema-autologin koema-protocol" ;;
        koema-painel) echo "koema-painel koema-appimage koema-aur koema-flatpak koema-shell koema-config koema-autologin koema-protocol" ;;
        koema-login) echo "koema-login koema-shell koema-config koema-autologin koema-protocol" ;;
        koema-lock) echo "koema-lock koema-login koema-shell koema-config koema-autologin koema-protocol" ;;
        koema-hw) echo "koema-hw koema-config" ;;
        koema-loja) echo "koema-loja koema-appimage koema-aur koema-flatpak koema-painel koema-shell koema-config koema-autologin koema-protocol" ;;
    esac
}
domains="koema-comp koema-shell koema-painel koema-login koema-lock koema-hw koema-loja"

pot_of() { # domain, output file
    sources=$(for crate in $(crates_of "$1"); do find "crates/$crate/src" -name '*.rs'; done | LC_ALL=C sort)
    # xgettext skips the body of a `macro_rules!` (the shortcut table keeps its `noop(...)` texts there)
    # and of a path-qualified macro call such as `glib::clone!(...)`: it reads copies spelled so that
    # it does not see either (the translation test reads the sources itself and checks the result)
    copies=$(mktemp -d)
    for source in $sources; do
        mkdir -p "$copies/$(dirname "$source")"
        sed -E 's/macro_rules!/macro_rules_!/g; s/([A-Za-z0-9_]+::)+([A-Za-z0-9_]+)!/\2!/g' "$source" > "$copies/$source"
    done
    # shellcheck disable=SC2086
    (cd "$copies" && xgettext --language=Rust --from-code=UTF-8 --no-location \
        --keyword=gettext --keyword=ngettext:1,2 --keyword=noop \
        --package-name=koema --msgid-bugs-address=koema@localhost --add-comments=TRANSLATORS \
        -o "$2" $sources)
    rm -rf "$copies"
}

case ${1:-} in
    pot)
        mkdir -p "$2"
        for domain in $domains; do pot_of "$domain" "$2/$domain.pot"; done
        ;;
    mo)
        work=$(mktemp -d)
        trap 'rm -rf "$work"' EXIT
        for domain in $domains; do
            pot_of "$domain" "$work/$domain.pot"
            for catalogue in po/*.po; do
                language=$(basename "$catalogue" .po)
                mkdir -p "$2/$language/LC_MESSAGES"
                # only the domain's own texts, translated from the language's one catalogue
                msgmerge --quiet --no-fuzzy-matching --compendium="$catalogue" -o "$work/$domain.$language.po" /dev/null "$work/$domain.pot"
                msgfmt --check --output-file="$2/$language/LC_MESSAGES/$domain.mo" "$work/$domain.$language.po"
            done
        done
        ;;
    update)
        work=$(mktemp -d)
        trap 'rm -rf "$work"' EXIT
        for domain in $domains; do pot_of "$domain" "$work/$domain.pot"; done
        msgcat --use-first --output-file="$work/all.pot" "$work"/*.pot
        for catalogue in po/*.po; do
            msgmerge --quiet --update --no-wrap --no-fuzzy-matching --backup=none --no-location "$catalogue" "$work/all.pot"
            # a text the code no longer has is dropped, not kept as an obsolete #~ entry
            msgattrib --no-obsolete --no-wrap --no-location --output-file="$catalogue" "$catalogue"
        done
        ;;
    *)
        sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//' >&2
        exit 2
        ;;
esac
