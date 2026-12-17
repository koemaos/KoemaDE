//! The Loja under the account's Controle parental, in the real window: a made-up AccountsService
//! with malcontent's interface on the test's own system bus (`private_accounts`), the made-up
//! catalogue and the fake PackageKit. Nothing of this machine's accounts, packages or network.

use super::*;

use glib::variant::ToVariant;
use koema_shell::accounts::parental::Limits;

/// What the made-up AccountsService says of the session's own account.
#[derive(Clone, Default)]
pub struct Account {
    pub administrator: bool,
    /// malcontent's interface is there (its package is installed); without it there is no limit.
    pub interface: bool,
    /// The highest age of the limit (6 to 18; 0 is "L"), none for no age limit.
    pub age: Option<u32>,
    pub cannot_install: bool,
    pub show_unrated: bool,
    /// The service never answers what is limited.
    pub hang: bool,
}

impl Account {
    pub fn limited(age: u32) -> Self {
        Self { interface: true, age: Some(age), ..Self::default() }
    }

    pub fn start(&self, address: &str, dir: &Path) -> private_accounts::Accounts {
        let uid = koema_shell::accounts::own_uid();
        let icons = dir.join("account-icons");
        std::fs::create_dir_all(&icons).unwrap();
        let accounts = private_accounts::Accounts::start(address, uid, "maria", "Maria Exemplo", self.administrator, &icons);
        if self.interface {
            accounts.enable_parental(uid);
            self.write(&accounts);
        }
        accounts.script.lock().unwrap().hang = self.hang;
        accounts
    }

    /// What the service keeps is this, as another program (malcontent's own) writes it.
    pub fn write(&self, accounts: &private_accounts::Accounts) {
        let uid = koema_shell::accounts::own_uid();
        let mut limits = Limits::default();
        limits.set_age(self.age);
        let mut list = Vec::<String>::new();
        if self.show_unrated {
            list.push(koema_shell::accounts::parental::SHOW_UNRATED.to_owned());
        }
        accounts.set_parental_elsewhere(uid, "AppFilter", (false, list).to_variant());
        accounts.set_parental_elsewhere(uid, "OarsFilter", ("oars-1.1", limits.oars.into_iter().collect::<std::collections::HashMap<_, _>>()).to_variant());
        accounts.set_parental_elsewhere(uid, "AllowUserInstallation", (!self.cannot_install).to_variant());
        accounts.set_parental_elsewhere(uid, "AllowSystemInstallation", (!self.cannot_install).to_variant());
    }
}

/// The packages of the apps of the Controle parental, besides the usual ones: the grown-ups' game
/// is installed, the app with no rating is not.
fn packages() -> Vec<private_packagekit::Package> {
    let mut all = default_packages();
    all.push(private_packagekit::Package::listed("jogo-sangrento", "1.0-1", 5_000_000, true));
    all.push(private_packagekit::Package::listed("sem-classificacao", "1.0-1", 5_000_000, false));
    all
}

fn setup(account: Account) -> Setup {
    Setup {
        account: Some(account),
        parental_apps: true,
        packages: Some(packages()),
        entries: vec![("compilador-facil.desktop", "Compilador Fácil")],
        ..Setup::default()
    }
}

/// Searches `text` and gives the screen once the search has answered (a list or "nothing found").
fn search(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, text: &str, found: bool) -> seen::Screen {
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.type_text(loja, text);
    match found {
        true => koema_comp.until(loja, &world.seen, "the result", |s| !s.all("list item").is_empty()),
        false => koema_comp.until(loja, &world.seen, "no result", |s| s.says("Não achei nenhum aplicativo assim")),
    }
}

fn clear_search(koema_comp: &mut KoemaComp, loja: &mut Loja) {
    koema_comp.type_key(loja, ESC);
}

