//! The Fila: the Loja's requests in order, one at a time (one that waits for the system's updates
//! lets the others go on, and takes its turn again when they are done). A task is a title, an icon, a Fonte,
//! progress, a way to cancel and an end; what runs it is a future that gets a [`Handle`] to say
//! how far it is and to ask the person something. Repositories, Flatpak, AppImage and the AUR put
//! their work here. The queue belongs to the application, not to a window: it goes on with the
//! window closed, and nothing of it is written anywhere (closing the session in the middle leaves
//! to PackageKit to finish what it already started).

use std::{
    cell::{Cell, RefCell},
    future::Future,
    path::PathBuf,
    pin::Pin,
    rc::Rc,
    task::Waker,
};

/// How a task ended, in words for a person who never used Linux.
pub enum End {
    Done(String),
    /// What happened, and what to do now (empty when `what` says it already).
    Failed { what: String, todo: String },
    Cancelled,
}

/// What a task asks the person: the text, what goes, and the label of the yes (the no is
/// "Cancelar").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub text: String,
    pub goes: Vec<String>,
    pub yes: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// In line, behind another.
    Waiting,
    /// The request would update the system; it goes on when the updates are done. How many.
    WaitingForUpdates(usize),
    Asking(Ask),
    Running {
        percentage: Option<u32>,
        /// What it is doing now, in words.
        note: Option<String>,
        can_cancel: bool,
    },
    Done(String),
    Failed { what: String, todo: String },
    Cancelled,
}

impl State {
    /// Whether the task still has something to do.
    pub fn active(&self) -> bool {
        !matches!(self, State::Done(_) | State::Failed { .. } | State::Cancelled)
    }
}

/// The icon of a task: the file of the catalogue or the name of a themed icon.
#[derive(Debug, Clone, Default)]
pub struct Icon {
    pub file: Option<PathBuf>,
    pub name: Option<String>,
}

/// Where the work comes from, which the account's Controle parental judges again when the task's
/// turn comes (not only on the button).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// The repositories: PackageKit.
    Repository,
    /// Flathub's apps, installed system-wide by Flatpak.
    Flatpak,
    /// AppImage and the AUR: what an account with control never has.
    Outside,
}

pub type Run = Box<dyn FnOnce(Handle) -> Pin<Box<dyn Future<Output = End>>>>;

pub struct Spec {
    pub title: String,
    pub icon: Icon,
    /// The Fonte, in words: "Repositórios", later "Flatpak".
    pub source: String,
    /// What the pages find the task by (the package's name): one task per key is active at a time.
    pub key: String,
    /// What it does to `key`.
    pub removing: bool,
    pub from: Origin,
    pub run: Run,
}

pub struct Task {
    pub id: u64,
    pub title: String,
    pub icon: Icon,
    pub source: String,
    pub key: String,
    pub removing: bool,
    pub from: Origin,
    /// More about what it does, said by the task once it knows.
    detail: RefCell<String>,
    /// The last lines of what the work printed (the AUR's build), for a folded part of the line.
    log: RefCell<String>,
    state: RefCell<State>,
    run: RefCell<Option<Run>>,
    cancelled: Cell<bool>,
    /// What "Cancelar" does while PackageKit runs it.
    on_cancel: RefCell<Option<Rc<dyn Fn()>>>,
    waker: RefCell<Option<Waker>>,
    /// Something outside happened that a waiting task wants to know (PackageKit's lists changed).
    nudged: Cell<bool>,
    answer: Cell<Option<bool>>,
    /// The words of the one tick a question may carry (never ticked beforehand), and its state.
    tick: RefCell<Option<String>>,
    ticked: Cell<bool>,
    queue: std::rc::Weak<Inner>,
}

impl Task {
    pub fn state(&self) -> State {
        self.state.borrow().clone()
    }

    pub fn detail(&self) -> String {
        self.detail.borrow().clone()
    }

    pub fn log(&self) -> String {
        self.log.borrow().clone()
    }

