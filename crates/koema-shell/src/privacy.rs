//! The Ilha's privacy Widget: which programs use the microphone or the camera, and whether the
//! screen is captured, as plain values. The microphone is what the sound server lists as
//! recorded ([`crate::volume::Recorder`]); the camera is what PipeWire's graph says ([`graph`]);
//! the screen is what Koema Comp tells. Its view is [`view`].
//!
//! What it cannot see is as much a part of it as what it sees: a program that opens the camera
//! (`/dev/video*`) or the sound card (ALSA) itself, without PipeWire, is invisible to every one
//! of these sources. The Painel and the manual say so, and so does this module's naming: a
//! source that cannot be read is `None`, which is not the same as "nobody".

use gettextrs::gettext;

use crate::volume::Recorder;

pub mod graph;
pub mod view;

/// A program that uses something, as the Widget and the Painel name it: the rule of the Painel do
/// volume ([`crate::volume::who`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    pub name: String,
    /// An icon name that is safe to look up in the icon theme.
    pub icon: String,
}

/// What the Widget tells of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Microphone,
    Camera,
    Screen,
}

impl Kind {
    /// In the order the Widget and the Painel show them.
    pub const ALL: [Kind; 3] = [Kind::Microphone, Kind::Camera, Kind::Screen];

    /// The Tema's name for it, after `island-privacy-`.
    pub fn class(self) -> &'static str {
        match self {
            Kind::Microphone => "microphone",
            Kind::Camera => "camera",
            Kind::Screen => "screen",
        }
    }

    /// The icons of the icon theme for it, the first it has: a different drawing for each, so that
    /// the colour is never the only way to tell them apart.
    pub fn icons(self) -> &'static [&'static str] {
        match self {
            Kind::Microphone => &["audio-input-microphone-symbolic"],
            Kind::Camera => &["camera-web-symbolic"],
            Kind::Screen => &["screen-shared-symbolic", "video-display-symbolic"],
        }
    }

    /// The icon a program using this gets when it names none, or none the theme has: the kind's own
    /// for a program on the microphone or on the camera, which the Painel do volume's (a sound's)
    /// would mislead: the Painel says that something records, and a note does not.
    pub fn fallback_icon(self) -> &'static str {
        match self {
            Kind::Microphone | Kind::Camera => self.icons()[0],
            Kind::Screen => crate::volume::FALLBACK_ICON,
        }
    }

    /// Its name, for a title of the Painel.
    pub fn title(self) -> String {
        match self {
            Kind::Microphone => gettext("Microfone"),
            Kind::Camera => gettext("Câmera"),
            Kind::Screen => gettext("Compartilhamento da tela"),
        }
    }
}

/// What is in use, as the sources last told. A source that cannot be read (no sound server, no
/// PipeWire, no Koema Comp) is `None`: "nobody uses it" and "cannot tell" are different things, and
/// the Painel says which.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Uses {
    pub microphone: Option<Vec<Who>>,
    pub camera: Option<Vec<Who>>,
    pub screen: Option<bool>,
}

/// The programs using a microphone among `recorders`, once each: those whose stream records
/// (it is not paused) and listens to a microphone (not to what an output plays, and not a meter
/// of levels). Two streams of one program, of one name and one icon, are one.
pub fn microphone(recorders: &[Recorder]) -> Vec<Who> {
    let mut using = Vec::new();
    for recorder in recorders.iter().filter(|r| !r.corked && !r.monitor) {
        // a program that names no icon has the microphone's: the sound's is the Painel do volume's
        let icon = match recorder.icon == crate::volume::FALLBACK_ICON {
            true => Kind::Microphone.fallback_icon().to_owned(),
            false => recorder.icon.clone(),
        };
        let who = Who {
            name: recorder.name.clone(),
            icon,
        };
        if !using.contains(&who) {
            using.push(who);
        }
    }
    using
}

impl Uses {
    /// The programs using `kind`; none for the screen, which is not known by program.
    pub fn programs(&self, kind: Kind) -> &[Who] {
        match kind {
            Kind::Microphone => self.microphone.as_deref(),
            Kind::Camera => self.camera.as_deref(),
            Kind::Screen => None,
        }
        .unwrap_or_default()
    }

    /// Whether something of `kind` is in use.
    pub fn is_in_use(&self, kind: Kind) -> bool {
        match kind {
            Kind::Screen => self.screen == Some(true),
            _ => !self.programs(kind).is_empty(),
        }
    }