#[test]
fn an_age_limit_hides_what_is_above_it_and_what_has_no_rating_everywhere() {
    let (mut koema_comp, mut loja, world) = open("parental-idade", &setup(Account::limited(12)));
    // Início: the app for grown-ups is nowhere, the others are there
    let home = koema_comp.read(&mut loja, &world.seen);
    assert!(!home.says("Jogo Sangrento") && !home.says("Sem Classificacao"), "{}", home.dump());
    assert!(home.all("grid cell").len() > 3, "{}", home.dump());
    // the search finds the ordinary ones and not those two
    search(&mut koema_comp, &mut loja, &world, "compilador", true);
    clear_search(&mut koema_comp, &mut loja);
    search(&mut koema_comp, &mut loja, &world, "sangrento", false);
    clear_search(&mut koema_comp, &mut loja);
    search(&mut koema_comp, &mut loja, &world, "classificacao", false);
    // a package with no entry of the catalogue has no rating either: no "Outros pacotes"
    clear_search(&mut koema_comp, &mut loja);
    search(&mut koema_comp, &mut loja, &world, "htop", true);
    koema_comp.wait(&mut loja, Duration::from_millis(1200));
    let screen = koema_comp.read(&mut loja, &world.seen);
    assert!(!screen.says("htop") && !screen.says("Outros pacotes"), "{}", screen.dump());
    // what is installed stays in Instalados and says it is limited; its page says nothing of it
    clear_search(&mut koema_comp, &mut loja);
    pictures::section(&mut koema_comp, &mut loja, &world, "Instalados");
    let list = koema_comp.until(&mut loja, &world.seen, "Instalados", |s| s.find("list item", "Jogo Sangrento").is_some());
    assert!(list.says("Limitado nesta conta"), "{}", list.dump());
    let others = list.all("list item").into_iter().filter(|row| row.name != "Jogo Sangrento" && row.name.starts_with("Compilador") || row.name.starts_with("Cantiga"));
    for row in others {
        assert!(!row.name.contains("Limitado"), "{}", list.dump());
    }
    down_to(&mut koema_comp, &mut loja, &world, "Jogo Sangrento");
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the page", |s| s.says("Esta conta não pode ver este aplicativo"));
    assert!(!page.says("Jogo Sangrento") && !page.says("Tiros e sangue") && page.find("button", "Instalar").is_none(), "{}", page.dump());
}

/// The Menu Iniciar and the Painel open pages of the Loja by a name: a limited account is told that
/// it may not, and nothing of the app.
#[test]
fn a_page_asked_for_by_another_program_obeys_the_limits() {
    let args = |option: &str, value: &str| vec![option.to_owned(), value.to_owned()];
    let files = vec![("store.toml", "[sources]\naur = true\n")];
    let (mut koema_comp, mut loja, world) =
        open("parental-de-fora", &Setup { args: args("--aplicativo", "jogo-sangrento"), files, session: true, ..setup(Account::limited(12)) });
    let page = koema_comp.until(&mut loja, &world.seen, "the page", |s| s.says("Esta conta não pode ver este aplicativo"));
    assert!(!page.says("Jogo Sangrento") && page.find("button", "Instalar").is_none(), "{}", page.dump());
    crate::appimages::second_start(&mut koema_comp, &mut loja, &world, &args("--aur", "toyaur"));
    let card = koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("heading", "AUR não liberado").is_some());
    assert!(card.find("button", "Ver as configurações").is_none(), "{}", card.dump());
}

fn down_to(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, name: &str) {
    for _ in 0..40 {
        koema_comp.type_key(loja, TAB);
        if koema_comp.read(loja, &world.seen).all("list item").iter().any(|row| row.focused && row.name == name) {
            return;
        }
    }
    panic!("the keyboard never reached {name}");
}

