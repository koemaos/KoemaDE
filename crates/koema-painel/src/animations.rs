//! The Animações page: the level and the speed of the animations, which Koema Comp, the Koema Shell
//! and the Painel itself follow (`[motion]` of `appearance.toml`), and Koema Comp's own animation of
//! minimising (`[animations]` of `koema-comp.toml`). The two old keys of that table, `enabled` and
//! `duration_factor`, are lines of the page only while the file has them: they still rule Koema Comp,
//! with the level, and the page is the way back from them.
//!
//! Over the page there is a preview ([`Demo`], drawn by `animations_view.rs`): a Painel that grows
//! from a Widget of the Ilha, holds and goes back in, along the curves and times of the Regra de
//! movimento, which `koema_config::movement` has for the compositor and for this to draw from.

use std::{path::Path, time::Duration};

use gettextrs::gettext;
use koema_config::{
    appearance::{AnimationLevel, Appearance, Motion},
    koema_comp::{KoemaComp, Level, Minimize},
    movement::{self, Growth},
};

use crate::{Control, Dimmed, File, Lead, Page, acessibilidade, query::Running};

pub const ID: &str = "animations";
const LEVEL: &[&str] = &["motion", "level"];
const SPEED: &[&str] = &["motion", "speed"];
const ENABLED: &[&str] = &["animations", "enabled"];
const DURATION: &[&str] = &["animations", "duration_factor"];

pub fn page(dir: &Path, running: Option<&Running>) -> Page {
    let koema_comp = File::<KoemaComp>::read(dir);
    let appearance = File::<Appearance>::read(dir);
    let animations = &koema_comp.loaded.config.animations;
    let mut minimize = koema_comp.setting(
        &["animations", "minimize"],
        "window-minimize-symbolic",
        gettext("Animação de minimizar"),
        gettext(
            // never "restaurar": the search for the shortcut "Restaurar a janela" would find this
            // card first
            "Como a janela vai até o ícone dela na Barra de Tarefas ao minimizar, e volta dele. \
             Gênio: a janela afunila até o ícone; no nível de qualidade baixo, ela encolhe.",
        ),
        Control::Segmented(vec![("shrink", gettext("Encolher")), ("genie", gettext("Gênio"))]),
    );
    if animations.minimize == Minimize::Genie
        && running.is_some_and(|running| running.in_force == Some(Level::Low))
    {
        minimize.description = format!(
            "{} {}",
            minimize.description,
            gettext("Agora o nível de qualidade é o baixo: o Gênio aparece como encolhimento.")
        );
    }
    let level = appearance.setting(
        LEVEL,
        "media-playback-start-symbolic",
        gettext("Nível das animações"),
        gettext(
            "Todas: o Painel que nasce de um Widget da Ilha passa um pouco do tamanho antes de \
             assentar. Reduzidas: sem esse quique. Nenhuma: tudo aparece de uma vez.",
        ),
        Control::Segmented(vec![
            ("all", gettext("Todas")),
            ("reduced", gettext("Reduzidas")),
            ("none", gettext("Nenhuma")),
        ]),
    );
    let speed = appearance.setting(
        SPEED,
        "preferences-system-time-symbolic",
        gettext("Velocidade das animações"),
        gettext(
            "A duração: 1 é a normal, 2 leva metade do tempo e 0,5 o dobro. Vale no Koema Comp, no Koema \
             Shell e no Painel.",
        ),
        // quarters: the halves and doubles a person asks for, and the file's 0.25 to 4 whole
        Control::Slider {
            min: *Motion::SPEEDS.start(),
            max: *Motion::SPEEDS.end(),
            step: 0.25,
        },
    );
    // the two of before the level: only while the file has them, with icons of their own, not the
    // level's and the speed's, which they would be taken for
    let mut enabled = koema_comp.setting(
        ENABLED,
        "system-run-symbolic",
        gettext("Animações do Koema Comp ligadas"),
        gettext(
            "Uma chave do koema-comp.toml de antes do nível, que continua valendo só no Koema Comp, junto \
             com o nível: o mais restrito vence. Desligada, o Koema Comp não anima as janelas. Voltar \
             ao padrão tira a chave do arquivo.",
        ),
        Control::Switch,
    );
    let mut duration = koema_comp.setting(
        DURATION,
        "media-seek-forward-symbolic",
        gettext("Duração das animações do Koema Comp"),
        gettext(
            "Uma chave do koema-comp.toml de antes da velocidade, que continua valendo só no Koema Comp, \
             junto com a velocidade e o nível: multiplica a duração, e 0 é o mesmo que sem animação. \
             Voltar ao padrão tira a chave do arquivo.",
        ),
        Control::Slider {
            min: 0.0,
            max: 4.0,
            step: 0.25,
        },
    );
    enabled.hidden = !enabled.written;
    duration.hidden = !duration.written;
    let mut settings = vec![level, speed, minimize, enabled, duration];

    let appearance_now = &appearance.loaded.config;
    // what is stored stays as it is; Acessibilidade and the level only override it
    if appearance_now.accessibility.reduce_motion {
        for setting in &mut settings {
            setting.dimmed = Some(Dimmed {
                why: gettext("Desligadas por Acessibilidade (Menos movimento)."),
                leads_to: Some(Lead::Setting {
                    page: acessibilidade::ID,
                    path: acessibilidade::REDUCE_MOTION,
                }),
            });
        }
    } else if appearance_now.motion.level == AnimationLevel::Off {
        for setting in &mut settings[1..] {
            setting.dimmed.get_or_insert(Dimmed {
                why: gettext("Vale só com as animações ligadas."),
                leads_to: Some(Lead::Setting {
                    page: ID,
                    path: LEVEL,
                }),
            });
        }
    } else if !animations.enabled {
        // the old switch is Koema Comp's own: the level and the speed are still the Shell's
        for setting in &mut settings[2..] {
            if setting.path != ENABLED {
                setting.dimmed.get_or_insert(Dimmed {
                    why: gettext("Vale só com as animações ligadas."),
                    leads_to: Some(Lead::Setting {
                        page: ID,
                        path: ENABLED,
                    }),
                });
            }
        }
    }
    Page {
        id: ID,
        group: gettext("Personalização"),
        icon: "media-playback-start-symbolic",
        name: gettext("Animações"),
        about: gettext(
            "Quanto o KoemaDE se move e com que velocidade: janelas, Painéis, Áreas de Trabalho e os realces.",
        ),
        settings,
        preview: None,
        tiling: None,
    }
    .in_sections(vec![(0, gettext("Movimento"))])
}

