//! The language of the texts of every Koema program. The Portuguese text in the code is the gettext
//! msgid; English (`po/en.po`) and Spanish (`po/es.po`, one catalogue for every country) have
//! catalogues, so the one thing to decide is what a system language with no catalogue (French,
//! say) shows: English, not the msgids.

use gettextrs::{bind_textdomain_codeset, bindtextdomain, textdomain};

/// The `LANGUAGE` the programs need, given the environment, or `None` to leave it as it is.
///
/// gettext tries the languages of `LANGUAGE` (else the locale's) in order and shows the msgid when
/// none has a catalogue. Portuguese has none, being the msgids, so gettext skips a `pt` and takes
/// the next language with a catalogue: a list whose first catalogue language is `en` or `es` (every
/// `es_*` finds `es`) already ends right; a `pt` before them is where the list is cut (`pt_BR:en`
/// becomes `pt_BR`, Portuguese first as asked); a list with neither gets `:en` at its end.
/// Every catalogue is complete (the translation test), so a language that has one never falls
/// through to the msgids. The `C` locale has no language: gettext
/// ignores `LANGUAGE` there, and the programs keep their Portuguese.
pub fn fallback_to_english(
    language: Option<&str>,
    all: Option<&str>,
    messages: Option<&str>,
    lang: Option<&str>,
) -> Option<String> {
    let set = |value: &&str| !value.is_empty();
    // LC_ALL, then LC_MESSAGES, then LANG, as the C library picks the locale of the messages
    let locale = [all, messages, lang].into_iter().flatten().find(set)?;
    let code = |name: &str| {
        name.split(['_', '.', '@'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase()
    };
    if matches!(code(locale).as_str(), "c" | "posix") {
        return None;
    }
    let wanted = language.filter(set).unwrap_or(locale);
    let entries = wanted.split(':').collect::<Vec<_>>();
    for (at, entry) in entries.iter().enumerate() {
        match code(entry).as_str() {
            "en" | "es" => return None,
            // Portuguese has no `.mo`, so gettext would skip it and take the next language that has
            // one: the list ends at the `pt`
            "pt" => return (at + 1 < entries.len()).then(|| entries[..=at].join(":")),
            _ => {}
        }
    }
    Some(format!("{wanted}:en"))
}

/// The start of a program: English for a language with no catalogue (see
/// [`fallback_to_english`]), then the program's gettext domain bound to `dir`.
///
/// shortcut: the `LANGUAGE` it sets (e.g. `fr_FR.UTF-8:en`) is inherited by every program Koema
/// starts, and one started with its own `LANG=fr_FR.UTF-8` is overridden by it; Koema Comp has four
/// spawn points and the Shell, Painel and Menu Iniciar launch apps through gio at six or more
/// scattered ones, so the original is not restored for the children; upgrade by a shared launcher.
///
/// # Safety
///
/// It changes the environment (`set_var`): call it first in `main`, before any thread exists.
pub unsafe fn init(domain: &str, dir: &str) {
    // `KOEMA_LOCALE_DIR`: where the tests (and a manual run) keep catalogues that are not installed
    let dir = std::env::var("KOEMA_LOCALE_DIR").unwrap_or_else(|_| dir.to_owned());
    let var = |name| std::env::var(name).ok();
    let (language, all, messages, lang) = (var("LANGUAGE"), var("LC_ALL"), var("LC_MESSAGES"), var("LANG"));
    let english = fallback_to_english(
        language.as_deref(),
        all.as_deref(),
        messages.as_deref(),
        lang.as_deref(),
    );
    if let Some(english) = english {
        // SAFETY: the caller promised that no other thread exists.
        unsafe { std::env::set_var("LANGUAGE", english) };
    }
    let _ = bindtextdomain(domain, dir.as_str());
    let _ = bind_textdomain_codeset(domain, "UTF-8");
    let _ = textdomain(domain);
}

#[cfg(test)]
mod tests {
    use super::fallback_to_english as decide;

    #[test]
    fn portuguese_and_english_are_left_alone() {
        assert_eq!(decide(None, None, None, Some("pt_BR.UTF-8")), None);
        assert_eq!(decide(None, None, None, Some("pt_PT.UTF-8")), None);
        assert_eq!(decide(None, None, None, Some("en_US.UTF-8")), None);
        assert_eq!(decide(None, None, None, Some("en_GB")), None);
    }

    #[test]
    fn spanish_has_a_catalogue_in_every_country() {
        for lang in ["es_ES.UTF-8", "es_MX.UTF-8", "es_AR", "es_419", "es"] {
            assert_eq!(decide(None, None, None, Some(lang)), None, "{lang}");
        }
        // `LANGUAGE` with a Spanish entry already ends right, in either place
        assert_eq!(decide(Some("es:pt"), None, None, Some("fr_FR")), None);
        assert_eq!(decide(Some("fr:es"), None, None, Some("fr_FR")), None);
    }

    #[test]
    fn a_language_without_catalogue_falls_to_english() {
        assert_eq!(
            decide(None, None, None, Some("fr_FR.UTF-8")).as_deref(),
            Some("fr_FR.UTF-8:en")
        );
        assert_eq!(
            decide(None, None, None, Some("de_DE")).as_deref(),
            Some("de_DE:en")
        );
    }

    #[test]
    fn the_c_locale_and_an_unset_one_have_no_language() {
        assert_eq!(decide(None, None, None, None), None);
        assert_eq!(decide(None, None, None, Some("")), None);
        assert_eq!(decide(None, None, None, Some("C")), None);
        assert_eq!(decide(None, None, None, Some("POSIX")), None);
        // gettext ignores LANGUAGE in the C locale
        assert_eq!(decide(Some("fr"), None, None, Some("C")), None);
    }

    #[test]
    fn the_locale_is_picked_as_the_c_library_does() {
        // LC_ALL beats LC_MESSAGES beats LANG, and an empty one is unset
        assert_eq!(
            decide(None, Some("fr_FR"), Some("pt_BR"), Some("pt_BR")).as_deref(),
            Some("fr_FR:en")
        );
        assert_eq!(
            decide(None, Some(""), Some("fr_FR"), Some("pt_BR")).as_deref(),
            Some("fr_FR:en")
        );
        assert_eq!(decide(None, None, Some("pt_BR"), Some("fr_FR")), None);
    }

    #[test]
    fn portuguese_listed_before_a_catalogue_language_cuts_the_list() {
        let pt = |language| decide(Some(language), None, None, Some("pt_BR.UTF-8"));
        for (language, expected) in [
            ("pt_BR:en", Some("pt_BR")),
            ("pt_BR:en_US", Some("pt_BR")),
            ("pt_BR:es", Some("pt_BR")),
            ("pt_BR:pt:en", Some("pt_BR")),
            ("pt_BR:fr", Some("pt_BR")),
            ("fr:pt:en", Some("fr:pt")),
            ("fr:pt", None),
            ("es:pt", None),
            ("en:pt", None),
            ("pt_BR", None),
        ] {
            assert_eq!(pt(language).as_deref(), expected, "{language}");
        }
    }

    #[test]
    fn the_language_variable_beats_the_locale() {
        assert_eq!(
            decide(Some("de:fr"), None, None, Some("pt_BR.UTF-8")).as_deref(),
            Some("de:fr:en")
        );
        assert_eq!(decide(Some("pt_BR"), None, None, Some("fr_FR")), None);
        assert_eq!(decide(Some("en"), None, None, Some("fr_FR")), None);
        assert_eq!(
            decide(Some(""), None, None, Some("fr_FR")).as_deref(),
            Some("fr_FR:en")
        );
    }
}
