//! The Galeria de Widgets: one row for each type of Widget, with its icon, its name, one line on
//! what it does and the Zona it goes to when it is switched on. This table is the one place that
//! says all of that: a new type of Widget in `koema_config` adds its entry here, and a test fails
//! until it does. Meanwhile [`rows`] still gives a type with no entry a row of its own name, so the
//! page never lacks a Widget.

use gettextrs::gettext;
use koema_config::island::Widget;

use super::Zone;

/// Which card of the Galeria a Widget is in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Desktop,
    Tiling,
    Media,
    Time,
    System,
    Notices,
}

impl Group {
    /// In the order the Galeria shows them.
    pub const ALL: [Group; 6] = [
        Group::Desktop,
        Group::Tiling,
        Group::Media,
        Group::Time,
        Group::System,
        Group::Notices,
    ];

    pub fn title(self) -> String {
        match self {
            Group::Desktop => gettext("Áreas de Trabalho e janelas"),
            Group::Tiling => gettext("Tiling"),
            Group::Media => gettext("Mídia e som"),
            Group::Time => gettext("Hora e agenda"),
            Group::System => gettext("Teclado, rede e máquina"),
            Group::Notices => gettext("Avisos e ajustes"),
        }
    }
}

/// What the Galeria says of one type of Widget.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// The type, as `island.toml` writes it.
    pub type_name: &'static str,
    /// A freedesktop icon name.
    pub icon: &'static str,
    pub name: String,
    /// One line, in plain words, on what the Widget does.
    pub about: String,
    /// Where it goes when switched on, at the end of that Zona.
    pub zone: Zone,
    /// It is gone from the Ilha while it has nothing to show, which the row says.
    pub comes_and_goes: bool,
    /// Its row wears the outline of a window, the drawing the Widget has in the Ilha, in the place of
    /// `icon`.
    pub outline: bool,
    pub group: Group,
}

/// The sentence a row of a Widget that comes and goes carries.
pub fn when_there_is_something() -> String {
    gettext("Aparece quando há o que mostrar")
}

fn entry(
    type_name: &'static str,
    icon: &'static str,
    name: String,
    about: String,
    zone: Zone,
    group: Group,
) -> Entry {
    Entry {
        type_name,
        icon,
        name,
        about,
        zone,
        comes_and_goes: false,
        outline: false,
        group,
    }
}

fn goes(entry: Entry) -> Entry {
    Entry {
        comes_and_goes: true,
        ..entry
    }
}

fn outlined(entry: Entry) -> Entry {
    Entry {
        outline: true,
        ..entry
    }
}

