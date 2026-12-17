//! The stars and the reviews of ODRS in the real window, against the test's own server (`server`):
//! the Loja is told its address by `KOEMA_LOJA_ODRS_LOCAL` and, without it, reaches a closed port and
//! nothing else. Nothing here talks to the real service. What is proved is in the window: what is
//! asked and when (the server hears every request whole), what is said, and that nothing is sent by
//! typing, by Cancelar or by Esc.

use serde_json::{Value, json};

use super::*;
use crate::server::{Reply, Server};

const STATE_FILE: &str = "home/.local/state/koema/odrs-user";

fn setup(server: &Server) -> Setup {
    Setup { extra_env: vec![("KOEMA_LOJA_ODRS_LOCAL", server.address.clone())], ..Setup::default() }
}

/// What the ratings file of the service looks like, for Cantiga (212 ratings, 4,3) and Cofre with three.
fn ratings() -> Reply {
    Reply::json(json!({
        "cantiga": {"star0": 0, "star1": 5, "star2": 7, "star3": 20, "star4": 70, "star5": 110, "total": 212},
        "cofre": {"star5": 2, "star4": 1, "total": 3},
    }))
}

fn review(id: u64, rating: u32, summary: &str, text: &str) -> Value {
    json!({"review_id": id, "rating": rating, "summary": summary, "description": text, "user_display": "Ana",
        "version": "1.0", "distro": "Arch", "date_created": 1700000000.0, "karma_up": 2, "karma_down": 0, "reported": 0,
        "user_hash": "d".repeat(40), "user_skey": "a".repeat(40)})
}

fn many(n: u64) -> Reply {
    let mut list: Vec<Value> = (1..=n).map(|id| review(id, 80, &format!("Titulo {id}"), &format!("Texto {id}"))).collect();
    // markup and a very long text are a stranger's: plain, and cut
    list[0] = review(1, 100, "<b>Gostei</b> muito", "Linha <i>um</i> <script>x</script>\nLinha dois");
    list[1] = review(2, 40, "Longo", &"palavra comprida de muitas letras ".repeat(40));
    Reply::json(json!(list))
}

fn names_with<'a>(screen: &'a seen::Screen, part: &str) -> Vec<&'a str> {
    screen.nodes().iter().filter(|n| n.name.contains(part)).map(|n| n.name.as_str()).collect()
}

fn fetches(server: &Server) -> Vec<server::Request> {
    server.requests().into_iter().filter(|r| r.path == "/fetch").collect()
}

/// The page of Cantiga, installed in the made-up system, from the search.
fn cantiga(koema_comp: &mut KoemaComp, loja: &mut Loja, world: &World) -> seen::Screen {
    koema_comp.chord(loja, &[CTRL, F]);
    koema_comp.type_text(loja, "cantiga");
    koema_comp.until(loja, &world.seen, "the result", |s| s.find("list item", "Cantiga").is_some());
    koema_comp.type_key(loja, DOWN);
    koema_comp.type_key(loja, ENTER);
    koema_comp.until(loja, &world.seen, "the page", |s| s.find("heading", "Cantiga").is_some() && s.says("Avaliações"))
}

fn press(koema_comp: &mut KoemaComp, loja: &mut Loja, key: u32, times: usize) {
    for _ in 0..times {
        koema_comp.type_key(loja, key);
    }
}