/// The preview of the page, as a model: a Painel that grows from a Widget of the Ilha, holds
/// open and goes back in, once, and then rests closed. It moves as `koema_config::movement` has
/// the compositor move it (the same curves, the same width then height), at the time of the
/// level and the speed in force, so what is seen is what the desktop does. With no animation it
/// is there and then gone, with nothing between.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Demo {
    motion: Motion,
}

impl Demo {
    /// How long it stays open, to be looked at: not the animations' own time, so no speed changes it.
    pub const HOLD: Duration = Duration::from_millis(1200);
    /// How long it rests closed at the end.
    pub const REST: Duration = Duration::from_millis(600);

    /// `motion` is what is in force: "Menos movimento" already counted.
    pub fn new(motion: Motion) -> Self {
        Self { motion }
    }

    /// What the files in `dir` say, as Koema Comp draws it: "Menos movimento" over the level, and the
    /// two keys of `[animations]` from before the level (off, or a duration factor) over the speed.
    pub fn of(dir: &Path) -> Self {
        let appearance = koema_config::load(dir, &Appearance::default()).config;
        let animations = koema_config::load(dir, &KoemaComp::default()).config.animations;
        let motion = appearance.motion.in_force(appearance.accessibility.reduce_motion);
        Self::new(match animations.enabled && animations.duration_factor > 0.0 {
            true => Motion {
                speed: motion.speed / animations.duration_factor,
                ..motion
            },
            false => Motion {
                level: AnimationLevel::Off,
                ..motion
            },
        })
    }

    pub fn motion(&self) -> Motion {
        self.motion
    }

    /// How long it takes to grow: zero with no animation.
    pub fn opening(&self) -> Duration {
        movement::ENTRY.mul_f64(self.motion.duration_factor())
    }

    /// How long it takes to go back in.
    pub fn closing(&self) -> Duration {
        movement::NORMAL.mul_f64(self.motion.duration_factor())
    }

    /// The whole run, to the end of the rest.
    pub fn length(&self) -> Duration {
        self.opening() + Self::HOLD + self.closing() + Self::REST
    }

    /// How far it has grown `elapsed` into the run: 0 is the size of the Widget and 1 its own; the
    /// bounce passes 1. After the run it is closed.
    pub fn at(&self, elapsed: Duration) -> Growth {
        let (open, shut) = (
            Growth {
                width: 1.0,
                height: 1.0,
            },
            Growth {
                width: 0.0,
                height: 0.0,
            },
        );
        let opening = self.opening();
        if elapsed < opening {
            let shown = elapsed.as_secs_f64() / opening.as_secs_f64();
            return movement::island_growth(shown, true, self.motion.bounces());
        }
        let held = elapsed - opening;
        if held < Self::HOLD {
            return open;
        }
        let left = held - Self::HOLD;
        let closing = self.closing();
        if left < closing {
            let shown = 1.0 - left.as_secs_f64() / closing.as_secs_f64();
            return movement::island_growth(shown, false, false);
        }
        shut
    }
}
