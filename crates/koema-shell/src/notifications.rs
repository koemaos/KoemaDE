//! The Notificações the apps send: which ones exist, which are in the Histórico, and what each
//! app is told when one of its own ends. Everything that happens to a Notificação comes in as a
//! call here and what to tell the app comes out, so its whole life is decided without a bus
//! (see "A vida de uma notificação" in the manual). The real
//! source speaks D-Bus, [`dbus`].

pub mod dbus;

use std::{path::PathBuf, time::Duration};

/// The most Notificações the Histórico keeps: past it the oldest goes.
pub const MAX_HISTORY: usize = 100;

/// The most letters kept of what an app sends, each as shown: its name, a title, a body and the
/// label of an action; and the most actions. Any program on the bus sends as much as it likes,
/// and it is all kept in the Histórico and laid out as text.
pub const MAX_NAME: usize = 100;
pub const MAX_SUMMARY: usize = 300;
pub const MAX_BODY: usize = 5000;
pub const MAX_ACTIONS: usize = 8;

/// `text` cut to `most` letters, with an ellipsis for the rest.
pub fn cut(text: &str, most: usize) -> String {
    match text.char_indices().nth(most) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// The most Avisos on screen at once, on all monitors together: the others wait.
pub const MAX_ON_SCREEN: usize = 3;

/// How long an Aviso stays when the app does not say.
pub const DEFAULT_LIFE: Duration = Duration::from_secs(5);

/// The category of a Lembrete of the calendar. Its Aviso comes through the Não perturbe, as an
/// urgent one does, without the looks of one.
pub const REMINDER: &str = "x-koema.calendar.reminder";

/// The most bytes of pixels kept for one Notificação's picture (1024 by 1024 with alpha): any
/// program on the bus can send one, and a hundred stay in the Histórico.
pub const MAX_PIXELS: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Urgency {
    Low,
    #[default]
    Normal,
    Critical,
}

/// How long its Aviso stays, as the app asked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Timeout {
    /// The Koema Shell decides.
    #[default]
    Default,
    Never,
    Millis(u32),
}

/// Pixels an app sent: 8 bits a channel, three channels or, with `has_alpha`, four.
#[derive(Clone, Debug, PartialEq)]
pub struct Pixels {
    pub width: i32,
    pub height: i32,
    pub rowstride: i32,
    pub has_alpha: bool,
    pub bytes: Vec<u8>,
}

impl Pixels {
    /// What an app's `image-data` holds, if its numbers agree with its bytes and it is not past
    /// [`MAX_PIXELS`].
    // shortcut: a picture past the cap is dropped, not scaled down; scale it if an app is seen sending bigger ones
    pub fn checked(
        width: i32,
        height: i32,
        rowstride: i32,
        has_alpha: bool,
        bits_per_sample: i32,
        channels: i32,
        bytes: Vec<u8>,
    ) -> Option<Self> {
        let expected = if has_alpha { 4 } else { 3 };
        if bits_per_sample != 8 || channels != expected || width <= 0 || height <= 0 {
            return None;
        }
        let row = usize::try_from(width).ok()?.checked_mul(expected as usize)?;
        let stride = usize::try_from(rowstride).ok()?;
        // the last row may stop at its last pixel
        let needed = stride.checked_mul(height as usize - 1)?.checked_add(row)?;
        (stride >= row && bytes.len() >= needed && bytes.len() <= MAX_PIXELS).then_some(Self {
            width,
            height,
            rowstride,
            has_alpha,
            bytes,
        })
    }
}

/// The one picture of a Notificação.
#[derive(Clone, Debug, PartialEq)]
pub enum Image {
    Pixels(Pixels),
    File(PathBuf),
    /// A name of the icon theme.
    Named(String),
}

impl Image {
    /// What an `image-path` or an `app_icon` names: a `file://` address, a path or an icon's
    /// name; none when empty.
    pub fn named(text: &str) -> Option<Self> {
        if text.is_empty() {
            return None;
        }
        if let Some(path) = text.strip_prefix("file://") {
            return Some(Self::File(PathBuf::from(unescaped(path))));
        }
        Some(if text.starts_with('/') {
            Self::File(PathBuf::from(text))
        } else {
            Self::Named(text.to_owned())
        })
    }
}

