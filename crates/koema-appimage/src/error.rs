//! Everything that can go wrong here, with the sentence the person reads. The first group is why a
//! file was not read (the app is still kept, by the file's name and a generic icon).

use std::fmt;

use gettextrs::gettext;

use crate::answer::{IconNote, Reason};

#[derive(Debug)]
pub enum Error {
    NotAppImage,
    Type1,
    DwarFs,
    NoSquashfs,
    UnknownCompression,
    Damaged,
    TooBig,
    NoDesktop,
    /// No `bwrap` (or `prlimit`): the file is never read without them.
    NoSandbox,
    NoReader,
    /// The reader or the sandbox around it ended without an answer.
    ReaderDied,
    Timeout,
    AnswerTooBig,
    AnswerInvalid,
    IconMissing,
    IconSvg,
    IconUnsupported,
    IconDamaged,
    IconTooBig,
    BadId,
    NotKept,
    RecordInvalid,
    /// The record names a file or an entry outside the app's folder.
    RecordOutside,
    /// A file of the app is a link or not a plain file.
    NotRegular,
    HashDiffers,
    SizeDiffers,
    /// Another program's file already has the menu entry's name.
    EntryTaken,
    TooLarge,
    /// No network, or the site did not answer.
    Offline,
    Cancelled,
    NotHttps,
    BadAddress,
    /// The address, or a redirect, leads to this machine or to a private network.
    PrivateAddress,
    TooManyRedirects,
    /// The project, the release or the file is not there any more (404, 410).
    ProjectGone,
    /// The site's limit of requests was reached; the time it ends, as seconds since 1970, if it said.
    RateLimited(Option<i64>),
    HttpStatus(u32),
    /// An answer of a forge that is not what its API says.
    BadAnswer,
    /// The release has no AppImage for this processor.
    NoFileForCpu,
    /// The release has several AppImages for this processor and nothing says which one continues the kept file.
    SeveralFiles,
    BodyTooLong,
    BodyTooShort,
    DigestDiffers,
    NoSpace,
    /// The new file says it comes from another project than the one kept.
    ProjectDiffers,
    /// The release is the one kept, or is older.
    NotNewer,
    NoPrevious,
    NoOrigin,
    /// A cut made on purpose by a test, between two steps of a swap.
    Interrupted,
    /// `when` is a sentence ending the one "Não foi possível ...".
    Io {
        when: String,
        source: std::io::Error,
    },
}

impl Error {
    pub fn io(when: String, source: std::io::Error) -> Self {
        Error::Io { when, source }
    }
}

impl From<Reason> for Error {
    fn from(reason: Reason) -> Self {
        match reason {
            Reason::NotAppImage => Error::NotAppImage,
            Reason::Type1 => Error::Type1,
            Reason::DwarFs => Error::DwarFs,
            Reason::NoSquashfs => Error::NoSquashfs,
            Reason::UnknownCompression => Error::UnknownCompression,
            Reason::Damaged | Reason::Io => Error::Damaged,
            Reason::TooBig => Error::TooBig,
            Reason::NoDesktop => Error::NoDesktop,
        }
    }
}

