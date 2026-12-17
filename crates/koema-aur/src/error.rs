//! Everything that can go wrong here, with the sentence the person reads. The errors of the HTTP
//! client speak of AppImages, so they are translated to ours.

use std::fmt;

use gettextrs::gettext;

#[derive(Debug)]
pub enum Error {
    /// A package name or base the AUR does not allow (or one that could be taken for an option).
    BadName,
    Offline,
    Cancelled,
    RateLimited,
    HttpStatus(u32),
    /// The AUR (or the address) refused the connection rules: not https, a private address, a loop.
    Refused,
    /// The recipe is not there (404).
    NotFound,
    /// An answer that is not what the AUR's interface says, or is too big.
    BadAnswer,
    /// A tool the isolation needs is not installed. The recipe is never read or built without them.
    NoTool(&'static str),
    /// The archive has links, paths that leave the folder, or too many or too big files.
    ArchiveRefused,
    ArchiveUnreadable,
    NoPkgbuild,
    NoSrcinfo,
    /// The `.SRCINFO` does not parse, or names another base than asked.
    SrcinfoInvalid,
    NotAccepted,
    /// The recipe differs from what was accepted.
    RecipeChanged,
    RecordInvalid,
    /// A step that has no network ended badly; the log is in `Error::log`.
    PrepareFailed(String),
    BuildFailed(String),
    /// The build did not work without network. The caller may ask the person and call again.
    BuildFailedOffline(String),
    /// The recipe names signing keys that are neither in it nor on the key server.
    KeysMissing,
    Timeout,
    DiskFull,
    TooMuchOutput,
    /// The build used more memory than it may, or the kernel killed it for lack of memory.
    OutOfMemory,
    /// There is no user's systemd to hold the memory of the build, or it refused: nothing starts.
    NoMemoryLimit,
    /// What came out is not one package of this recipe.
    BadPackage,
    /// The package declares other dependencies, conflicts, replacements or provisions than the recipe.
    PackageDiffers,
    NoPackages,
    Io {
        /// A sentence ending the one "Não foi possível ...".
        when: String,
        source: std::io::Error,
    },
}

impl Error {
    pub fn io(when: String, source: std::io::Error) -> Self {
        Error::Io { when, source }
    }

    /// The last of what the build printed, with the marks of `marks::visible`, when there is one.
    pub fn log(&self) -> Option<&str> {
        match self {
            Error::PrepareFailed(l) | Error::BuildFailed(l) | Error::BuildFailedOffline(l) => Some(l),
            _ => None,
        }
    }

    pub(crate) fn net(e: koema_appimage::Error) -> Self {
        use koema_appimage::Error as E;
        match e {
            E::Offline => Error::Offline,
            E::Cancelled => Error::Cancelled,
            E::RateLimited(_) => Error::RateLimited,
            E::HttpStatus(c) => Error::HttpStatus(c),
            E::ProjectGone => Error::NotFound,
            E::BadAnswer => Error::BadAnswer,
            E::Io { when, source } => Error::Io { when, source },
            _ => Error::Refused,
        }
    }
}

pub(crate) fn ctx(what: String) -> impl FnOnce(std::io::Error) -> Error {
    move |e| Error::io(what, e)
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Error::BadName => gettext("O nome do pacote não é válido no AUR."),
            Error::Offline => gettext("Sem conexão com o AUR, ou ele não respondeu."),
            Error::Cancelled => gettext("Cancelado."),
            Error::RateLimited => gettext("O AUR limitou os pedidos; tente mais tarde."),
            Error::HttpStatus(code) => gettext("O AUR respondeu com o erro {}.").replacen("{}", &code.to_string(), 1),
            Error::Refused => gettext("O endereço do AUR não passou nas regras de conexão (só https, e nunca para esta máquina)."),
            Error::NotFound => gettext("O pacote não está mais no AUR."),
            Error::BadAnswer => gettext("A resposta do AUR não é a esperada."),
            Error::NoTool(tool) => gettext("A ferramenta {} não está instalada, e a receita nunca é lida nem montada sem o isolamento.")
                .replacen("{}", tool, 1),
            Error::ArchiveRefused => gettext(
                "O arquivo da receita traz links, caminhos que saem da pasta, ou arquivos demais ou grandes demais, e foi recusado.",
            ),
            Error::ArchiveUnreadable => gettext("O arquivo da receita está quebrado ou não pôde ser aberto."),
            Error::NoPkgbuild => gettext("A receita não tem um PKGBUILD."),
            Error::NoSrcinfo => gettext("A receita não tem um .SRCINFO."),
            Error::SrcinfoInvalid => gettext("O .SRCINFO da receita está quebrado, ou é de outro pacote."),
            Error::NotAccepted => gettext("Esta receita ainda não foi aceita."),
            Error::RecipeChanged => gettext("A receita mudou depois de aceita, e por isso não é montada."),
            Error::RecordInvalid => gettext("O registro da receita aceita está quebrado ou foi alterado."),
            Error::PrepareFailed(_) => gettext("A preparação da montagem (baixar e conferir as fontes) falhou."),
            Error::BuildFailed(_) => gettext("A montagem do pacote falhou."),
            Error::BuildFailedOffline(_) => gettext("A montagem falhou sem rede. Algumas receitas baixam coisas durante a montagem."),
            Error::KeysMissing => gettext("As chaves de assinatura que a receita pede não estão nela nem no servidor de chaves."),
            Error::Timeout => gettext("A montagem demorou demais e foi interrompida."),
            Error::DiskFull => gettext("A montagem passou do espaço em disco permitido e foi interrompida."),
            Error::TooMuchOutput => gettext("A montagem escreveu texto demais e foi interrompida."),
            Error::OutOfMemory => gettext("A montagem usou memória demais e foi interrompida."),
            Error::NoMemoryLimit => gettext("Não foi possível limitar a memória da montagem, e por isso ela não começou."),
            Error::BadPackage => gettext("O que a montagem entregou não é o pacote esperado."),
            Error::PackageDiffers => gettext(
                "O pacote montado declara dependências, conflitos ou substituições diferentes dos da receita revista.",
            ),
            Error::NoPackages => gettext("A montagem não entregou nenhum pacote."),
            Error::Io { when, source } => gettext("Não foi possível {}: {}")
                .replacen("{}", when, 1)
                .replacen("{}", &source.to_string(), 1),
        };
        f.write_str(&text)
    }
}

impl std::error::Error for Error {}
