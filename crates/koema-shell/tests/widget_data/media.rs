//! The Ilha's media Widget: players as their MPRIS properties would report them, by bus name,
//! and what the Widget shows and which player each button asks.

use koema_shell::{
    media::{Button, MAX_LENGTH, Media, Player, Shown},
    window_title::Title,
};

/// A player with a song loaded that it can play, pause and skip, playing or paused.
fn song(title: &str, artists: &[&str], playing: bool) -> Player {
    Player {
        playing,
        title: title.into(),
        artists: artists.iter().map(|artist| artist.to_string()).collect(),
        has_metadata: true,
        can_control: true,
        can_play: true,
        can_pause: true,
        can_go_previous: true,
        can_go_next: true,
        art_url: String::new(),
        ..Player::default()
    }
}

/// A browser's player while no page plays anything: stopped, with no metadata, unable to play.
fn idle_browser() -> Player {
    Player {
        can_control: true,
        ..Player::default()
    }
}

fn text(shown: Option<Shown>) -> Option<String> {
    shown.map(|shown| shown.text.whole)
}

#[test]
fn the_widget_shows_the_title_and_the_artists_of_what_plays_joined_by_commas() {
    let mut media = Media::default();
    media.update(
        "org.mpris.MediaPlayer2.mpv",
        song("Águas de Março", &["Elis Regina"], true),
    );
    let shown = media.shown().unwrap();
    assert_eq!(shown.text.whole, "Águas de Março – Elis Regina");
    assert_eq!(shown.text.shown, shown.text.whole, "short: not cut");
    assert!(shown.playing);

    media.update(
        "org.mpris.MediaPlayer2.mpv",
        song("Águas de Março", &["Elis Regina", "Tom Jobim"], true),
    );
    assert_eq!(
        text(media.shown()).as_deref(),
        Some("Águas de Março – Elis Regina, Tom Jobim")
    );

    // an untagged file has no artist
    media.update("org.mpris.MediaPlayer2.mpv", song("gravação.ogg", &[], true));
    assert_eq!(text(media.shown()).as_deref(), Some("gravação.ogg"));
}

#[test]
fn a_long_title_is_cut_and_whole_in_the_tooltip() {
    let mut media = Media::default();
    let long = "Uma canção de nome comprido demais para caber na Ilha";
    media.update("org.mpris.MediaPlayer2.mpv", song(long, &["Banda"], true));
    let Title { shown, whole } = media.shown().unwrap().text;
    assert_eq!(whole, format!("{long} – Banda"));
    assert!(shown.chars().count() <= MAX_LENGTH as usize + 1, "{shown}");
    assert!(shown.ends_with('…') && whole.starts_with(shown.trim_end_matches('…')));
}

#[test]
fn the_middle_button_pauses_what_plays_and_continues_what_is_paused() {
    let mut media = Media::default();
    let mpv = "org.mpris.MediaPlayer2.mpv";
    media.update(mpv, song("Faixa", &[], true));
    assert_eq!(media.pressed(Button::PlayPause), Some((mpv.into(), "Pause")));

    // paused, the Widget stays, with its title
    media.update(mpv, song("Faixa", &[], false));
    let shown = media.shown().unwrap();
    assert_eq!(shown.text.whole, "Faixa");
    assert!(!shown.playing && shown.play_pause);
    assert_eq!(media.pressed(Button::PlayPause), Some((mpv.into(), "Play")));
}

#[test]
fn previous_and_next_ask_the_player_shown() {
    let mut media = Media::default();
    media.update("org.mpris.MediaPlayer2.spotify", song("Faixa", &[], true));
    assert_eq!(
        media.pressed(Button::Previous),
        Some(("org.mpris.MediaPlayer2.spotify".into(), "Previous"))
    );
    assert_eq!(
        media.pressed(Button::Next),
        Some(("org.mpris.MediaPlayer2.spotify".into(), "Next"))
    );
}

#[test]
fn a_button_the_player_cannot_answer_is_dimmed_and_asks_nothing() {
    let mut media = Media::default();
    let mpv = "org.mpris.MediaPlayer2.mpv";
    // one file: nothing before or after it
    media.update(
        mpv,
        Player {
            can_go_previous: false,
            can_go_next: false,
            ..song("Faixa", &[], true)
        },
    );
    let shown = media.shown().unwrap();
    assert_eq!(
        (shown.previous, shown.play_pause, shown.next),
        (false, true, false)
    );
    assert_eq!(media.pressed(Button::Previous), None);
    assert_eq!(media.pressed(Button::Next), None);

    // playing, the middle one follows CanPause; paused, CanPlay
    media.update(
        mpv,
        Player {
            can_pause: false,
            ..song("Faixa", &[], true)
        },
    );
    assert!(!media.shown().unwrap().play_pause);
    assert_eq!(media.pressed(Button::PlayPause), None);
    media.update(
        mpv,
        Player {
            can_pause: false,
            ..song("Faixa", &[], false)
        },
    );
    assert!(media.shown().unwrap().play_pause);

    // CanControl false: none of them
    media.update(
        mpv,
        Player {
            can_control: false,
            ..song("Faixa", &[], true)
        },
    );
    let shown = media.shown().unwrap();
    assert_eq!(
        (shown.previous, shown.play_pause, shown.next),
        (false, false, false)
    );
    assert_eq!(media.pressed(Button::PlayPause), None);
}