    fn set(&self, state: State) {
        if *self.state.borrow() != state {
            *self.state.borrow_mut() = state;
            if let Some(queue) = self.queue.upgrade() {
                Queue(queue).changed();
            }
        }
    }

    fn wake(&self) {
        if let Some(waker) = self.waker.borrow_mut().take() {
            waker.wake();
        }
    }

    /// The words of the tick of the question asked now, when it has one.
    pub fn tick_label(&self) -> Option<String> {
        self.tick.borrow().clone()
    }

    pub fn ticked(&self) -> bool {
        self.ticked.get()
    }

    pub fn set_ticked(&self, on: bool) {
        self.ticked.set(on);
    }

    /// The person's answer to a question.
    pub fn answer(&self, yes: bool) {
        self.answer.set(Some(yes));
        self.wake();
    }

    /// "Cancelar": a task still in line just leaves; one that waits or asks stops waiting; one
    /// that runs asks PackageKit to stop and ends when it says it has.
    pub fn cancel(self: &Rc<Self>) {
        let state = self.state();
        if !state.active() || self.cancelled.replace(true) {
            return;
        }
        match state {
            // still in line: it just leaves; one already started notices the flag
            State::Waiting if self.run.borrow_mut().take().is_some() => {
                self.set(State::Cancelled);
                if let Some(queue) = self.queue.upgrade() {
                    Queue(queue).ended(self);
                }
            }
            State::Waiting => {}
            State::Running { .. } => match self.on_cancel.borrow().clone() {
                Some(cancel) => cancel(),
                None => self.cancelled.set(false),
            },
            _ => self.wake(),
        }
    }

    /// Whether "Cancelar" does something now.
    pub fn can_cancel(&self) -> bool {
        match self.state() {
            State::Running { can_cancel, .. } => can_cancel && !self.cancelled.get(),
            State::Waiting | State::WaitingForUpdates(_) | State::Asking(_) => true,
            _ => false,
        }
    }
}

/// What the task's future holds: how to say how far it is, and to wait for the person or the world.
#[derive(Clone)]
pub struct Handle(Rc<Task>);

impl Handle {
    pub fn running(&self, percentage: Option<u32>, note: Option<String>, can_cancel: bool) {
        self.0.set(State::Running { percentage, note, can_cancel });
    }

    /// Waits for the updates, outside the line: the requests behind go on.
    pub fn waiting_for_updates(&self, count: usize) {
        self.0.set(State::WaitingForUpdates(count));
        if let Some(queue) = self.0.queue.upgrade() {
            Queue(queue).leave(self.0.id);
        }
    }

    pub fn detail(&self, text: String) {
        *self.0.detail.borrow_mut() = text;
        if let Some(queue) = self.0.queue.upgrade() {
            Queue(queue).changed();
        }
    }

    /// The last lines of what the work printed.
    pub fn log(&self, text: String) {
        if *self.0.log.borrow() != text {
            *self.0.log.borrow_mut() = text;
            if let Some(queue) = self.0.queue.upgrade() {
                Queue(queue).changed();
            }
        }
    }

    /// What "Cancelar" does while the work runs.
    pub fn on_cancel(&self, cancel: impl Fn() + 'static) {
        *self.0.on_cancel.borrow_mut() = Some(Rc::new(cancel));
    }

    pub fn cancelled(&self) -> bool {
        self.0.cancelled.get()
    }

    /// The world changed in a way a waiting task wants to look at again.
    pub fn nudge(&self) {
        self.0.nudged.set(true);
        self.0.wake();
    }

