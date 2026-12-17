//! The stars and the reviews of ODRS (`koema_loja::odrs`) in the window.
//!
//! - The stars of the cards and of the head of a page come from the ratings file, read away from
//!   the main loop the first time a page wants a star (the cached one first, and the service asked
//!   for a new one only when it is a day old). A star that comes late is put in its place, with no
//!   page built again. Offline and never fetched: nothing is shown, and nothing says why.
//! - The reviews are asked for when the page of an app opens, once for that page however many
//!   times it is built again, and the asking stops when the page is left (`Loja::show` calls
//!   `keep_reviews_for`). Nothing is sent by that asking but the app, its version, the language and
//!   the distribution (`odrs.rs` has the table).
//! - Writing a review and voting send something of the person: the card says what, in plain words,
//!   before anything leaves, and nothing leaves by typing, by Cancelar or by Esc.
//! - Every text of the service is a stranger's: plain labels, wrapped, cut with "Ler tudo".

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use gettextrs::{gettext, ngettext};
use gtk4::{self as gtk, gio, glib, prelude::*};
use koema_appimage::Client;
use koema_loja::{
    catalog::{self, App, Source},
    odrs::{self, Draft, Odrs, Rating, Ratings, Review, Vote},
    web::Error,
};
use koema_painel::layout;

use crate::{
    loja::{Loja, Route},
    sheet::Choice,
    views::text,
};

/// Fewer ratings than this say the number and no average.
const ENOUGH: u32 = 5;
/// Reviews shown at first and with each "Ver mais".
const PAGE: usize = 5;
/// How long the reviews of a page are kept when it is built again or visited again at once.
const FRESH: Duration = Duration::from_secs(60);
/// A review longer than this is cut, with "Ler tudo".
const LONG_CHARS: usize = 360;
const LONG_LINES: usize = 6;

type Outcome = Option<Rc<Vec<Review>>>;
type Sink = Box<dyn Fn(&Outcome) -> bool>;

/// What a star is put in when the ratings arrive.
enum Fill {
    Stars { ids: Vec<String>, size: i32 },
    Summary { ids: Vec<String> },
}

struct Job {
    serial: u64,
    id: String,
    cancel: gio::Cancellable,
    done: Option<(Instant, Outcome)>,
    sinks: Vec<Sink>,
}

/// What the person typed in the card of a review, kept while the window lives (a failure or an
/// Esc does not take the text away).
#[derive(Clone, Default)]
struct Typed {
    stars: u8,
    title: String,
    text: String,
    name: String,
}

/// What the Loja keeps for the ratings and the reviews.
#[derive(Default)]
pub struct Shared {
    ratings: RefCell<Option<Rc<Ratings>>>,
    asked: Cell<bool>,
    waiting: RefCell<Vec<(glib::WeakRef<gtk::Box>, Fill)>>,
    job: RefCell<Option<Job>>,
    serial: Cell<u64>,
    /// The reviews already voted on in this window, by app and review.
    voted: RefCell<HashSet<(String, u64)>>,
    drafts: RefCell<HashMap<String, Typed>>,
    sending: Cell<bool>,
}

/// What a page of an app tells the reviews about it.
struct Ctx {
    /// The id ODRS knows the app by.
    id: String,
    name: String,
    version: String,
    /// Every id the ratings may have it under.
    ids: Vec<String>,
}

fn odrs() -> Odrs {
    let language = catalog::session_languages().into_iter().next().unwrap_or_default();
    // the tests' build reaches only the address a test names (`KOEMA_LOJA_ODRS_LOCAL`), else a closed port
    #[cfg(feature = "test-server")]
    {
        let base = std::env::var("KOEMA_LOJA_ODRS_LOCAL").unwrap_or_else(|_| "http://127.0.0.1:1".to_owned());
        let host = base.trim_start_matches("http://").to_owned();
        Odrs::new(Client::local([(host.as_str(), base.as_str()); 3]), &language).at(&base)
    }
    #[cfg(not(feature = "test-server"))]
    Odrs::new(Client::new(), &language)
}

/// The cache folder (the ratings file) and the state folder (the number that is this account's for
/// the service): a test points both at its own.
fn cache_dir() -> PathBuf {
    glib::user_cache_dir().join("koema-loja")
}

fn state_dir() -> PathBuf {
    let state = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .unwrap_or_else(|| glib::home_dir().join(".local/state"));
    state.join("koema")
}

fn language() -> String {
    catalog::session_languages().into_iter().next().unwrap_or_else(|| "en".to_owned())
}

/// `4.3` as the language writes it (the mark is the translation's, as in `usage.rs`).
fn decimal(average: f32) -> String {
    let tenths = (average * 10.0).round() as u32;
    gettext("{whole},{tenth}").replace("{whole}", &(tenths / 10).to_string()).replace("{tenth}", &(tenths % 10).to_string())
}

