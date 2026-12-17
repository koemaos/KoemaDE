//! Koema Comp's configuration: `koema-comp.toml`, `appearance.toml` and the layouts of `layouts/` in the
//! configuration directory, read with the shared library ([`koema_config`]) and read again whenever
//! it is saved; and, for claro ou escuro, the Tema `shell.toml` chooses and its file in
//! `themes/`, which the Koema Shell reads for the rest. `main` reads it once at startup and
//! [`watch`]es the directory; the tests give [`State::load_config`] a directory of their own.

use std::{
    cell::Cell,
    io,
    mem::MaybeUninit,
    os::fd::{AsFd, BorrowedFd},
    path::{Path, PathBuf},
    rc::Rc,
};

use gettextrs::gettext;
use koema_config::{
    Model,
    appearance::Accessibility,
    appearance::Appearance,
    koema_comp::{KoemaComp, TilingLayout},
    shell::{self, Shell},
};
use rustix::{
    fs::inotify::{self, CreateFlags, WatchFlags},
    io::Errno,
};
use smithay::reexports::calloop::{
    Interest, LoopHandle, Mode, PostAction,
    generic::Generic,
    timer::{TimeoutAction, Timer},
};

use crate::State;

/// The files of the configuration directory Koema Comp reads.
const FILES: [&str; 3] = [KoemaComp::FILE, Appearance::FILE, Shell::FILE];

