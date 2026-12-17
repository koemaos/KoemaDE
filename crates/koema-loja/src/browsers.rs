//! The Extensão da Loja by browser. The Loja finds a browser by its menu entry (never by reading
//! its folders) and can open the browser's own pages; it can not know whether the extension is in
//! the browser (that is in a profile, which the Loja never reads), and it never writes a policy or
//! touches a profile. A line of Configurações is a pure function of the browser and of the address
//! of its page in the browser's store.

use std::path::{Path, PathBuf};

use gettextrs::gettext;

// The pages of the extension in each browser's own store. The accounts that publish it are the
// owner's and the addresses do not exist yet: while one is empty the Loja says the extension for
// that browser is not published, and offers nothing that does not work.
pub const FIREFOX_ADDRESS: &str = "";
pub const CHROMIUM_ADDRESS: &str = "";
pub const CHROME_ADDRESS: &str = "";
pub const BRAVE_ADDRESS: &str = "";
pub const BRAVE_ORIGIN_ADDRESS: &str = "";
pub const VIVALDI_ADDRESS: &str = "";
pub const EDGE_ADDRESS: &str = "";
pub const OPERA_ADDRESS: &str = "";

pub struct Browser {
    pub name: &'static str,
    /// The menu entries that say it is installed (the distribution's, then Flatpak's).
    pub entries: &'static [&'static str],
    /// The page of the browser where its extensions are, passed to the browser as an address.
    pub extensions_page: &'static str,
    /// The page of the extension in the browser's store; empty while it is not published.
    pub store_address: &'static str,
}

pub const BROWSERS: [Browser; 8] = [
    Browser { name: "Firefox", entries: &["firefox.desktop", "org.mozilla.firefox.desktop"], extensions_page: "about:addons", store_address: FIREFOX_ADDRESS },
    Browser { name: "Brave", entries: &["brave-browser.desktop", "com.brave.Browser.desktop"], extensions_page: "brave://extensions", store_address: BRAVE_ADDRESS },
    Browser { name: "Brave Origin", entries: &["brave-origin.desktop"], extensions_page: "brave://extensions", store_address: BRAVE_ORIGIN_ADDRESS },
    Browser { name: "Chromium", entries: &["chromium.desktop", "org.chromium.Chromium.desktop"], extensions_page: "chrome://extensions", store_address: CHROMIUM_ADDRESS },
    Browser { name: "Google Chrome", entries: &["google-chrome.desktop", "com.google.Chrome.desktop"], extensions_page: "chrome://extensions", store_address: CHROME_ADDRESS },
    Browser { name: "Vivaldi", entries: &["vivaldi-stable.desktop", "com.vivaldi.Vivaldi.desktop"], extensions_page: "vivaldi://extensions", store_address: VIVALDI_ADDRESS },
    Browser { name: "Microsoft Edge", entries: &["microsoft-edge.desktop", "com.microsoft.Edge.desktop"], extensions_page: "edge://extensions", store_address: EDGE_ADDRESS },
    Browser { name: "Opera", entries: &["opera.desktop", "com.opera.Opera.desktop"], extensions_page: "opera://extensions", store_address: OPERA_ADDRESS },
];

/// The folders whose `applications/` hold menu entries: the test points the Loja at its own.
pub fn application_dirs(override_dir: Option<PathBuf>) -> Vec<PathBuf> {
    match override_dir {
        Some(dir) => vec![dir],
        None => std::iter::once(glib::user_data_dir()).chain(glib::system_data_dirs()).collect(),
    }
}

/// A browser that is installed, with the file of its menu entry.
pub struct Found {
    pub browser: &'static Browser,
    pub entry: PathBuf,
}

/// The browsers that have a menu entry in `dirs`, in the list's order.
pub fn installed(dirs: &[PathBuf]) -> Vec<Found> {
    BROWSERS
        .iter()
        .filter_map(|browser| {
            dirs.iter()
                .flat_map(|dir| browser.entries.iter().map(move |entry| dir.join("applications").join(entry)))
                .find(|path| Path::new(path).is_file())
                .map(|entry| Found { browser, entry })
        })
        .collect()
}

/// What a line of Configurações says and offers for one browser.
#[derive(Debug, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    /// The address "Instalar" opens in the browser, when there is one.
    pub install: Option<&'static str>,
    /// Whether "Remover" is offered (it opens the browser's page of extensions and says the steps).
    pub remove: bool,
}

pub fn line(browser: &Browser, address: &'static str) -> Line {
    if address.is_empty() {
        return Line {
            text: gettext("A extensão para o {} ainda não foi publicada. Quando for, o botão Instalar aparece aqui.")
                .replacen("{}", browser.name, 1),
            install: None,
            remove: false,
        };
    }
    Line {
        text: gettext(
            "A Loja não vê o que há dentro do {}, por isso não sabe se a extensão já está instalada. Instalar abre a página dela no navegador.",
        )
        .replacen("{}", browser.name, 1),
        install: Some(address),
        remove: true,
    }
}

/// How to remove it, in words: the browser's page opens too, but a page that did not open must not
/// leave the person with nothing.
pub fn removal_steps(browser: &Browser) -> String {
    gettext(
        "Na página de extensões do {} (a Loja tentou abrir), procure \"Loja do KoemaOS\" e escolha Remover. \
         Se a página não abriu, abra o menu do navegador e vá em Extensões.",
    )
    .replacen("{}", browser.name, 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_address_offers_nothing_and_an_address_offers_install_and_remove() {
        let firefox = &BROWSERS[0];
        let none = line(firefox, "");
        assert_eq!((none.install, none.remove), (None, false));
        assert!(none.text.contains("ainda não foi publicada"));
        let some = line(firefox, "https://example.org/extension");
        assert_eq!((some.install, some.remove), (Some("https://example.org/extension"), true));
        assert!(some.text.contains("não sabe se a extensão já está instalada"));
    }

    #[test]
    fn every_constant_is_empty_until_the_owner_publishes() {
        assert!(BROWSERS.iter().all(|b| b.store_address.is_empty()));
    }

    #[test]
    fn a_browser_is_found_by_its_menu_entry_only() {
        let dir = std::env::temp_dir().join(format!("koema-loja-browsers-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("applications")).unwrap();
        std::fs::write(dir.join("applications/org.mozilla.firefox.desktop"), "").unwrap();
        let found = installed(&[dir.clone()]);
        assert_eq!(found.iter().map(|f| f.browser.name).collect::<Vec<_>>(), ["Firefox"]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
