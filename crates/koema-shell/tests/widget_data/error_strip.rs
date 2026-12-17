//! The faixa de erros: what the configuration files and Temas have wrong now, from each source
//! that reads them, one per line above the Barra de Tarefas, until fixed or dismissed.

use std::path::{Path, PathBuf};

use koema_config::FileError;
use koema_shell::error_strip::{ErrorStrip, Line, Source};

const DIR: &str = "/home/ana/.config/koema";

fn error(file: &str, line: Option<usize>, reason: &str) -> FileError {
    FileError {
        file: Path::new(DIR).join(file),
        line,
        reason: reason.to_owned(),
    }
}

fn repeat() -> FileError {
    error(
        "koema-comp.toml",
        Some(3),
        "repeat_rate: precisa ser um número inteiro de 1 a 100",
    )
}

fn tema() -> FileError {
    error("themes/meu.css", Some(12), "No property named \"colr\"")
}

fn image() -> FileError {
    error(
        "appearance.toml",
        None,
        "papel de parede: a imagem /x.png não abre: não existe",
    )
}

/// The text of each line shown.
fn shown(strip: &ErrorStrip) -> Vec<String> {
    strip
        .lines(Path::new(DIR))
        .into_iter()
        .map(|line| line.text)
        .collect()
}

#[test]
fn each_error_of_every_source_is_a_line_with_its_file_line_and_reason() {
    let mut strip = ErrorStrip::default();
    assert_eq!(shown(&strip), Vec::<String>::new(), "no error, no strip");
    strip.report(Source::KoemaComp, vec![repeat()]);
    strip.report(Source::Themes, vec![tema()]);
    strip.report(Source::Wallpaper, vec![image()]);
    assert_eq!(
        strip.lines(Path::new(DIR)),
        [
            Line {
                file: Some(PathBuf::from(DIR).join("koema-comp.toml")),
                text: "koema-comp.toml, linha 3: repeat_rate: precisa ser um número inteiro de 1 a 100"
                    .to_owned(),
            },
            Line {
                file: Some(PathBuf::from(DIR).join("themes/meu.css")),
                text: "themes/meu.css, linha 12: No property named \"colr\"".to_owned(),
            },
            Line {
                file: Some(PathBuf::from(DIR).join("appearance.toml")),
                text: "appearance.toml: papel de parede: a imagem /x.png não abre: não existe".to_owned(),
            },
        ],
        "files in the configuration folder by their name in it, in the order the sources reported"
    );
}

#[test]
fn past_five_errors_the_last_line_counts_the_rest_and_opens_nothing() {
    // a Tema converted from elsewhere may have an error on every rule: the strip, which
    // takes room from the windows, must not take the whole monitor
    let errors = (1..=12)
        .map(|line| error("themes/meu.css", Some(line), "motivo"))
        .collect();
    let mut strip = ErrorStrip::default();
    strip.report(Source::Themes, errors);
    let lines = strip.lines(Path::new(DIR));
    assert_eq!(lines.len(), 5);
    assert_eq!(lines[3].text, "themes/meu.css, linha 4: motivo");
    assert_eq!(
        lines[4],
        Line {
            file: None,
            text: "e mais 8 erros".to_owned(),
        }
    );
}

#[test]
fn a_file_outside_the_configuration_folder_is_named_by_its_whole_path() {
    let mut strip = ErrorStrip::default();
    let elsewhere = FileError {
        file: PathBuf::from("/opt/temas/azul.css"),
        line: Some(1),
        reason: "motivo".to_owned(),
    };
    strip.report(Source::Themes, vec![elsewhere]);
    assert_eq!(shown(&strip), ["/opt/temas/azul.css, linha 1: motivo"]);
}