impl State {
    /// Reads Koema Comp's configuration files in `dir` again and puts in force each section that
    /// changed; what is wrong with them is printed and kept in [`State::config_errors`]. A key
    /// whose value is invalid keeps the value in force, and a file that does not read changes
    /// nothing; a file of `layouts/` that is not valid is no layout.
    pub fn load_config(&mut self, dir: &Path) {
        let mut loaded = koema_config::load(dir, &self.config);
        let (layouts, errors) = koema_config::koema_comp::read_tiling_layouts(dir);
        loaded.errors.extend(errors);
        let tiling = &mut loaded.config.tiling;
        tiling.layouts = layouts;
        // a layout of `layouts/` is known only now; one of a file that changed is the new one
        match tiling.layout_named(tiling.default_layout.name()) {
            Some(layout) => tiling.default_layout = layout,
            None => {
                loaded.errors.push(koema_config::FileError {
                    file: koema_config::file_in(dir, KoemaComp::FILE),
                    line: tiling.default_layout_line,
                    reason: format!(
                        "default_layout: {}",
                        koema_config::koema_comp::Tiling::no_such_layout()
                    ),
                });
                let in_force = self.config.tiling.default_layout.name();
                tiling.default_layout = tiling.layout_named(in_force).unwrap_or_default();
            }
        }
        for warning in &loaded.warnings {
            eprintln!("{} {warning}", gettext("Koema Comp: aviso de configuração:"));
        }
        for error in &loaded.errors {
            eprintln!("{} {error}", gettext("Koema Comp: erro de configuração:"));
        }
        self.config_errors = loaded.errors;
        self.events.reloaded = true;
        self.arrangement_error = None;
        self.config_dir = dir.to_owned();
        let old = std::mem::replace(&mut self.config, loaded.config);
        if self.config.keyboard.numlock && !old.keyboard.numlock {
            self.lock_numlock_as_configured();
        }
        let (new_keyboard, old_keyboard) = (&self.config.keyboard, &old.keyboard);
        // only a change to them makes a new keymap, which loses the layout in force and Caps Lock
        if (&new_keyboard.layouts, &new_keyboard.options) != (&old_keyboard.layouts, &old_keyboard.options) {
            let keyboard = new_keyboard.clone();
            if let Err(reason) = self.set_layouts(&keyboard) {
                let error = koema_config::FileError {
                    file: koema_config::file_in(dir, KoemaComp::FILE),
                    line: keyboard.layouts_line,
                    reason: format!("layouts: {reason}"),
                };
                eprintln!("{} {error}", gettext("Koema Comp: erro de configuração:"));
                self.config_errors.push(error);
                // the layouts are the error: the options saved with them apply over the ones in
                // force
                let in_force = &mut self.config.keyboard;
                in_force.layouts = old.keyboard.layouts.clone();
                in_force.layouts_line = old.keyboard.layouts_line;
                let keyboard = in_force.clone();
                if keyboard.options != old.keyboard.options && self.set_layouts(&keyboard).is_err() {
                    self.config.keyboard.options = old.keyboard.options.clone();
                }
            }
        }
        let (new_keyboard, old_keyboard) = (&self.config.keyboard, &old.keyboard);
        if (new_keyboard.repeat_rate, new_keyboard.repeat_delay)
            != (old_keyboard.repeat_rate, old_keyboard.repeat_delay)
        {
            self.keyboard()
                .change_repeat_info(new_keyboard.repeat_rate as i32, new_keyboard.repeat_delay as i32);
        }
        if (&self.config.mouse, &self.config.touchpad) != (&old.mouse, &old.touchpad) {
            self.apply_device_options();
        }
        if self.config.arrangement != old.arrangement {
            // an arrangement the monitors plugged in cannot show is an error, and the one in
            // force stays
            if let Err((line, reason)) = self.arrangement_in_force() {
                let new = std::mem::replace(&mut self.config.arrangement, old.arrangement);
                if self.arrangement_in_force().is_ok() {
                    let error = koema_config::FileError {
                        file: koema_config::file_in(dir, KoemaComp::FILE),
                        line,
                        reason: format!("arrangement: {reason}"),
                    };
                    eprintln!("{} {error}", gettext("Koema Comp: erro de configuração:"));
                    self.config_errors.push(error);
                } else {
                    // neither can be shown: the monitors stay side by side, and the new one's
                    // error is the one given
                    self.config.arrangement = new;
                }
            }
            self.apply_arrangement();
        }
        // one the monitors plugged in since cannot show is still an error
        self.check_arrangement();
        if self.config.frame != old.frame {
            // every window's Moldura is drawn again
            self.redraw_queued = true;
        }
        if self.config.tiling != old.tiling {
            // an Área keeps a layout of `layouts/` as its file now says, or, with the file gone or
            // no longer valid, takes the default
            let tiling = &self.config.tiling;
            let parked = self.parked.iter_mut().map(|(workspace, _)| workspace);
            for workspace in self
                .workspaces
                .values_mut()
                .flat_map(|w| &mut w.list)
                .chain(parked)
            {
                if let Some(kind @ TilingLayout::Custom(_)) = &workspace.layout {
                    let layout = tiling.layout_named(kind.name());
                    workspace.layout = Some(layout.unwrap_or_else(|| tiling.default_layout.clone()));
                }
            }
            // the gap, the margin and the border of every Área de Trabalho shown in Tiling
            self.arrange_tiled();
            self.redraw_queued = true;
        }
        // only a change of the key: a level a test fixed in the field outlives a change of the light
        if self.config.effects.quality != old.effects.quality {
            self.decide_quality();
        }
        if self.config.effects.light != old.effects.light {
            // every rim is drawn again
            self.redraw_queued = true;
        }
        if self.config.night_light != old.night_light {
            self.redraw_queued = true;
            self.arm_night_light();
        }
        self.load_color_scheme(dir);
        self.load_appearance(dir);
    }

    /// Claro ou escuro of the Tema `shell.toml` chooses, the file of the user's own Tema read for
    /// it: the Moldura of every window is drawn again when it changes. What is wrong with
    /// `shell.toml`, or with the CSS of the Tema, is the Koema Shell's to say; claro ou escuro
    /// is the chosen file's all the same, as for every reader of it (`shell::color_scheme`).
    fn load_color_scheme(&mut self, dir: &Path) {
        let scheme = shell::chosen_color_scheme(dir);
        if scheme != self.color_scheme {
            self.color_scheme = scheme;
            self.redraw_queued = true;
        }
    }

