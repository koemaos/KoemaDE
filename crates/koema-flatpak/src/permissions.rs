//! The permissions an app asks for, in plain words, from its `metadata` file (`man 5 flatpak-metadata`,
//! Flatpak 1.18) and before it is installed. They are what the app's own metadata asks for: the
//! person's overrides, the portals and what the app does once it runs are not here, and a short list
//! never means an app is safe. A key or a value this file does not know comes out as `Unknown`, and
//! is never left out.

use gettextrs::gettext;
use glib::{KeyFile, KeyFileFlags};
use serde::{Deserialize, Serialize};

const MAX_METADATA: usize = 256 * 1024;

/// How much a permission matters, the most first (`Unknown` goes after `Medium`: what is not known
/// is never taken for harmless).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Severity {
    High,
    Medium,
    Unknown,
    Low,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permission {
    /// What the file says, `sockets=x11`: how one permission is told from another.
    pub key: String,
    /// One sentence, in the words of somebody who never used Linux.
    pub sentence: String,
    pub severity: Severity,
    /// Why it matters, in a sentence.
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    /// In the order of what matters: by severity, then as the file has them.
    pub items: Vec<Permission>,
    /// A line for the top of the list. It never says the app is safe.
    pub overall: String,
}

fn item(key: String, severity: Severity, sentence: String, reason: String) -> Permission {
    Permission { key, sentence, severity, reason }
}

fn unknown(key: String, what: &str) -> Permission {
    item(
        key,
        Severity::Unknown,
        gettext("Pede um acesso que a Loja não reconhece: {}").replacen("{}", &crate::text::plain(what, 120), 1),
        gettext("A Loja não sabe o que isto permite; trate como um acesso amplo até saber."),
    )
}

/// `ro`, `rw` or `create` after the last colon of a filesystem entry.
fn split_mode(token: &str) -> (&str, bool) {
    match token.rsplit_once(':') {
        Some((path, "ro")) => (path, true),
        Some((path, "rw" | "create")) => (path, false),
        _ => (token, false),
    }
}