#[test]
fn the_stars_are_on_the_cards_and_the_head_and_few_ratings_say_only_their_number() {
    let server = Server::start();
    server.set("GET /ratings", ratings());
    server.set("POST /fetch", Reply::json(json!([])));
    let (mut koema_comp, mut loja, world) = open("notas", &setup(&server));
    // Cofre, on a tile of the Início, has three ratings: it says three, not an average
    let home = koema_comp.until(&mut loja, &world.seen, "the number of a few", |s| names_with(s, "3 notas").len() == 1);
    assert!(names_with(&home, "de 5, 3 notas").is_empty() && names_with(&home, "4,3 de 5, 212 notas").len() <= 1, "{}", home.dump());
    // the stars of Cantiga on its card in the search, with the words a screen reader says
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "cantiga");
    let results = koema_comp.until(&mut loja, &world.seen, "the stars of the result", |s| s.find("list item", "Cantiga").is_some() && names_with(s, "4,3 de 5, 212 notas").len() == 1);
    assert!(results.find("label", "4,3 de 5, 212 notas").is_some(), "{}", results.dump());
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the page with its numbers", |s| {
        s.find("heading", "Cantiga").is_some() && s.find("meter", "5 de 5 estrelas: 110 notas").is_some()
    });
    assert!(page.find("label", "4,3 de 5, 212 notas").is_some(), "{}", page.dump());
    assert!(page.find("meter", "1 de 5 estrelas: 5 notas").is_some(), "{}", page.dump());
    // the ratings file was asked for once and nothing else but the reading of the page
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    let asked: Vec<String> = server.requests().iter().map(|r| format!("{} {}", r.method, r.path)).collect();
    assert_eq!(asked.iter().filter(|a| *a == "GET /ratings").count(), 1, "{asked:?}");
    assert_eq!(asked.iter().filter(|a| *a == "POST /fetch").count(), 1, "{asked:?}");
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert_eq!(loja.ended, None);
}

#[test]
fn opening_a_page_sends_only_the_reading_request_and_nothing_is_asked_again_for_what_is_known() {
    let server = Server::start();
    server.set("GET /ratings", ratings());
    server.set("POST /fetch", many(7));
    let (mut koema_comp, mut loja, world) = open("lendo", &setup(&server));
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    // typing and moving about a Início and the search ask nothing of the reviews
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_text(&mut loja, "cantiga");
    koema_comp.until(&mut loja, &world.seen, "the result", |s| s.find("list item", "Cantiga").is_some());
    assert!(fetches(&server).is_empty());
    koema_comp.type_key(&mut loja, DOWN);
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "the reviews", |s| s.says("Titulo 3"));
    koema_comp.wait(&mut loja, Duration::from_secs(2));
    let sent = fetches(&server);
    assert_eq!(sent.len(), 1, "one reading request for the page");
    assert_eq!(sent[0].json(), json!({"app_id": "cantiga", "locale": "pt_BR", "distro": "KoemaOS", "version": "1.4.2", "limit": 20}));
    assert!(!sent[0].head.contains("cookie") && !sent[0].head.contains("referer"), "{}", sent[0].head);
    // no number is made for the person by reading
    assert!(!world.runtime_dir.join(STATE_FILE).exists());
    // five at first, the markup of a stranger gone, and "Ver mais" brings the others
    assert!(page.says("Gostei muito") && page.says("Linha um x\nLinha dois") && labels_with(&page, "<").is_empty(), "{}", page.dump());
    assert!(page.says("Titulo 5") && !page.says("Titulo 6"), "{}", page.dump());
    assert!(names_with(&page, "Ana · 14/11/2023 · versão 1.0 · usando Arch").len() == 5, "{}", page.dump());
    assert!(page.find("image", "5 de 5 estrelas").is_some(), "{}", page.dump());
    seen_click(&world, &page, "button", "Ver mais");
    let page = koema_comp.until(&mut loja, &world.seen, "the other two", |s| s.says("Titulo 7"));
    assert!(page.find("button", "Ver mais").is_none(), "{}", page.dump());
    // the long one is cut, and "Ler tudo" shows all of it
    let long = page.nodes().iter().find(|n| n.name.starts_with("palavra comprida")).expect("the long text");
    let cut = world.seen.lines(long).len();
    seen_click(&world, &page, "button", "Ler tudo");
    let page = koema_comp.until(&mut loja, &world.seen, "the whole text", |s| s.find("button", "Ler tudo").is_none_or(|b| !b.sensitive));
    let long = page.nodes().iter().find(|n| n.name.starts_with("palavra comprida")).expect("the long text");
    assert!(world.seen.lines(long).len() > cut, "{cut} lines before, {} after", world.seen.lines(long).len());
    // leaving and coming back asks again (what was asked for stops with the page), nothing else does
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "the results", |s| s.says("Resultados para «cantiga»"));
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    assert_eq!(fetches(&server).len(), 1);
    koema_comp.type_key(&mut loja, ENTER);
    koema_comp.until(&mut loja, &world.seen, "the page again", |s| s.find("heading", "Cantiga").is_some() && s.says("Titulo 3"));
    assert_eq!(fetches(&server).len(), 2);
    assert_eq!(loja.ended, None);
}

