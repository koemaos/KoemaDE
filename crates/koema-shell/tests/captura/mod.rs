//! The capture bar and the recording of the screen, the real Shell against Koema Comp: the key
//! that opens the choice, the bar the Shell draws on the monitor of the pointer, what each control
//! of it asks Koema Comp for, the sign of a recording on the Barra de Tarefas and the avisos of its
//! end. The encoder is a stand-in script the Koema Comp's test seam names, and no sound is opened.
use super::*;

use std::os::unix::{fs::PermissionsExt, net::UnixListener};

const KEY_ESC: u32 = 1;
const KEY_PRINT: u32 = 99;
const KEY_ENTER: u32 = 28;
const KEY_SPACE: u32 = 57;
const KEY_TAB: u32 = 15;
const KEY_LEFT: u32 = 105;
const KEY_RIGHT: u32 = 106;
pub(super) const BAR: &str = "Barra de captura";

/// The stand-in for the encoder: it logs its arguments, writes what it reads to the file it is
/// given last, copies the input when asked to remux and succeeds when asked to probe a sound; a
/// file `fail` makes it exit at once.
const STAND_IN: &str = r#"#!/bin/sh
dir=$(dirname "$0")
case "$*" in
  *"-f null"*) exit 0;;
esac
echo "$@" >> "$dir/args.log"
for last; do :; done
case "$*" in
  *"-c copy"*)
    prev=""; in=""
    for a in "$@"; do [ "$prev" = "-i" ] && in="$a"; prev="$a"; done
    cp "$in" "$last"; exit 0;;
esac
[ -e "$dir/fail" ] && exit 1
cat > "$last"
"#;

/// The Shell and Koema Comp with a stand-in encoder, folders of the test's own and a bus.
pub(super) struct Rig {
    pub koema_comp: KoemaComp,
    pub shell: ShellSupervisor,
    pub seen: Seen,
    pub outputs: Vec<Output>,
    pub screen: camera::Screen,
    pub root: PathBuf,
    /// The Koema configuration folder of the Shell.
    pub config: PathBuf,
    pub bus: Bus,
    _pulse: UnixListener,
}

impl Rig {
    pub(super) fn new(name: &str, monitors: &[(i32, i32)]) -> Self {
        let runtime_dir = runtime_dir(name);
        pin(&runtime_dir, &[]);
        let root = runtime_dir.join("captura");
        std::fs::create_dir_all(&root).unwrap();
        let program = root.join("encoder.sh");
        std::fs::write(&program, STAND_IN).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        // the video's viewer, by the type of a video
        let script = runtime_dir.join("viewer.sh");
        executable_file::write_executable(
            &script,
            format!(
                "#!/bin/sh\nprintf %s \"$1\" > \"{0}/opened.new\" && mv \"{0}/opened.new\" \"{0}/opened\"\n",
                root.display()
            ),
        );
        let applications = runtime_dir.join("data/applications");
        std::fs::create_dir_all(&applications).unwrap();
        std::fs::write(
            applications.join("org.koemaos.Viewer.desktop"),
            format!(
                "[Desktop Entry]\nType=Application\nName=Visualizador\nExec=\"{}\" %f\nMimeType=video/mp4;video/x-matroska;\nNoDisplay=true\n",
                script.display()
            ),
        )
        .unwrap();
        let config = runtime_dir.join("config");
        // the icons of the image's theme, not of this machine's
        std::fs::create_dir_all(config.join("gtk-4.0")).unwrap();
        std::fs::write(config.join("gtk-4.0/settings.ini"), "[Settings]\ngtk-icon-theme-name=Adwaita\n").unwrap();
        std::fs::write(
            config.join("mimeapps.list"),
            "[Default Applications]\nvideo/mp4=org.koemaos.Viewer.desktop\nvideo/x-matroska=org.koemaos.Viewer.desktop\n",
        )
        .unwrap();
        let bus = Bus::start(&format!("{name}-bus"));
        let probe = bus.connect();
        let seen = Seen::start(&format!("shell-{name}"));
        let mut koema_comp = KoemaComp::new();
        let outputs: Vec<Output> = monitors
            .iter()
            .enumerate()
            .map(|(at, size)| koema_comp.add_monitor(&(at + 1).to_string(), *size))
            .collect();
        // a socket to connect to is all a sound server is to the stand-in
        let pulse = UnixListener::bind(root.join("pulse")).unwrap();
        koema_comp.state.recording.program = program;
        koema_comp.state.recording.folder = Some(root.join("videos"));
        koema_comp.state.recording.pulse_socket = Some(root.join("pulse"));
        koema_comp.state.screenshots.folder = Some(root.join("pictures"));
        let mut shell = real_shell(&runtime_dir, None, Some(&bus), Some(&seen));
        let count = outputs.len();
        koema_comp.run_until(
            &mut shell,
            "the bars, and the Shell's server of Avisos",
            |k, s| {
                k.bars_with_blur(s, 3)
                    .filter(|bars| bars.len() == count)
                    .filter(|_| owner(&probe, "org.freedesktop.Notifications").is_some())
            },
        );
        let screen = camera::Screen::new(&outputs[0]);
        Self {
            koema_comp,
            shell,
            seen,
            outputs,
            screen,
            root,
            config: runtime_dir.join("config/koema"),
            bus,
            _pulse: pulse,
        }
    }