fn filesystem(token: &str) -> Permission {
    let key = format!("filesystems={token}");
    let (path, ro) = split_mode(token);
    let high = |sentence: String, reason: String| item(key.clone(), Severity::High, sentence, reason);
    let medium = |sentence: String, reason: String| item(key.clone(), Severity::Medium, sentence, reason);
    let low = |sentence: String, reason: String| item(key.clone(), Severity::Low, sentence, reason);
    let (head, sub) = match path.split_once('/') {
        Some((h, s)) if !h.is_empty() && !h.contains(':') => (h, Some(s)),
        _ => (path, None),
    };
    match (head, sub) {
        ("host" | "host-root", None) => high(
            if ro { gettext("Lê todos os arquivos do computador") } else { gettext("Lê e altera todos os arquivos do computador") },
            gettext("Inclui as suas pastas, as dos outros usuários e discos conectados."),
        ),
        ("home" | "~", None) => high(
            if ro { gettext("Lê todos os seus arquivos pessoais") } else { gettext("Lê e altera todos os seus arquivos pessoais") },
            gettext("Fotos, documentos, senhas salvas em arquivos e tudo o mais que está na sua pasta pessoal."),
        ),
        ("host-os", None) => medium(
            gettext("Lê os programas e bibliotecas do sistema"),
            gettext("Mostra ao aplicativo quais programas e versões estão instalados."),
        ),
        ("host-etc", None) => medium(
            gettext("Lê a configuração do sistema"),
            gettext("A pasta /etc tem a configuração da máquina e da rede."),
        ),
        ("xdg-desktop" | "xdg-documents" | "xdg-download" | "xdg-music" | "xdg-pictures" | "xdg-public-share" | "xdg-videos" | "xdg-templates", sub) => {
            let name = match head {
                "xdg-desktop" => gettext("Área de Trabalho"),
                "xdg-documents" => gettext("Documentos"),
                "xdg-download" => gettext("Downloads"),
                "xdg-music" => gettext("Músicas"),
                "xdg-pictures" => gettext("Imagens"),
                "xdg-public-share" => gettext("Público"),
                "xdg-videos" => gettext("Vídeos"),
                _ => gettext("Modelos"),
            };
            let sentence = match (sub.is_some(), ro) {
                (false, true) => gettext("Lê a sua pasta {}"),
                (false, false) => gettext("Lê e altera a sua pasta {}"),
                (true, true) => gettext("Lê uma pasta dentro de {}"),
                (true, false) => gettext("Lê e altera uma pasta dentro de {}"),
            }
            .replacen("{}", &name, 1);
            let reason = gettext("O aplicativo vê o que você guardou ali.");
            if sub.is_some() { low(sentence, reason) } else { medium(sentence, reason) }
        }
        // the places where an app can give itself more permissions, start by itself or take another's place
        ("xdg-config" | "xdg-data", Some(sub))
            if ["flatpak", "autostart", "applications", "systemd", "dbus-1"].iter().any(|s| sub == *s || sub.starts_with(&format!("{s}/"))) =>
        {
            let (sentence, reason) = (
                if ro { gettext("Lê as pastas que decidem o que o sistema abre e permite") } else { gettext("Muda as pastas que decidem o que o sistema abre e permite") },
                gettext("Quem muda ali pode se dar mais acessos, abrir-se sozinho ao entrar ou tomar o lugar de outro aplicativo."),
            );
            if ro { medium(sentence, reason) } else { high(sentence, reason) }
        }
        ("xdg-cache" | "xdg-config" | "xdg-data", sub) => {
            let sentence = match (sub.is_some(), ro) {
                (false, true) => gettext("Lê os dados e as configurações de outros aplicativos"),
                (false, false) => gettext("Lê e altera os dados e as configurações de outros aplicativos"),
                (true, true) => gettext("Lê uma pasta de dados de outros aplicativos"),
                (true, false) => gettext("Lê e altera uma pasta de dados de outros aplicativos"),
            };
            let reason = gettext("Pode ler o que outros aplicativos guardam e mudar o jeito como eles funcionam.");
            if sub.is_some() { medium(sentence, reason) } else { high(sentence, reason) }
        }
        ("xdg-run", Some(sub)) if sub.starts_with("keyring") || sub.starts_with("gnupg") || sub.starts_with("ssh") => high(
            gettext("Usa o chaveiro, as chaves GPG ou SSH do sistema"),
            gettext("Com elas o aplicativo pode agir em seu nome e ler senhas guardadas."),
        ),
        ("xdg-run", Some(sub)) => medium(
            gettext("Usa o ponto de comunicação {} da sua sessão").replacen("{}", &crate::text::plain(sub, 120), 1),
            gettext("São os pontos por onde os programas da sua sessão conversam entre si."),
        ),
        _ if path.starts_with('/') || path.starts_with("~/") || head == "home" => {
            let secret = [".ssh", ".gnupg", ".password-store", "keyrings", ".mozilla", ".config/google-chrome"]
                .iter()
                .any(|s| path.contains(s));
            let name = crate::text::plain(path.trim_start_matches("home/"), 120);
            let sentence = if ro { gettext("Lê a pasta {}") } else { gettext("Lê e altera a pasta {}") }.replacen("{}", &name, 1);
            if secret {
                high(sentence, gettext("Ali ficam chaves, senhas ou dados de navegação."))
            } else {
                medium(sentence, gettext("O aplicativo vê o que está nessa pasta."))
            }
        }
        _ => unknown(key, token),
    }
}

/// The names a session or a system bus policy gives a high or a low weight to.
const BUS_HIGH: &[&str] = &[
    "org.freedesktop.Flatpak",
    "org.freedesktop.secrets",
    "org.freedesktop.PolicyKit1",
    "org.freedesktop.systemd1",
    "org.freedesktop.login1",
    "org.freedesktop.Accounts",
    "org.gnome.Shell",
    "org.gnome.keyring",
    "org.kde.kwalletd",
    "org.kde.kwalletd5",
    "org.kde.kwalletd6",
];
/// Names any app may own for what it is: a media player shows up in the sound controls.
const BUS_OWN_OK: &[&str] = &["org.mpris.MediaPlayer2"];
const BUS_LOW: &[&str] = &[
    "org.freedesktop.Notifications",
    "org.freedesktop.portal",
    "org.freedesktop.ScreenSaver",
    "org.mpris.MediaPlayer2",
    "org.kde.StatusNotifierWatcher",
    "org.kde.StatusNotifierItem",
    "com.canonical.AppMenu.Registrar",
    "org.freedesktop.FileManager1",
    "org.freedesktop.Tracker3",
    "ca.desrt.dconf",
];

fn bus_matches(list: &[&str], name: &str) -> bool {
    let name = name.trim_end_matches(".*").trim_end_matches('*').trim_end_matches('.');
    list.iter().any(|known| name == *known || name.starts_with(&format!("{known}.")))
}