fn count_text(count: u32) -> String {
    ngettext("{} nota", "{} notas", count).replace("{}", &count.to_string())
}

/// What a screen reader says of the stars of an app: "4,3 de 5, 212 notas"; few ratings, only their number.
fn said_rating(rating: &Rating) -> String {
    if rating.count < ENOUGH {
        return count_text(rating.count);
    }
    gettext("{} de 5, {}").replacen("{}", &decimal(rating.average), 1).replacen("{}", &count_text(rating.count), 1)
}

fn star_image(name: &str, size: i32) -> gtk::Image {
    let image = gtk::Image::from_icon_name(name);
    image.set_pixel_size(size);
    image.add_css_class(if name.starts_with("non") { "star-empty" } else { "star" });
    image.update_state(&[gtk::accessible::State::Hidden(true)]);
    image
}

/// Five stars filled as `halves` (0 to 10) says.
fn five_stars(halves: u32, size: i32) -> gtk::Box {
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    row.update_state(&[gtk::accessible::State::Hidden(true)]);
    for n in 1..=5u32 {
        let name = match halves {
            h if h >= 2 * n => "starred-symbolic",
            h if h + 1 == 2 * n => "semi-starred-symbolic",
            _ => "non-starred-symbolic",
        };
        row.append(&star_image(name, size));
    }
    row
}

/// The stars of a rating and its number, one stop for a screen reader: the number's label says it all.
fn rating_view(rating: &Rating, size: i32) -> gtk::Box {
    let view = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    let words = if rating.count < ENOUGH {
        count_text(rating.count)
    } else {
        view.append(&five_stars((rating.average * 2.0).round() as u32, size));
        format!("{} ({})", decimal(rating.average), rating.count)
    };
    let label = gtk::Label::new(Some(&words));
    label.add_css_class("card-description");
    label.update_property(&[gtk::accessible::Property::Label(&said_rating(rating))]);
    view.append(&label);
    view
}

fn rating_of(ratings: &Ratings, ids: &[String]) -> Option<Rating> {
    ids.iter().find_map(|id| ratings.of(id))
}

fn ids_of(app: &App) -> Vec<String> {
    let mut ids = vec![app.id.clone()];
    for source in &app.sources {
        if !ids.contains(&source.id) {
            ids.push(source.id.clone());
        }
    }
    ids
}

/// The version of the app as the person has it (or the catalogue's newest), plain, for the service.
fn version_of(loja: &Loja, chosen: &Source) -> String {
    if !chosen.is_flatpak()
        && let Some(package) = loja.installed_name(&chosen.package)
    {
        // `epoch:version-release`: the version is what is between
        let version = package.version.rsplit_once('-').map_or(package.version.as_str(), |(version, _)| version);
        return version.rsplit_once(':').map_or(version, |(_, version)| version).to_owned();
    }
    chosen.version.clone().unwrap_or_default()
}

/// The words for what went wrong, ours when the service's answer is known.
fn said_error(error: &Error) -> String {
    match error {
        Error::Net(_) => gettext("Não consegui falar com o serviço de avaliações agora. Confira a conexão com a internet."),
        Error::Refused(why) => {
            let why = why.to_lowercase();
            if why.contains("already reviewed") {
                gettext("Você já avaliou este aplicativo.")
            } else if why.contains("already voted") {
                gettext("Você já votou nesta avaliação.")
            } else {
                error.to_string()
            }
        }
        other => other.to_string(),
    }
}

fn date_text(when: i64) -> Option<String> {
    glib::DateTime::from_unix_utc(when).ok().and_then(|date| date.format("%x").ok()).map(|date| date.to_string())
}

impl Loja {
    // the ratings ---------------------------------------------------------------------------

    /// The stars of `app`, for a card (`size` of the stars in pixels): empty and out of sight until
    /// the ratings are known and say something of the app.
    pub(crate) fn stars_slot(self: &Rc<Self>, app: &App, size: i32) -> gtk::Box {
        let slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        slot.set_visible(false);
        self.fill_or_wait(&slot, Fill::Stars { ids: ids_of(app), size });
        slot
    }

    fn fill_or_wait(self: &Rc<Self>, slot: &gtk::Box, fill: Fill) {
        let ratings = self.odrs.ratings.borrow().clone();
        match ratings {
            Some(ratings) => self.put(slot, &ratings, &fill),
            None => {
                self.ensure_ratings();
                let mut waiting = self.odrs.waiting.borrow_mut();
                waiting.retain(|(slot, _)| slot.upgrade().is_some());
                waiting.push((slot.downgrade(), fill));
            }
        }
    }