#[test]
fn a_sources_report_replaces_only_its_own_errors() {
    let mut strip = ErrorStrip::default();
    strip.report(Source::Themes, vec![tema()]);
    strip.report(Source::Wallpaper, vec![image()]);
    // the wallpaper reports again on each reload while the image does not open
    strip.report(Source::Wallpaper, vec![image()]);
    assert_eq!(
        shown(&strip).len(),
        2,
        "the Tema's error stays, the image's is there once"
    );

    strip.report(Source::Themes, vec![]);
    assert_eq!(
        shown(&strip),
        ["appearance.toml: papel de parede: a imagem /x.png não abre: não existe"],
        "the Tema fixed"
    );
    strip.report(Source::Wallpaper, vec![]);
    assert!(
        shown(&strip).is_empty(),
        "every error fixed: the strip goes away by itself"
    );
}

#[test]
fn the_same_error_from_koema_comp_and_the_shell_is_one_line() {
    // both read appearance.toml
    let both = error(
        "appearance.toml",
        Some(1),
        "text_scale: precisa ser 1.0, 1.25 ou 1.5",
    );
    let mut strip = ErrorStrip::default();
    strip.report(Source::KoemaComp, vec![both.clone()]);
    strip.report(Source::Themes, vec![both]);
    assert_eq!(shown(&strip).len(), 1);
}

#[test]
fn dismissed_it_stays_away_until_an_error_changes() {
    let mut strip = ErrorStrip::default();
    strip.report(Source::KoemaComp, vec![repeat()]);
    strip.report(Source::Wallpaper, vec![image()]);
    strip.dismiss();
    assert!(shown(&strip).is_empty());

    strip.report(Source::Wallpaper, vec![image()]);
    strip.report(Source::KoemaComp, vec![repeat()]);
    assert!(shown(&strip).is_empty(), "the same errors told again");
    strip.report(Source::Wallpaper, vec![]);
    assert!(shown(&strip).is_empty(), "one fixed, nothing new");

    strip.report(Source::Themes, vec![tema()]);
    assert_eq!(
        shown(&strip).len(),
        2,
        "a new error brings back every line in force"
    );

    strip.dismiss();
    let other = error(
        "koema-comp.toml",
        Some(3),
        "repeat_rate: precisa ser um número inteiro de 1 a 100, e 0 não é",
    );
    strip.report(Source::KoemaComp, vec![other]);
    assert_eq!(shown(&strip).len(), 2, "an error that changed brings it back");
}

#[test]
fn an_error_fixed_and_made_again_brings_it_back() {
    let mut strip = ErrorStrip::default();
    strip.report(
        Source::Pinned,
        vec![error("pinned.toml", Some(1), "apps: motivo")],
    );
    strip.dismiss();
    strip.report(Source::Pinned, vec![]);
    strip.report(
        Source::Pinned,
        vec![error("pinned.toml", Some(1), "apps: motivo")],
    );
    assert_eq!(shown(&strip).len(), 1);
}

/// Who answers for the Notificações is a line with no file to open,
/// dismissed as the errors are and back when it says something else.
#[test]
fn a_line_with_no_file_is_shown_dismissed_and_comes_back_when_it_changes() {
    let mut strip = ErrorStrip::default();
    strip.report(Source::KoemaComp, vec![repeat()]);
    strip.tell(Source::Notifications, Some("outro programa (a)".to_owned()));
    let lines = strip.lines(Path::new(DIR));
    assert_eq!(lines.len(), 2);
    assert_eq!(
        lines[1],
        Line {
            file: None,
            text: "outro programa (a)".to_owned()
        }
    );

    strip.dismiss();
    assert_eq!(strip.lines(Path::new(DIR)), []);
    strip.tell(Source::Notifications, Some("outro programa (b)".to_owned()));
    assert_eq!(strip.lines(Path::new(DIR)).len(), 2, "another owner is news");

    strip.tell(Source::Notifications, None);
    strip.report(Source::KoemaComp, Vec::new());
    assert_eq!(strip.lines(Path::new(DIR)), []);
}
