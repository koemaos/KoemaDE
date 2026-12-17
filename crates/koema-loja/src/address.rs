//! What the Loja is asked on its command line, read as hostile text (T4): the address
//! `koema-loja:appimage?url=<https address, percent-encoded>` that the Extensão da Loja and the
//! browsers hand over, and the files a double click opens. Reading only decides what the person is
//! shown: nothing here downloads, installs or opens anything.
//!
//! The rules for the address are those of the extension's own `fromLojaAddress` and `cleanHttps`
//! (`extensao/src/juiz.js`), rule for rule: an address the extension may send is never refused here,
//! and one it would never send is.

use std::path::PathBuf;

use gettextrs::gettext;

/// Longest address of a download, and (encoded) three times that.
pub const MAX_URL: usize = 4096;
const PREFIX: &str = "koema-loja:appimage?url=";

/// What an argument asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Show the confirmation of this AppImage download.
    Link(String),
    /// An AppImage on the disk.
    File(PathBuf),
    /// A `.flatpakref` on the disk.
    Flatpakref(PathBuf),
    /// `--aplicativo <id>`: the page of the app with this AppStream id. Only a page: nothing is
    /// installed, so no card and no switch is asked.
    OpenApp(String),
    /// `--aur <name>`: the page of this AUR package.
    OpenAur(String),
}

/// The options that only open a page. A site can open an address but never pass an option, so these
/// are for our own programs (the Menu Iniciar, the Painel de Configurações).
pub const OPTION_APP: &str = "--aplicativo";
pub const OPTION_AUR: &str = "--aur";

/// Why an argument is not taken, in a sentence for the person (see [`Refusal::text`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Not an address or a file the Loja opens (other schemes, other forms, look-alikes of an answer).
    NotUnderstood,
    TooLong,
    /// Control characters, a backslash or bytes that are not plain text.
    BadCharacters,
    NotHttps,
    /// A name before the site, as in `https://<site>@<other site>/`: the real site is what comes after the at sign.
    Disguised { real_host: String },
    /// An IP address, a name with no dot, a name of this computer or of a private network.
    NotAnInternetSite,
    TooMany,
}

impl Refusal {
    pub fn text(&self) -> String {
        match self {
            Refusal::NotUnderstood => gettext("A Loja não entendeu este pedido. Nada foi feito."),
            Refusal::TooLong => gettext("Este endereço é longo demais. Nada foi feito."),
            Refusal::BadCharacters => gettext("Este endereço tem caracteres estranhos. Nada foi feito."),
            Refusal::NotHttps => gettext("A Loja só baixa de endereços seguros (https). Nada foi feito."),
            Refusal::Disguised { real_host } => gettext(
                "Este endereço parece levar a um site, mas leva a {}. É um truque comum para enganar. Nada foi feito.",
            )
            .replacen("{}", real_host, 1),
            Refusal::NotAnInternetSite => {
                gettext("Este endereço não é de um site da internet (é do seu computador ou de uma rede local). Nada foi feito.")
            }
            Refusal::TooMany => gettext("Muitos pedidos de uma vez. Peça um de cada vez. Nada foi feito."),
        }
    }
}

/// The site of an address, as it is: the name the address really goes to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Site {
    /// Lower case, as the address writes it (a name in other letters is in its `xn--` form).
    pub host: String,
    pub port: Option<u16>,
    /// The same name in the letters it imitates, when it has `xn--` parts.
    pub unicode: Option<String>,
}

impl Site {
    /// The name and the port when it is not the usual one.
    pub fn shown(&self) -> String {
        match self.port {
            Some(port) if port != 443 => format!("{}:{port}", self.host),
            _ => self.host.clone(),
        }
    }

    /// The name split in the part that tells who owns it (the last two names, three when the
    /// second is a generic one such as `co.uk`) and what comes before, which anybody can write.
    pub fn owner_split(&self) -> (String, String) {
        let labels: Vec<&str> = self.host.split('.').collect();
        let generic = ["co", "com", "org", "net", "gov", "edu", "ac"];
        let keep = match labels.as_slice() {
            [.., second, last] if labels.len() > 2 && last.len() == 2 && generic.contains(second) => 3,
            _ => 2,
        };
        let at = labels.len().saturating_sub(keep);
        let before = labels[..at].iter().map(|l| format!("{l}.")).collect::<String>();
        (before, labels[at..].join("."))
    }
}