    /// Koema Comp's loop for `ms`, drawing the first monitor as the session does: a screenshot is
    /// taken and a recording is fed at the frames.
    pub(super) fn frames(&mut self, ms: u64) {
        let until = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < until {
            self.koema_comp.turn(&mut self.shell);
            self.screen.frame(&mut self.koema_comp.state, false);
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// What the accessibility tree shows now.
    pub(super) fn read(&mut self) -> seen::Screen {
        self.koema_comp.read_the_ilha(&mut self.shell, &self.seen)
    }

    /// Frames and reads until `found` gives something from what the tree shows.
    pub(super) fn until<T>(
        &mut self,
        what: &str,
        mut found: impl FnMut(&Self, &seen::Screen) -> Option<T>,
    ) -> T {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            self.frames(50);
            let screen = self.read();
            if let Some(value) = found(self, &screen) {
                return value;
            }
            assert!(
                Instant::now() < deadline,
                "{what}: not within {TIMEOUT:?}, in\n{}",
                screen.dump()
            );
        }
    }

    /// Puts the pointer in the middle of monitor `at`: the one Print and Ctrl+Print act on.
    pub(super) fn point_at(&mut self, at: usize) {
        let geometry = self
            .koema_comp
            .state
            .space
            .output_geometry(&self.outputs[at])
            .unwrap();
        let time = self.koema_comp.time();
        let middle = (
            f64::from(geometry.loc.x + geometry.size.w / 2),
            f64::from(geometry.loc.y + geometry.size.h / 3),
        );
        self.koema_comp.state.pointer_motion(middle.into(), time);
    }

    /// The bar's window: what it shows now.
    pub(super) fn bar(screen: &seen::Screen) -> seen::Screen {
        screen.window(BAR)
    }

    /// Print, until the bar is there.
    pub(super) fn open_the_bar(&mut self) -> seen::Screen {
        self.koema_comp.type_key(KEY_PRINT);
        self.until("the capture bar", |_, screen| {
            Self::bar(screen)
                .find("toggle button", "Área")
                .map(|_| Self::bar(screen))
        })
    }

    /// Waits for the bar to be as `holds` says, and gives it.
    pub(super) fn bar_where(
        &mut self,
        what: &str,
        mut holds: impl FnMut(&seen::Screen) -> bool,
    ) -> seen::Screen {
        self.until(what, |_, screen| {
            let bar = Self::bar(screen);
            (!bar.nodes().is_empty() && holds(&bar)).then_some(bar)
        })
    }

    /// Presses the control of the bar with the name `name`, as a screen reader's action does.
    pub(super) fn press(&mut self, role: &str, name: &str) {
        let node = self
            .bar_where(&format!("{role} {name:?}"), |bar| {
                bar.find(role, name).is_some_and(|node| node.sensitive)
            })
            .find(role, name)
            .unwrap()
            .clone();
        let seen = &self.seen;
        thread::scope(|scope| {
            let pressing = scope.spawn(|| seen.click(&node));
            while !pressing.is_finished() {
                self.koema_comp.turn(&mut self.shell);
                thread::sleep(Duration::from_millis(5));
            }
            pressing.join().unwrap();
        });
        self.frames(200);
    }

    /// Records the first monitor with the bar, up to the sign on its Barra de Tarefas.
    pub(super) fn start_recording(&mut self) {
        self.point_at(0);
        self.open_the_bar();
        self.press("toggle button", "Vídeo");
        self.press("toggle button", "Tela inteira");
        self.until("the sign", |_, screen| recording_sign(screen).map(|_| ()));
    }

    /// Presses the sign of the recording on the Barra de Tarefas.
    pub(super) fn press_sign(&mut self) {
        let node = self.until("the sign", |_, screen| recording_sign(screen));
        let seen = &self.seen;
        thread::scope(|scope| {
            let pressing = scope.spawn(|| seen.click(&node));
            while !pressing.is_finished() {
                self.koema_comp.turn(&mut self.shell);
                thread::sleep(Duration::from_millis(5));
            }
            pressing.join().unwrap();
        });
    }

    /// The files in `folder` of the test's own, by name.
    pub(super) fn files(&self, folder: &str) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let mut folders = vec![self.root.join(folder)];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                match entry.file_type() {
                    Ok(kind) if kind.is_dir() => folders.push(entry.path()),
                    Ok(_) => files.push(entry.path()),
                    Err(_) => {}
                }
            }
        }
        files.sort();
        files
    }

    /// How many "pulse" inputs the encoder was last started with: the sounds the recording takes.
    pub(super) fn sounds_of_the_last_recording(&self) -> usize {
        let log = std::fs::read_to_string(self.root.join("args.log")).unwrap_or_default();
        let last = log.lines().last().unwrap_or_default();
        last.split_whitespace().filter(|word| *word == "pulse").count()
    }
}