    /// `appearance.toml`, as [`State::load_config`] reads `koema-comp.toml`: what changes in it draws
    /// every window's Moldura again.
    fn load_appearance(&mut self, dir: &Path) {
        let mut loaded = koema_config::load(dir, &self.appearance);
        // the login screen follows the options in its own folder, which every user may write:
        // of that file only the four options count, and the file of `dir` is the administrator's
        if let (true, Some(told)) = (
            self.login_mode,
            self.login_state_dir
                .as_deref()
                .and_then(Accessibility::told_to_login),
        ) {
            loaded.config.accessibility = told;
        }
        for warning in &loaded.warnings {
            eprintln!("{} {warning}", gettext("Koema Comp: aviso de configuração:"));
        }
        for error in &loaded.errors {
            eprintln!("{} {error}", gettext("Koema Comp: erro de configuração:"));
        }
        self.config_errors.extend(loaded.errors);
        if loaded.config != self.appearance {
            let accessibility = self.appearance.accessibility;
            self.appearance = loaded.config;
            self.redraw_queued = true;
            // a change while the session runs, not what the user's file says at its start
            if self.appearance_known && self.appearance.accessibility != accessibility {
                self.mirror_accessibility_to_login();
            }
            self.sync_screen_reader(true);
        }
        self.appearance_known = true;
    }
}