fn bus(system: bool, name: &str, level: &str, app: &str) -> Option<Permission> {
    let key = format!("{}={name}={level}", if system { "system-bus" } else { "session-bus" });
    let shown = crate::text::plain(name, 120);
    let own_name = (!app.is_empty() && (name == app || name.starts_with(&format!("{app}.")))) || bus_matches(BUS_OWN_OK, name);
    // the weight of a name that is talked to or owned: the table's, else the default
    let rank = |default: Severity| {
        if bus_matches(BUS_HIGH, name) {
            Severity::High
        } else if bus_matches(BUS_LOW, name) && level != "own" {
            Severity::Low
        } else {
            default
        }
    };
    let whose = || if system { gettext("do sistema") } else { gettext("da sua sessão") };
    Some(match level {
        "none" => return None,
        "see" => item(
            key,
            Severity::Low,
            gettext("Vê que o serviço {} existe").replacen("{}", &shown, 1),
            gettext("Só enumera: não manda mensagens a ele."),
        ),
        "talk" => item(
            key,
            rank(Severity::Medium),
            gettext("Conversa com o serviço {} {}").replacen("{}", &shown, 1).replacen("{}", &whose(), 1),
            gettext("Pode pedir a ele o que ele sabe fazer, dentro das regras dele."),
        ),
        "own" if own_name => item(
            key,
            Severity::Low,
            gettext("Oferece o serviço {} aos outros programas").replacen("{}", &shown, 1),
            gettext("É o nome do próprio aplicativo."),
        ),
        "own" => item(
            key,
            rank(Severity::Medium),
            gettext("Passa a ser o serviço {} {}").replacen("{}", &shown, 1).replacen("{}", &whose(), 1),
            gettext("Um aplicativo pode se passar por um serviço que outros usam."),
        ),
        _ => unknown(key, &format!("{name}={level}")),
    })
}

/// flatpak's name for the GPG daemon's socket.
const GPG_SOCKET: &str = concat!("gpg-", "ag", "ent");

