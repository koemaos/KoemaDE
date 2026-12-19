//! The Ilha's media Widget: what is playing, and previous, play or pause, and next. Its source
//! reports each player's MPRIS properties as plain values under the player's bus name, and the
//! model says which player the Widget shows and what each button asks of it. The real source
//! speaks D-Bus, [`dbus`]; tests also pass players by hand.

pub mod dbus;
pub mod lyrics;
pub mod net;

use crate::window_title::{Title, cut};

/// How many letters of the title and the artists show; all of them are in the tooltip.
pub const MAX_LENGTH: u32 = 40;

/// What a player reports about itself: the MPRIS Player properties the Widget reads.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Player {
    /// Its `PlaybackStatus` is `Playing`.
    pub playing: bool,
    pub title: String,
    pub artists: Vec<String>,
    /// Its `Metadata` holds anything at all.
    pub has_metadata: bool,
    pub can_control: bool,
    pub can_play: bool,
    pub can_pause: bool,
    pub can_go_previous: bool,
    pub can_go_next: bool,
    /// Its `mpris:artUrl`, whatever it holds: [`cover_path`] says if it is one that is shown.
    pub art_url: String,
    /// The application, as the lyrics' list names it: its desktop file, else its name, else the
    /// bus name; filled in by the source.
    pub app: String,
    /// The lyrics the player announces (`xesam:asText`), as it said them.
    pub as_text: Option<String>,
    /// `mpris:length` in microseconds; 0 when the player does not say.
    pub length_us: i64,
    /// Its `Position` in microseconds, as it was when the source read it at `read_at_us` of the
    /// monotonic clock.
    pub position_us: i64,
    pub read_at_us: i64,
    /// Its `Rate`; 0 when the player does not say, which is 1.
    pub rate: f64,
}

/// A button of the Widget.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Button {
    Previous,
    PlayPause,
    Next,
    Stop,
}

/// What the Widget shows: one player.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// "Title – Artist, Artist", cut; whole for the tooltip.
    pub text: Title,
    /// The title and the artists apart, whole, for the Painel, which has the room.
    pub title: String,
    pub artists: String,
    /// The picture of the song, when the player names a file of this computer for it.
    pub cover: Option<std::path::PathBuf>,
    /// The `https` address the player names for the cover, when it names one: [`net`] decides
    /// whether it is taken.
    pub cover_url: Option<String>,
    /// The picture that address gave, once the source has it.
    pub fetched: Option<glib::Bytes>,
    pub playing: bool,
    /// What the lyrics have to show; none while the option is off.
    pub lyrics: Option<LyricsShown>,
    /// Whether each button can be pressed; one that cannot is dimmed.
    pub previous: bool,
    pub play_pause: bool,
    pub next: bool,
}

/// What the Widget and the Painel have to say of the lyrics of the song shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LyricsState {
    Searching,
    /// The player announced none, and the lookup on the internet is off.
    Unannounced,
    /// The application is turned off in the list.
    AppOff,
    /// It does not look like a song.
    NotMusic,
    /// The service could not be reached.
    NoAccess,
    Instrumental,
    NotFound,
    Found,
}

#[derive(Clone, Debug)]
pub struct LyricsShown {
    pub state: LyricsState,
    pub lyrics: Option<std::sync::Arc<lyrics::Lyrics>>,
    /// The index of the line sung now, in synchronised lyrics of a song that plays.
    pub current: Option<usize>,
    /// Whether the lyrics came from the service, which the Painel credits.
    pub from_service: bool,
    /// How the sung line looks, from the options.
    pub style: Style,
}

/// How the sung line looks in the Ilha.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Style {
    /// The line takes the place of the song's name.
    pub in_title: bool,
    pub size: koema_config::media::Size,
    pub width: koema_config::media::Width,
    pub color: koema_config::media::Color,
}

impl LyricsShown {
    /// The line sung now, for the Ilha: only for a song that plays, in synchronised lyrics, and
    /// not between two lines.
    pub fn sung(&self, playing: bool) -> Option<&str> {
        let lines = &self.lyrics.as_ref()?.lines;
        let line = lines.get(self.current.filter(|_| playing && self.state == LyricsState::Found)?)?;
        Some(line.text.as_str()).filter(|text| !text.is_empty())
    }
}

impl PartialEq for LyricsShown {
    fn eq(&self, other: &Self) -> bool {
        self.state == other.state
            && self.current == other.current
            && self.from_service == other.from_service
            && self.style == other.style
            && match (&self.lyrics, &other.lyrics) {
                (Some(a), Some(b)) => std::sync::Arc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            }
    }
}

/// The players on the bus, in the order they arrived, and the one shown.
#[derive(Default)]
pub struct Media {
    players: Vec<(String, Player)>,
    chosen: Option<String>,
}

/// The file `art_url` names, if it is a file of this computer. The URL comes from whatever is on
/// the bus: any other kind is no file.
pub fn cover_path(art_url: &str) -> Option<std::path::PathBuf> {
    let (path, host) = glib::filename_from_uri(art_url).ok()?;
    host.is_none_or(|host| host.is_empty() || host == "localhost")
        .then_some(path)
}