#[test]
fn an_empty_and_an_offline_page_say_it_in_one_quiet_sentence_and_no_stars_come() {
    let server = Server::start();
    server.set("GET /ratings", Reply::Body(500, Vec::new()));
    server.set("POST /fetch", Reply::json(json!([])));
    let (mut koema_comp, mut loja, world) = open("vazio", &setup(&server));
    cantiga(&mut koema_comp, &mut loja, &world);
    let page = koema_comp.until(&mut loja, &world.seen, "the empty page", |s| s.says("Ainda não há avaliações deste aplicativo."));
    // the ratings file that does not come is no stars and no error in the way
    assert!(names_with(&page, "de 5,").is_empty() && page.find("button", "Voltar").is_some(), "{}", page.dump());
    drop((koema_comp, loja, world));
    // nobody answers: the reading is refused by a closed port
    let (mut koema_comp, mut loja, world) = open("fora", &Setup::default());
    cantiga(&mut koema_comp, &mut loja, &world);
    let page = koema_comp.until(&mut loja, &world.seen, "the offline sentence", |s| s.says("Não consegui trazer as avaliações agora. Confira a conexão com a internet."));
    assert!(names_with(&page, "de 5,").is_empty() && page.find("meter", "5 de 5 estrelas: 110 notas").is_none(), "{}", page.dump());
    // the rest of the page is whole
    assert!(page.says("Informações") && page.find("button", "Remover").is_some(), "{}", page.dump());
}