/// Every entry, in the order of the Galeria.
pub fn entries() -> Vec<Entry> {
    use Group::*;
    use Zone::*;
    vec![
        entry(
            "workspaces",
            "view-grid-symbolic",
            gettext("Áreas de Trabalho"),
            gettext("Os números das Áreas de Trabalho; um clique troca de Área."),
            Left,
            Desktop,
        ),
        entry(
            "window_title",
            "focus-windows-symbolic",
            gettext("Título da janela ativa"),
            gettext("O título da janela em foco, para o Tiling e janelas sem barra de título."),
            Center,
            Desktop,
        ),
        outlined(entry(
            "tiling",
            "view-app-grid-symbolic",
            gettext("Tiling"),
            gettext("Um botão só: liga o Tiling e escolhe o Layout; o clique abre o Painel dele."),
            Left,
            Tiling,
        )),
        goes(entry(
            "tiling_layout",
            "view-dual-symbolic",
            gettext("Layout do Tiling"),
            gettext("Só o nome do Layout em uso; um clique passa ao seguinte, a roda também."),
            Left,
            Tiling,
        )),
        goes(entry(
            "stack",
            "view-paged-symbolic",
            gettext("Pilha da janela ativa"),
            gettext("A Pilha da janela em foco: um ícone por janela; um clique a mostra."),
            Left,
            Tiling,
        )),
        entry(
            "tiling_control",
            "preferences-desktop-multitasking-symbolic",
            gettext("Controle do Tiling"),
            gettext("Botões que ligam o Tiling, o monóculo e a janela flutuante."),
            Left,
            Tiling,
        ),
        goes(entry(
            "media",
            "multimedia-player-symbolic",
            gettext("Mídia"),
            gettext("O que está tocando e os botões do tocador; o título abre o Painel de mídia."),
            Center,
            Media,
        )),
        entry(
            "volume",
            "audio-volume-high-symbolic",
            gettext("Volume"),
            gettext("O volume da saída de som; um clique abre o Painel do volume."),
            Right,
            Media,
        ),
        entry(
            "clock",
            "preferences-system-time-symbolic",
            gettext("Relógio"),
            gettext("A hora, no formato escolhido para o relógio da Barra de Tarefas."),
            Right,
            Time,
        ),
        entry(
            "calendar",
            "x-office-calendar-symbolic",
            gettext("Calendário"),
            gettext("A data e o próximo evento; um clique abre o Painel do calendário."),
            Right,
            Time,
        ),
        entry(
            "timer",
            "alarm-symbolic",
            gettext("Timer e cronômetro"),
            gettext("O timer, o cronômetro e o Pomodoro: mostra o que está contando."),
            Right,
            Time,
        ),
        entry(
            "weather",
            "weather-few-clouds-symbolic",
            gettext("Clima"),
            gettext("A temperatura da cidade escolhida; o clique mostra as próximas 24 horas."),
            Right,
            Time,
        ),
        goes(entry(
            "keyboard_layout",
            "input-keyboard-symbolic",
            gettext("Layout do teclado"),
            gettext("O layout do teclado em uso; um clique passa ao seguinte."),
            Right,
            System,
        )),
        entry(
            "network",
            "network-wireless-symbolic",
            gettext("Rede"),
            gettext("O estado da rede, Wi-Fi ou cabo; um clique abre o Painel da rede."),
            Right,
            System,
        ),
        entry(
            "bluetooth",
            "bluetooth-symbolic",
            gettext("Bluetooth"),
            gettext("O estado do Bluetooth; um clique abre o Painel do Bluetooth."),
            Right,
            System,
        ),
        entry(
            "cpu_memory",
            "computer-symbolic",
            gettext("Processador e memória"),
            gettext("O uso do processador e da memória, em porcentagem, com gráfico."),
            Right,
            System,
        ),
        entry(
            "network_speed",
            "network-transmit-receive-symbolic",
            gettext("Velocidade da rede"),
            gettext("A velocidade de download e de upload da rede em uso, com gráfico."),
            Right,
            System,
        ),
        goes(entry(
            "battery",
            "battery-good-symbolic",
            gettext("Bateria"),
            gettext("A carga da bateria; o clique mostra o tempo que falta e o plano de energia."),
            Right,
            System,
        )),
        entry(
            "brightness",
            "display-brightness-symbolic",
            gettext("Brilho"),
            gettext("O brilho da tela, que a roda do mouse muda; o clique abre a luz noturna."),
            Right,
            System,
        ),
        goes(entry(
            "notifications",
            "preferences-system-notifications-symbolic",
            gettext("Contagem de notificações"),
            gettext("Quantas notificações há no Histórico; um clique o abre."),
            Right,
            Notices,
        )),
        entry(
            "do_not_disturb",
            "notifications-disabled-symbolic",
            gettext("Não perturbe"),
            gettext("Liga e desliga o Não perturbe: as notificações vão direto ao Histórico."),
            Right,
            Notices,
        ),
        goes(entry(
            "privacy",
            "camera-web-symbolic",
            gettext("Privacidade"),
            gettext("Quais aplicativos usam o microfone e a câmera, e se a tela está sendo capturada."),
            Right,
            Notices,
        )),
        entry(
            "quick_settings",
            "preferences-system-symbolic",
            gettext("Ajustes rápidos"),
            gettext("O botão que abre os Ajustes rápidos: Wi-Fi, Bluetooth, volume e brilho."),
            Right,
            Notices,
        ),
    ]
}

/// An option inside the gear of a Widget's row. Named here, once, for the row that draws it and
/// for the search that finds it: the options are drawn only while the Widget is in the bar, so the
/// page has nothing to read them from when it is not.
#[derive(Debug, Clone, PartialEq)]
pub struct GearOption {
    /// Within its type, as the controls' names carry it: `letters`, `button-0`...
    pub key: &'static str,
    pub name: String,
    /// What it also says, under the name; empty for none.
    pub about: String,
}

/// The options of the type `type_name`, in the order the gear shows them; none for a type with no
/// gear. [`super::has_options`] says which types have one, and a test keeps the two together.
pub fn options_of(type_name: &str) -> Vec<GearOption> {
    let option = |key, name: String, about: String| GearOption { key, name, about };
    match type_name {
        "window_title" => vec![option(
            "letters",
            gettext("Letras do título"),
            gettext("Também é a largura do Widget na Ilha."),
        )],
        "tiling_control" => vec![
            option("button-0", gettext("Botão do Tiling"), String::new()),
            option("button-1", gettext("Botão do monóculo"), String::new()),
            option("button-2", gettext("Botão da janela flutuante"), String::new()),
        ],
        _ => Vec::new(),
    }
}

/// The option `key` of the type `type_name`, which the row that draws it knows exists.
pub fn option(type_name: &str, key: &str) -> GearOption {
    (options_of(type_name).into_iter())
        .find(|option| option.key == key)
        .unwrap_or_else(|| panic!("{type_name} has no option {key}"))
}

/// What the Galeria says of the type `type_name`, if it has an entry for it.
pub fn of(type_name: &str) -> Option<Entry> {
    entries().into_iter().find(|entry| entry.type_name == type_name)
}

/// One row for each type of `koema_config`, in the order of the Galeria: the entries, then the
/// types with no entry yet, each with its own name. A type with no entry is a bug a test finds.
pub fn rows() -> Vec<Entry> {
    let mut rows = entries();
    let missing = Widget::TYPES
        .iter()
        .map(Widget::type_name)
        .filter(|name| !rows.iter().any(|entry| entry.type_name == *name))
        .collect::<Vec<_>>();
    for type_name in missing {
        rows.push(Entry {
            type_name,
            icon: "view-grid-symbolic",
            name: type_name.to_owned(),
            about: String::new(),
            zone: Zone::Right,
            comes_and_goes: false,
            outline: false,
            group: Group::System,
        });
    }
    rows
}