#[test]
fn what_has_no_rating_is_shown_when_the_administrator_chose_so() {
    let account = Account { show_unrated: true, ..Account::limited(12) };
    let (mut koema_comp, mut loja, world) = open("parental-sem-classificacao", &setup(account));
    let found = search(&mut koema_comp, &mut loja, &world, "classificacao", true);
    assert!(found.find("list item", "Sem Classificacao").is_some(), "{}", found.dump());
    // the rating of the grown-ups' game is still too high
    clear_search(&mut koema_comp, &mut loja);
    search(&mut koema_comp, &mut loja, &world, "sangrento", false);
    // and the packages with no entry come back
    clear_search(&mut koema_comp, &mut loja);
    search(&mut koema_comp, &mut loja, &world, "htop", true);
    let screen = koema_comp.until(&mut loja, &world.seen, "Outros pacotes", |s| s.says("htop-extras"));
    assert!(screen.says("Outros pacotes"), "{}", screen.dump());
}

#[test]
fn without_the_right_to_install_every_instalar_is_out_of_reach_with_the_reason_and_remover_stays() {
    let account = Account { interface: true, cannot_install: true, ..Account::default() };
    let (mut koema_comp, mut loja, world) = open("parental-instalar", &setup(account));
    // the app with no age limit is shown; this account only does not install
    let page = open_page(&mut koema_comp, &mut loja, &world, "compilador", "Compilador Fácil");
    let page = koema_comp.until(&mut loja, &world.seen, "the reason", |s| s.says("Quem administra o computador escolheu que esta conta não instala aplicativos."));
    let install = page.find("button", "Instalar").unwrap_or_else(|| panic!("{}", page.dump()));
    assert!(!install.sensitive, "{}", page.dump());
    // the keyboard cannot press it, and the fake PackageKit is never asked to install
    for _ in 0..8 {
        koema_comp.type_key(&mut loja, TAB);
    }
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.wait(&mut loja, Duration::from_millis(600));
    assert!(world.packagekit.as_ref().unwrap().asked().iter().all(|call| call.method != "InstallPackages"));
    // what is installed can still be taken off
    koema_comp.type_key(&mut loja, ESC);
    let page = open_page(&mut koema_comp, &mut loja, &world, "cantiga", "Cantiga");
    let page = koema_comp.until(&mut loja, &world.seen, "Remover", |s| s.find("button", "Remover").is_some());
    assert!(page.find("button", "Instalar").is_none(), "{}", page.dump());
}

#[test]
fn an_account_without_the_malcontent_files_or_an_administrator_has_no_limit() {
    for (name, account) in [
        ("sem-arquivos", Account { interface: false, ..Account::default() }),
        ("administrador", Account { administrator: true, ..Account::limited(12) }),
    ] {
        let (mut koema_comp, mut loja, world) = open(&format!("parental-livre-{name}"), &setup(account));
        let found = search(&mut koema_comp, &mut loja, &world, "sangrento", true);
        assert!(found.find("list item", "Jogo Sangrento").is_some(), "{name}: {}", found.dump());
        clear_search(&mut koema_comp, &mut loja);
        let page = open_page(&mut koema_comp, &mut loja, &world, "compilador", "Compilador Fácil");
        let page = koema_comp.until(&mut loja, &world.seen, "Instalar", |s| s.find("button", "Instalar").is_some_and(|b| b.sensitive));
        assert!(!page.says("Quem administra o computador"), "{name}: {}", page.dump());
    }
}

#[test]
fn appimage_and_the_aur_are_off_and_out_of_reach_whatever_the_file_says() {
    let account = Account::limited(18);
    let mut setup = setup(account);
    setup.files = vec![("store.toml", "[sources]\nappimage = true\naur = true\n")];
    // an address or a file that arrives at the first start is refused in a card, not offered
    setup.args = vec!["/caminho/que/nao/existe/Ferramenta.AppImage".to_owned()];
    setup.session = true;
    let (mut koema_comp, mut loja, world) = open("parental-fora", &setup);
    let card = koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("heading", "AppImages não liberados").is_some());
    assert!(!labels_with(&card, "esta conta não usa AppImage nem AUR. Nada foi baixado").is_empty(), "{}", card.dump());
    assert!(card.find("button", "Instalar").is_none(), "{}", card.dump());
    // the sidebar has no AppImages, and the page of the Configurações says why
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "the card is closed", |s| s.find("heading", "AppImages não liberados").is_none());
    let screen = koema_comp.read(&mut loja, &world.seen);
    assert!(screen.find("list item", "AppImages").is_none(), "{}", screen.dump());
    pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
    let page = koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "AppImage").is_some());
    for name in ["AppImage", "AUR"] {
        let switch = page.find("switch", name).unwrap_or_else(|| panic!("{name}: {}", page.dump()));
        assert!(!switch.sensitive && !switch.chosen, "{name}: {}", page.dump());
    }
    assert!(page.says("Quem administra o computador escolheu que esta conta não usa AppImage nem AUR."), "{}", page.dump());
    assert!(page.find("switch", "Atualizar os AppImages pelo Painel de Configurações").is_none_or(|s| !s.chosen));
    // the file was never touched
    assert_eq!(std::fs::read_to_string(world.config.join("store.toml")).unwrap(), "[sources]\nappimage = true\naur = true\n");
}

