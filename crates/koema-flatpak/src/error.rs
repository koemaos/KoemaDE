//! Everything that can go wrong here, with the sentence the person reads (what to do is in it when
//! there is something to do). A helper that dies, is missing or lies is an error of its own: it is
//! never the Loja's death.

use std::fmt;

use gettextrs::gettext;

/// What a name was meant to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    Id,
    Branch,
    Remote,
}

#[derive(Debug)]
pub enum Error {
    /// An id, a branch or a repository name that is not valid, or that could be taken for an option.
    BadName(What),
    /// The Flatpak library is not on this machine: turning the Fonte on installs it.
    FlatpakMissing,
    /// `koema-flatpak-ajudante` is not where it should be.
    HelperMissing,
    /// It ended before it answered: the exit code, or `None` when a signal ended it.
    HelperDied(Option<i32>),
    /// It answered something that is not the protocol, or something too big or not valid.
    HelperNonsense,
    Cancelled,
    Offline,
    NoSpace,
    /// The password was refused, or the person is not allowed to do this.
    NotAuthorized,
    AlreadyInstalled,
    NotInstalled,
    RemoteNotFound,
    RefNotFound,
    /// The app is no longer maintained (the reason Flathub gives, when it gives one).
    EndOfLife(String),
    /// The app needs a repository that is not here (its address).
    NeedsRemote(String),
    /// The signature of what was downloaded does not match the repository's key.
    Untrusted,
    /// What would run is not what was shown: the repository changed in the meantime.
    PlanChanged,
    /// There is a remote called `flathub` that is not Flathub, and it is left as it is.
    NotFlathub,
    /// The plan is of another kind than the function that was called.
    WrongPlan,
    /// libflatpak's own words, for what was not told apart.
    Other(String),
    Io {
        /// A sentence ending the one "Não foi possível ...".
        when: String,
        source: std::io::Error,
    },
}

impl Error {
    pub(crate) fn io(when: String, source: std::io::Error) -> Self {
        Error::Io { when, source }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Error::BadName(What::Id) => gettext("O identificador do aplicativo não é válido."),
            Error::BadName(What::Branch) => gettext("O ramo do aplicativo não é válido."),
            Error::BadName(What::Remote) => gettext("O nome do repositório não é válido."),
            Error::FlatpakMissing => gettext("O Flatpak não está instalado neste computador."),
            Error::HelperMissing => gettext("O programa auxiliar do Flatpak não foi encontrado; reinstale a Loja."),
            Error::HelperDied(_) => gettext("O programa auxiliar do Flatpak parou no meio do trabalho. Nada foi deixado pela metade; tente de novo."),
            Error::HelperNonsense => gettext("O programa auxiliar do Flatpak respondeu algo que a Loja não entende, e por isso foi parado."),
            Error::Cancelled => gettext("Cancelado."),
            Error::Offline => gettext("Sem conexão com a internet, ou o Flathub não respondeu. Confira a rede e tente de novo."),
            Error::NoSpace => gettext("Não há espaço livre suficiente no disco. Libere espaço e tente de novo."),
            Error::NotAuthorized => gettext("A senha foi recusada, ou esta conta não pode instalar ou remover aplicativos."),
            Error::AlreadyInstalled => gettext("Este aplicativo já está instalado."),
            Error::NotInstalled => gettext("Este aplicativo não está instalado."),
            Error::RemoteNotFound => gettext("O repositório não está configurado neste computador."),
            Error::RefNotFound => gettext("O repositório não tem este aplicativo (ou esta versão dele)."),
            Error::EndOfLife(reason) if reason.is_empty() => gettext("Este aplicativo não é mais mantido e não será instalado."),
            Error::EndOfLife(reason) => gettext("Este aplicativo não é mais mantido ({}) e não será instalado.")
                .replacen("{}", &crate::text::plain(reason, 200), 1),
            Error::NeedsRemote(url) if url.is_empty() => gettext("Este aplicativo precisa de um componente que nenhum repositório configurado tem. Esta versão da Loja só usa o Flathub."),
            Error::NeedsRemote(url) => gettext("Este aplicativo precisa do repositório {}, que não está configurado. Esta versão da Loja só usa o Flathub.")
                .replacen("{}", &crate::text::plain(url, 200), 1),
            Error::Untrusted => gettext("A assinatura do que foi baixado não confere com a chave do repositório, e por isso nada foi instalado."),
            Error::PlanChanged => gettext("O que ia ser feito mudou desde que você viu (o repositório foi atualizado). Veja de novo antes de continuar."),
            Error::NotFlathub => gettext("Já existe um repositório chamado flathub que não é o Flathub de verdade (outro endereço ou outra chave). Ele não foi mexido; remova-o ou renomeie-o para ligar o Flatpak."),
            Error::WrongPlan => gettext("Este plano não é do tipo pedido."),
            Error::Other(detail) => gettext("O Flatpak não conseguiu terminar: {}").replacen("{}", &crate::text::plain(detail, 300), 1),
            Error::Io { when, source } => gettext("Não foi possível {}: {}")
                .replacen("{}", when, 1)
                .replacen("{}", &source.to_string(), 1),
        };
        f.write_str(&text)
    }
}

impl std::error::Error for Error {}