#[test]
fn a_review_is_written_only_for_an_installed_app_and_nothing_is_sent_before_enviar() {
    let server = Server::start();
    server.set("GET /ratings", ratings());
    server.set("POST /fetch", Reply::json(json!([])));
    server.set("POST /submit", Reply::json(json!({"success": true, "review_id": 41})));
    let (mut koema_comp, mut loja, world) = open("escrever", &setup(&server));
    // a Destaque is not installed: no button
    koema_comp.chord(&mut loja, &[CTRL, F]);
    koema_comp.type_key(&mut loja, TAB);
    koema_comp.type_key(&mut loja, ENTER);
    let page = koema_comp.until(&mut loja, &world.seen, "its page", |s| s.find("heading", fixture::invented(1)).is_some() && s.says("Avaliações"));
    koema_comp.wait(&mut loja, Duration::from_secs(1));
    assert!(page.find("button", "Escrever uma avaliação").is_none(), "{}", page.dump());
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "the Início", |s| s.find("heading", "Destaques").is_some());
    // an installed one has it
    cantiga(&mut koema_comp, &mut loja, &world);
    let screen = koema_comp.until(&mut loja, &world.seen, "the button", |s| s.find("button", "Escrever uma avaliação").is_some());
    seen_click(&world, &screen, "button", "Escrever uma avaliação");
    let card = koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("heading", "Escrever uma avaliação").is_some() && s.find("button", "Enviar").is_some());
    // what is sent is said before anything is, in plain words
    for said in [
        "As estrelas, o título, o texto e o nome que você digitar (sem nome, vai «Anônimo»).",
        "O aplicativo Cantiga e a versão 1.4.2.",
        "O idioma do seu sistema (pt_BR) e que este computador usa o KoemaOS.",
        "O serviço também vê o endereço de internet deste computador.",
        "A avaliação fica pública. A Loja não consegue apagá-la nem tirá-la de quem já a leu.",
    ] {
        assert!(names_with(&card, said).len() == 1, "{said}: {}", card.dump());
    }
    assert!(names_with(&card, "Um número sorteado que identifica esta conta neste computador").len() == 1 && names_with(&card, "liga entre si todas as avaliações").len() == 1);
    // the name starts empty, never the account's; Enviar is out of reach until the review is in order
    let name = card.find("text box", "Seu nome").unwrap_or_else(|| panic!("{}", card.dump()));
    assert_eq!(world.seen.text(name), "");
    assert!(card.find("button", "Enviar").is_some_and(|b| !b.sensitive), "{}", card.dump());
    let before = server.count();
    // the stars by the keyboard: the card starts on them
    koema_comp.until(&mut loja, &world.seen, "the keyboard on the stars", |s| s.find("toggle button", "1 estrela").is_some_and(|b| b.focused));
    press(&mut koema_comp, &mut loja, TAB, 4);
    koema_comp.type_key(&mut loja, SPACE);
    koema_comp.until(&mut loja, &world.seen, "five stars", |s| s.find("toggle button", "5 estrelas").is_some_and(|b| b.chosen));
    // the title, then the text
    koema_comp.type_key(&mut loja, TAB);
    koema_comp.type_text(&mut loja, "otimo app");
    koema_comp.type_key(&mut loja, TAB);
    koema_comp.type_text(&mut loja, "gostei muito");
    // Enviar: within reach once the guard has passed and the review is whole
    koema_comp.until(&mut loja, &world.seen, "Enviar within reach", |s| s.find("button", "Enviar").is_some_and(|b| b.sensitive));
    assert_eq!(server.count(), before, "typing sends nothing");
    // Esc is Cancelar: nothing goes, no number is made, and what was typed comes back
    koema_comp.type_key(&mut loja, ESC);
    koema_comp.until(&mut loja, &world.seen, "the card gone", |s| s.find("heading", "Escrever uma avaliação").is_none() && s.find("button", "Escrever uma avaliação").is_some());
    koema_comp.wait(&mut loja, Duration::from_millis(500));
    assert_eq!(server.count(), before, "Esc sends nothing");
    assert!(!world.runtime_dir.join(STATE_FILE).exists());
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Escrever uma avaliação");
    let card = koema_comp.until(&mut loja, &world.seen, "the card again with what was typed", |s| s.find("button", "Enviar").is_some_and(|b| b.sensitive) || s.find("toggle button", "5 estrelas").is_some_and(|b| b.chosen));
    let title = card.find("text box", "Título da avaliação").unwrap_or_else(|| panic!("{}", card.dump()));
    assert_eq!(world.seen.text(title), "otimo app");
    // Cancelar by the button is the same
    seen_click(&world, &card, "button", "Cancelar");
    koema_comp.until(&mut loja, &world.seen, "the card gone again", |s| s.find("heading", "Escrever uma avaliação").is_none());
    assert_eq!(server.count(), before);
    // and now it goes: the name typed is sent as it is
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Escrever uma avaliação");
    koema_comp.until(&mut loja, &world.seen, "Enviar within reach", |s| s.find("button", "Enviar").is_some_and(|b| b.sensitive));
    // the stars (4 more stops), the title, the text, then the name
    press(&mut koema_comp, &mut loja, TAB, 7);
    koema_comp.until(&mut loja, &world.seen, "the keyboard on the name", |s| s.find("text box", "Seu nome").is_some_and(|b| b.focused));
    koema_comp.type_text(&mut loja, "maria");
    let card = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &card, "button", "Enviar");
    let page = koema_comp.until(&mut loja, &world.seen, "the thanks", |s| s.says("Obrigado! A sua avaliação foi enviada."));
    assert!(page.find("heading", "Escrever uma avaliação").is_none());
    let submits: Vec<_> = server.requests().into_iter().filter(|r| r.path == "/submit").collect();
    assert_eq!(submits.len(), 1);
    let body = submits[0].json();
    let hash = std::fs::read_to_string(world.runtime_dir.join(STATE_FILE)).unwrap();
    assert_eq!(hash.trim().len(), 40);
    assert_eq!(body["user_hash"], hash.trim());
    assert_eq!(
        (body["app_id"].clone(), body["rating"].clone(), body["summary"].clone(), body["description"].clone(), body["version"].clone(), body["distro"].clone()),
        (json!("cantiga"), json!(100), json!("otimo app"), json!("gostei muito"), json!("1.4.2"), json!("KoemaOS"))
    );
    assert_eq!(body["user_display"], "maria");
    assert_eq!(body.as_object().unwrap().len(), 9);
    assert_eq!(loja.ended, None);
}