    /// Waits for the nudge and for its turn in the line (true), or for "Cancelar" (false). A nudge
    /// that came before the waiting counts: what changed meanwhile is looked at again.
    pub async fn nudged(&self) -> bool {
        std::future::poll_fn(|context| {
            if self.0.cancelled.get() {
                return std::task::Poll::Ready(false);
            }
            if let Some(queue) = self.0.queue.upgrade().filter(|queue| self.0.nudged.get() && queue.running.get().is_none()) {
                self.0.nudged.set(false);
                queue.running.set(Some(self.0.id));
                return std::task::Poll::Ready(true);
            }
            *self.0.waker.borrow_mut() = Some(context.waker().clone());
            std::task::Poll::Pending
        })
        .await
    }

    /// Asks with one tick that starts unticked: `Some(ticked)` for a yes, `None` for "Cancelar".
    pub async fn ask_with_tick(&self, ask: Ask, tick: String) -> Option<bool> {
        self.0.ticked.set(false);
        *self.0.tick.borrow_mut() = Some(tick);
        let yes = self.ask(ask).await;
        self.0.tick.borrow_mut().take();
        yes.then(|| self.0.ticked.get())
    }

    /// Asks the person; false is "Cancelar", which is also what closing the Fila's question means.
    pub async fn ask(&self, ask: Ask) -> bool {
        self.0.answer.set(None);
        self.0.set(State::Asking(ask));
        std::future::poll_fn(|context| {
            if self.0.cancelled.get() {
                return std::task::Poll::Ready(false);
            }
            if let Some(answer) = self.0.answer.take() {
                return std::task::Poll::Ready(answer);
            }
            *self.0.waker.borrow_mut() = Some(context.waker().clone());
            std::task::Poll::Pending
        })
        .await
    }
}

#[derive(Default)]
struct Inner {
    tasks: RefCell<Vec<Rc<Task>>>,
    next: Cell<u64>,
    /// The task whose turn it is.
    running: Cell<Option<u64>>,
    watchers: RefCell<Vec<Rc<dyn Fn()>>>,
    enders: RefCell<Vec<Rc<dyn Fn(&Rc<Task>)>>>,
}

/// The Fila: cheap to clone, one for the whole application.
#[derive(Clone, Default)]
pub struct Queue(Rc<Inner>);

impl Queue {
    /// Puts a request in line (it starts when the ones before are over). A finished entry of the
    /// same key is replaced.
    pub fn add(&self, spec: Spec) -> Rc<Task> {
        let id = self.0.next.get() + 1;
        self.0.next.set(id);
        let task = Rc::new(Task {
            id,
            title: spec.title,
            icon: spec.icon,
            source: spec.source,
            key: spec.key,
            removing: spec.removing,
            from: spec.from,
            detail: RefCell::default(),
            log: RefCell::default(),
            state: RefCell::new(State::Waiting),
            run: RefCell::new(Some(spec.run)),
            cancelled: Cell::new(false),
            on_cancel: RefCell::default(),
            waker: RefCell::default(),
            nudged: Cell::new(false),
            answer: Cell::new(None),
            tick: RefCell::default(),
            ticked: Cell::new(false),
            queue: Rc::downgrade(&self.0),
        });
        self.0.tasks.borrow_mut().retain(|other| other.key != task.key || other.state().active());
        self.0.tasks.borrow_mut().push(task.clone());
        self.changed();
        self.pump();
        task
    }

    /// Every entry, in order: the ones still to do, and the ones that ended and were not dismissed.
    pub fn tasks(&self) -> Vec<Rc<Task>> {
        self.0.tasks.borrow().clone()
    }

    /// The entry of `key` that is still to do, or else the last that ended.
    pub fn of(&self, key: &str) -> Option<Rc<Task>> {
        let tasks = self.0.tasks.borrow();
        tasks.iter().rev().find(|task| task.key == key && task.state().active()).or_else(|| tasks.iter().rev().find(|task| task.key == key)).cloned()
    }

    /// How many are still to do.
    pub fn active(&self) -> usize {
        self.0.tasks.borrow().iter().filter(|task| task.state().active()).count()
    }

    /// The percentage of the one running, when it knows.
    pub fn percentage(&self) -> Option<u32> {
        self.0.tasks.borrow().iter().find_map(|task| match task.state() {
            State::Running { percentage, .. } => percentage,
            _ => None,
        })
    }