/// A path out of a `file://` address, its `%xx` read as bytes.
fn unescaped(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|hex| std::str::from_utf8(hex).ok());
        match (bytes[i], hex.and_then(|hex| u8::from_str_radix(hex, 16).ok())) {
            (b'%', Some(byte)) => {
                out.push(byte);
                i += 3;
            }
            (byte, _) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A button of a Notificação. The key `default` is the click on the Aviso itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub key: String,
    pub label: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notification {
    /// Given by [`Notifications::notify`]; never 0.
    pub id: u32,
    /// The bus name of the app's connection: who is told what happens to it.
    pub sender: String,
    pub app_name: String,
    pub image: Option<Image>,
    pub summary: String,
    /// Markup a GTK label shows as it is: see [`markup`].
    pub body: String,
    pub urgency: Urgency,
    pub timeout: Timeout,
    pub actions: Vec<Action>,
    /// Never in the Histórico: it ends when its Aviso leaves the screen.
    pub transient: bool,
    /// Stays after one of its actions is chosen.
    pub resident: bool,
    pub desktop_entry: Option<String>,
    pub category: Option<String>,
    /// When it arrived, in seconds of the caller's clock; one that takes the place of another
    /// keeps the time, as it keeps the place in the Histórico.
    pub at: i64,
}

/// Why a Notificação ended, with the numbers of `NotificationClosed`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reason {
    Expired = 1,
    Dismissed = 2,
    Closed = 3,
    /// The Histórico was full and it was the oldest.
    Undefined = 4,
}

/// The app at `to` is told its Notificação `id` ended.
#[derive(Clone, Debug, PartialEq)]
pub struct Closed {
    pub to: String,
    pub id: u32,
    pub reason: Reason,
}

/// Every Notificação that exists, oldest first.
#[derive(Default)]
pub struct Notifications {
    last_id: u32,
    list: Vec<Notification>,
}

impl Notifications {
    /// A Notificação arrives. With `replaces` naming one that exists it takes its place and its
    /// id; otherwise it is new, with a new id (also when `replaces` names none, as in GNOME: the
    /// specification does not say). Gives its id, and who is told what ended to make room.
    pub fn notify(&mut self, mut notification: Notification, replaces: u32) -> (u32, Vec<Closed>) {
        if let Some(old) = self.list.iter_mut().find(|n| replaces != 0 && n.id == replaces) {
            notification.id = replaces;
            notification.at = old.at;
            *old = notification;
            return (replaces, Vec::new());
        }
        // never 0, never one in use, also after the counter goes round
        loop {
            self.last_id = self.last_id.checked_add(1).unwrap_or(1);
            if self.get(self.last_id).is_none() {
                break;
            }
        }
        notification.id = self.last_id;
        self.list.push(notification);
        let mut closed = Vec::new();
        while self.history().count() > MAX_HISTORY {
            let oldest = self.list.iter().position(|n| !n.transient).unwrap();
            closed.push(self.ended(oldest, Reason::Undefined));
        }
        (self.last_id, closed)
    }

    /// The app closes its Notificação; `None` when `id` names none.
    pub fn close(&mut self, id: u32) -> Option<Closed> {
        self.end(id, Reason::Closed)
    }

    /// The user dismisses it, from its Aviso or from the Histórico: it is gone for good.
    pub fn dismiss(&mut self, id: u32) -> Option<Closed> {
        self.end(id, Reason::Dismissed)
    }

    /// The user empties the Histórico: every Notificação goes, the passing ones too.
    pub fn dismiss_all(&mut self) -> Vec<Closed> {
        (0..self.list.len())
            .map(|_| self.ended(0, Reason::Dismissed))
            .collect()
    }

    /// Its Aviso left the screen by itself. It stays in the Histórico and the app is told
    /// nothing; only a passing one, with no Histórico, ends here.
    pub fn left_screen(&mut self, id: u32) -> Option<Closed> {
        self.get(id)?
            .transient
            .then(|| self.end(id, Reason::Expired))
            .flatten()
    }

    pub fn get(&self, id: u32) -> Option<&Notification> {
        self.list.iter().find(|n| n.id == id)
    }

    /// The Histórico, newest first: every Notificação but the passing ones, from when it comes.
    pub fn history(&self) -> impl Iterator<Item = &Notification> {
        self.list.iter().rev().filter(|n| !n.transient)
    }