/// The sign of a recording on the first Barra de Tarefas, or of one that is being stopped.
pub(super) fn recording_sign(screen: &seen::Screen) -> Option<seen::Node> {
    let taskbar = screen.window("Barra de Tarefas do monitor headless-1");
    let sign = taskbar
        .nodes()
        .iter()
        .find(|node| node.name.contains("a gravação da tela"));
    sign.cloned()
}

/// Whether the toggle named `name` in `bar` is down.
fn is_down(bar: &seen::Screen, name: &str) -> bool {
    bar.find("toggle button", name)
        .unwrap_or_else(|| panic!("no toggle {name:?} in {}", bar.dump()))
        .chosen
}

/// Whether the control named `name` can be used.
fn is_on(bar: &seen::Screen, name: &str) -> bool {
    bar.find("toggle button", name)
        .unwrap_or_else(|| panic!("no toggle {name:?} in {}", bar.dump()))
        .sensitive
}

fn bar_on(rig: &Rig, monitor: usize) -> bool {
    rig.koema_comp.layers()[monitor]
        .iter()
        .any(|name| name == "koema-capture-bar")
}

/// Print opens the bar on the monitor of the pointer and on that one only, in the state every
/// opening starts in; Esc takes it down; the next opening starts the same whatever the last one
/// was left in, the sound switches included.
#[test]
fn the_capture_bar_comes_up_on_the_monitor_of_the_pointer_starts_the_same_every_time_and_goes_away() {
    let mut rig = Rig::new("captura-abre", &[(1280, 720), (1280, 720)]);
    rig.point_at(1);
    let bar = rig.open_the_bar();
    assert!(
        bar_on(&rig, 1) && !bar_on(&rig, 0),
        "{:?}",
        rig.koema_comp.layers()
    );
    assert!(rig.koema_comp.state.capture_bar_shown());
    // Área and Foto are down; the other targets and kinds are not; the switches are not there
    assert!(is_down(&bar, "Área") && !is_down(&bar, "Tela inteira") && !is_down(&bar, "Janela"));
    assert!(is_down(&bar, "Foto") && !is_down(&bar, "Vídeo"));
    assert!(
        bar.find("toggle button", "Som do computador").is_none(),
        "{}",
        bar.dump()
    );
    assert!(bar.find("button", "Fechar a barra de captura").is_some());

    // changed: Vídeo, the microphone on and the computer's sound off
    rig.press("toggle button", "Vídeo");
    rig.bar_where("Vídeo down, the switches in their start", |bar| {
        bar.find("toggle button", "Microfone").is_some()
            && is_down(bar, "Vídeo")
            && !is_down(bar, "Foto")
            && is_down(bar, "Som do computador")
            && !is_down(bar, "Microfone")
    });
    rig.press("toggle button", "Microfone");
    rig.press("toggle button", "Som do computador");
    rig.bar_where("the switches turned", |bar| {
        is_down(bar, "Microfone") && !is_down(bar, "Som do computador")
    });
    // the frames per second start at 30; 60 is chosen
    rig.bar_where("30 down", |bar| is_down(bar, "30 quadros por segundo") && !is_down(bar, "60 quadros por segundo"));
    rig.press("toggle button", "60 quadros por segundo");
    rig.bar_where("60 down", |bar| is_down(bar, "60 quadros por segundo") && !is_down(bar, "30 quadros por segundo"));

    // Esc is Koema Comp's: the bar goes
    rig.koema_comp.type_key(KEY_ESC);
    rig.until("the bar gone", |rig, _| {
        (!bar_on(rig, 1) && !bar_on(rig, 0)).then_some(())
    });
    assert!(!rig.koema_comp.state.capture_bar_shown());

    // again, on the first monitor now: the same start
    rig.point_at(0);
    let bar = rig.open_the_bar();
    assert!(bar_on(&rig, 0) && !bar_on(&rig, 1));
    assert!(is_down(&bar, "Área") && is_down(&bar, "Foto") && !is_down(&bar, "Vídeo"));
    rig.press("toggle button", "Vídeo");
    rig.bar_where("the switches back at their start", |bar| {
        bar.find("toggle button", "Microfone").is_some()
            && is_down(bar, "Som do computador")
            && !is_down(bar, "Microfone")
            && is_down(bar, "30 quadros por segundo")
            && !is_down(bar, "60 quadros por segundo")
    });

    // its own way out ends the choice as Esc does
    rig.press("button", "Fechar a barra de captura");
    rig.until("the bar gone by its own button", |rig, _| {
        (!bar_on(rig, 0)).then_some(())
    });
    assert!(!rig.koema_comp.state.capture_bar_shown());
}