#[test]
fn with_no_player_with_something_loaded_the_widget_is_gone() {
    let mut media = Media::default();
    assert_eq!(media.shown(), None);
    assert_eq!(media.pressed(Button::PlayPause), None);

    // a browser keeps a stopped, empty player while it runs
    media.update("org.mpris.MediaPlayer2.chromium.instance42", idle_browser());
    assert_eq!(media.shown(), None);

    // until a page plays something
    media.update(
        "org.mpris.MediaPlayer2.chromium.instance42",
        song("Vídeo", &[], true),
    );
    assert_eq!(text(media.shown()).as_deref(), Some("Vídeo"));
    media.update("org.mpris.MediaPlayer2.chromium.instance42", idle_browser());
    assert_eq!(media.shown(), None);
}

#[test]
fn with_two_players_the_widget_shows_the_one_playing_and_moves_to_one_that_starts() {
    let (mpv, spotify) = ("org.mpris.MediaPlayer2.mpv", "org.mpris.MediaPlayer2.spotify");
    let mut media = Media::default();
    media.update(mpv, song("Do mpv", &[], false));
    media.update(spotify, song("Do Spotify", &[], true));
    assert_eq!(
        text(media.shown()).as_deref(),
        Some("Do Spotify"),
        "the one playing"
    );

    // the other starts: it is shown, though the first still plays
    media.update(mpv, song("Do mpv", &[], true));
    assert_eq!(text(media.shown()).as_deref(), Some("Do mpv"));
    assert_eq!(media.pressed(Button::Next), Some((mpv.into(), "Next")));

    // the one shown pauses while the other plays: the one playing
    media.update(mpv, song("Do mpv", &[], false));
    assert_eq!(text(media.shown()).as_deref(), Some("Do Spotify"));

    // none plays: the last that played stays
    media.update(spotify, song("Do Spotify", &[], false));
    assert_eq!(text(media.shown()).as_deref(), Some("Do Spotify"));
    media.update(mpv, song("Outra do mpv", &[], false));
    assert_eq!(
        text(media.shown()).as_deref(),
        Some("Do Spotify"),
        "a change is no start"
    );
}

#[test]
fn a_player_that_closes_leaves_the_widget() {
    let (mpv, spotify) = ("org.mpris.MediaPlayer2.mpv", "org.mpris.MediaPlayer2.spotify");
    let mut media = Media::default();
    media.update(mpv, song("Do mpv", &[], false));
    media.update(spotify, song("Do Spotify", &[], true));
    media.remove(spotify);
    assert_eq!(text(media.shown()).as_deref(), Some("Do mpv"));
    media.remove(mpv);
    assert_eq!(media.shown(), None);
}

#[test]
fn the_painel_has_the_title_and_the_artists_apart_and_whole() {
    let mut media = Media::default();
    let long = "Uma canção de nome comprido demais para caber na Ilha, que o Painel mostra inteira";
    media.update(
        "org.mpris.MediaPlayer2.mpv",
        song(long, &["Elis Regina", "Tom Jobim"], true),
    );
    let shown = media.shown().unwrap();
    assert_eq!(shown.title, long, "not cut: the Painel wraps it");
    assert_eq!(shown.artists, "Elis Regina, Tom Jobim");
    assert!(shown.text.shown.ends_with('…'), "the Widget's text is still cut");

    media.update("org.mpris.MediaPlayer2.mpv", song("gravação.ogg", &[], true));
    let shown = media.shown().unwrap();
    assert_eq!(
        (shown.title.as_str(), shown.artists.as_str()),
        ("gravação.ogg", "")
    );
}

#[test]
fn the_cover_is_the_local_file_the_player_names_and_nothing_else() {
    let mpv = "org.mpris.MediaPlayer2.mpv";
    let cover = |url: &str| {
        let mut media = Media::default();
        media.update(
            mpv,
            Player {
                art_url: url.into(),
                ..song("Faixa", &[], true)
            },
        );
        media.shown().unwrap().cover
    };
    // the file's name is what the URL spells, with its percent signs undone
    assert_eq!(
        cover("file:///tmp/Capa%20do%20disco.png"),
        Some(std::path::PathBuf::from("/tmp/Capa do disco.png"))
    );
    assert_eq!(
        cover("file://localhost/tmp/capa.jpg"),
        Some(std::path::PathBuf::from("/tmp/capa.jpg"))
    );
    // a picture from the network is not fetched, nor is a file of another computer, a picture
    // inside the message, a path that is not a URL, or no URL at all
    for url in [
        "https://i.example.org/capa.jpg",
        "http://i.example.org/capa.jpg",
        "file://outro-computador/tmp/capa.png",
        "data:image/png;base64,AAAA",
        "/tmp/capa.png",
        "file:capa.png",
        "",
    ] {
        assert_eq!(cover(url), None, "{url}");
    }
}

#[test]
fn a_new_cover_is_a_change_of_what_the_widget_shows() {
    let mpv = "org.mpris.MediaPlayer2.mpv";
    let mut media = Media::default();
    media.update(mpv, song("Faixa", &[], true));
    let before = media.shown();
    media.update(
        mpv,
        Player {
            art_url: "file:///tmp/capa.png".into(),
            ..song("Faixa", &[], true)
        },
    );
    assert_ne!(media.shown(), before, "the source tells its views");
}