#[test]
fn a_change_while_the_window_is_open_is_followed() {
    let (mut koema_comp, mut loja, world) = open("parental-muda", &setup(Account { interface: true, ..Account::default() }));
    let accounts = world.accounts.as_ref().unwrap();
    search(&mut koema_comp, &mut loja, &world, "sangrento", true);
    // the page of the app, with its Instalar
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "the page", |s| s.find("heading", "Jogo Sangrento").is_some() && s.find("button", "Voltar").is_some());
    // an age limit comes
    Account::limited(12).write(accounts);
    let page = koema_comp.until(&mut loja, &world.seen, "the app is gone", |s| s.says("Esta conta não pode ver este aplicativo"));
    assert!(!page.says("Jogo Sangrento") && !page.says("Tiros e sangue"), "{}", page.dump());
    // going back, the search finds nothing
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "no result", |s| s.says("Não achei nenhum aplicativo assim"));
    // the limit goes: the app is back, with no new start
    Account { interface: true, ..Account::default() }.write(accounts);
    koema_comp.until(&mut loja, &world.seen, "the app is back", |s| s.find("list item", "Jogo Sangrento").is_some());
    // and a limit again, now that the malcontent files go away altogether: no limit
    world.accounts.as_ref().unwrap().disable_parental(koema_shell::accounts::own_uid());
    koema_comp.wait(&mut loja, Duration::from_millis(500));
    assert!(koema_comp.read(&mut loja, &world.seen).find("list item", "Jogo Sangrento").is_some());
}

#[test]
fn a_service_that_never_answers_still_opens_the_window_and_then_shows_the_strictest() {
    let account = Account { interface: true, hang: true, ..Account::default() };
    let started = Instant::now();
    let (mut koema_comp, mut loja, world) = open("parental-trava", &Setup { settle: Duration::ZERO, ..setup(account) });
    let window = started.elapsed();
    // the catalogue is held back: the page says it is loading, and no app is shown
    koema_comp.wait(&mut loja, Duration::from_millis(1500));
    let screen = koema_comp.read(&mut loja, &world.seen);
    assert!(screen.says("Carregando os aplicativos") && !screen.says("Cantiga"), "{}", screen.dump());
    // until the reader gives up (2 s a call, asked again three times), then the strictest
    let page = koema_comp.until(&mut loja, &world.seen, "the strictest", |s| s.says("Nenhum aplicativo liberado para esta conta"));
    let held = started.elapsed();
    eprintln!("MEASURE the window opened in {window:?}; the catalogue was held back for {held:?}");
    assert!(held < Duration::from_secs(25), "{held:?}");
    assert!(!page.says("Cantiga"), "{}", page.dump());
}

fn open_page(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, query: &str, name: &str) -> seen::Screen {
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.type_text(loja, query);
    koema_comp.until(loja, &world.seen, "the result", |s| s.find("list item", name).is_some());
    koema_comp.type_key(loja, DOWN);
    koema_comp.type_key(loja, ENTER);
    koema_comp.until(loja, &world.seen, "the page", |s| s.find("heading", name).is_some() && s.find("button", "Voltar").is_some())
}

