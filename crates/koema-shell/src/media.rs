//! The Ilha's media Widget: what is playing, and previous, play or pause, and next. Its source
//! reports each player's MPRIS properties as plain values under the player's bus name, and the
//! model says which player the Widget shows and what each button asks of it. The real source
//! speaks D-Bus, [`dbus`]; tests also pass players by hand.

pub mod dbus;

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
    pub playing: bool,
    /// Whether each button can be pressed; one that cannot is dimmed.
    pub previous: bool,
    pub play_pause: bool,
    pub next: bool,
}

/// The players on the bus, in the order they arrived, and the one shown.
#[derive(Default)]
pub struct Media {
    players: Vec<(String, Player)>,
    chosen: Option<String>,
}

/// The file `art_url` names, if it is a file of this computer. The Shell does not go to the
/// network for a player's picture, and the URL comes from whatever is on the bus: any other kind
/// is no cover.
pub fn cover_path(art_url: &str) -> Option<std::path::PathBuf> {
    let (path, host) = glib::filename_from_uri(art_url).ok()?;
    host.is_none_or(|host| host.is_empty() || host == "localhost")
        .then_some(path)
}

impl Shown {
    /// What a Painel de mídia has with no player: nothing, and every button dimmed.
    pub fn nothing() -> Self {
        Self {
            text: cut("", MAX_LENGTH),
            title: String::new(),
            artists: String::new(),
            cover: None,
            playing: false,
            previous: false,
            play_pause: false,
            next: false,
        }
    }
}

impl Player {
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
            playing: player.playing,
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