fn simple(list: &str, token: &str) -> Permission {
    use Severity::*;
    let key = format!("{list}={token}");
    let make = |sev: Severity, sentence: String, reason: String| item(key.clone(), sev, sentence, reason);
    match (list, token) {
        ("shared", "network") => make(Low, gettext("Usa a internet"), gettext("Pode enviar e receber dados pela internet e pela sua rede local.")),
        ("shared", "ipc") => make(
            Low,
            gettext("Compartilha memória com outros programas"),
            gettext("Necessário a programas gráficos antigos; deixa o aplicativo trocar dados com eles."),
        ),
        ("sockets", "x11") => make(
            High,
            gettext("Vê tudo o que você digita em aplicativos antigos"),
            gettext("Programas antigos (X11) não são separados uns dos outros: este pode ler o teclado e a tela deles."),
        ),
        ("sockets", "fallback-x11") => make(
            Medium,
            gettext("Se o sistema gráfico moderno faltar, vê o que você digita em aplicativos antigos"),
            gettext("Só usa o modo antigo (X11) quando o moderno não está lá."),
        ),
        ("sockets", "wayland") => make(Low, gettext("Mostra janelas na tela"), gettext("Cada janela é separada das dos outros programas.")),
        ("sockets", "inherit-wayland-socket") => make(Low, gettext("Usa a tela do programa que o abriu"), gettext("Só desenha onde o outro programa deixar.")),
        ("sockets", "pulseaudio") => make(
            Medium,
            gettext("Toca e grava som, inclusive pelo microfone"),
            gettext("Pode ouvir o microfone a qualquer momento enquanto está aberto."),
        ),
        ("sockets", "session-bus") => make(
            High,
            gettext("Fala livremente com todos os programas da sua sessão"),
            gettext("Pode abrir outros programas fora do isolamento e controlar o ambiente de trabalho."),
        ),
        ("sockets", "system-bus") => make(
            High,
            gettext("Fala livremente com os serviços do sistema"),
            gettext("Pode pedir ao sistema coisas que só um administrador deveria pedir, dentro das regras de cada serviço."),
        ),
        ("sockets", "ssh-auth") => make(
            High,
            gettext("Usa as suas chaves SSH para entrar em servidores"),
            gettext("Pode agir em seu nome nos servidores que você acessa."),
        ),
        ("sockets", GPG_SOCKET) => make(
            High,
            gettext("Usa as suas chaves GPG para assinar e abrir mensagens"),
            gettext("Pode assinar em seu nome."),
        ),
        ("sockets", "pcsc") => make(Medium, gettext("Usa leitores de cartão inteligente"), gettext("Cartões de banco ou de identidade, quando há um leitor.")),
        ("sockets", "cups") => make(Low, gettext("Imprime"), gettext("Fala com o serviço de impressão.")),
        ("devices", "dri") => make(Low, gettext("Usa a placa de vídeo"), gettext("Jogos, vídeo e gráficos pesados.")),
        ("devices", "input") => make(
            High,
            gettext("Lê teclado, mouse e controles diretamente"),
            gettext("Vê tudo o que é digitado ou apertado, mesmo em outros programas."),
        ),
        ("devices", "usb") => make(Medium, gettext("Usa os dispositivos USB"), gettext("Pendrives, câmeras e outros aparelhos ligados ao computador.")),
        ("devices", "kvm") => make(Low, gettext("Usa a virtualização do processador"), gettext("Para rodar máquinas virtuais.")),
        ("devices", "shm") => make(Low, gettext("Usa a memória compartilhada do sistema"), gettext("Pode ver o que outros programas deixaram ali.")),
        ("devices", "all") => make(
            High,
            gettext("Usa todos os dispositivos do computador"),
            gettext("Câmera, microfone, discos e tudo o que aparece como dispositivo."),
        ),
        ("features", "devel") => make(
            Medium,
            gettext("Pode usar ferramentas de depuração de programas"),
            gettext("Elas enfraquecem o isolamento do aplicativo."),
        ),
        ("features", "multiarch") => make(Low, gettext("Roda programas de 32 bits"), gettext("Só ajuda o aplicativo a funcionar.")),
        ("features", "bluetooth") => make(Low, gettext("Usa o Bluetooth"), gettext("Fala com aparelhos Bluetooth próximos.")),
        ("features", "canbus") => make(Low, gettext("Usa redes CAN"), gettext("Usadas em carros e máquinas.")),
        ("features", "per-app-dev-shm") => make(Low, gettext("Tem a sua própria memória compartilhada"), gettext("Só ajuda o aplicativo a funcionar.")),
        ("persistent", p) => make(
            Low,
            gettext("Guarda a pasta {} do aplicativo na pasta própria dele").replacen("{}", &crate::text::plain(p, 120), 1),
            gettext("Os dados ficam em uma pasta só do aplicativo, e não espalhados."),
        ),
        ("unset-environment", v) => make(
            Low,
            gettext("Esconde dele a variável de ambiente {}").replacen("{}", &crate::text::plain(v, 80), 1),
            gettext("Só muda como ele enxerga o ambiente."),
        ),
        _ => unknown(key, &format!("{list}={token}")),
    }
}

/// The tokens of a list in `[Context]`, as `(token, only sometimes)`: a denial (`!x`) is no
/// permission, a condition that is `false` grants nothing, any other condition grants it sometimes.
fn tokens(list: &[String]) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for raw in list {
        let raw = raw.trim();
        if raw.is_empty() || raw.starts_with('!') {
            continue;
        }
        if let Some(rest) = raw.strip_prefix("if:") {
            let Some((token, condition)) = rest.rsplit_once(':') else {
                out.push((raw.to_owned(), true));
                continue;
            };
            if condition != "false" {
                match out.iter_mut().find(|(t, _)| t == token) {
                    Some(_) => {}
                    None => out.push((token.to_owned(), true)),
                }
            }
            continue;
        }
        match out.iter_mut().find(|(t, _)| t == raw) {
            Some(existing) => existing.1 = false,
            None => out.push((raw.to_owned(), false)),
        }
    }
    out
}

