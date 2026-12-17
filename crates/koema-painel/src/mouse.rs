//! The Mouse e touchpad page: `[mouse]` and `[touchpad]` of `koema-comp.toml`, dimmed where the
//! Koema Comp running cannot use them.

use gettextrs::gettext;
use koema_config::koema_comp::KoemaComp;
use std::path::Path;

use crate::{Control, Dimmed, File, Page, query::Running};

pub const ID: &str = "mouse";

pub fn page(dir: &Path, running: Option<&Running>) -> Page {
    let file = File::<KoemaComp>::read(dir);
    let window_mode = gettext(
        "No modo janela o mouse e o touchpad são os da outra sessão: estas opções valem na sessão real.",
    );
    // `None` from the canal is not knowing, never no touchpad
    let (mouse_why, touchpad_why) = match running {
        Some(running) if running.window_mode => (Some(window_mode.clone()), Some(window_mode)),
        Some(Running {
            touchpads: Some(0), ..
        }) => (
            None,
            Some(gettext(
                "Não há touchpad ligado: estas opções valem quando houver um.",
            )),
        ),
        Some(Running {
            touchpads: Some(_), ..
        }) => (None, None),
        Some(_) => (
            None,
            Some(gettext(
                "O Koema Comp não disse se há touchpad: estas opções valem quando houver um.",
            )),
        ),
        None => (
            None,
            Some(gettext(
                "Fora do Koema Comp não dá para saber se há touchpad: abra o Painel na sessão do KoemaOS.",
            )),
        ),
    };
    let options = [
        (
            &["mouse", "speed"],
            "input-mouse-symbolic",
            gettext("Velocidade do mouse"),
            gettext("De mais lento (-1) a mais rápido (1)."),
            Control::Slider {
                min: -1.0,
                max: 1.0,
                step: 0.1,
            },
        ),
        (
            &["mouse", "acceleration"],
            "input-mouse-symbolic",
            gettext("Aceleração do mouse"),
            gettext("Mover o mouse mais rápido leva o ponteiro mais longe."),
            Control::Switch,
        ),
        (
            &["mouse", "natural_scroll"],
            "input-mouse-symbolic",
            gettext("Rolagem natural do mouse"),
            gettext("O conteúdo acompanha a roda, como numa tela de toque."),
            Control::Switch,
        ),
        (
            &["mouse", "left_handed"],
            "input-mouse-symbolic",
            gettext("Botões trocados"),
            gettext("O botão direito do mouse clica e o esquerdo abre menus, para canhotos."),
            Control::Switch,
        ),
        (
            &["touchpad", "speed"],
            "input-touchpad-symbolic",
            gettext("Velocidade do touchpad"),
            gettext("De mais lento (-1) a mais rápido (1)."),
            Control::Slider {
                min: -1.0,
                max: 1.0,
                step: 0.1,
            },
        ),
        (
            &["touchpad", "acceleration"],
            "input-touchpad-symbolic",
            gettext("Aceleração do touchpad"),
            gettext("O dedo mais rápido leva o ponteiro mais longe; nem todo touchpad a desliga."),
            Control::Switch,
        ),
        (
            &["touchpad", "natural_scroll"],
            "input-touchpad-symbolic",
            gettext("Rolagem natural do touchpad"),
            gettext("O conteúdo acompanha os dedos, como numa tela de toque."),
            Control::Switch,
        ),
        (
            &["touchpad", "tap_to_click"],
            "input-touchpad-symbolic",
            gettext("Toque para clicar"),
            gettext("Um toque leve no touchpad vale um clique."),
            Control::Switch,
        ),
        (
            &["touchpad", "two_finger_click"],
            "input-touchpad-symbolic",
            gettext("Clique com dois dedos"),
            gettext("Apertar com dois dedos é o botão direito; desligado, é o canto de baixo à direita."),
            Control::Switch,
        ),
        (
            &["touchpad", "disable_while_typing"],
            "input-touchpad-symbolic",
            gettext("Desativar ao digitar"),
            gettext("O touchpad para enquanto se digita, para a mão não mover o ponteiro."),
            Control::Switch,
        ),
    ];
    let settings = options
        .into_iter()
        .map(|(path, icon, name, description, control)| {
            let mut setting = file.setting(path, icon, name, description, control);
            // each device has its own default, which the Painel cannot know: the control would
            // show a value that may be false
            if setting.value.is_none() {
                setting.description = format!(
                    "{} {}",
                    setting.description,
                    gettext("Sem escolha sua, vale o padrão do aparelho, que o controle não mostra.")
                );
            }
            let why = if path[0] == "mouse" {
                &mouse_why
            } else {
                &touchpad_why
            };
            if let Some(why) = why {
                setting.dimmed.get_or_insert(Dimmed {
                    why: why.clone(),
                    leads_to: None,
                });
            }
            setting
        })
        .collect();
    Page {
        id: ID,
        group: gettext("Dispositivos"),
        icon: "input-mouse-symbolic",
        name: gettext("Mouse e touchpad"),
        about: gettext("A velocidade, a rolagem e os botões do mouse e do touchpad."),
        settings,
        preview: None,
        tiling: None,
    }
    .in_sections(vec![(0, gettext("Mouse")), (4, gettext("Touchpad"))])
}