    fn put(&self, slot: &gtk::Box, ratings: &Ratings, fill: &Fill) {
        match fill {
            Fill::Stars { ids, size } => {
                if let Some(rating) = rating_of(ratings, ids) {
                    slot.append(&rating_view(&rating, *size));
                    slot.set_visible(true);
                }
            }
            Fill::Summary { ids } => {
                if let Some(rating) = rating_of(ratings, ids) {
                    slot.append(&summary(&rating));
                    slot.set_visible(true);
                }
            }
        }
    }

    /// Reads the ratings file, once for the window and away from the main loop: the cached one,
    /// then the service's if the cached one is a day old.
    pub(crate) fn ensure_ratings(self: &Rc<Self>) {
        if self.odrs.asked.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let cache = cache_dir();
            let from = cache.clone();
            if let Ok(Some(ratings)) = gio::spawn_blocking(move || Ratings::cached(&from)).await
                && let Some(loja) = weak.upgrade()
            {
                loja.have_ratings(ratings);
            }
            let to = cache.clone();
            let fetched = gio::spawn_blocking(move || Ratings::refresh(&odrs(), &to, &gio::Cancellable::new())).await;
            if matches!(fetched, Ok(Ok(true))) {
                let now = gio::spawn_blocking(move || Ratings::cached(&cache)).await;
                if let (Ok(Some(ratings)), Some(loja)) = (now, weak.upgrade()) {
                    loja.have_ratings(ratings);
                }
            }
        });
    }

    fn have_ratings(&self, ratings: Ratings) {
        let ratings = Rc::new(ratings);
        *self.odrs.ratings.borrow_mut() = Some(ratings.clone());
        for (slot, fill) in self.odrs.waiting.take() {
            if let Some(slot) = slot.upgrade() {
                self.put(&slot, &ratings, &fill);
            }
        }
    }

    // the reviews asked for ----------------------------------------------------------------

    /// Called when a page is shown: the reviews being asked for stop unless it is the page of the same app.
    pub(crate) fn keep_reviews_for(&self, route: &Route) {
        let mut job = self.odrs.job.borrow_mut();
        if job.as_ref().is_some_and(|job| !matches!(route, Route::App(id) if *id == job.id))
            && let Some(job) = job.take()
        {
            job.cancel.cancel();
        }
    }

    /// `sink` gets the reviews of the app when they are known (at once, if they already are and are
    /// young). Nothing is asked twice for a page that is built again.
    fn reviews_for(self: &Rc<Self>, ctx: &Ctx, sink: impl Fn(&Outcome) -> bool + 'static) {
        let mut sink: Option<Sink> = Some(Box::new(sink));
        let young = {
            let mut job = self.odrs.job.borrow_mut();
            match job.as_mut().filter(|job| job.id == ctx.id && !job.cancel.is_cancelled()) {
                Some(job) if job.done.is_none() => {
                    job.sinks.extend(sink.take());
                    return;
                }
                Some(Job { done: Some((at, Some(outcome))), .. }) if at.elapsed() < FRESH => Some(outcome.clone()),
                _ => None,
            }
        };
        let Some(sink) = sink else { return };
        if let Some(outcome) = young {
            sink(&Some(outcome));
            return;
        }
        let serial = self.odrs.serial.get() + 1;
        self.odrs.serial.set(serial);
        let cancel = gio::Cancellable::new();
        if let Some(old) = self.odrs.job.borrow_mut().replace(Job { serial, id: ctx.id.clone(), cancel: cancel.clone(), done: None, sinks: vec![sink] }) {
            old.cancel.cancel();
        }
        let (id, version, weak) = (ctx.id.clone(), ctx.version.clone(), Rc::downgrade(self));
        glib::spawn_future_local(async move {
            let asked = cancel.clone();
            let said = gio::spawn_blocking(move || odrs().reviews(&id, &version, &asked)).await;
            if cancel.is_cancelled() {
                return;
            }
            let Some(loja) = weak.upgrade() else { return };
            let outcome: Outcome = said.ok().and_then(|said| said.ok()).map(Rc::new);
            let sinks = match loja.odrs.job.borrow_mut().as_mut().filter(|job| job.serial == serial) {
                Some(job) => {
                    job.done = Some((Instant::now(), outcome.clone()));
                    std::mem::take(&mut job.sinks)
                }
                None => return,
            };
            for sink in sinks {
                sink(&outcome);
            }
        });
    }

    // the section of the page ---------------------------------------------------------------

    /// "Avaliações": the numbers, the reviews, and the way to write one.
    pub(crate) fn reviews_section(self: &Rc<Self>, app: &App, chosen: &Source) -> gtk::Widget {
        let ctx = Rc::new(Ctx { id: app.id.clone(), name: app.name.clone(), version: version_of(self, chosen), ids: ids_of(app) });
        let section = gtk::Box::new(gtk::Orientation::Vertical, 12);
        section.add_css_class(layout::SECTION);
        section.set_accessible_role(gtk::AccessibleRole::Group);
        section.update_property(&[gtk::accessible::Property::Label(&gettext("Avaliações"))]);
        section.append(&text(&gettext("Avaliações"), &["section-title"]));

        let numbers = gtk::Box::new(gtk::Orientation::Vertical, 0);
        numbers.set_visible(false);
        self.fill_or_wait(&numbers, Fill::Summary { ids: ctx.ids.clone() });
        section.append(&numbers);

        if self.is_installed(app) {
            section.append(&self.write_row(&ctx));
        }

        let list = gtk::Box::new(gtk::Orientation::Vertical, 12);
        list.append(&text(&gettext("Procurando as avaliações…"), &["card-description"]));
        section.append(&list);
        let (weak, here) = (Rc::downgrade(self), ctx.clone());
        let list = list.downgrade();
        self.reviews_for(&ctx, move |outcome| {
            let (Some(loja), Some(list)) = (weak.upgrade(), list.upgrade()) else { return false };
            loja.fill_reviews(&list, &here, outcome);
            true
        });
        section.upcast()
    }

    fn fill_reviews(self: &Rc<Self>, holder: &gtk::Box, ctx: &Rc<Ctx>, outcome: &Outcome) {
        while let Some(child) = holder.first_child() {
            holder.remove(&child);
        }
        let reviews = match outcome {
            None => {
                holder.append(&text(&gettext("Não consegui trazer as avaliações agora. Confira a conexão com a internet."), &["card-description"]));
                return;
            }
            Some(reviews) if reviews.is_empty() => {
                holder.append(&text(&gettext("Ainda não há avaliações deste aplicativo."), &["card-description"]));
                return;
            }
            Some(reviews) => reviews.clone(),
        };
        let items = gtk::Box::new(gtk::Orientation::Vertical, 12);
        holder.append(&items);
        let more = gtk::Button::with_label(&gettext("Ver mais"));
        more.set_halign(gtk::Align::Start);
        more.add_css_class("flat");
        holder.append(&more);
        let shown = Rc::new(Cell::new(0usize));
        let add = {
            let (loja, items, more, shown, ctx) = (Rc::downgrade(self), items.downgrade(), more.downgrade(), shown.clone(), ctx.clone());
            move || {
                let (Some(loja), Some(items), Some(more)) = (loja.upgrade(), items.upgrade(), more.upgrade()) else { return };
                let from = shown.get();
                let to = (from + PAGE).min(reviews.len());
                let mut first = None;
                for review in &reviews[from..to] {
                    let item = loja.review_item(&ctx, review);
                    items.append(&item);
                    first.get_or_insert(item);
                }
                shown.set(to);
                if to == reviews.len() {
                    // the keyboard goes to the first of the new ones, not nowhere
                    let had_focus = more.has_focus();
                    more.set_visible(false);
                    if let (true, Some(first)) = (had_focus, first) {
                        first.grab_focus();
                    }
                }
            }
        };
        add();
        let add = Rc::new(add);
        more.connect_clicked(move |_| add());
    }

    /// One review: stars and title, its text (cut when long), who wrote it and when, and the votes.
    fn review_item(self: &Rc<Self>, ctx: &Rc<Ctx>, review: &Review) -> gtk::Box {
        let item = gtk::Box::new(gtk::Orientation::Vertical, 6);
        item.add_css_class("review");
        item.set_focusable(true);
        item.set_accessible_role(gtk::AccessibleRole::Group);
        let title = if review.summary.is_empty() { gettext("Sem título") } else { review.summary.clone() };
        item.update_property(&[gtk::accessible::Property::Label(&title)]);

        let head = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let stars = five_stars(u32::from(review.stars) * 2, 14);
        let words = gettext("{} de 5 estrelas").replace("{}", &review.stars.to_string());
        stars.update_state(&[gtk::accessible::State::Hidden(false)]);
        stars.set_accessible_role(gtk::AccessibleRole::Img);
        stars.update_property(&[gtk::accessible::Property::Label(&words)]);
        stars.set_valign(gtk::Align::Center);
        head.append(&stars);
        head.append(&text(&title, &["card-name"]));
        item.append(&head);

        if !review.text.is_empty() {
            let body = text(&review.text, &["description-text"]);
            let long = review.text.chars().count() > LONG_CHARS || review.text.lines().count() > LONG_LINES;
            if long {
                body.set_lines(LONG_LINES as i32);
                body.set_ellipsize(gtk::pango::EllipsizeMode::End);
            }
            item.append(&body);
            if long {
                let all = gtk::Button::with_label(&gettext("Ler tudo"));
                all.set_halign(gtk::Align::Start);
                all.add_css_class("flat");
                let body = body.downgrade();
                all.connect_clicked(move |button| {
                    if let Some(body) = body.upgrade() {
                        // the whole text, and the button goes: it said what it does once
                        body.set_lines(-1);
                        body.set_ellipsize(gtk::pango::EllipsizeMode::None);
                        button.set_visible(false);
                        body.set_focusable(true);
                        body.grab_focus();
                    }
                });
                item.append(&all);
            }
        }

        let mut meta = vec![review.author.clone().unwrap_or_else(|| gettext("Anônimo"))];
        meta.extend(review.when.and_then(date_text));
        if !review.version.is_empty() {
            meta.push(gettext("versão {}").replace("{}", &review.version));
        }
        if !review.distro.is_empty() {
            meta.push(gettext("usando {}").replace("{}", &review.distro));
        }
        item.append(&text(&meta.join(" · "), &["card-description"]));
        item.append(&self.vote_row(ctx, review, &title));
        item
    }

    // the votes -----------------------------------------------------------------------------

    fn vote_row(self: &Rc<Self>, ctx: &Rc<Ctx>, review: &Review, title: &str) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        if review.useful > 0 {
            let said = ngettext("{} pessoa achou útil", "{} pessoas acharam útil", review.useful).replace("{}", &review.useful.to_string());
            row.append(&crate::views::tag(&said, &["card-description"]));
        }
        let said = gtk::Label::new(None);
        said.add_css_class("card-description");
        said.set_visible(false);
        said.set_focusable(true);
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        buttons.set_hexpand(true);
        buttons.set_halign(gtk::Align::End);
        for (label, vote) in [(gettext("Útil"), Vote::Useful), (gettext("Não útil"), Vote::NotUseful), (gettext("Denunciar"), Vote::Report)] {
            let button = gtk::Button::with_label(&label);
            button.add_css_class("flat");
            button.update_property(&[gtk::accessible::Property::Label(&label), gtk::accessible::Property::Description(title)]);
            let (weak, ctx, id, row_weak, buttons_weak, said_weak) =
                (Rc::downgrade(self), ctx.clone(), review.id, row.downgrade(), buttons.downgrade(), said.downgrade());
            button.connect_clicked(move |_| {
                if let (Some(loja), Some(row), Some(buttons), Some(said)) = (weak.upgrade(), row_weak.upgrade(), buttons_weak.upgrade(), said_weak.upgrade()) {
                    loja.ask_vote(&ctx, id, vote, Rc::new((row, buttons, said)));
                }
            });
            buttons.append(&button);
        }
        row.append(&buttons);
        row.append(&said);
        if self.odrs.voted.borrow().contains(&(ctx.id.clone(), review.id)) || review.voted {
            Self::voted_row(&buttons, &said, &gettext("Você já votou nesta avaliação."), false);
        }
        row
    }

    /// The buttons go and a line says so: a vote is given once.
    fn voted_row(buttons: &gtk::Box, said: &gtk::Label, words: &str, focus: bool) {
        buttons.set_visible(false);
        said.set_label(words);
        said.set_visible(true);
        if focus {
            said.grab_focus();
        }
    }

    /// Whether the number that is this account's for the service exists yet: until it does, a
    /// vote is the first thing that goes, and the card says what goes.
    fn first_to_send() -> bool {
        !state_dir().join("odrs-user").exists()
    }

    /// Useful and not useful go at once (after the first, which says what goes); a report asks first.
    fn ask_vote(self: &Rc<Self>, ctx: &Rc<Ctx>, review: u64, vote: Vote, parts: Rc<(gtk::Box, gtk::Box, gtk::Label)>) {
        let (first, report) = (Self::first_to_send(), vote == Vote::Report);
        if !first && !report {
            return self.send_vote(ctx, review, vote, parts);
        }
        let body = gtk::Box::new(gtk::Orientation::Vertical, 8);
        if report {
            body.append(&text(&gettext("Denunciar serve para o que é ofensivo, enganoso ou propaganda. Com duas denúncias o serviço esconde a avaliação de todos."), &["description-text"]));
        }
        body.append(&text(&gettext("Seu voto vai para o serviço de avaliações do GNOME e do KDE: qual avaliação, de qual aplicativo, o seu voto e um número sorteado que identifica esta conta neste computador. O serviço também vê o endereço de internet deste computador."), &["description-text"]));
        let weak = Rc::downgrade(self);
        let ctx = ctx.clone();
        let (title, yes) = if report { (gettext("Denunciar esta avaliação?"), gettext("Denunciar")) } else { (gettext("Mandar o seu voto?"), gettext("Votar")) };
        let choices = vec![
            Choice::yes(&yes, move || {
                if let Some(loja) = weak.upgrade() {
                    loja.send_vote(&ctx, review, vote, parts.clone());
                }
            }),
            Choice::new(&gettext("Cancelar"), || {}),
        ];
        if let Some(card) = self.open_card(&title, &body, choices) {
            card.ready();
        }
    }

    fn send_vote(self: &Rc<Self>, ctx: &Rc<Ctx>, review: u64, vote: Vote, parts: Rc<(gtk::Box, gtk::Box, gtk::Label)>) {
        let (weak, ctx) = (Rc::downgrade(self), ctx.clone());
        parts.1.set_sensitive(false);
        glib::spawn_future_local(async move {
            let (id, version) = (ctx.id.clone(), ctx.version.clone());
            let said = gio::spawn_blocking(move || odrs().vote(&id, &version, review, vote, &state_dir(), &gio::Cancellable::new())).await;
            let Some(loja) = weak.upgrade() else { return };
            let (_, buttons, said_label) = &*parts;
            buttons.set_sensitive(true);
            let result = said.unwrap_or(Err(Error::BadAnswer));
            let already = matches!(&result, Err(Error::Refused(why)) if why.to_lowercase().contains("already voted"));
            if result.is_ok() || already {
                loja.odrs.voted.borrow_mut().insert((ctx.id.clone(), review));
                let words = match (already, vote) {
                    (true, _) => gettext("Você já votou nesta avaliação."),
                    (_, Vote::Report) => gettext("Você denunciou esta avaliação. Obrigado."),
                    _ => gettext("Você votou nesta avaliação. Obrigado."),
                };
                Self::voted_row(buttons, said_label, &words, true);
            } else if let Err(error) = result {
                said_label.set_label(&said_error(&error));
                said_label.set_visible(true);
            }
        });
    }

    // writing one ---------------------------------------------------------------------------

    /// The button "Escrever uma avaliação" and the line that says how it went.
    fn write_row(self: &Rc<Self>, ctx: &Rc<Ctx>) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let button = gtk::Button::with_label(&gettext("Escrever uma avaliação"));
        button.set_halign(gtk::Align::Start);
        let said = text("", &["card-description"]);
        said.set_visible(false);
        said.set_focusable(true);
        let (weak, ctx, said_weak) = (Rc::downgrade(self), ctx.clone(), said.downgrade());
        button.connect_clicked(move |button| {
            if let (Some(loja), Some(said)) = (weak.upgrade(), said_weak.upgrade()) {
                loja.write_card(&ctx, button, &said);
            }
        });
        row.append(&button);
        row.append(&said);
        row
    }

    fn write_card(self: &Rc<Self>, ctx: &Rc<Ctx>, button: &gtk::Button, said: &gtk::Label) {
        if self.odrs.sending.get() {
            return;
        }
        let typed = self.odrs.drafts.borrow().get(&ctx.id).cloned().unwrap_or_default();
        let body = gtk::Box::new(gtk::Orientation::Vertical, 10);

        // what goes, before it goes
        body.append(&text(&gettext("O que vai para o serviço de avaliações do GNOME e do KDE quando você tocar em Enviar:"), &["card-name"]));
        let sent = gtk::Box::new(gtk::Orientation::Vertical, 4);
        for line in [
            gettext("As estrelas, o título, o texto e o nome que você digitar (sem nome, vai «Anônimo»)."),
            two(&gettext("O aplicativo {} e a versão {}."), &ctx.name, &if ctx.version.is_empty() { gettext("desconhecida") } else { ctx.version.clone() }),
            gettext("O idioma do seu sistema ({}) e que este computador usa o KoemaOS.").replace("{}", &language()),
            gettext("Um número sorteado que identifica esta conta neste computador para o serviço. Ele não diz quem você é, mas liga entre si todas as avaliações que você escrever."),
            gettext("O serviço também vê o endereço de internet deste computador."),
            gettext("A avaliação fica pública. A Loja não consegue apagá-la nem tirá-la de quem já a leu."),
        ] {
            sent.append(&text(&format!("• {line}"), &["card-description"]));
        }
        body.append(&sent);

        // the stars
        let chosen = Rc::new(Cell::new(0u8));
        let ready: Rc<RefCell<Option<Rc<crate::sheet::Card>>>> = Rc::default();
        let title = gtk::Entry::builder().max_length(odrs::MAX_SUMMARY as i32).placeholder_text(gettext("Em poucas palavras")).build();
        let name = gtk::Entry::builder().max_length(odrs::MAX_NAME as i32).placeholder_text(gettext("Anônimo")).build();
        let review = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).accepts_tab(false).top_margin(6).bottom_margin(6).left_margin(8).right_margin(8).build();
        let counter = text("", &["card-description"]);
        let check = {
            let (chosen, ready, title, review, counter) = (chosen.clone(), ready.clone(), title.downgrade(), review.downgrade(), counter.downgrade());
            Rc::new(move || {
                let (Some(title), Some(review), Some(counter)) = (title.upgrade(), review.upgrade(), counter.upgrade()) else { return };
                let (summary, body) = (title.text().trim().chars().count(), buffer_text(&review).trim().chars().count());
                counter.set_label(&gettext("{} de {} letras").replacen("{}", &body.to_string(), 1).replacen("{}", &odrs::MAX_DESCRIPTION.to_string(), 1));
                let ok = (1..=5).contains(&chosen.get()) && (2..=odrs::MAX_SUMMARY).contains(&summary) && (2..=odrs::MAX_DESCRIPTION).contains(&body);
                if let Some(card) = &*ready.borrow() {
                    card.allow(ok);
                }
            })
        };
        let stars = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        stars.set_accessible_role(gtk::AccessibleRole::Group);
        stars.update_property(&[gtk::accessible::Property::Label(&gettext("Sua nota"))]);
        let mut buttons: Vec<gtk::ToggleButton> = Vec::new();
        for n in 1..=5u8 {
            let button = gtk::ToggleButton::new();
            button.add_css_class("flat");
            button.set_child(Some(&star_image("non-starred-symbolic", 24)));
            let words = ngettext("{} estrela", "{} estrelas", u32::from(n)).replace("{}", &n.to_string());
            button.update_property(&[gtk::accessible::Property::Label(&words)]);
            if let Some(first) = buttons.first() {
                button.set_group(Some(first));
            }
            buttons.push(button);
        }
        let all = buttons;
        for (n, button) in all.iter().enumerate() {
            // weak: a star that held the others would keep the five of them after the card is gone
            let others: Vec<_> = all.iter().map(|other| other.downgrade()).collect();
            let (chosen, check) = (chosen.clone(), check.clone());
            button.connect_toggled(move |button| {
                if !button.is_active() {
                    return;
                }
                chosen.set(n as u8 + 1);
                for (m, other) in others.iter().filter_map(|other| other.upgrade()).enumerate() {
                    other.set_child(Some(&star_image(if m <= n { "starred-symbolic" } else { "non-starred-symbolic" }, 24)));
                }
                check();
            });
            stars.append(button);
        }
        body.append(&stars);

        body.append(&field(&gettext("Título"), &title));
        title.update_property(&[gtk::accessible::Property::Label(&gettext("Título da avaliação"))]);
        review.update_property(&[gtk::accessible::Property::Label(&gettext("Texto da avaliação"))]);
        let scroll = gtk::ScrolledWindow::builder().min_content_height(90).hscrollbar_policy(gtk::PolicyType::Never).child(&review).build();
        scroll.add_css_class("review-box");
        let field_text = gtk::Box::new(gtk::Orientation::Vertical, 4);
        field_text.append(&text(&gettext("Sua avaliação"), &["card-name"]));
        field_text.append(&scroll);
        field_text.append(&counter);
        body.append(&field_text);
        body.append(&field(&gettext("Seu nome (se quiser)"), &name));
        name.update_property(&[gtk::accessible::Property::Label(&gettext("Seu nome")), gtk::accessible::Property::Description(&gettext("Deixe em branco para aparecer como Anônimo"))]);

        // the card holds what was typed before, if the last try did not go
        chosen.set(0);
        title.set_text(&typed.title);
        name.set_text(&typed.name);
        review.buffer().set_text(&typed.text);
        if (1..=5).contains(&typed.stars) {
            all[typed.stars as usize - 1].set_active(true);
        }
        {
            let check = check.clone();
            title.connect_changed({
                let check = check.clone();
                move |_| check()
            });
            review.buffer().connect_changed(move |_| check());
        }

        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height((self.window.height() - 240).max(200))
            .child(&body)
            .build();
        let wrapper = gtk::Box::new(gtk::Orientation::Vertical, 0);
        wrapper.append(&scrolled);

        let read = {
            let (chosen, title, name, review) = (chosen.clone(), title.clone(), name.clone(), review.clone());
            Rc::new(move || {
                Typed { stars: chosen.get(), title: title.text().trim().to_owned(), text: buffer_text(&review).trim().to_owned(), name: name.text().trim().to_owned() }
            })
        };
        let (weak, ctx_send, ctx_keep, button, said, read_send, read_keep) =
            (Rc::downgrade(self), ctx.clone(), ctx.clone(), button.downgrade(), said.downgrade(), read.clone(), read.clone());
        let weak_keep = Rc::downgrade(self);
        let choices = vec![
            Choice::yes(&gettext("Enviar"), move || {
                if let (Some(loja), Some(button), Some(said)) = (weak.upgrade(), button.upgrade(), said.upgrade()) {
                    loja.send_review(&ctx_send, read_send(), &button, &said);
                }
            }),
            Choice::new(&gettext("Cancelar"), move || {
                // nothing is sent; what was typed stays for the next time in this window
                if let Some(loja) = weak_keep.upgrade() {
                    let typed = read_keep();
                    if typed.stars > 0 || !typed.title.is_empty() || !typed.text.is_empty() || !typed.name.is_empty() {
                        loja.odrs.drafts.borrow_mut().insert(ctx_keep.id.clone(), typed);
                    }
                }
            }),
        ];
        let Some(card) = self.open_card(&gettext("Escrever uma avaliação"), &wrapper, choices) else { return };
        *ready.borrow_mut() = Some(card);
        check();
        if let Some(first) = all.first() {
            first.grab_focus();
        }
    }

    fn send_review(self: &Rc<Self>, ctx: &Rc<Ctx>, typed: Typed, button: &gtk::Button, said: &gtk::Label) {
        self.odrs.drafts.borrow_mut().insert(ctx.id.clone(), typed.clone());
        self.odrs.sending.set(true);
        button.set_sensitive(false);
        said.set_label(&gettext("Enviando a sua avaliação…"));
        said.set_visible(true);
        let (weak, ctx, button, said) = (Rc::downgrade(self), ctx.clone(), button.downgrade(), said.downgrade());
        let draft = Draft { stars: typed.stars, summary: typed.title, text: typed.text, name: typed.name };
        glib::spawn_future_local(async move {
            let (id, version) = (ctx.id.clone(), ctx.version.clone());
            let result = gio::spawn_blocking(move || odrs().submit(&id, &version, &draft, &state_dir(), &gio::Cancellable::new())).await;
            let Some(loja) = weak.upgrade() else { return };
            loja.odrs.sending.set(false);
            let result = result.unwrap_or(Err(Error::BadAnswer));
            let words = match &result {
                Ok(_) => {
                    loja.odrs.drafts.borrow_mut().remove(&ctx.id);
                    // the list of the page is asked again the next time it opens
                    if let Some(job) = loja.odrs.job.borrow_mut().take() {
                        job.cancel.cancel();
                    }
                    gettext("Obrigado! A sua avaliação foi enviada.")
                }
                Err(error) => gettext("Não foi enviada. {} O que você escreveu continua guardado: toque em Escrever uma avaliação para tentar de novo.").replace("{}", &said_error(error)),
            };
            if let Some(button) = button.upgrade() {
                button.set_sensitive(true);
            }
            if let Some(said) = said.upgrade() {
                said.set_label(&words);
                said.grab_focus();
            }
        });
    }
}