    /// The user chose the action `key` of the Notificação `id`: the app to tell, if it offers
    /// that action still, and the end of the Notificação, which goes with the choice unless it
    /// is `resident`.
    pub fn invoked(&mut self, id: u32, key: &str) -> Option<(String, Option<Closed>)> {
        let notification = self.get(id)?;
        notification.actions.iter().find(|action| action.key == key)?;
        let (to, stays) = (notification.sender.clone(), notification.resident);
        Some((
            to,
            if stays {
                None
            } else {
                self.end(id, Reason::Dismissed)
            },
        ))
    }

    /// The app `sender` left the bus: its Notificações stay, with nothing left to choose.
    /// Whether any changed.
    pub fn sender_left(&mut self, sender: &str) -> bool {
        let mut changed = false;
        for notification in self.list.iter_mut().filter(|n| n.sender == sender) {
            changed |= !notification.actions.is_empty();
            notification.actions.clear();
        }
        changed
    }

    fn end(&mut self, id: u32, reason: Reason) -> Option<Closed> {
        let index = self.list.iter().position(|n| n.id == id)?;
        Some(self.ended(index, reason))
    }

    fn ended(&mut self, index: usize, reason: Reason) -> Closed {
        let notification = self.list.remove(index);
        Closed {
            to: notification.sender,
            id: notification.id,
            reason,
        }
    }
}

/// The body an app sent, as markup a GTK label always takes: `b`, `i` and `u` stay, closed in
/// the order they opened; every other tag goes and its text stays (a link is not clickable, an
/// image shows nothing: the Koema Shell promises neither); a `<` or `&` that starts nothing is
/// shown as it is.
pub fn markup(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut open: Vec<&str> = Vec::new();
    let mut rest = body;
    while let Some(at) = rest.find(['<', '>', '&']) {
        out.push_str(&rest[..at]);
        let from = &rest[at..];
        rest = &from[1..];
        match from.as_bytes()[0] {
            b'>' => out.push_str("&gt;"),
            b'&' => match entity(from) {
                Some(length) => {
                    out.push_str(&from[..length]);
                    rest = &from[length..];
                }
                None => out.push_str("&amp;"),
            },
            _ => {
                // a tag is a name, with a slash before or attributes after, up to the next `>`
                let end = from.find('>').filter(|end| !from[1..*end].contains('<'));
                let inside = end.map(|end| &from[1..end]).unwrap_or_default();
                let closing = inside.starts_with('/');
                let name = inside.trim_start_matches('/');
                let name = name
                    .split(|c: char| !c.is_ascii_alphanumeric())
                    .next()
                    .unwrap_or_default();
                let Some(end) = end.filter(|_| !name.is_empty()) else {
                    out.push_str("&lt;");
                    continue;
                };
                rest = &from[end + 1..];
                let kept = ["b", "i", "u"]
                    .into_iter()
                    .find(|tag| name.eq_ignore_ascii_case(tag));
                let plain = inside.len() == name.len() + usize::from(closing);
                match kept {
                    // closing one closes those opened inside it
                    Some(tag) if closing && plain && open.contains(&tag) => {
                        while let Some(inner) = open.pop() {
                            out.push_str(&format!("</{inner}>"));
                            if inner == tag {
                                break;
                            }
                        }
                    }
                    Some(tag) if !closing && plain => {
                        open.push(tag);
                        out.push_str(&format!("<{tag}>"));
                    }
                    _ => {}
                }
            }
        }
    }
    out.push_str(rest);
    for tag in open.into_iter().rev() {
        out.push_str(&format!("</{tag}>"));
    }
    out
}

/// How many bytes at the start of `text`, which begins with `&`, are an entity a GTK label
/// knows: the five of XML, or a character by its number.
fn entity(text: &str) -> Option<usize> {
    let end = text.find(';').filter(|end| *end <= 10)?;
    let name = &text[1..end];
    let known = match name.strip_prefix('#') {
        Some(number) => {
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) if hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
                    u32::from_str_radix(hex, 16).ok()?
                }
                None if number.bytes().all(|b| b.is_ascii_digit()) => number.parse().ok()?,
                _ => return None,
            };
            // what XML allows in text
            char::from_u32(code).is_some_and(|c| c >= ' ' || matches!(c, '\t' | '\n' | '\r'))
        }
        None => matches!(name, "amp" | "lt" | "gt" | "quot" | "apos"),
    };
    known.then_some(end + 1)
}

