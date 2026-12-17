//! The two options that only open a page, `--aplicativo <id>` and `--aur <name>`, through the real
//! command line: they show the page and nothing else (no click, no card answered, nothing asked of
//! PackageKit but what reads); a second start with a card up changes nothing; what is not an id or
//! a name is the same refusal as any other argument. The AUR's pages are in `aur/mod.rs`.

use super::*;

fn with_args(args: &[&str]) -> Setup {
    Setup { packages: Some(default_packages()), ..setup(&Server::start(), args.iter().map(|a| a.to_string()).collect(), &[]) }
}

fn on_the_page_of(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World, name: &str) -> seen::Screen {
    koema_comp.until(loja, &world.seen, name, |s| s.says("Informações") && s.find("heading", name).is_some())
}

#[test]
fn the_option_aplicativo_opens_the_page_of_the_app_on_a_first_start_and_asks_nothing_that_writes() {
    for (name, id) in [("a", "cantiga"), ("b", "cantiga.desktop")] {
        let (mut koema_comp, mut loja, world) = open(&format!("abrir-app-{name}"), &with_args(&["--aplicativo", id]));
        let page = on_the_page_of(&mut koema_comp, &mut loja, &world, "Cantiga");
        assert!(page.find("heading", "Aplicativo da Loja").is_none(), "{}", page.dump());
        koema_comp.wait(&mut loja, Duration::from_secs(1));
        only_reads(world.packagekit.as_ref().unwrap());
    }
}

#[test]
fn an_app_that_is_not_in_the_catalogue_is_said_in_a_card_and_a_card_up_makes_a_second_start_do_nothing() {
    let (mut koema_comp, mut loja, world) = open("abrir-app-nao-ha", &with_args(&["--aplicativo", "org.nao.Existe"]));
    let card = card_with(&mut koema_comp, &mut loja, &world, "Aplicativo da Loja");
    assert!(has(&card, "não achou este aplicativo"), "{}", card.dump());
    // a card is up: the second start is dropped without a word
    second_start(&mut koema_comp, &mut loja, &world, &["--aplicativo".into(), "cantiga".into()]);
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    let after = koema_comp.read(&mut loja, &world.seen);
    assert!(after.find("heading", "Aplicativo da Loja").is_some() && after.find("heading", "Cantiga").is_none(), "{}", after.dump());
    // answered, and after the cooldown, it opens the page
    click(&world, &after, "Fechar");
    no_card(&mut koema_comp, &mut loja, &world, "Aplicativo da Loja");
    koema_comp.wait(&mut loja, Duration::from_millis(3300));
    second_start(&mut koema_comp, &mut loja, &world, &["--aplicativo".into(), "cantiga".into()]);
    on_the_page_of(&mut koema_comp, &mut loja, &world, "Cantiga");
    only_reads(world.packagekit.as_ref().unwrap());
}

#[test]
fn what_is_not_an_id_a_name_or_exactly_two_arguments_is_refused_like_any_other_argument() {
    let (mut koema_comp, mut loja, world) = open("abrir-recusa", &with_args(&[]));
    for (n, args) in [["--aplicativo", "a b"], ["--aur", "-rf"], ["--aplicativo", "../x"], ["--aur", ""]].iter().enumerate() {
        koema_comp.wait(&mut loja, Duration::from_millis(3300));
        second_start(&mut koema_comp, &mut loja, &world, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>());
        let card = card_with(&mut koema_comp, &mut loja, &world, "Não deu para abrir");
        assert!(has(&card, "não entendeu este pedido"), "{n}: {}", card.dump());
        click(&world, &card, "Fechar");
        no_card(&mut koema_comp, &mut loja, &world, "Não deu para abrir");
    }
    koema_comp.wait(&mut loja, Duration::from_millis(3300));
    second_start(&mut koema_comp, &mut loja, &world, &["--aplicativo".into(), "cantiga".into(), "x".into()]);
    let card = card_with(&mut koema_comp, &mut loja, &world, "Não deu para abrir");
    assert!(has(&card, "Muitos pedidos"), "{}", card.dump());
    only_reads(world.packagekit.as_ref().unwrap());
}