/// `template` with its two `{}` filled in one pass, so that a `{}` in a name is not taken for the second.
fn two(template: &str, first: &str, second: &str) -> String {
    match template.split_once("{}").and_then(|(before, rest)| rest.split_once("{}").map(|(middle, after)| (before, middle, after))) {
        Some((before, middle, after)) => format!("{before}{first}{middle}{second}{after}"),
        None => template.to_owned(),
    }
}

fn buffer_text(view: &gtk::TextView) -> String {
    let buffer = view.buffer();
    buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string()
}

/// A field with its name above it.
fn field(name: &str, entry: &gtk::Entry) -> gtk::Box {
    let field = gtk::Box::new(gtk::Orientation::Vertical, 4);
    field.append(&text(name, &["card-name"]));
    field.append(entry);
    field
}

/// The number of the app: the average with its stars, and how many gave each.
fn summary(rating: &Rating) -> gtk::Box {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
    if rating.count < ENOUGH {
        let said = ngettext("Só {} nota até agora: ainda é pouco para uma média.", "Só {} notas até agora: ainda é pouco para uma média.", rating.count);
        column.append(&text(&said.replace("{}", &rating.count.to_string()), &["card-description"]));
        return column;
    }
    let top = rating_view(rating, 20);
    top.add_css_class("rating-top");
    column.append(&top);
    let bars = gtk::Box::new(gtk::Orientation::Vertical, 4);
    for n in (1..=5usize).rev() {
        let count = rating.stars[n - 1];
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let label = gtk::Label::new(Some(&n.to_string()));
        label.set_width_chars(1);
        label.update_state(&[gtk::accessible::State::Hidden(true)]);
        line.append(&label);
        let bar = gtk::LevelBar::for_interval(0.0, f64::from(rating.count));
        bar.set_value(f64::from(count));
        bar.set_hexpand(true);
        bar.set_valign(gtk::Align::Center);
        bar.set_size_request(120, -1);
        let words = gettext("{} de 5 estrelas: {}").replacen("{}", &n.to_string(), 1).replacen("{}", &count_text(count), 1);
        bar.update_property(&[gtk::accessible::Property::Label(&words)]);
        line.append(&bar);
        let number = gtk::Label::new(Some(&count.to_string()));
        number.add_css_class("card-description");
        number.set_width_chars(5);
        number.set_xalign(1.0);
        number.update_state(&[gtk::accessible::State::Hidden(true)]);
        line.append(&number);
        bars.append(&line);
    }
    bars.set_size_request(260, -1);
    bars.set_halign(gtk::Align::Start);
    column.append(&bars);
    column
}