/// With Vídeo, Janela is shown and cannot be chosen, with the words that say why, and a window
/// chosen before Vídeo goes back to Área; the two sound switches are there only with Vídeo.
#[test]
fn with_video_the_window_cannot_be_chosen_and_the_two_sound_switches_show() {
    let mut rig = Rig::new("captura-video", &[(1280, 720)]);
    let bar = rig.open_the_bar();
    assert!(is_on(&bar, "Janela"));
    rig.press("toggle button", "Janela");
    let bar = rig.bar_where("Janela down", |bar| {
        is_down(bar, "Janela") && !is_down(bar, "Área")
    });
    assert!(!bar.says("Gravar uma janela ainda não é possível."));

    rig.press("toggle button", "Vídeo");
    let bar = rig.bar_where("Vídeo down and Janela not usable", |bar| {
        is_down(bar, "Vídeo") && !is_on(bar, "Janela")
    });
    assert!(
        !is_down(&bar, "Janela") && is_down(&bar, "Área"),
        "{}",
        bar.dump()
    );
    assert!(
        bar.says("Gravar uma janela ainda não é possível."),
        "{}",
        bar.dump()
    );
    assert!(
        bar.find("toggle button", "Som do computador").is_some()
            && bar.find("toggle button", "Microfone").is_some()
            && bar.find("toggle button", "30 quadros por segundo").is_some()
            && bar.find("toggle button", "60 quadros por segundo").is_some()
    );

    // back to Foto: the window can be chosen again, and the switches are gone
    rig.press("toggle button", "Foto");
    rig.bar_where("Foto down, Janela usable and the switches gone", |bar| {
        is_down(bar, "Foto")
            && is_on(bar, "Janela")
            && bar.find("toggle button", "Microfone").is_none()
            && bar.find("toggle button", "30 quadros por segundo").is_none()
    });
}

/// Foto and Tela inteira: the monitor is taken at once, the bar goes and the Shell says the
/// picture was saved.
#[test]
fn the_whole_screen_with_foto_takes_the_picture_and_takes_the_bar_down() {
    let mut rig = Rig::new("captura-foto", &[(1280, 720)]);
    rig.open_the_bar();
    rig.press("toggle button", "Tela inteira");
    rig.until("the picture and its aviso", |rig, screen| {
        let aviso = screen.window("Koema Shell: Captura salva");
        (!bar_on(rig, 0) && aviso.nodes().len() > 0 && !rig.files("pictures").is_empty()).then_some(())
    });
    assert!(!rig.koema_comp.state.capture_bar_shown());
    assert!(rig.files("videos").is_empty());
}