fn site_of(authority_host: &str, port: Option<u16>) -> Site {
    let host = authority_host.to_ascii_lowercase();
    let unicode = host
        .split('.')
        .any(|label| label.starts_with("xn--"))
        .then(|| glib::hostname_to_unicode(&host).map(|name| name.to_string()))
        .flatten()
        .filter(|name| *name != host);
    Site { host, port, unicode }
}

/// The site of an address that `parse_url` took.
pub fn site(url: &str) -> Option<Site> {
    split(url).ok().map(|(site, _)| site)
}

/// The test door, only in a build for tests: the one `host:port` of the test's own server, which
/// is plain `http` on this machine. Nothing else gets past: no program turns the feature on.
#[cfg(feature = "test-server")]
pub fn door() -> Option<String> {
    std::env::var("KOEMA_LOJA_REDE_LOCAL").ok().filter(|value| value.starts_with("127.0.0.1:"))
}

#[cfg(not(feature = "test-server"))]
pub fn door() -> Option<String> {
    None
}

/// The address cut in the site and what follows it (`/path?query`), or why it is refused.
fn split(url: &str) -> Result<(Site, String), Refusal> {
    if url.len() > MAX_URL {
        return Err(Refusal::TooLong);
    }
    if !url.bytes().all(|b| (0x21..=0x7e).contains(&b)) || url.contains('\\') {
        return Err(Refusal::BadCharacters);
    }
    let lower = url.to_ascii_lowercase();
    if let Some(door) = door()
        && let Some(rest) = lower.strip_prefix("http://")
        && rest.split(['/', '?', '#']).next() == Some(door.as_str())
    {
        let (host, port) = door.split_once(':').expect("the door has a port");
        return Ok((Site { host: host.to_owned(), port: port.parse().ok(), unicode: None }, rest[door.len()..].to_owned()));
    }
    let Some(rest) = lower.strip_prefix("https://") else {
        return Err(Refusal::NotHttps);
    };
    let at = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(at);
    if authority.is_empty() {
        return Err(Refusal::NotHttps);
    }
    // a name and a password before the site: what comes after the last `@` is where it goes
    if let Some((_, real)) = authority.rsplit_once('@') {
        let real_host = real.split(':').next().unwrap_or_default().to_owned();
        return Err(Refusal::Disguised { real_host });
    }
    let (host, port) = match authority.rsplit_once(':') {
        Some((host, port)) => match port.parse::<u16>() {
            Ok(number) if number > 0 && number.to_string() == port => (host, Some(number)),
            _ => return Err(Refusal::BadCharacters),
        },
        None => (authority, None),
    };
    let named = host.split('.').count() > 1
        && host.split('.').all(|label| !label.is_empty() && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    let numbers = host.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    let local = host
        .rsplit('.')
        .next()
        .is_some_and(|last| ["localhost", "local", "internal", "lan"].contains(&last))
        || host.ends_with(".home.arpa");
    if !named || numbers || local || host.starts_with('-') {
        return Err(Refusal::NotAnInternetSite);
    }
    // the path is kept as written (the extension's `u.href` form: whatever the browser encoded)
    let tail = if tail.is_empty() { "/".to_owned() } else { url[url.len() - tail.len()..].to_owned() };
    Ok((site_of(host, port), tail))
}

/// A download address as the extension's `cleanHttps` takes it: the same address, or why not.
pub fn parse_url(url: &str) -> Result<String, Refusal> {
    let (_, _) = split(url)?;
    // no control character even when percent-encoded (`%00` to `%1f`, `%7f`)
    let bytes = url.as_bytes();
    for at in 0..bytes.len().saturating_sub(2) {
        if bytes[at] == b'%' {
            let code = u8::from_str_radix(&url[at + 1..at + 3], 16).ok();
            if code.is_some_and(|code| code < 0x20 || code == 0x7f) {
                return Err(Refusal::BadCharacters);
            }
        }
    }
    Ok(url.to_owned())
}

/// Takes `%XX` apart once, and nothing else: false if a `%` is not followed by two hex digits.
fn decode_once(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            let hex = text.get(at + 1..at + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok().filter(|_| hex.bytes().all(|b| b.is_ascii_hexdigit()))?);
            at += 3;
        } else {
            out.push(bytes[at]);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// `koema-loja:appimage?url=...`, exactly that form and nothing else after it.
pub fn parse_address(address: &str) -> Result<Request, Refusal> {
    if address.len() > MAX_URL * 3 + PREFIX.len() {
        return Err(Refusal::TooLong);
    }
    let Some(encoded) = address.strip_prefix(PREFIX) else {
        return Err(Refusal::NotUnderstood);
    };
    // the extension encodes everything but these: a second parameter, a fragment or anything that
    // tries to look like an answer cannot be in it
    if encoded.is_empty() || !encoded.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~%".contains(&b)) {
        return Err(Refusal::NotUnderstood);
    }
    let url = decode_once(encoded).ok_or(Refusal::BadCharacters)?;
    parse_url(&url).map(Request::Link)
}

/// One argument of the command line.
pub fn parse_arg(arg: &str) -> Result<Request, Refusal> {
    if arg.len() > MAX_URL * 3 + PREFIX.len() {
        return Err(Refusal::TooLong);
    }
    if arg.chars().any(|c| c.is_control()) {
        return Err(Refusal::BadCharacters);
    }
    if arg.starts_with("koema-loja:") {
        return parse_address(arg);
    }
    // a file: a path, or the `file:` address a file manager gives (only here, never inside `url=`)
    let path = match arg.strip_prefix("file://") {
        Some(_) => glib::filename_from_uri(arg).ok().map(|(path, host)| (path, host)),
        None if arg.starts_with('/') => Some((PathBuf::from(arg), None)),
        None => None,
    };
    let Some((path, host)) = path else {
        return Err(Refusal::NotUnderstood);
    };
    if host.is_some_and(|host| !host.is_empty() && host != "localhost") {
        return Err(Refusal::NotUnderstood);
    }
    let name = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    match name {
        n if n.ends_with(".appimage") => Ok(Request::File(path)),
        n if n.ends_with(".flatpakref") => Ok(Request::Flatpakref(path)),
        _ => Err(Refusal::NotUnderstood),
    }
}

/// The line's one argument as an absolute path when it is a relative one: the folder of who called
/// is what counts (`xdg-open file.AppImage`), never the Loja's own. Anything else, an option, an
/// address, `file:`, an absolute path or a line of several arguments, is left as it was; what
/// comes out goes through the same checks as an absolute path.
pub fn with_folder_of_the_caller(args: &[String], cwd: Option<&std::path::Path>) -> Vec<String> {
    let [one] = args else { return args.to_vec() };
    let scheme = one.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
    });
    match cwd {
        Some(cwd) if cwd.is_absolute() && !one.is_empty() && !one.starts_with(['/', '-']) && !scheme => {
            vec![cwd.join(one).display().to_string()]
        }
        _ => args.to_vec(),
    }
}