#[test]
fn the_refusal_of_the_service_is_said_in_our_words_and_what_was_typed_stays() {
    let server = Server::start();
    server.set("GET /ratings", ratings());
    server.set("POST /fetch", Reply::json(json!([])));
    server.set("POST /submit", Reply::Body(400, serde_json::to_vec(&json!({"success": false, "msg": "already reviewed this app"})).unwrap()));
    let (mut koema_comp, mut loja, world) = open("recusa", &setup(&server));
    cantiga(&mut koema_comp, &mut loja, &world);
    let screen = koema_comp.until(&mut loja, &world.seen, "the button", |s| s.find("button", "Escrever uma avaliação").is_some());
    seen_click(&world, &screen, "button", "Escrever uma avaliação");
    koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("toggle button", "1 estrela").is_some_and(|b| b.focused));
    press(&mut koema_comp, &mut loja, TAB, 3);
    koema_comp.type_key(&mut loja, SPACE);
    press(&mut koema_comp, &mut loja, TAB, 2);
    koema_comp.type_text(&mut loja, "ruim");
    koema_comp.type_key(&mut loja, TAB);
    koema_comp.type_text(&mut loja, "nao gostei");
    let card = koema_comp.until(&mut loja, &world.seen, "Enviar within reach", |s| s.find("button", "Enviar").is_some_and(|b| b.sensitive));
    seen_click(&world, &card, "button", "Enviar");
    koema_comp.until(&mut loja, &world.seen, "the refusal in our words", |s| names_with(s, "Não foi enviada. Você já avaliou este aplicativo.").len() == 1);
    let page = koema_comp.read(&mut loja, &world.seen);
    // no name typed: it goes as the service's own "no name"
    let sent = server.requests().into_iter().find(|r| r.path == "/submit").unwrap().json();
    assert_eq!((sent["user_display"].clone(), sent["rating"].clone()), (json!("Unknown"), json!(80)));
    // the text is still there for another try
    seen_click(&world, &page, "button", "Escrever uma avaliação");
    let card = koema_comp.until(&mut loja, &world.seen, "the card with the text", |s| s.find("text box", "Título da avaliação").is_some());
    assert_eq!(world.seen.text(card.find("text box", "Título da avaliação").unwrap()), "ruim");
}