/// Vídeo, the microphone on and Tela inteira: Koema Comp records the monitor with both sounds, the
/// Barra de Tarefas of every monitor shows the sign with the time, which counts, a second press
/// is not sent twice, and when the file is finished the sign goes and the aviso says it is saved,
/// whose click opens the video.
#[test]
fn a_recording_of_the_screen_shows_the_sign_on_every_taskbar_counts_stops_once_and_says_it_is_saved() {
    let mut rig = Rig::new("captura-gravacao", &[(1280, 720), (1280, 720)]);
    rig.point_at(0);
    rig.open_the_bar();
    rig.press("toggle button", "Vídeo");
    rig.press("toggle button", "Microfone");
    rig.press("toggle button", "Tela inteira");
    let sign = |screen: &seen::Screen, monitor: &str| {
        let taskbar = screen.window(&format!("Barra de Tarefas do monitor {monitor}"));
        taskbar
            .nodes()
            .iter()
            .find(|node| node.name.contains("Parar a gravação da tela"))
            .cloned()
    };
    rig.until("the sign on both taskbars", |_, screen| {
        sign(screen, "headless-1")
            .zip(sign(screen, "headless-2"))
            .map(|_| ())
    });
    assert!(rig.koema_comp.state.recording.is_recording());
    // the two sounds: the computer's and the microphone's
    assert_eq!(
        rig.sounds_of_the_last_recording(),
        2,
        "{:?}",
        std::fs::read_to_string(rig.root.join("args.log"))
    );
    // it counts: the time it names goes past the second
    rig.until("the time counting", |_, screen| {
        sign(screen, "headless-1")
            .filter(|node| node.name.ends_with("00:01") || node.name.ends_with("00:02"))
            .map(|_| ())
    });
    // the sign is no "A tela está sendo compartilhada"
    let screen = rig.read();
    assert!(
        screen
            .window("Barra de Tarefas do monitor headless-1")
            .find("image", "A tela está sendo compartilhada")
            .is_none()
    );

    // a press stops it, once: until the file is finished the sign says it is stopping
    let node = sign(&screen, "headless-1").unwrap();
    {
        let seen = &rig.seen;
        thread::scope(|scope| {
            let pressing = scope.spawn(|| seen.click(&node));
            while !pressing.is_finished() {
                rig.koema_comp.turn(&mut rig.shell);
                thread::sleep(Duration::from_millis(5));
            }
            pressing.join().unwrap();
        });
    }
    rig.until("the aviso and the sign gone", |rig, screen| {
        let aviso = screen.window("Koema Shell: Gravação salva");
        let gone = sign(screen, "headless-1").is_none() && sign(screen, "headless-2").is_none();
        (gone && !aviso.nodes().is_empty() && !rig.koema_comp.state.recording.is_recording()).then_some(())
    });
    let videos = rig.files("videos");
    assert_eq!(videos.len(), 1, "{videos:?}");
    let name = videos[0].file_name().unwrap().to_string_lossy().into_owned();
    let screen = rig.read();
    assert!(
        screen.window("Koema Shell: Gravação salva").says(&name),
        "{}",
        screen.dump()
    );

    // the click on the aviso opens the video
    let aviso = rig
        .koema_comp
        .run_until(&mut rig.shell, "its Aviso", |k, _| k.avisos_when(1))[0]
        .geometry;
    let at = (
        f64::from(aviso.loc.x + aviso.size.w / 2),
        f64::from(aviso.loc.y + 14),
    );
    let opened = rig.root.join("opened");
    rig.koema_comp
        .click_until(&mut rig.shell, at, "the video opened", |_| opened.exists());
    assert!(std::fs::read_to_string(&opened).unwrap().contains(".mp4"));
}