/// Calls [`State::load_config`] on `dir` shortly after one of Koema Comp's files in it, or in its
/// `layouts/`, is saved, made, removed or replaced, and after `dir` itself is made again, as when a backup is copied
/// back in its place. Makes `dir` if there is none.
pub fn watch(handle: &LoopHandle<'_, State>, dir: PathBuf) -> io::Result<()> {
    std::fs::create_dir_all(&dir)?;
    let (Some(parent), Some(folder)) = (dir.parent(), dir.file_name()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let folder = folder.as_encoded_bytes().to_vec();
    let fd = inotify::init(CreateFlags::NONBLOCK | CreateFlags::CLOEXEC)?;
    let in_dir = WatchFlags::CLOSE_WRITE
        | WatchFlags::MOVED_TO
        | WatchFlags::MOVED_FROM
        | WatchFlags::CREATE
        | WatchFlags::DELETE;
    let mut dir_watch = inotify::add_watch(&fd, &dir, in_dir)?;
    let parent_watch = inotify::add_watch(&fd, parent, WatchFlags::CREATE | WatchFlags::MOVED_TO)?;
    // a file that is a link (dotfiles, GNU stow) is saved where it points to
    let watch_links = move |fd: BorrowedFd, dir: &Path| -> Vec<(i32, Vec<u8>)> {
        let target = |file: &str| {
            let path = dir.join(file);
            let target = path.is_symlink().then(|| std::fs::canonicalize(&path).ok())??;
            let watch = inotify::add_watch(fd, target.parent()?, in_dir).ok()?;
            Some((watch, target.file_name()?.as_encoded_bytes().to_vec()))
        };
        FILES.iter().filter_map(|file| target(file)).collect()
    };
    let mut links = watch_links(fd.as_fd(), &dir);
    // a folder of its own, made, emptied or taken away while Koema Comp runs
    let layouts = dir.join(koema_config::koema_comp::LAYOUTS);
    let mut layouts_watch = inotify::add_watch(&fd, &layouts, in_dir).ok();
    // the Tema files, one of which says claro ou escuro
    let themes = dir.join(shell::THEMES_DIR);
    let mut themes_watch = inotify::add_watch(&fd, &themes, in_dir).ok();
    // the file of a Tema chosen by a path outside `themes/` (an absolute one, or one that goes up
    // out of it), by the folder it is in: the watch and the name of the file. The file a link
    // points to is the one saved.
    let outside = move |fd: BorrowedFd, dir: &Path| -> Option<(i32, Vec<u8>)> {
        let theme = koema_config::load(dir, &Shell::default()).config.theme;
        let file = shell::theme_file(dir, &theme)?;
        let file = std::fs::canonicalize(&file).unwrap_or(file);
        let watch = inotify::add_watch(fd, file.parent()?, in_dir).ok()?;
        Some((watch, file.file_name()?.as_encoded_bytes().to_vec()))
    };
    let mut chosen_tema = outside(fd.as_fd(), &dir);

    let settling = Rc::new(Cell::new(false));
    let timers = handle.clone();
    handle
        .insert_source(Generic::new(fd, Interest::READ, Mode::Level), move |_, fd, _| {
            let mut buffer = [MaybeUninit::uninit(); 4096];
            let mut events = inotify::Reader::new(fd.as_fd(), &mut buffer);
            let mut changed = false;
            loop {
                // a watch that fails is reported and left, never an error of the event loop,
                // which would end the session
                let event = match events.next() {
                    Ok(event) => event,
                    Err(Errno::AGAIN) => break,
                    Err(error) => {
                        not_watched(error);
                        return Ok(PostAction::Remove);
                    }
                };
                let name = event.file_name().map(|name| name.to_bytes()).unwrap_or_default();
                if event.wd() == parent_watch && name == folder {
                    // a `koema` that is not a folder, or went away again at once, is not watched
                    match inotify::add_watch(fd.as_fd(), &dir, in_dir) {
                        Ok(watch) => dir_watch = watch,
                        Err(error) => not_watched(error),
                    }
                    changed = true;
                } else if event.wd() == dir_watch && FILES.iter().any(|file| file.as_bytes() == name)
                    // or the file a link points to, in its own folder
                    || links.iter().any(|(watch, target)| event.wd() == *watch && name == target)
                    || event.wd() == dir_watch && name == koema_config::koema_comp::LAYOUTS.as_bytes()
                    || Some(event.wd()) == layouts_watch && name.ends_with(b".toml")
                    || event.wd() == dir_watch && name == shell::THEMES_DIR.as_bytes()
                    || Some(event.wd()) == themes_watch && name.ends_with(b".css")
                    || chosen_tema
                        .as_ref()
                        .is_some_and(|(watch, file)| event.wd() == *watch && name == file)
                {
                    changed = true;
                }
            }
            if changed {
                // a link made or changed since
                // shortcut: the watch of a folder no link points to any more stays until the
                // session ends; remove it if users relink often
                links = watch_links(fd.as_fd(), &dir);
                // shortcut: a file of `layouts/` that is a link is read again only when the link
                // changes, not when the file it points to is saved; watch those as above if asked
                layouts_watch = inotify::add_watch(fd.as_fd(), &layouts, in_dir).ok();
                themes_watch = inotify::add_watch(fd.as_fd(), &themes, in_dir).ok();
                // `shell.toml` may have chosen another Tema: the folder of the one no longer chosen
                // is not watched, unless it is also one of the folders watched for other files
                let before = chosen_tema.as_ref().map(|(watch, _)| *watch);
                chosen_tema = outside(fd.as_fd(), &dir);
                let kept = |old: i32| {
                    [Some(dir_watch), Some(parent_watch), layouts_watch, themes_watch].contains(&Some(old))
                        || chosen_tema.as_ref().is_some_and(|(watch, _)| *watch == old)
                        || links.iter().any(|(watch, _)| *watch == old)
                };
                if let Some(old) = before.filter(|&old| !kept(old)) {
                    // it fails when the folder is gone, and the watch with it
                    let _ = inotify::remove_watch(fd.as_fd(), old);
                }
            }
            if changed && !settling.replace(true) {
                let (settling, dir) = (settling.clone(), dir.clone());
                timers
                    .insert_source(
                        Timer::from_duration(koema_config::SAVE_SETTLE),
                        move |_, _, state| {
                            settling.set(false);
                            state.load_config(&dir);
                            TimeoutAction::Drop
                        },
                    )
                    .expect("a timer can always be added");
            }
            Ok(PostAction::Continue)
        })
        .map_err(|error| error.error)?;
    Ok(())
}

fn not_watched(error: Errno) {
    eprintln!(
        "{}",
        gettext("Koema Comp: a configuração não será lida de novo ao salvar: {error}")
            .replace("{error}", &error.to_string())
    );
}