#[test]
fn a_vote_says_what_it_sends_the_first_time_a_report_asks_and_a_vote_is_given_once() {
    let server = Server::start();
    server.set("GET /ratings", ratings());
    server.set("POST /fetch", many(3));
    for path in ["upvote", "downvote", "report"] {
        server.set(&format!("POST /{path}"), Reply::json(json!({"success": true, "msg": "ok"})));
    }
    let (mut koema_comp, mut loja, world) = open("votos", &setup(&server));
    cantiga(&mut koema_comp, &mut loja, &world);
    let screen = koema_comp.until(&mut loja, &world.seen, "the reviews", |s| s.says("Titulo 3"));
    let votes = |server: &Server| server.requests().into_iter().filter(|r| ["/upvote", "/downvote", "/report"].contains(&r.path.as_str())).count();
    // the first vote says what goes; Cancelar sends nothing and makes no number
    seen_click(&world, &screen, "button", "Útil");
    let card = koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("heading", "Mandar o seu voto?").is_some());
    assert!(!names_with(&card, "Seu voto vai para o serviço de avaliações do GNOME e do KDE").is_empty(), "{}", card.dump());
    // the card is a modal dialog with a name, so that a screen reader says it when the keyboard enters
    let dialog = card.all("dialog").into_iter().find(|node| node.name == "Mandar o seu voto?").unwrap_or_else(|| panic!("{}", card.dump()));
    assert!(dialog.modal, "{}", card.dump());
    seen_click(&world, &card, "button", "Cancelar");
    koema_comp.until(&mut loja, &world.seen, "the card gone", |s| s.find("heading", "Mandar o seu voto?").is_none());
    assert_eq!(votes(&server), 0);
    assert!(!world.runtime_dir.join(STATE_FILE).exists());
    // Votar: the key is asked for with the number, then the vote goes
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Útil");
    koema_comp.until(&mut loja, &world.seen, "Votar within reach", |s| s.find("button", "Votar").is_some_and(|b| b.sensitive));
    let card = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &card, "button", "Votar");
    let page = koema_comp.until(&mut loja, &world.seen, "the vote given", |s| s.says("Você votou nesta avaliação. Obrigado."));
    assert_eq!(votes(&server), 1);
    let up = server.requests().into_iter().find(|r| r.path == "/upvote").unwrap().json();
    let hash = std::fs::read_to_string(world.runtime_dir.join(STATE_FILE)).unwrap();
    assert_eq!((up["review_id"].clone(), up["user_hash"].clone(), up["app_id"].clone()), (json!(1), json!(hash.trim()), json!("cantiga")));
    let keyed = server.requests().into_iter().filter(|r| r.path == "/fetch").nth(1).expect("the fetch that gets the key").json();
    assert_eq!((keyed["limit"].clone(), keyed["user_hash"].clone()), (json!(1), json!(hash.trim())));
    // given once: that review's buttons are gone, the others' stay
    assert_eq!(page.all("button").iter().filter(|b| b.name == "Útil").count(), 2, "{}", page.dump());
    // the second one goes at once (the person was told); a report asks, and Cancelar sends nothing
    seen_click(&world, &page, "button", "Não útil");
    koema_comp.until(&mut loja, &world.seen, "the second vote", |s| votes_given(s) == 2);
    assert_eq!(votes(&server), 2);
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Denunciar");
    let card = koema_comp.until(&mut loja, &world.seen, "the question", |s| s.find("heading", "Denunciar esta avaliação?").is_some());
    assert!(!names_with(&card, "Com duas denúncias o serviço esconde a avaliação de todos.").is_empty(), "{}", card.dump());
    seen_click(&world, &card, "button", "Cancelar");
    koema_comp.until(&mut loja, &world.seen, "the question gone", |s| s.find("heading", "Denunciar esta avaliação?").is_none());
    assert_eq!(votes(&server), 2);
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Denunciar");
    // the card's own button is the last of the name, after the page's
    let confirm = |s: &seen::Screen| s.all("button").into_iter().rfind(|b| b.name == "Denunciar").filter(|b| b.sensitive).is_some();
    let card = koema_comp.until(&mut loja, &world.seen, "Denunciar within reach", |s| s.find("heading", "Denunciar esta avaliação?").is_some() && confirm(s));
    world.seen.click(card.all("button").into_iter().rfind(|b| b.name == "Denunciar").unwrap());
    koema_comp.until(&mut loja, &world.seen, "the report", |s| s.says("Você denunciou esta avaliação. Obrigado."));
    assert_eq!(votes(&server), 3);
    assert_eq!(server.requests().last().unwrap().path, "/report");
}

fn votes_given(screen: &seen::Screen) -> usize {
    screen.nodes().iter().filter(|n| n.name.starts_with("Você votou nesta avaliação")).count()
}