/// The address `art_url` is, if it is one of `https`: any other kind is no cover from the network.
pub fn cover_url(art_url: &str) -> Option<String> {
    let (scheme, rest) = art_url.split_once("://")?;
    (scheme.eq_ignore_ascii_case("https") && !rest.is_empty()).then(|| art_url.to_owned())
}

impl Shown {
    /// What a Painel de mídia has with no player: nothing, and every button dimmed.
    pub fn nothing() -> Self {
        Self {
            text: cut("", MAX_LENGTH),
            title: String::new(),
            artists: String::new(),
            cover: None,
            cover_url: None,
            fetched: None,
            playing: false,
            lyrics: None,
            previous: false,
            play_pause: false,
            next: false,
        }
    }
}

impl Player {
    /// Where the song is at `now_us` of the monotonic clock: the position read, moved on by the time
    /// since at the player's rate while it plays, and never past the end.
    pub fn position_secs(&self, now_us: i64) -> f64 {
        let rate = if self.rate > 0.0 { self.rate } else { 1.0 };
        let moved = if self.playing { (now_us - self.read_at_us).max(0) as f64 * rate } else { 0.0 };
        let mut at = (self.position_us as f64 + moved) / 1e6;
        if self.length_us > 0 {
            at = at.min(self.length_us as f64 / 1e6);
        }
        at.max(0.0)
    }

    /// Something to play: a stopped player with nothing, as a browser keeps while it runs, has not.
    fn loaded(&self) -> bool {
        self.can_play || self.has_metadata
    }
}

impl Media {
    /// A player arrived, or changed; one that starts playing is shown.
    pub fn update(&mut self, name: &str, player: Player) {
        let started = player.playing && !self.player(name).is_some_and(|known| known.playing);
        match self.players.iter_mut().find(|(known, _)| known == name) {
            Some((_, known)) => *known = player,
            None => self.players.push((name.to_owned(), player)),
        }
        if started {
            self.chosen = Some(name.to_owned());
        }
        self.choose();
    }

    pub fn remove(&mut self, name: &str) {
        self.players.retain(|(known, _)| known != name);
        self.choose();
    }

    /// None while no player has anything loaded: the Widget is gone.
    pub fn shown(&self) -> Option<Shown> {
        let player = self.player(self.chosen.as_deref()?)?;
        let artists = player.artists.join(", ");
        let whole = match (player.title.as_str(), artists.as_str()) {
            (title, "") => title.to_owned(),
            ("", artists) => artists.to_owned(),
            (title, artists) => format!("{title} – {artists}"),
        };
        let can = |flag: bool| player.can_control && flag;
        Some(Shown {
            text: cut(&whole, MAX_LENGTH),
            title: player.title.clone(),
            artists,
            cover: cover_path(&player.art_url),
            cover_url: cover_url(&player.art_url),
            fetched: None,
            playing: player.playing,
            lyrics: None,
            previous: can(player.can_go_previous),
            play_pause: can(if player.playing {
                player.can_pause
            } else {
                player.can_play
            }),
            next: can(player.can_go_next),
        })
    }

    /// The player `button` asks, and the MPRIS method it calls; None for a dimmed button.
    pub fn pressed(&self, button: Button) -> Option<(String, &'static str)> {
        let shown = self.shown()?;
        // Play or Pause, not PlayPause, which a player that cannot pause answers with an error
        let (can, method) = match button {
            Button::Previous => (shown.previous, "Previous"),
            Button::PlayPause if shown.playing => (shown.play_pause, "Pause"),
            Button::PlayPause => (shown.play_pause, "Play"),
            Button::Next => (shown.next, "Next"),
            // a playing player that takes control; one stopped has nothing to stop
            Button::Stop => (
                shown.playing && self.player(self.chosen.as_deref()?)?.can_control,
                "Stop",
            ),
        };
        can.then_some((self.chosen.clone()?, method))
    }

    /// The player shown, with its bus name.
    pub fn chosen(&self) -> Option<(&str, &Player)> {
        let name = self.chosen.as_deref()?;
        Some((name, self.player(name)?))
    }

    pub fn set_app(&mut self, name: &str, app: &str) {
        if let Some((_, player)) = self.players.iter_mut().find(|(known, _)| known == name) {
            player.app = app.to_owned();
        }
    }

    /// The player `name` says where the song is: `position_us` at `now_us`.
    pub fn set_position(&mut self, name: &str, position_us: i64, now_us: i64) {
        if let Some((_, player)) = self.players.iter_mut().find(|(known, _)| known == name) {
            player.position_us = position_us;
            player.read_at_us = now_us;
        }
    }

    fn player(&self, name: &str) -> Option<&Player> {
        (self.players.iter())
            .find(|(known, _)| known == name)
            .map(|(_, player)| player)
    }

    /// Plasma's rule, among the players with something loaded: the one shown while it plays,
    /// else one that plays, else the one shown last, else the first.
    fn choose(&mut self) {
        let loaded: Vec<&(String, Player)> = (self.players.iter())
            .filter(|(_, player)| player.loaded())
            .collect();
        let chosen = (loaded.iter()).find(|(name, _)| Some(name) == self.chosen.as_ref());
        let playing = |(_, player): &&&(String, Player)| player.playing;
        let pick = (chosen.filter(playing))
            .or_else(|| loaded.iter().find(playing))
            .or(chosen)
            .or(loaded.first());
        self.chosen = pick.map(|(name, _)| name.clone());
    }
}
