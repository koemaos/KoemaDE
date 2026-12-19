//! The lyrics of the song shown, in the source: when they are looked for, what is kept of the
//! answers, the one request at a time, the retry after a failure, and the clock that moves the
//! sung line while something on screen needs it.

use std::{sync::Arc, time::Duration};

use super::{Source, net};
use crate::media::{
    LyricsShown, LyricsState,
    lyrics::{self, Lyrics, Outcome, Request},
};

/// How far ahead of the player's position a line is sung, in seconds: what a singer has already
/// started when the line is read.
const LEAD: f64 = 0.25;
/// How often the sung line is looked at while it is watched.
const TICK: Duration = Duration::from_millis(100);

#[derive(Default)]
pub struct Engine {
    /// What the Widget has to say of the song, none while there is nothing to say.
    state: Option<(LyricsState, Option<Arc<Lyrics>>, bool)>,
    /// The song the service is being asked about.
    busy: bool,
    /// Answers kept, newest last; in memory only.
    cache: Vec<(String, Outcome)>,
    /// A song whose lookup failed, until the retry.
    failed: Option<String>,
    /// The clock that moves the sung line, running while the flag is set.
    tick: Option<std::rc::Rc<std::cell::Cell<bool>>>,
    watched: bool,
    last_line: Option<usize>,
}

impl Source {
    /// Something on screen shows the sung line (the Ilha's Widget, or the Painel open): only then
    /// does the clock run.
    pub fn set_watched(&self, watched: bool) {
        self.0.lyrics.borrow_mut().watched = watched;
        self.arm();
    }

    /// Whether the clock that moves the sung line is running.
    pub fn ticking(&self) -> bool {
        self.0.lyrics.borrow().tick.is_some()
    }

    /// Where the list of applications seen is told when it changes, to be written down.
    pub fn on_apps(&self, sink: impl Fn(&[String]) + 'static) {
        *self.0.apps_sink.borrow_mut() = Some(Box::new(sink));
    }

    /// What the lyrics have to show for the song shown, at this moment.
    pub(super) fn lyrics_shown(&self) -> Option<LyricsShown> {
        if !self.0.options.borrow().lyrics {
            return None;
        }
        let (state, lyrics, from_service) = self.0.lyrics.borrow().state.clone()?;
        let current = lyrics.as_ref().and_then(|lyrics| {
            let media = self.0.media.borrow();
            let (_, player) = media.chosen()?;
            lyrics.line_at(player.position_secs(glib::monotonic_time()) + LEAD)
        });
        let options = self.0.options.borrow();
        let style = crate::media::Style {
            in_title: options.lyrics_in_title,
            size: options.size,
            width: options.width,
            color: options.color.clone(),
        };
        Some(LyricsShown { state, lyrics, current, from_service, style })
    }

    /// Looks again at what the lyrics should be for the song shown now: nothing with the option
    /// off, else the application's turn, what the player announces, whether it is a song, what is
    /// kept, and only then a question to the service.
    pub(super) fn sync_lyrics(&self) {
        let options = self.0.options.borrow().clone();
        let song = self.0.media.borrow().chosen().map(|(name, player)| {
            let app = if player.app.is_empty() { name.trim_start_matches("org.mpris.MediaPlayer2.").to_owned() } else { player.app.clone() };
            (app, player.title.clone(), player.artists.join(", "), player.length_us as f64 / 1e6, player.as_text.clone())
        });
        let Some((app, title, artist, duration, announced)) = song.filter(|_| options.lyrics).filter(|s| !s.1.is_empty()) else {
            self.0.lyrics.borrow_mut().state = None;
            self.arm();
            return;
        };
        // each application that plays is noted, on, once the option is on
        if self.0.options.borrow_mut().note_app(&app) {
            let apps = self.0.options.borrow().apps.clone();
            if let Some(sink) = &*self.0.apps_sink.borrow() {
                sink(&apps);
            }
        }
        let options = self.0.options.borrow().clone();
        let key = format!("{title}\n{artist}");
        let announced = announced.and_then(|text| lyrics::parse(&text));
        let state = if !options.app_on(&app) {
            (LyricsState::AppOff, None, false)
        } else if let Some(lyrics) = announced {
            (LyricsState::Found, Some(Arc::new(lyrics)), false)
        } else if !options.lyrics_search {
            // the lookup on the internet is its own switch: without it nothing is asked
            (LyricsState::Unannounced, None, false)
        } else if !lyrics::looks_like_music(&title, &lyrics::artist_of(&artist), &app, duration) {
            (LyricsState::NotMusic, None, false)
        } else if let Some(outcome) = self.0.lyrics.borrow().cache.iter().find(|(k, _)| *k == key).map(|(_, o)| o.clone()) {
            match outcome {
                Outcome::Found(lyrics) if lyrics.instrumental => (LyricsState::Instrumental, None, true),
                Outcome::Found(lyrics) => (LyricsState::Found, Some(lyrics), true),
                _ => (LyricsState::NotFound, None, true),
            }
        } else if self.0.lyrics.borrow().failed.as_deref() == Some(key.as_str()) {
            (LyricsState::NoAccess, None, false)
        } else {
            self.ask(key, Request { title, artist, duration });
            (LyricsState::Searching, None, false)
        };
        let mut engine = self.0.lyrics.borrow_mut();
        if engine.state.as_ref().map(|s| (s.0, s.2, s.1.as_ref().map(Arc::as_ptr)))
            != Some((state.0, state.2, state.1.as_ref().map(Arc::as_ptr)))
        {
            engine.last_line = None;
        }
        engine.state = Some(state);
        drop(engine);
        self.arm();
    }