/// With the keyboard: Tab and the arrows move among the controls, Enter and Space press, each
/// control says its name and its state to the screen reader.
#[test]
fn the_keyboard_walks_the_capture_bar_and_presses_its_controls() {
    let mut rig = Rig::new("captura-teclado", &[(1280, 720)]);
    rig.open_the_bar();
    // the keyboard is on the bar, at Área
    let focused = |bar: &seen::Screen| {
        bar.nodes()
            .iter()
            .find(|node| node.focused)
            .map(|node| node.name.clone())
    };
    rig.until("the keyboard on the bar", |_, screen| {
        (focused(&Rig::bar(screen)).is_some()).then_some(())
    });
    let mut walked = Vec::new();
    for _ in 0..12 {
        let bar = Rig::bar(&rig.read());
        walked.push(focused(&bar).unwrap_or_default());
        rig.koema_comp.type_key(KEY_RIGHT);
        rig.frames(150);
    }
    assert!(
        walked.contains(&"Tela inteira".to_owned()) && walked.contains(&"Janela".to_owned()),
        "{walked:?}"
    );
    assert!(walked.contains(&"Vídeo".to_owned()), "{walked:?}");
    // back, then Enter on Vídeo and Space on Microfone
    for _ in 0..40 {
        let bar = Rig::bar(&rig.read());
        if focused(&bar).as_deref() == Some("Vídeo") {
            break;
        }
        rig.koema_comp.type_key(KEY_LEFT);
        rig.frames(150);
    }
    rig.koema_comp.type_key(KEY_ENTER);
    let bar = rig.until("Vídeo pressed by Enter", |_, screen| {
        is_down(&Rig::bar(screen), "Vídeo").then(|| Rig::bar(screen))
    });
    assert!(!is_down(&bar, "Foto"));
    for _ in 0..40 {
        let bar = Rig::bar(&rig.read());
        if focused(&bar).as_deref() == Some("Microfone") {
            break;
        }
        rig.koema_comp.type_key(KEY_RIGHT);
        rig.frames(150);
    }
    rig.koema_comp.type_key(KEY_SPACE);
    rig.until("the microphone pressed by Space", |_, screen| {
        is_down(&Rig::bar(screen), "Microfone").then_some(())
    });
    // Tab moves too
    let before = focused(&Rig::bar(&rig.read()));
    rig.koema_comp.type_key(KEY_TAB);
    rig.frames(300);
    assert_ne!(before, focused(&Rig::bar(&rig.read())));
}

/// The end of a recording is told as an aviso, in the words of how it ended: saved when the disk
/// is nearly full with the reason, not saved when the encoder failed; and not while the session is
/// locked: the recording the lock ended is told of once the session is unlocked.
#[test]
fn the_end_of_a_recording_is_told_by_how_it_ended_and_only_once_the_session_is_unlocked() {
    // the disk gets nearly full: saved, and the aviso says why it stopped
    let mut rig = Rig::new("captura-aviso-disco", &[(1280, 720)]);
    rig.start_recording();
    rig.koema_comp.state.recording.free_space = Box::new(|_| Some(0));
    rig.until("the aviso of the full disk", |_, screen| {
        let aviso = screen.window("Koema Shell: Gravação salva");
        aviso.says("A gravação parou porque o disco está quase cheio.").then_some(())
    });
    assert!(recording_sign(&rig.read()).is_none());
    assert_eq!(rig.files("videos").len(), 1);
    drop(rig);

    // the encoder fails: not saved
    let mut rig = Rig::new("captura-aviso-falha", &[(1280, 720)]);
    std::fs::write(rig.root.join("fail"), "").unwrap();
    rig.point_at(0);
    rig.open_the_bar();
    rig.press("toggle button", "Vídeo");
    rig.press("toggle button", "Tela inteira");
    rig.until("the aviso of the failure", |_, screen| {
        let aviso = screen.window("Koema Shell: Gravação não salva");
        aviso.says("Não foi possível gravar a tela.").then_some(())
    });
    assert!(recording_sign(&rig.read()).is_none());
    drop(rig);

    // the lock ends a recording, and nothing is said of it while the session is locked
    let mut rig = Rig::new("captura-aviso-bloqueio", &[(1280, 720)]);
    rig.start_recording();
    let mut window = TestWindow::open(&mut rig.koema_comp, &mut rig.shell, "org.koemaos.TestApp", "Tela de bloqueio");
    let lock = window.lock_session(&mut rig.koema_comp, &mut rig.shell);
    rig.until("the recording ended by the lock", |rig, _| (!rig.koema_comp.state.recording.is_recording()).then_some(()));
    rig.frames(2500);
    let screen = rig.read();
    for title in ["Koema Shell: Gravação salva", "Koema Shell: Gravação não salva"] {
        assert!(screen.window(title).nodes().is_empty(), "{title}: {}", screen.dump());
    }
    assert_eq!(rig.files("videos").len(), 1);
    // the person is back: now the aviso says the recording was saved
    window.unlock_session(lock, &mut rig.koema_comp, &mut rig.shell);
    rig.until("the aviso of the recording the lock ended, after the unlock", |_, screen| {
        (!screen.window("Koema Shell: Gravação salva").nodes().is_empty()).then_some(())
    });
}