impl From<IconNote> for Error {
    fn from(note: IconNote) -> Self {
        match note {
            IconNote::Missing => Error::IconMissing,
            IconNote::Svg => Error::IconSvg,
            IconNote::Unsupported => Error::IconUnsupported,
            IconNote::Damaged => Error::IconDamaged,
            IconNote::TooBig => Error::IconTooBig,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            Error::NotAppImage => gettext("O arquivo não é um AppImage."),
            Error::Type1 => gettext("É um AppImage do tipo 1, que não se lê sem executá-lo."),
            Error::DwarFs => gettext("Este AppImage usa DwarFS, que não se lê sem executá-lo."),
            Error::NoSquashfs => gettext("Não há um sistema de arquivos SquashFS dentro do arquivo."),
            Error::UnknownCompression => {
                gettext("A compressão deste AppImage não é uma das lidas (gzip, xz e zstd).")
            }
            Error::Damaged => gettext("O arquivo está quebrado ou foi montado de um jeito que não se lê."),
            Error::TooBig => gettext(
                "O arquivo passa dos limites de leitura (arquivos demais ou grande demais por dentro).",
            ),
            Error::NoDesktop => gettext("O AppImage não traz um arquivo .desktop utilizável na raiz."),
            Error::NoSandbox => {
                gettext("O isolamento (bubblewrap) não está instalado, e o arquivo nunca é lido sem ele.")
            }
            Error::NoReader => gettext("O programa que lê AppImages não foi encontrado."),
            Error::ReaderDied => gettext("O leitor foi interrompido, ou o isolamento não pôde ser criado."),
            Error::Timeout => gettext("A leitura demorou demais e foi interrompida."),
            Error::AnswerTooBig => gettext("O leitor respondeu mais do que o permitido."),
            Error::AnswerInvalid => gettext("A resposta do leitor não é válida."),
            Error::IconMissing => gettext("O AppImage não traz um ícone legível."),
            Error::IconSvg => gettext("O ícone é um SVG, que não é aceito."),
            Error::IconUnsupported => gettext("O formato do ícone não é aceito (só PNG)."),
            Error::IconDamaged => gettext("O ícone está quebrado ou aponta para fora do AppImage."),
            Error::IconTooBig => gettext("O ícone é grande demais."),
            Error::BadId => gettext("O identificador do aplicativo não é válido."),
            Error::NotKept => gettext("A Loja não guardou este aplicativo."),
            Error::RecordInvalid => gettext("O registro do aplicativo está quebrado ou foi alterado."),
            Error::RecordOutside => gettext("O registro aponta para fora da pasta do aplicativo."),
            Error::NotRegular => gettext(
                "Um arquivo do aplicativo foi trocado por um link ou por algo que não é um arquivo comum.",
            ),
            Error::HashDiffers => gettext("A soma SHA-256 do arquivo não bate com a do registro."),
            Error::SizeDiffers => gettext("O tamanho do arquivo não bate com o do registro."),
            Error::EntryTaken => gettext("O nome da entrada de menu já é de um arquivo que não é da Loja."),
            Error::TooLarge => gettext("O arquivo é grande demais para guardar."),
            Error::Offline => gettext("Sem conexão com o site, ou ele não respondeu."),
            Error::Cancelled => gettext("Cancelado."),
            Error::NotHttps => gettext("Só endereços https são aceitos."),
            Error::BadAddress => gettext("O endereço não é válido, ou traz usuário e senha."),
            Error::PrivateAddress => {
                gettext("O endereço leva a esta máquina ou a uma rede privada, e não é seguido.")
            }
            Error::TooManyRedirects => gettext("O endereço foi redirecionado vezes demais."),
            Error::ProjectGone => gettext("O projeto, a versão ou o arquivo não está mais lá."),
            Error::RateLimited(Some(at)) => {
                let hour = glib::DateTime::from_unix_local(*at)
                    .ok()
                    .and_then(|t| t.format("%H:%M").ok())
                    .map(|t| t.to_string())
                    .unwrap_or_default();
                gettext("O site limitou os pedidos; tente de novo às {}.").replacen("{}", &hour, 1)
            }
            Error::RateLimited(None) => gettext("O site limitou os pedidos; tente mais tarde."),
            Error::HttpStatus(code) => {
                gettext("O site respondeu com o erro {}.").replacen("{}", &code.to_string(), 1)
            }
            Error::BadAnswer => gettext("A resposta do site não é a esperada."),
            Error::NoFileForCpu => gettext("Esta versão não tem um AppImage certo para este processador."),
            Error::SeveralFiles => gettext("Esta versão tem mais de um AppImage para este processador, e a Loja não sabe qual escolher. Baixe o arquivo à mão pelo site do projeto."),
            Error::BodyTooLong => gettext("O arquivo veio maior do que o anunciado."),
            Error::BodyTooShort => gettext("O arquivo veio menor do que o anunciado."),
            Error::DigestDiffers => gettext("A soma SHA-256 do arquivo baixado não é a que o site anunciou."),
            Error::NoSpace => gettext("Não há espaço livre para baixar o arquivo."),
            Error::ProjectDiffers => gettext("O arquivo novo diz vir de outro projeto."),
            Error::NotNewer => gettext("A versão achada não é mais nova do que a guardada."),
            Error::NoPrevious => gettext("Não há versão anterior guardada."),
            Error::NoOrigin => gettext("O aplicativo não tem Origem, e não se atualiza."),
            Error::Interrupted => gettext("Interrompido no meio da troca."),
            Error::Io { when, source } => gettext("Não foi possível {}: {}")
                .replacen("{}", when, 1)
                .replacen("{}", &source.to_string(), 1),
        };
        f.write_str(&text)
    }
}

impl std::error::Error for Error {}