/// What the file asks for. A file that does not read gives one `Unknown` item.
pub fn read(metadata: &str) -> Vec<Permission> {
    let file = KeyFile::new();
    // glib's own string conversion panics on a NUL
    if metadata.len() > MAX_METADATA || metadata.contains('\0') || file.load_from_data(metadata, KeyFileFlags::NONE).is_err() {
        return vec![unknown("metadata".into(), &gettext("a lista de permissões não pôde ser lida"))];
    }
    let app = file
        .string("Application", "name")
        .or_else(|_| file.string("Runtime", "name"))
        .map(|s| s.to_string())
        .unwrap_or_default();
    let mut out: Vec<Permission> = Vec::new();
    let groups: Vec<String> = file.groups().iter().map(|g| g.to_string()).collect();
    for group in &groups {
        let group = group.as_str();
        let keys: Vec<String> = file.keys(group).map(|k| k.iter().map(|k| k.to_string()).collect()).unwrap_or_default();
        match group {
            // groups that describe the build or the running instance and grant nothing
            "Application" | "Runtime" | "ExtensionOf" | "Build" | "Instance" => {}
            g if g.starts_with("Extension ") => {}
            "Context" => {
                for key in &keys {
                    let list: Vec<String> = file.string_list(group, key).map(|l| l.iter().map(|s| s.to_string()).collect()).unwrap_or_default();
                    match key.as_str() {
                        "shared" | "sockets" | "devices" | "features" | "persistent" | "unset-environment" => {
                            for (token, sometimes) in tokens(&list) {
                                let mut p = simple(key, &token);
                                if sometimes {
                                    p.reason = format!("{} {}", p.reason, gettext("(Só quando a condição do aplicativo for atendida.)"));
                                }
                                out.push(p);
                            }
                        }
                        "filesystems" => out.extend(tokens(&list).into_iter().map(|(t, _)| filesystem(&t))),
                        other => out.push(unknown(format!("Context.{other}"), other)),
                    }
                }
            }
            "Session Bus Policy" | "System Bus Policy" => {
                for key in &keys {
                    let level = file.string(group, key).map(|v| v.to_string()).unwrap_or_default();
                    out.extend(bus(group == "System Bus Policy", key, level.trim(), &app));
                }
            }
            "Environment" if !keys.is_empty() => out.push(item(
                "environment".into(),
                Severity::Low,
                gettext("Muda {} variáveis do ambiente do aplicativo").replacen("{}", &keys.len().to_string(), 1),
                gettext("Só muda como ele funciona por dentro."),
            )),
            "Environment" => {}
            "Extra Data" => out.push(item(
                "extra-data".into(),
                Severity::Medium,
                gettext("Baixa arquivos extras da internet ao ser instalado"),
                gettext("Esses arquivos não passam pela revisão do Flathub; só a conferência de que são os que o autor indicou."),
            )),
            "USB Devices" => {
                if keys.iter().any(|k| k == "enumerable-devices") {
                    out.push(item(
                        "usb-devices".into(),
                        Severity::Medium,
                        gettext("Pode listar os dispositivos USB ligados"),
                        gettext("Só vê quais aparelhos existem, e só os que o aplicativo indica."),
                    ));
                }
            }
            other => out.push(unknown(format!("group={other}"), &format!("[{other}]"))),
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.key.clone()));
    out.sort_by_key(|p| p.severity);
    out
}

fn overall(items: &[Permission]) -> String {
    let worst = items.iter().map(|p| p.severity).min();
    let any_unknown = items.iter().any(|p| p.severity == Severity::Unknown);
    let text = match worst {
        Some(Severity::High) => gettext("Pede acessos muito amplos ao seu computador. Instale só se você confia em quem o fez."),
        Some(Severity::Medium) => gettext("Pede alguns acessos além do básico. Veja a lista abaixo."),
        Some(Severity::Unknown) => gettext("Pede acessos que a Loja não reconhece. Veja a lista abaixo."),
        Some(Severity::Low) => gettext("Pede poucos acessos, mas isso não garante que o aplicativo seja bom ou confiável."),
        None => gettext("Não pede acessos além do básico, mas isso não garante que o aplicativo seja bom ou confiável."),
    };
    if any_unknown && worst != Some(Severity::Unknown) {
        format!("{text} {}", gettext("Há também acessos que a Loja não reconhece."))
    } else {
        text
    }
}

/// The permissions of one `metadata` file, in the order of what matters, with an overall line.
pub fn review(metadata: &str) -> Review {
    let items = read(metadata);
    let overall = overall(&items);
    Review { items, overall }
}

/// A filesystem key as the folder it is about and whether it is read only.
fn folder(key: &str) -> Option<(&str, bool)> {
    key.strip_prefix("filesystems=").map(split_mode)
}

/// What the new `metadata` asks for that the old one did not: a permission whose key is not in the old
/// file, a folder that was read only and is now read and write included (and not the other way round).
pub fn update_adds(old: &str, new: &str) -> Vec<Permission> {
    let before: Vec<String> = read(old).into_iter().map(|p| p.key).collect();
    let had = |key: &str| match folder(key) {
        // read and write covers read only
        Some((path, ro)) => before.iter().filter_map(|k| folder(k)).any(|(p, was_ro)| p == path && (!was_ro || ro)),
        None => before.iter().any(|k| k == key),
    };
    read(new).into_iter().filter(|p| !had(&p.key)).collect()
}