    /// Takes one ended entry off the list.
    pub fn dismiss(&self, id: u64) {
        self.0.tasks.borrow_mut().retain(|task| task.id != id || task.state().active());
        self.changed();
    }

    /// Takes the ended entries off the list.
    pub fn dismiss_ended(&self) {
        self.0.tasks.borrow_mut().retain(|task| task.state().active());
        self.changed();
    }

    /// `watcher` runs whenever anything in the queue changed.
    pub fn watch(&self, watcher: impl Fn() + 'static) {
        self.0.watchers.borrow_mut().push(Rc::new(watcher));
    }

    /// `ender` runs when a task ended (done, failed or cancelled).
    pub fn on_end(&self, ender: impl Fn(&Rc<Task>) + 'static) {
        self.0.enders.borrow_mut().push(Rc::new(ender));
    }

    /// Tells the tasks that wait that the world changed.
    pub fn nudge(&self) {
        for task in self.tasks() {
            Handle(task).nudge();
        }
    }

    fn changed(&self) {
        let watchers = self.0.watchers.borrow().clone();
        for watcher in watchers {
            watcher();
        }
    }

    fn ended(&self, task: &Rc<Task>) {
        let enders = self.0.enders.borrow().clone();
        for ender in enders {
            ender(task);
        }
    }

    /// The task `id` gives its turn to the next (if it has it).
    fn leave(&self, id: u64) {
        if self.0.running.get() == Some(id) {
            self.0.running.set(None);
        }
        self.pump();
    }

    /// Gives the turn, if nobody has it: to one that waited for the updates and was told to look
    /// again, or else to the first in line.
    fn pump(&self) {
        if self.0.running.get().is_some() {
            return;
        }
        let back = self.0.tasks.borrow().iter().find(|task| matches!(task.state(), State::WaitingForUpdates(_)) && task.nudged.get()).cloned();
        if let Some(task) = back {
            task.wake();
            return;
        }
        let next = self.0.tasks.borrow().iter().find(|task| task.run.borrow().is_some()).cloned();
        let Some(task) = next else { return };
        let Some(run) = task.run.borrow_mut().take() else { return };
        self.0.running.set(Some(task.id));
        let queue = self.clone();
        // the Controle parental is asked again here: a button that was out of reach, an address or
        // a file that arrived, or a limit that came while the task waited, never get past it
        if let Some(what) = refusal(&task) {
            drop(run);
            glib::spawn_future_local(async move {
                task.set(State::Failed { what, todo: String::new() });
                queue.ended(&task);
                queue.leave(task.id);
            });
            return;
        }
        // the future starts at the next turn of the loop, so that `add` returns first
        glib::spawn_future_local(async move {
            let end = run(Handle(task.clone())).await;
            task.set(match end {
                End::Done(text) => State::Done(text),
                End::Failed { what, todo } => State::Failed { what, todo },
                End::Cancelled => State::Cancelled,
            });
            queue.ended(&task);
            queue.leave(task.id);
        });
    }
}

/// Why the account's Controle parental does not let the task start, in words; removing is never
/// refused (what polkit and malcontent let the account do stays theirs to say).
fn refusal(task: &Task) -> Option<String> {
    use crate::policy;
    if task.removing {
        return None;
    }
    match task.from {
        Origin::Outside if !policy::outside_sources_allowed() => {
            Some(gettextrs::gettext("Quem administra o computador escolheu que esta conta não usa AppImage nem AUR."))
        }
        Origin::Flatpak if !policy::may_install_flatpak() => {
            Some(gettextrs::gettext("Quem administra o computador escolheu que esta conta não instala aplicativos."))
        }
        _ if !policy::may_install() => {
            Some(gettextrs::gettext("Quem administra o computador escolheu que esta conta não instala aplicativos."))
        }
        _ => None,
    }
}