/// Which Notificações have an Aviso on screen and for how long, and which wait for room. Time is
/// the caller's, counted from wherever it likes: the shell's clock, or a test's.
#[derive(Default)]
pub struct Avisos {
    /// Oldest first: the first is the one at the bottom.
    shown: Vec<Aviso>,
    /// In the order they came, each with how long its Aviso will stay, whether it comes through
    /// the Não perturbe, and whether it [yields](Aviso::yields).
    waiting: Vec<(u32, Option<Duration>, bool, bool)>,
    /// With the Não perturbe on, or a window in tela cheia in front where the Avisos would
    /// show: only an urgent Notificação or a Lembrete that arrives gets an Aviso.
    quiet: bool,
}

struct Aviso {
    id: u32,
    /// Whether it comes through the Não perturbe: an urgent one, or a Lembrete.
    urgent: bool,
    /// Whether it leaves for one that arrives when none on screen would leave by itself: any
    /// but an urgent one, and a passing one, which would end with its Aviso.
    yields: bool,
    /// When it leaves; `None` for one that stays, or whose time is held.
    until: Option<Duration>,
    /// The time left to one under the pointer, which holds it.
    held: Option<Option<Duration>>,
}

/// How long the Aviso of `notification` stays on screen; `None` until the user dismisses it,
/// as an urgent one always does.
fn life(notification: &Notification) -> Option<Duration> {
    match (notification.urgency, notification.timeout) {
        (Urgency::Critical, _) | (_, Timeout::Never) => None,
        (_, Timeout::Millis(millis)) => Some(Duration::from_millis(millis.into())),
        (_, Timeout::Default) => Some(DEFAULT_LIFE),
    }
}

impl Avisos {
    /// `notification` came, or took the place of an older one. On screen it stays where it is,
    /// its time counted again; waiting, it keeps its turn; one whose Aviso had left gets
    /// another.
    ///
    /// Whether it has an Aviso, or waits for one: while it is [quiet](Self::set_quiet), one that
    /// is not urgent and has none gets none, now or later.
    pub fn arrived(&mut self, notification: &Notification, now: Duration) -> bool {
        let (id, life) = (notification.id, life(notification));
        let critical = notification.urgency == Urgency::Critical;
        let yields = !critical && !notification.transient;
        let urgent = critical || notification.category.as_deref() == Some(REMINDER);
        if let Some(aviso) = self.shown.iter_mut().find(|aviso| aviso.id == id) {
            (aviso.urgent, aviso.yields) = (urgent, yields);
            match &mut aviso.held {
                Some(left) => *left = life,
                None => aviso.until = life.map(|life| now + life),
            }
        } else if let Some(waiting) = self.waiting.iter_mut().find(|waiting| waiting.0 == id) {
            (waiting.1, waiting.2, waiting.3) = (life, urgent, yields);
        } else if self.quiet && !urgent {
            return false;
        } else {
            self.waiting.push((id, life, urgent, yields));
            self.fill(now);
        }
        true
    }

    /// Whether only an urgent Notificação that arrives gets an Aviso.
    pub fn set_quiet(&mut self, quiet: bool) {
        self.quiet = quiet;
    }

    /// The Não perturbe was turned on: the Avisos that are not urgent leave the screen, and
    /// those that waited for room wait no more. Their ids, for [`Notifications::left_screen`].
    pub fn silence(&mut self) -> Vec<u32> {
        let shown = self
            .shown
            .iter()
            .filter(|aviso| !aviso.urgent)
            .map(|aviso| aviso.id);
        let waiting = self
            .waiting
            .iter()
            .filter(|waiting| !waiting.2)
            .map(|waiting| waiting.0);
        let gone = shown.chain(waiting).collect();
        self.shown.retain(|aviso| aviso.urgent);
        self.waiting.retain(|waiting| waiting.2);
        gone
    }

    /// Whether the Aviso of `id` is of an urgent Notificação.
    pub fn urgent(&self, id: u32) -> bool {
        self.shown.iter().any(|aviso| aviso.id == id && aviso.urgent)
    }

    /// The Notificação `id` ended, whoever ended it: its Aviso goes, and the next takes the room.
    pub fn ended(&mut self, id: u32, now: Duration) {
        self.shown.retain(|aviso| aviso.id != id);
        self.waiting.retain(|waiting| waiting.0 != id);
        self.fill(now);
    }