const LOOKS: [(&str, &str, &str); 5] = [
    ("escuro", "", ""),
    ("claro", "theme = \"Koema Claro\"\n", ""),
    ("alto-contraste", "", "[accessibility]\nhigh_contrast = true\n"),
    ("texto-1-5", "", "[accessibility]\ntext_scale = 1.5\n"),
    ("estreita", "", ""),
];

/// Pictures of every new state, for a person to look at, in each look. Written to the folder
/// `KOEMA_PICTURES` names. `#[ignore]`d: `cargo test -p koema-loja --test with_koema_comp -- --ignored parental::pictures`.
#[test]
#[ignore = "pictures"]
fn pictures_of_the_parental_control() {
    let dir = std::env::var_os("KOEMA_PICTURES")
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new(env!("CARGO_TARGET_TMPDIR")).join("loja-pictures-257"));
    let mut camera = camera::Camera::in_dir(dir);
    let mut shoot = |koema_comp: &mut KoemaComp, loja: &mut Loja, name: &str| {
        koema_comp.wait(loja, Duration::from_millis(1200));
        let output = koema_comp.outputs[0].clone();
        camera.take(&mut koema_comp.state, &output, &format!("loja-{name}"));
    };
    for (look, shell, appearance) in LOOKS {
        let files = vec![("shell.toml", shell), ("appearance.toml", appearance), ("store.toml", "[sources]\nappimage = true\naur = true\n")];
        let limited = Setup { files: files.clone(), ..setup(Account::limited(12)) };
        let (mut koema_comp, mut loja, world) = open(&format!("fp-a-{look}"), &limited);
        if look == "estreita" {
            koema_comp.narrow(&mut loja, 600);
        }
        shoot(&mut koema_comp, &mut loja, &format!("inicio-{look}"));
        pictures::section(&mut koema_comp, &mut loja, &world, "Instalados");
        koema_comp.until(&mut loja, &world.seen, "Instalados", |s| s.find("list item", "Jogo Sangrento").is_some());
        shoot(&mut koema_comp, &mut loja, &format!("instalados-{look}"));
        down_to(&mut koema_comp, &mut loja, &world, "Jogo Sangrento");
        koema_comp.type_key(&mut loja, ENTER);
        koema_comp.until(&mut loja, &world.seen, "the page", |s| s.says("Esta conta não pode ver este aplicativo"));
        shoot(&mut koema_comp, &mut loja, &format!("pagina-escondida-{look}"));
        pictures::section(&mut koema_comp, &mut loja, &world, "Configurações");
        koema_comp.until(&mut loja, &world.seen, "Configurações", |s| s.find("switch", "AppImage").is_some());
        shoot(&mut koema_comp, &mut loja, &format!("configuracoes-{look}"));
        drop((koema_comp, loja, world));

        let cannot = Setup { files: files.clone(), ..setup(Account { interface: true, cannot_install: true, ..Account::default() }) };
        let (mut koema_comp, mut loja, world) = open(&format!("fp-b-{look}"), &cannot);
        if look == "estreita" {
            koema_comp.narrow(&mut loja, 600);
        }
        open_page(&mut koema_comp, &mut loja, &world, "compilador", "Compilador Fácil");
        koema_comp.until(&mut loja, &world.seen, "the reason", |s| s.says("Quem administra o computador escolheu que esta conta não instala aplicativos."));
        shoot(&mut koema_comp, &mut loja, &format!("sem-instalar-{look}"));
        drop((koema_comp, loja, world));

        let nothing = Setup { files, ..setup(Account::limited(0)) };
        let (mut koema_comp, mut loja, world) = open(&format!("fp-c-{look}"), &nothing);
        if look == "estreita" {
            koema_comp.narrow(&mut loja, 600);
        }
        koema_comp.until(&mut loja, &world.seen, "nothing to show", |s| s.says("Nenhum aplicativo liberado para esta conta"));
        shoot(&mut koema_comp, &mut loja, &format!("nada-liberado-{look}"));
    }
}