    /// What is in use, in the order of [`Kind::ALL`].
    pub fn in_use(&self) -> Vec<Kind> {
        Kind::ALL
            .into_iter()
            .filter(|kind| self.is_in_use(*kind))
            .collect()
    }

    /// Whether anything is in use: the Widget is on the Ilha only then.
    pub fn any(&self) -> bool {
        !self.in_use().is_empty()
    }

    /// The names of the programs using `kind`, those `keep` lets through.
    fn names(&self, kind: Kind, keep: impl Fn(&Who) -> bool) -> Vec<&str> {
        (self.programs(kind).iter())
            .filter(|who| keep(who))
            .map(|who| who.name.as_str())
            .collect()
    }

    /// What a screen reader is told the Widget holds: "Microfone em uso por Firefox. Câmera em
    /// uso por Zoom."; empty when nothing is in use.
    pub fn spoken(&self) -> String {
        self.tooltip().replace('\n', " ")
    }

    /// The Widget's tooltip: the sentences of [`Uses::spoken`], a line each.
    pub fn tooltip(&self) -> String {
        let names = |kind| self.names(kind, |_| true);
        said(
            &names(Kind::Microphone),
            &names(Kind::Camera),
            self.is_in_use(Kind::Screen),
        )
        .join("\n")
    }

    /// What began since `before`, in the words of [`Uses::spoken`]: a program that was not using
    /// that thing, a thing that was not in use. What goes on or ends says nothing, and a thing the
    /// sources could not see before counts as not in use.
    pub fn started(&self, before: &Uses) -> String {
        let new = |kind| self.names(kind, |who| !before.programs(kind).contains(who));
        let screen = self.is_in_use(Kind::Screen) && !before.is_in_use(Kind::Screen);
        said(&new(Kind::Microphone), &new(Kind::Camera), screen).join(" ")
    }

    /// What the Painel says under a title of `kind` when nothing is in use there: that nobody is
    /// using it, or that it cannot be seen right now (and why), which is a different thing.
    pub fn says_nothing(&self, kind: Kind) -> String {
        let seen = match kind {
            Kind::Microphone => self.microphone.is_some(),
            Kind::Camera => self.camera.is_some(),
            Kind::Screen => self.screen.is_some(),
        };
        match (kind, seen) {
            (Kind::Microphone, true) => gettext("Nenhum aplicativo está usando o microfone."),
            (Kind::Camera, true) => gettext("Nenhum aplicativo está usando a câmera."),
            (Kind::Screen, true) => gettext("A tela não está sendo compartilhada."),
            (Kind::Microphone, false) => {
                gettext("Não dá para ver o microfone agora: o servidor de som não responde.")
            }
            (Kind::Camera, false) => gettext("Não dá para ver a câmera agora: o PipeWire não responde."),
            (Kind::Screen, false) => {
                gettext("Não dá para ver a captura da tela agora: o Koema Comp não informa.")
            }
        }
    }
}

/// One sentence for each thing in use, naming its programs, in the order of [`Kind::ALL`].
fn said(microphone: &[&str], camera: &[&str], screen: bool) -> Vec<String> {
    let mut sentences = Vec::new();
    if !microphone.is_empty() {
        sentences.push(in_use_by(Kind::Microphone, microphone));
    }
    if !camera.is_empty() {
        sentences.push(in_use_by(Kind::Camera, camera));
    }
    if screen {
        sentences.push(gettext("A tela está sendo compartilhada."));
    }
    sentences
}

/// "Microfone em uso por A, B e C."
fn in_use_by(kind: Kind, names: &[&str]) -> String {
    let apps = list(names);
    match kind {
        // TRANSLATORS: {apps} as "Firefox", "Firefox e Zoom" or "Firefox, Zoom e Obs"
        Kind::Microphone => gettext("Microfone em uso por {apps}."),
        // TRANSLATORS: {apps} as "Firefox", "Firefox e Zoom" or "Firefox, Zoom e Obs"
        _ => gettext("Câmera em uso por {apps}."),
    }
    .replace("{apps}", &apps)
}

/// `names` as one phrase: "A", "A e B", "A, B e C".
fn list(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [only] => (*only).to_owned(),
        [others @ .., last] => {
            // TRANSLATORS: the last of a list of names, {others} as "A, B" and {last} as "C"
            gettext("{others} e {last}")
                .replace("{others}", &others.join(", "))
                .replace("{last}", last)
        }
    }
}