    /// The pointer came over the Aviso of `id` or left it: its time stops meanwhile.
    pub fn hover(&mut self, id: u32, over: bool, now: Duration) {
        let Some(aviso) = self.shown.iter_mut().find(|aviso| aviso.id == id) else {
            return;
        };
        match (over, aviso.held) {
            (true, None) => aviso.held = Some(aviso.until.take().map(|until| until.saturating_sub(now))),
            (false, Some(left)) => {
                aviso.until = left.map(|left| now + left);
                aviso.held = None;
                // it may be the one that leaves for an Aviso that waits, which it could not while
                // it was held
                self.fill(now);
            }
            _ => {}
        }
    }

    /// The Avisos whose time is over at `now` leave the screen: their ids, for
    /// [`Notifications::left_screen`].
    pub fn expired(&mut self, now: Duration) -> Vec<u32> {
        let over = |aviso: &Aviso| aviso.until.is_some_and(|until| until <= now);
        let gone = self
            .shown
            .iter()
            .filter(|aviso| over(aviso))
            .map(|aviso| aviso.id)
            .collect();
        self.shown.retain(|aviso| !over(aviso));
        self.fill(now);
        gone
    }

    /// When the next Aviso leaves by itself, if any will.
    pub fn next(&self) -> Option<Duration> {
        self.shown.iter().filter_map(|aviso| aviso.until).min()
    }

    /// The Notificações with an Aviso on screen, from the bottom one up.
    pub fn on_screen(&self) -> Vec<u32> {
        self.shown.iter().map(|aviso| aviso.id).collect()
    }

    /// Those that wait come in while there is room; the time of each counts from then.
    fn fill(&mut self, now: Duration) {
        while self.shown.len() < MAX_ON_SCREEN && !self.waiting.is_empty() {
            let (id, life, urgent, yields) = self.waiting.remove(0);
            self.shown.push(Aviso {
                id,
                urgent,
                yields,
                until: life.map(|life| now + life),
                held: None,
            });
        }
        // one still waits and none on screen would leave by itself: the oldest that yields, and
        // is not under the pointer, leaves now, so that what arrives is seen
        let stays = |aviso: &Aviso| aviso.until.is_none() && !matches!(aviso.held, Some(Some(_)));
        if !self.waiting.is_empty() && self.shown.iter().all(stays) {
            let oldest = self
                .shown
                .iter_mut()
                .find(|aviso| aviso.yields && aviso.held.is_none());
            if let Some(oldest) = oldest {
                oldest.until = Some(now);
            }
        }
    }
}

/// What the Ilha's Widget of the count of Notificações shows.
#[derive(Debug, PartialEq, Eq)]
pub struct CountShown {
    /// How many the Histórico holds, "3", "99+" past 99; empty while another program answers.
    pub text: String,
    pub tooltip: String,
    /// Whether the Koema Shell answers for the Notificações: dimmed otherwise.
    pub ours: bool,
}

/// What the count shows with `count` Notificações in the Histórico; with `other`, what says
/// that another program answers for them, that alone, dimmed. Nothing with none to count.
pub fn count_shown(count: usize, other: Option<&str>) -> Option<CountShown> {
    if let Some(other) = other {
        return Some(CountShown {
            text: String::new(),
            tooltip: other.to_owned(),
            ours: false,
        });
    }
    let text = match count {
        0 => return None,
        1..=99 => count.to_string(),
        _ => "99+".to_owned(),
    };
    let tooltip = match count {
        1 => gettextrs::gettext("1 notificação"),
        // TRANSLATORS: how many notifications the history holds, two or more
        _ => gettextrs::gettext("{n} notificações").replace("{n}", &count.to_string()),
    };
    Some(CountShown {
        text,
        tooltip,
        ours: true,
    })
}

/// What the Ilha's Widget of the Não perturbe shows.
#[derive(Debug, PartialEq, Eq)]
pub struct QuietShown {
    pub on: bool,
    pub tooltip: String,
    /// Whether the Koema Shell answers for the Notificações: dimmed otherwise, and a click does
    /// nothing.
    pub ours: bool,
}

/// What the Não perturbe shows, `on` or off; with `other`, what says that another program
/// answers for the Notificações, dimmed.
pub fn quiet_shown(on: bool, other: Option<&str>) -> QuietShown {
    let tooltip = match (other, on) {
        (Some(other), _) => other.to_owned(),
        (None, true) => gettextrs::gettext("Não perturbe: ligado"),
        (None, false) => gettextrs::gettext("Não perturbe: desligado"),
    };
    QuietShown {
        on,
        tooltip,
        ours: other.is_none(),
    }
}