/// The page, down at the reviews, and the card to write one, in each look and narrow, for a person
/// to look at: `KOEMA_PICTURES=<folder> cargo test -p koema-loja --test with_koema_comp -- --ignored pictures_of_the_reviews`.
#[test]
#[ignore = "pictures"]
fn pictures_of_the_reviews() {
    const PAGE_DOWN: u32 = 109;
    let server = Server::start();
    server.set("GET /ratings", ratings());
    server.set("POST /fetch", many(7));
    server.set("POST /submit", Reply::json(json!({"success": true, "review_id": 41})));
    let looks = [("escuro", pictures::DARK, ""), ("claro", pictures::LIGHT, ""), ("contraste", pictures::DARK, pictures::CONTRAST), ("texto-grande", pictures::DARK, pictures::TEXT_BIG)];
    let mut camera = pictures::camera();
    let (mut koema_comp, mut loja, world) = open("foto-avaliacoes", &setup(&server));
    cantiga(&mut koema_comp, &mut loja, &world);
    koema_comp.until(&mut loja, &world.seen, "the reviews", |s| s.says("Titulo 3"));
    for (name, shell, appearance) in looks {
        pictures::look(&mut koema_comp, &mut loja, &world, shell, appearance);
        pictures::shoot(&mut koema_comp, &mut loja, &mut camera, &format!("avaliacoes-topo-{name}"));
        press(&mut koema_comp, &mut loja, PAGE_DOWN, 8);
        pictures::shoot(&mut koema_comp, &mut loja, &mut camera, &format!("avaliacoes-lista-{name}"));
        press(&mut koema_comp, &mut loja, 104, 8);
    }
    pictures::look(&mut koema_comp, &mut loja, &world, pictures::DARK, "");
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Escrever uma avaliação");
    koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("toggle button", "1 estrela").is_some_and(|b| b.focused));
    press(&mut koema_comp, &mut loja, TAB, 3);
    koema_comp.type_key(&mut loja, SPACE);
    press(&mut koema_comp, &mut loja, TAB, 2);
    koema_comp.type_text(&mut loja, "otimo e leve");
    koema_comp.type_key(&mut loja, TAB);
    koema_comp.type_text(&mut loja, "abre rapido e nao trava nunca");
    for (name, shell, appearance) in looks {
        pictures::look(&mut koema_comp, &mut loja, &world, shell, appearance);
        pictures::shoot(&mut koema_comp, &mut loja, &mut camera, &format!("avaliacoes-escrever-{name}"));
    }
    koema_comp.type_key(&mut loja, ESC);
    pictures::look(&mut koema_comp, &mut loja, &world, pictures::DARK, "");
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Denunciar");
    koema_comp.until(&mut loja, &world.seen, "the question", |s| s.find("heading", "Denunciar esta avaliação?").is_some());
    for (name, shell, appearance) in looks {
        pictures::look(&mut koema_comp, &mut loja, &world, shell, appearance);
        pictures::shoot(&mut koema_comp, &mut loja, &mut camera, &format!("avaliacoes-denunciar-{name}"));
    }
    // the stars on the cards of the Início and of a category
    koema_comp.type_key(&mut loja, ESC);
    pictures::look(&mut koema_comp, &mut loja, &world, pictures::DARK, "");
    pictures::section(&mut koema_comp, &mut loja, &world, "Início");
    pictures::shoot(&mut koema_comp, &mut loja, &mut camera, "avaliacoes-cartoes-inicio-escuro");
    pictures::look(&mut koema_comp, &mut loja, &world, pictures::LIGHT, "");
    pictures::section(&mut koema_comp, &mut loja, &world, "Áudio e vídeo");
    pictures::shoot(&mut koema_comp, &mut loja, &mut camera, "avaliacoes-cartoes-categoria-claro");
    drop((koema_comp, loja, world));
    let (mut koema_comp, mut loja, world) = open("foto-avaliacoes-estreita", &setup(&server));
    koema_comp.narrow(&mut loja, 600);
    cantiga(&mut koema_comp, &mut loja, &world);
    koema_comp.until(&mut loja, &world.seen, "the reviews", |s| s.says("Titulo 3"));
    press(&mut koema_comp, &mut loja, PAGE_DOWN, 8);
    pictures::shoot(&mut koema_comp, &mut loja, &mut camera, "avaliacoes-lista-estreita");
    let screen = koema_comp.read(&mut loja, &world.seen);
    seen_click(&world, &screen, "button", "Escrever uma avaliação");
    koema_comp.until(&mut loja, &world.seen, "the card", |s| s.find("heading", "Escrever uma avaliação").is_some());
    pictures::shoot(&mut koema_comp, &mut loja, &mut camera, "avaliacoes-escrever-estreita");
}