    /// The service is asked about `request`, one song at a time: when another is being asked, this
    /// waits, and is looked at again when that one's answer comes.
    fn ask(&self, key: String, request: Request) {
        if self.0.lyrics.borrow().busy {
            return;
        }
        self.0.lyrics.borrow_mut().busy = true;
        let (client, base) = (self.0.net.lyrics.clone(), self.0.net.lyrics_base.clone());
        let this = self.clone();
        net::run(
            self.0.net.lyrics_limit,
            move |cancel| Some(lyrics::search(&client, &base, &request, cancel)),
            move |outcome| {
                let outcome = outcome.unwrap_or(Outcome::Failed);
                {
                    let mut engine = this.0.lyrics.borrow_mut();
                    engine.busy = false;
                    match outcome {
                        Outcome::Failed => engine.failed = Some(key.clone()),
                        _ => {
                            engine.cache.retain(|(k, _)| *k != key);
                            engine.cache.push((key.clone(), outcome));
                            let extra = engine.cache.len().saturating_sub(lyrics::KEPT);
                            engine.cache.drain(..extra);
                        }
                    }
                }
                let failed = this.0.lyrics.borrow().failed.clone() == Some(key.clone());
                if failed {
                    // the song is asked about again after a while, if it is still the song shown
                    let (again, retry) = (this.clone(), this.0.net.lyrics_retry);
                    net::after(retry, move || {
                        again.0.lyrics.borrow_mut().failed = None;
                        again.sync_lyrics();
                        (again.0.changed)(&again);
                    });
                }
                this.sync_lyrics();
                (this.0.changed)(&this);
            },
        );
    }

    /// Whether the sung line has to be followed: synchronised lyrics of a song that plays, with
    /// something on screen to show the line.
    fn needs_tick(&self) -> bool {
        let engine = self.0.lyrics.borrow();
        let synced = engine
            .state
            .as_ref()
            .is_some_and(|(state, lyrics, _)| *state == LyricsState::Found && lyrics.as_ref().is_some_and(|l| l.synced));
        synced
            && engine.watched
            && self.0.options.borrow().lyrics
            && self.0.media.borrow().chosen().is_some_and(|(_, player)| player.playing)
    }

    fn arm(&self) {
        let needed = self.needs_tick();
        let running = self.0.lyrics.borrow().tick.is_some();
        if needed && !running {
            let alive = std::rc::Rc::new(std::cell::Cell::new(true));
            self.0.lyrics.borrow_mut().tick = Some(alive.clone());
            let this = self.clone();
            glib::spawn_future_local(async move {
                loop {
                    glib::timeout_future(TICK).await;
                    if !alive.get() {
                        break;
                    }
                    if !this.needs_tick() {
                        this.0.lyrics.borrow_mut().tick = None;
                        break;
                    }
                    let line = this.lyrics_shown().and_then(|shown| shown.current);
                    if this.0.lyrics.borrow().last_line != line {
                        this.0.lyrics.borrow_mut().last_line = line;
                        (this.0.changed)(&this);
                    }
                }
            });
        } else if !needed && running {
            if let Some(alive) = self.0.lyrics.borrow_mut().tick.take() {
                alive.set(false);
            }
        }
    }
}
