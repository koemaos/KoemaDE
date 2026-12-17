//! The pinned and open apps on the Barra de Tarefas. Its sources are the window list
//! (Koema Comp's `wlr-foreign-toplevel-management`), the system's app files and the pinned file
//! ([`crate::pinned`]); tests pass plain lists.

/// One window as the window list reports it. `H` tells windows apart (the list's handle), `M`
/// monitors (the bar's `wl_output`).
#[derive(Debug, Clone, PartialEq)]
pub struct Window<H, M> {
    pub handle: H,
    /// The Wayland app id, or the window class of an X11 window.
    pub app_id: String,
    pub title: String,
    pub monitors: Vec<M>,
    pub active: bool,
    pub minimized: bool,
    /// Its app asks for the user's attention and the window has not got the focus.
    pub attention: bool,
}

/// An installed app, as its app file describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct App {
    /// The app file's id, e.g. `org.gnome.Nautilus.desktop`.
    pub id: String,
    pub name: String,
    /// The window class the file declares (`StartupWMClass`).
    pub wm_class: Option<String>,
}

/// One icon on a bar: an app and its windows on that bar's monitor.
#[derive(Debug, Clone, PartialEq)]
pub struct Icon<H> {
    /// The app file's id; none for a window of no known app, which gets the generic icon.
    pub app: Option<String>,
    /// The app's name, or the first window's title for a window of no known app.
    pub name: String,
    /// In the order they opened.
    pub windows: Vec<H>,
    /// One of its windows is the active one.
    pub active: bool,
    /// One of its windows asks for the user's attention.
    pub attention: bool,
    /// Its app is pinned: the icon stays with no window.
    pub pinned: bool,
}

/// What the Marcador de aplicativo aberto of an icon shows: a mark under the icon while the app has
/// a window on the bar's monitor, short while it is behind and long, in the accent, while it is in
/// front, and longer still with several windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Marker {
    /// One of the app's windows is the active one.
    pub focused: bool,
    pub several: bool,
}

/// The marker of `icon`; none for a pinned app with no window.
pub fn marker<H>(icon: &Icon<H>) -> Option<Marker> {
    (!icon.windows.is_empty()).then_some(Marker {
        focused: icon.active,
        several: icon.windows.len() > 1,
    })
}

/// What a click on an icon does.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Click<H> {
    /// Also restores a minimised window.
    Activate(H),
    Minimize(H),
    /// Opens a new window of the icon's app.
    Launch,
}

/// What the menu of an icon offers, in its order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    NewWindow,
    Pin,
    Unpin,
    /// Closes the icon's windows.
    CloseAll,
}

/// The app a window belongs to: the one whose file is named after the window's app id, else
/// the one declaring it as its window class; case does not matter.
pub fn app_of<'a>(app_id: &str, apps: &'a [App]) -> Option<&'a App> {
    if app_id.is_empty() {
        return None;
    }
    let file_name = |app: &&App| {
        app.id
            .strip_suffix(".desktop")
            .unwrap_or(&app.id)
            .eq_ignore_ascii_case(app_id)
    };
    let class = |app: &&App| {
        app.wm_class
            .as_deref()
            .is_some_and(|c| c.eq_ignore_ascii_case(app_id))
    };
    apps.iter().find(file_name).or_else(|| apps.iter().find(class))
}

/// The icons on the bar of `monitor`: first the `pinned` apps (by app file id) in that order,
/// with their windows or none; one pinned twice shows once and one not installed now not at
/// all. Then the others, from the windows in the order they opened: one per app, where its
/// first window opened. Windows of no known app share an icon by app id; a window without an
/// app id has its own.
pub fn icons<H: Clone, M: PartialEq>(
    windows: &[Window<H, M>],
    apps: &[App],
    pinned: &[String],
    monitor: &M,
) -> Vec<Icon<H>> {
    let mut open = open_icons(windows, apps, monitor);
    let mut shown: Vec<Icon<H>> = Vec::new();
    for id in pinned {
        let Some(app) = apps.iter().find(|app| &app.id == id) else {
            continue;
        };
        if shown.iter().any(|icon| icon.app.as_ref() == Some(id)) {
            continue;
        }
        let icon = match open.iter().position(|icon| icon.app.as_ref() == Some(id)) {
            Some(at) => open.remove(at),
            None => Icon {
                app: Some(id.clone()),
                name: app.name.clone(),
                windows: Vec::new(),
                active: false,
                attention: false,
                pinned: false,
            },
        };
        shown.push(Icon { pinned: true, ..icon });
    }
    shown.extend(open);
    shown
}

fn open_icons<H: Clone, M: PartialEq>(windows: &[Window<H, M>], apps: &[App], monitor: &M) -> Vec<Icon<H>> {
    // what groups an icon's windows: whether it is a known app's, and the app file id or app id
    type Group<'a> = Option<(bool, &'a str)>;
    let mut icons: Vec<(Group, Icon<H>)> = Vec::new();
    for window in windows.iter().filter(|w| w.monitors.contains(monitor)) {
        let app = app_of(&window.app_id, apps);
        let key = match app {
            Some(app) => Some((true, app.id.as_str())),
            None => Some((false, window.app_id.as_str())).filter(|(_, id)| !id.is_empty()),
        };
        match icons.iter_mut().find(|(k, _)| key.is_some() && *k == key) {
            Some((_, icon)) => {
                icon.windows.push(window.handle.clone());
                icon.active |= window.active;
                icon.attention |= window.attention;
            }
            None => icons.push((
                key,
                Icon {
                    app: app.map(|app| app.id.clone()),
                    name: app.map_or_else(|| window.title.clone(), |app| app.name.clone()),
                    windows: vec![window.handle.clone()],
                    active: window.active,
                    attention: window.attention,
                    pinned: false,
                },
            )),
        }
    }
    icons.into_iter().map(|(_, icon)| icon).collect()
}

/// What a click on `icon` does, decided on `windows` as they are now, the ones the bar shows:
/// one window of the icon is activated if it is not the active one (which restores a
/// minimised one) and minimised if it is; of several, the one after the active one in the
/// order they opened is activated, or the first when none is active. With none of its windows
/// among `windows`, as when they are all on another Área de Trabalho, a pinned app is launched
/// and any other icon does nothing.
pub fn click<H: Clone + PartialEq, M>(windows: &[Window<H, M>], icon: &Icon<H>) -> Option<Click<H>> {
    let mine: Vec<_> = windows
        .iter()
        .filter(|w| icon.windows.contains(&w.handle))
        .collect();
    let next = match mine.iter().position(|w| w.active) {
        Some(_) if mine.len() == 1 => return Some(Click::Minimize(mine[0].handle.clone())),
        Some(at) => mine[(at + 1) % mine.len()],
        None => match mine.first() {
            Some(first) => first,
            None => return icon.pinned.then_some(Click::Launch),
        },
    };
    Some(Click::Activate(next.handle.clone()))
}

/// What the menu of `icon` offers: a new window and pinning or unpinning for a known app, and
/// closing its windows when it has some.
pub fn actions<H>(icon: &Icon<H>) -> Vec<Action> {
    let mut actions = Vec::new();
    if icon.app.is_some() {
        actions.push(Action::NewWindow);
        actions.push(if icon.pinned { Action::Unpin } else { Action::Pin });
    }
    if !icon.windows.is_empty() {
        actions.push(Action::CloseAll);
    }
    actions
}