/// What a whole command line asks: nothing, one request, or why not. With two or more none is done:
/// the person answers one card at a time.
pub fn parse_args(args: &[String]) -> Option<Result<Request, Refusal>> {
    match args {
        [] => None,
        [one] => Some(parse_arg(one)),
        [option, value] if option == OPTION_APP || option == OPTION_AUR => Some(parse_option(option, value)),
        _ => Some(Err(Refusal::TooMany)),
    }
}

/// `--aplicativo <id>` and `--aur <name>`: the value checked as the catalogue and the AUR spell it.
fn parse_option(option: &str, value: &str) -> Result<Request, Refusal> {
    match option {
        OPTION_APP if koema_shell::loja_index::valid_id(value) => Ok(Request::OpenApp(value.to_owned())),
        OPTION_AUR if koema_aur::rpc::valid_name(value) => Ok(Request::OpenAur(value.to_owned())),
        _ => Err(Refusal::NotUnderstood),
    }
}

/// A link the person pasted: the address of the file itself.
pub fn parse_pasted(text: &str) -> Result<String, Refusal> {
    let text = text.trim();
    match parse_address(text) {
        Ok(Request::Link(url)) => return Ok(url),
        Err(Refusal::NotUnderstood) => {}
        other => return other.map(|_| unreachable!()),
    }
    parse_url(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn enc(url: &str) -> String {
        let mut out = String::from(PREFIX);
        for b in url.bytes() {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out
    }

    #[test]
    fn a_relative_path_is_the_folder_of_the_caller_and_nothing_else_is_touched() {
        let cwd = std::path::Path::new("/home/p/Downloads");
        let one = |arg: &str| with_folder_of_the_caller(&[arg.to_owned()], Some(cwd));
        assert_eq!(one("App.AppImage"), ["/home/p/Downloads/App.AppImage"]);
        assert_eq!(one("./sub/App.AppImage"), ["/home/p/Downloads/./sub/App.AppImage"]);
        assert_eq!(one("a:b.AppImage"), ["a:b.AppImage"], "a colon is a scheme: not a path");
        for left in ["/abs/App.AppImage", "file:///x/App.AppImage", "https://example.org/a", "koema-loja:appimage?url=x", "--aur", "-x", ""] {
            assert_eq!(one(left), [left]);
        }
        // two arguments: an option and its value; no caller's folder: as it came
        let two = ["--aplicativo".to_owned(), "x.desktop".to_owned()];
        assert_eq!(with_folder_of_the_caller(&two, Some(cwd)), two);
        assert_eq!(with_folder_of_the_caller(&["App.AppImage".to_owned()], None), ["App.AppImage"]);
        // the result goes through the checks of an absolute path
        assert_eq!(parse_arg(&one("App.AppImage")[0]), Ok(Request::File("/home/p/Downloads/App.AppImage".into())));
        assert_eq!(parse_arg(&one("nota.txt")[0]), Err(Refusal::NotUnderstood));
    }

    #[test]
    fn what_the_extension_sends_is_taken() {
        let url = "https://github.com/o/r/releases/download/v1/App-1.AppImage";
        assert_eq!(parse_arg(&enc(url)), Ok(Request::Link(url.into())));
        let signed = "https://objects.example.org/a?X-Sig=a%2Bb%3D&n=1";
        assert_eq!(parse_arg(&enc(signed)), Ok(Request::Link(signed.into())));
        assert_eq!(parse_pasted(&format!("  {url}  ")), Ok(url.into()));
    }

    #[test]
    fn hostile_addresses_are_refused() {
        let hostile = [
            "koema-loja:appimage?url=javascript%3Aalert(1)",
            "koema-loja:appimage?url=file%3A%2F%2F%2Fetc%2Fpasswd",
            "koema-loja:appimage?url=http%3A%2F%2Fexample.org%2Fa.AppImage",
            "koema-loja:appimage?url=https%3A%2F%2Fexample.org%2Fa.AppImage&answer=yes",
            "koema-loja:appimage?url=https%3A%2F%2Fexample.org%2Fa.AppImage#yes",
            "koema-loja:appimage?url=https%3A%2F%2Fexample.org%2F%00a",
            "koema-loja:appimage?url=https%3A%2F%2Fexample.org%2F%0a",
            "koema-loja:appimage?url=https%253A%252F%252Fexample.org%252Fa",
            "koema-loja:appimage?url=",
            "koema-loja:appimage?url=%",
            "koema-loja:appimage?url=%zz",
            "koema-loja:appimage?url=https%3A%2F%2Fgithub.com%40evil.example%2Fa.AppImage",
            "koema-loja:appimage?url=https%3A%2F%2Fgithub.com%5C%40evil.example%2Fa",
            "koema-loja:appimage?url=https%3A%2F%2Flocalhost%2Fa.AppImage",
            "koema-loja:appimage?url=https%3A%2F%2F127.0.0.1%2Fa.AppImage",
            "koema-loja:appimage?url=https%3A%2F%2F10.0.0.5%2Fa.AppImage",
            "koema-loja:appimage?url=https%3A%2F%2F192.168.1.1%2Fa.AppImage",
            "koema-loja:appimage?url=https%3A%2F%2F%5B%3A%3A1%5D%2Fa.AppImage",
            "koema-loja:appimage?url=https%3A%2F%2Fprinter.local%2Fa.AppImage",
            "koema-loja:appimage?url=https%3A%2F%2Fintranet%2Fa.AppImage",
            "koema-loja:appimage?url=https%3A%2F%2F2130706433%2Fa.AppImage",
            "koema-loja:appimage?url=https%3A%2F%2Fexample.org%3Aabc%2Fa",
            "koema-loja:install?pkg=a&noconfirm=1",
            "koema-loja:appimage?install=1&url=https%3A%2F%2Fexample.org%2Fa",
            "koema-loja://appimage?url=https%3A%2F%2Fexample.org%2Fa.AppImage",
            "KOEMA-LOJA:appimage?url=https%3A%2F%2Fexample.org%2Fa.AppImage",
            "gh://owner/repo",
            "--option",
            "https://example.org/a.AppImage",
            "../a.AppImage",
            "a.AppImage",
            "file://otherhost/home/a.AppImage",
            "/home/a.txt",
            "/home/a.AppImage\n",
        ];
        for address in hostile {
            let got = parse_arg(address);
            assert!(got.is_err(), "{address} was taken: {got:?}");
        }
        assert_eq!(parse_arg(&"a".repeat(MAX_URL * 3 + 100)), Err(Refusal::TooLong));
        assert_eq!(parse_arg(&enc(&format!("https://example.org/{}", "a".repeat(MAX_URL)))), Err(Refusal::TooLong));
    }

    #[test]
    fn a_disguised_address_says_where_it_really_goes() {
        let got = parse_arg(&enc(&format!("https://github.com{}evil.example:8443/a.AppImage", '@')));
        assert_eq!(got, Err(Refusal::Disguised { real_host: "evil.example".into() }));
    }

    #[test]
    fn files_are_told_by_their_ending() {
        assert_eq!(parse_arg("/home/p/App.AppImage"), Ok(Request::File("/home/p/App.AppImage".into())));
        assert_eq!(parse_arg("file:///home/p/A%20b.appimage"), Ok(Request::File("/home/p/A b.appimage".into())));
        assert_eq!(parse_arg("/home/p/x.flatpakref"), Ok(Request::Flatpakref("/home/p/x.flatpakref".into())));
        assert!(parse_args(&[]).is_none());
        let many: Vec<String> = (0..10).map(|n| format!("/home/p/{n}.AppImage")).collect();
        assert_eq!(parse_args(&many), Some(Err(Refusal::TooMany)));
        assert_eq!(parse_args(&many[..2]), Some(Err(Refusal::TooMany)));
    }

    #[test]
    fn the_site_is_shown_as_it_is() {
        let (site, _) = split("https://xn--pple-43d.com:8443/a").unwrap();
        assert_eq!(site.shown(), "xn--pple-43d.com:8443");
        assert_eq!(site.unicode.as_deref(), Some("аpple.com"));
        let (site, _) = split("https://github.com.evil.example/a").unwrap();
        assert_eq!(site.owner_split(), ("github.com.".to_owned(), "evil.example".to_owned()));
        let (site, _) = split("https://dl.example.co.uk/a").unwrap();
        assert_eq!(site.owner_split(), ("dl.".to_owned(), "example.co.uk".to_owned()));
        let (site, _) = split("HTTPS://Example.ORG:443/a").unwrap();
        assert_eq!(site.shown(), "example.org");
    }

    #[test]
    fn the_two_options_open_a_page_with_exactly_one_checked_value() {
        let args = |a: &[&str]| a.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        assert_eq!(parse_args(&args(&["--aplicativo", "org.gnome.Calculator.desktop"])), Some(Ok(Request::OpenApp("org.gnome.Calculator.desktop".into()))));
        assert_eq!(parse_args(&args(&["--aur", "google-chrome"])), Some(Ok(Request::OpenAur("google-chrome".into()))));
        for bad in ["", "-x", ".x", "a b", "a/b", "../x", "a\nb", "a;b", "$(x)"] {
            for option in ["--aplicativo", "--aur"] {
                assert_eq!(parse_args(&args(&[option, bad])), Some(Err(Refusal::NotUnderstood)), "{option} {bad:?}");
            }
        }
        // an option alone, a third argument, or the value first is not one
        assert_eq!(parse_args(&args(&["--aur"])), Some(Err(Refusal::NotUnderstood)));
        assert_eq!(parse_args(&args(&["--aur", "x", "y"])), Some(Err(Refusal::TooMany)));
        assert_eq!(parse_args(&args(&["x", "--aur"])), Some(Err(Refusal::TooMany)));
        assert_eq!(parse_args(&args(&["--instalar", "x"])), Some(Err(Refusal::TooMany)));
        // an address never carries the option
        assert!(matches!(parse_arg("koema-loja:aur?name=x"), Err(Refusal::NotUnderstood)));
    }
}
