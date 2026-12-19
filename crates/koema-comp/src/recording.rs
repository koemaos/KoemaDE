//! The recording of the screen. Koema Comp draws the monitor (or an area of it) itself, with the
//! pointer and without the capture bar, the dimming and the outline, and hands the frames to a
//! child `ffmpeg` that encodes them, with the sound if asked for, into a hidden Matroska file
//! beside the final one. When the recording stops the child ends, the file is remuxed to an
//! `.mp4` (`-c copy`, with its index first) under a hidden name that is renamed only once whole,
//! and the Matroska file goes. Koema Comp never waits on the encoder: the frames cross to a
//! writer thread through a bounded queue and a frame that finds it full is dropped, counted.
//!
//! **Time.** `ffmpeg` stamps raw video read from a pipe by counting frames at the rate it is
//! told (30 or 60 a second), while the sound it captures is stamped by the wall clock: a late or
//! dropped frame would make the picture drift from the sound for good. So the writer thread owns
//! the clock: exactly one frame goes down the pipe for every frame's time (1/30 or 1/60 s) of wall
//! clock, the newest one that arrived (the last again when nothing new did, which is how a still
//! screen costs nothing), and a thread that fell behind writes the frames it owes without
//! waiting. The count is then the wall clock's, whatever the screen does.
//!
//! The child dies with Koema Comp (`PR_SET_PDEATHSIG` before `exec`, and a kill when the
//! recording's state is dropped): a child left behind would go on recording the microphone.
//!
//! What a Koema Comp that died leaves is a hidden `.mkv` that still plays; [`recover_leftovers`]
//! finishes it into an `.mp4` at the next start, and leaves it alone if that fails: nothing the
//! user recorded is ever deleted without being saved.

use std::{
    ffi::OsString,
    io::Write,
    os::unix::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicI32, AtomicU64, Ordering},
        mpsc::{Receiver, Sender, SyncSender, TryRecvError, TrySendError, channel, sync_channel},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use gettextrs::gettext;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, ExportMem, Offscreen,
            damage::OutputDamageTracker,
            element::{Id, Kind, solid::SolidColorRenderElement},
            gles::{GlesRenderer, GlesTexture},
            utils::CommitCounter,
        },
    },
    output::Output,
    utils::{Buffer, Physical, Point, Rectangle, Size, Transform},
};

use crate::{
    State,
    render::{CLEAR_COLOR, OutputElement, upright_size},
};

/// Frames a second: the rate of the direct keys, and the one the capture bar starts at.
pub const SLOW: u32 = 30;
/// Frames a second: the other rate the capture bar may choose.
pub const FAST: u32 = 60;
/// Frames waiting for the writer thread: more than this are dropped.
const QUEUE: usize = 3;
/// The free space, in bytes, below which the recording stops.
const FLOOR: u64 = 500 << 20;
/// How often the free space is looked at.
const FLOOR_EVERY: Duration = Duration::from_secs(3);
/// The outline's width, in pixels, outside the recorded area.
const OUTLINE: i32 = 2;
/// How long a hidden leftover must be unchanged before it is taken for a dead recording's.
const LEFTOVER_AGE: Duration = Duration::from_secs(60);

/// The program that encodes, by its full path: never looked up in `PATH`.
pub const FFMPEG: &str = "/usr/bin/ffmpeg";

/// How a recording ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Stopped by the user or by the lock, and saved.
    Saved,
    /// It could not be made or saved.
    Failed,
    /// Stopped for lack of disk space, and saved.
    DiskFull,
}

/// What is recorded besides the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sound {
    /// What the computer plays.
    pub computer: bool,
    pub microphone: bool,
}

impl Default for Sound {
    fn default() -> Self {
        Self {
            computer: true,
            microphone: false,
        }
    }
}

enum Ctl {
    Stop,
    Kill,
}

/// What a worker reports once, at its end.
struct Done {
    path: Option<PathBuf>,
    end: End,
}

/// The thread that owns the child, the clock and the file.
struct Worker {
    ctl: Sender<Ctl>,
    done: Receiver<Done>,
    thread: Option<JoinHandle<()>>,
    /// The child's pid while it lives, 0 before and after.
    pid: Arc<AtomicI32>,
    /// The end the user asked for, told with the file.
    end: End,
}

impl Drop for Worker {
    /// A recording whose state is dropped kills its child, and finishes nothing. The child is
    /// killed here too, not only asked of the thread: one stuck writing to a child that does not
    /// read would never hear it.
    fn drop(&mut self) {
        let _ = self.ctl.send(Ctl::Kill);
        let pid = self.pid.load(Ordering::SeqCst);
        if pid > 0 {
            // SAFETY: the pid of a child of the worker, which resets it to 0 once it has waited
            unsafe { libc::kill(pid, libc::SIGKILL) };
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Active {
    worker: Worker,
    frames: SyncSender<Vec<u8>>,
    recycled: Receiver<Vec<u8>>,
    output: Output,
    /// What is recorded, in the monitor's pixels, of even size.
    area: Rectangle<i32, Physical>,
    whole_monitor: bool,
    started: Instant,
    /// Frames a second.
    fps: u32,
    last: Option<Instant>,
    /// A frame is due but came too early: a timer asks for another check.
    pending: bool,
    next_floor_check: Instant,
    /// What the monitor was drawn into, and what it was last drawn as, from frame to frame: a
    /// still screen is not drawn again.
    texture: Option<GlesTexture>,
    tracker: Option<OutputDamageTracker>,
    dropped: Arc<AtomicU64>,
    written: Arc<AtomicU64>,
    /// How many frames were taken from the monitor.
    taken: u64,
    /// How long taking them took, in all: drawing what changed and reading the area.
    took: Duration,
    path: PathBuf,
    /// Whether the Koema Shells new enough were told it started, one id for the recording.
    id: u64,
}

pub struct Recording {
    /// The program that encodes: [`FFMPEG`]. Only a test sets another (a stand-in that reads the
    /// frames and writes a file): nothing in the environment or the configuration can.
    pub program: PathBuf,
    /// Where the videos go; none: the user's Videos folder. Set by tests, which must not write
    /// into the real one.
    pub folder: Option<PathBuf>,
    /// The Pulse server's socket; none: the one of the session. Set by tests.
    pub pulse_socket: Option<PathBuf>,
    /// The bytes free where `path` is. Set by tests.
    pub free_space: Box<dyn Fn(&Path) -> Option<u64>>,
    active: Option<Active>,
    finishing: Vec<(Worker, PathBuf)>,
    next_id: u64,
    /// What the Koema Shells new enough are to be told, once the loop sends it: the path and the
    /// end of the recordings that finished.
    pub(crate) stopped: Vec<(String, End)>,
    ids: [Id; 4],
}

impl Default for Recording {
    fn default() -> Self {
        Self {
            program: PathBuf::from(FFMPEG),
            folder: None,
            pulse_socket: None,
            free_space: Box::new(|path| free_space(path)),
            active: None,
            finishing: Vec::new(),
            next_id: 1,
            stopped: Vec::new(),
            ids: std::array::from_fn(|_| Id::new()),
        }
    }
}

impl Active {
    fn frame_nanos(&self) -> u64 {
        1_000_000_000 / u64::from(self.fps)
    }

    /// A frame needs this long after the last one (a monitor of 144 Hz is not recorded at 144).
    fn least_gap(&self) -> Duration {
        Duration::from_nanos(self.frame_nanos() * 9 / 10)
    }
}

impl Recording {
    /// Whether a recording is under way (not the one finishing its file).
    pub fn is_recording(&self) -> bool {
        self.active.is_some()
    }

    /// The frames written to the encoder and the frames dropped so far in the recording under
    /// way: the writer's and the queue's.
    pub fn frames(&self) -> Option<(u64, u64)> {
        let active = self.active.as_ref()?;
        Some((
            active.written.load(Ordering::Relaxed),
            active.dropped.load(Ordering::Relaxed),
        ))
    }

    /// How many frames were taken from the monitor in the recording under way.
    pub fn taken(&self) -> u64 {
        self.active.as_ref().map_or(0, |active| active.taken)
    }

    /// The id of the recording under way, told to the Koema Shells.
    pub(crate) fn active_id(&self) -> Option<u64> {
        self.active.as_ref().map(|active| active.id)
    }

    /// The seconds the recording under way has lasted.
    pub(crate) fn elapsed(&self) -> u32 {
        self.active
            .as_ref()
            .map_or(0, |active| active.started.elapsed().as_secs() as u32)
    }

    /// The mean time taking a frame from the monitor took in the recording under way, for the
    /// frames that were taken (a screen that did not change costs none).
    pub fn mean_cost_of_a_frame(&self) -> Option<Duration> {
        let active = self.active.as_ref().filter(|active| active.taken > 0)?;
        Some(active.took / active.taken as u32)
    }

    /// The final file of the recording under way.
    pub fn path(&self) -> Option<&Path> {
        self.active.as_ref().map(|active| active.path.as_path())
    }

    /// The monitor being recorded and its area, in the monitor's pixels.
    pub fn target(&self) -> Option<(&Output, Rectangle<i32, Physical>)> {
        self.active.as_ref().map(|active| (&active.output, active.area))
    }

    /// Whether a recording under way or finishing exists.
    pub fn busy(&self) -> bool {
        self.active.is_some() || !self.finishing.is_empty()
    }
}

impl State {
    /// Whether a recording of the screen is under way.
    pub(crate) fn is_recording(&self) -> bool {
        self.recording.is_recording()
    }

    /// Starts recording `area` of `output` (none: all of it), with `sound`. Nothing while
    /// locked or while another recording is under way.
    pub fn start_recording(
        &mut self,
        output: &Output,
        area: Option<Rectangle<i32, Physical>>,
        sound: Sound,
        fps: u32,
    ) {
        let fps = if fps == FAST { FAST } else { SLOW };
        if self.is_locked() || self.recording.active.is_some() {
            return;
        }
        let whole = Rectangle::from_size(upright_size(output));
        let wanted = area.and_then(|area| area.intersection(whole)).unwrap_or(whole);
        // H.264 with 4:2:0 needs an even width and height
        let area = Rectangle::new(
            wanted.loc,
            (wanted.size.w.max(2) & !1, wanted.size.h.max(2) & !1).into(),
        );
        let whole_monitor = area == whole;
        let Some(folder) = self.video_folder() else {
            eprintln!("Koema Comp: recording: no home");
            return self.recording_failed_to_start();
        };
        let Some((mkv, mp4)) = reserve(&folder) else {
            eprintln!("Koema Comp: recording: no file could be made in {}", folder.display());
            return self.recording_failed_to_start();
        };
        let (frames, queue) = sync_channel::<Vec<u8>>(QUEUE);
        let (recycle, recycled) = channel();
        let (ctl, ctl_in) = channel();
        let (done_out, done) = channel();
        let (written, dropped) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let pid = Arc::new(AtomicI32::new(0));
        let job = Job {
            program: self.recording.program.clone(),
            size: (area.size.w, area.size.h),
            mkv,
            mp4: mp4.clone(),
            sound,
            fps,
            pulse: pulse_socket(self.recording.pulse_socket.clone()),
            frames: queue,
            recycle,
            ctl: ctl_in,
            done: done_out,
            written: written.clone(),
            pid: pid.clone(),
        };
        let thread = std::thread::Builder::new()
            .name("koema-recording".into())
            .spawn(move || work(job));
        let Ok(thread) = thread else {
            eprintln!("Koema Comp: recording: no thread");
            return self.recording_failed_to_start();
        };
        let now = Instant::now();
        let id = self.recording.next_id;
        self.recording.next_id += 1;
        self.recording.active = Some(Active {
            worker: Worker {
                ctl,
                done,
                thread: Some(thread),
                pid,
                end: End::Saved,
            },
            frames,
            recycled,
            output: output.clone(),
            area,
            whole_monitor,
            started: now,
            fps,
            last: None,
            pending: true,
            next_floor_check: now + FLOOR_EVERY,
            texture: None,
            tracker: None,
            dropped,
            written,
            taken: 0,
            took: Duration::ZERO,
            path: mp4,
            id,
        });
        self.arm_recording_timer();
        self.tell_recording_started();
        // the first frame is drawn at once
        self.redraw_queued = true;
    }

    /// A recording that could not even start is told as failed, with no file.
    fn recording_failed_to_start(&mut self) {
        self.recording.stopped.push((String::new(), End::Failed));
        self.tell_recording_stopped();
    }

    /// Stops the recording under way, if one is, for `end`; what is recorded is saved. The
    /// file is finished off the loop, and the Koema Shell told once it is whole.
    pub fn stop_recording(&mut self, end: End) {
        let Some(mut active) = self.recording.active.take() else {
            return;
        };
        active.worker.end = end;
        let _ = active.worker.ctl.send(Ctl::Stop);
        // the end of the queue is what tells the writer there are no more frames
        let Active { worker, path, .. } = active;
        self.recording.finishing.push((worker, path));
        self.redraw_queued = true;
    }

    /// The monitor of the recording under way is gone, or the session is leaving it: it stops.
    pub(crate) fn recording_output_gone(&mut self, output: &Output) {
        if self.recording.target().is_some_and(|(o, _)| o == output) {
            self.stop_recording(End::Saved);
        }
    }

    /// What every dispatch of the loop does for the recording: the child that died, the files
    /// that were finished, the free space; and what the Koema Shells are to be told.
    pub(crate) fn recording_tick(&mut self) {
        if self.recording.active.is_none() && self.recording.finishing.is_empty() {
            return;
        }
        // the child died, or the writer gave up
        let died = self.recording.active.as_ref().and_then(|active| match active.worker.done.try_recv() {
            Ok(done) => Some(done.path),
            Err(TryRecvError::Disconnected) => Some(None),
            Err(TryRecvError::Empty) => None,
        });
        if let Some(saved) = died {
            // what the child made before it died is saved if it could be
            self.recording.active = None;
            let path = saved.map(|path| path.to_string_lossy().into_owned());
            self.recording.stopped.push((path.unwrap_or_default(), End::Failed));
            self.redraw_queued = true;
        }
        let mut finished = Vec::new();
        self.recording.finishing.retain_mut(|(worker, _)| match worker.done.try_recv() {
            Ok(done) => {
                // saved is what the file's end was; what asked for the stop says why it stopped
                let end = if done.end == End::Saved { worker.end } else { done.end };
                finished.push(Done { end, ..done });
                false
            }
            Err(TryRecvError::Disconnected) => {
                finished.push(Done {
                    path: None,
                    end: End::Failed,
                });
                false
            }
            Err(TryRecvError::Empty) => true,
        });
        for Done { path, end } in finished {
            let path = path.map(|path| path.to_string_lossy().into_owned());
            self.recording.stopped.push((path.unwrap_or_default(), end));
        }
        let floor = self.recording.active.as_mut().and_then(|active| {
            let now = Instant::now();
            (now >= active.next_floor_check).then(|| {
                active.next_floor_check = now + FLOOR_EVERY;
                active.path.clone()
            })
        });
        if let Some(path) = floor {
            let folder = path.parent().unwrap_or(Path::new("/"));
            if (self.recording.free_space)(folder).is_some_and(|free| free < FLOOR) {
                self.stop_recording(End::DiskFull);
            }
        }
        if self.recording.active.as_ref().is_some_and(|active| active.pending) {
            self.redraw_queued = true;
        }
        self.tell_recording_stopped();
        self.tell_recording_started();
    }

    /// Koema Comp is leaving: the recording stops and its file is finished, for as long as it
    /// takes within `wait`.
    pub fn finish_recordings(&mut self, wait: Duration) {
        self.stop_recording(End::Saved);
        let until = Instant::now() + wait;
        while !self.recording.finishing.is_empty() && Instant::now() < until {
            self.recording_tick();
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Starts the timer that asks for the next frame of a screen that moved between two, and
    /// ends with the recording. Without a loop (the tests) the loop's own dispatches do it.
    fn arm_recording_timer(&mut self) {
        use smithay::reexports::calloop::timer::{TimeoutAction, Timer};
        let Some(handle) = &self.loop_handle else {
            return;
        };
        let nanos = self.recording.active.as_ref().map_or(33_333_333, |a| a.frame_nanos());
        let timer = Timer::from_duration(Duration::from_nanos(nanos));
        let _ = handle.insert_source(timer, move |_, _, state| {
            state.recording_tick();
            if state.recording.busy() {
                TimeoutAction::ToDuration(Duration::from_nanos(nanos))
            } else {
                TimeoutAction::Drop
            }
        });
    }

    /// The videos folder of `user-dirs.dirs`, else `~/Vídeos`, and in it `Gravações de tela`.
    fn video_folder(&self) -> Option<PathBuf> {
        let base = match &self.recording.folder {
            Some(folder) => folder.clone(),
            None => videos_folder()?,
        };
        Some(base.join(gettext("Gravações de tela")))
    }

    /// The outline of the area being recorded, on `output`, outside the area: it is not part
    /// of the video, which never draws it (see [`crate::render`]). None for a whole monitor.
    pub(crate) fn recording_outline(&self, output: &Output) -> Vec<OutputElement> {
        let Some(active) = self.recording.active.as_ref().filter(|a| a.output == *output) else {
            return Vec::new();
        };
        if active.whole_monitor {
            return Vec::new();
        }
        let (Point { x, y, .. }, Size { w, h, .. }) = (active.area.loc, active.area.size);
        let rect = |x, y, w, h| Rectangle::<i32, Physical>::new((x, y).into(), (w, h).into());
        let sides = [
            rect(x - OUTLINE, y - OUTLINE, w + 2 * OUTLINE, OUTLINE),
            rect(x - OUTLINE, y + h, w + 2 * OUTLINE, OUTLINE),
            rect(x - OUTLINE, y, OUTLINE, h),
            rect(x + w, y, OUTLINE, h),
        ];
        sides
            .into_iter()
            .zip(&self.recording.ids)
            .map(|(side, id)| {
                OutputElement::Solid(SolidColorRenderElement::new(
                    id.clone(),
                    side,
                    CommitCounter::default(),
                    [1.0, 1.0, 1.0, 1.0],
                    Kind::Unspecified,
                ))
            })
            .collect()
    }
}

/// Takes a frame of the recording, if one is due: `elements` are what the monitor shows, with
/// the pointer first and without the capture bar, the dimming and the outline. A screen that
/// did not change since the last frame is not read again: the writer repeats the last one.
pub(crate) fn capture(
    state: &mut State,
    renderer: &mut GlesRenderer,
    elements: &[OutputElement],
    output: &Output,
) {
    if state.is_locked() {
        return;
    }
    let Some(active) = state.recording.active.as_mut().filter(|a| a.output == *output) else {
        return;
    };
    let now = Instant::now();
    if active.last.is_some_and(|last| now.duration_since(last) < active.least_gap()) {
        active.pending = true;
        return;
    }
    active.pending = false;
    let size = upright_size(output);
    let scale = output.current_scale().fractional_scale();
    // a new texture and tracker, with the first frame and when the monitor's mode changed
    let mut texture = active.texture.take().filter(|texture| {
        let kept = smithay::backend::renderer::Texture::size(texture);
        (kept.w, kept.h) == (size.w, size.h)
    });
    let fresh = texture.is_none();
    if fresh {
        texture = renderer
            .create_buffer(Fourcc::Abgr8888, Size::<i32, Buffer>::from((size.w, size.h)))
            .ok();
        active.tracker = Some(OutputDamageTracker::new(size, scale, Transform::Normal));
    }
    let (Some(mut texture), Some(tracker)) = (texture, active.tracker.as_mut()) else {
        eprintln!("Koema Comp: recording: no texture to draw the monitor in");
        return;
    };
    let region = Rectangle::<i32, Buffer>::new(
        (active.area.loc.x, active.area.loc.y).into(),
        (active.area.size.w, active.area.size.h).into(),
    );
    let read = (|| -> Result<Option<Vec<u8>>, Box<dyn std::error::Error>> {
        let mut framebuffer = renderer.bind(&mut texture)?;
        let result = tracker
            .render_output(renderer, &mut framebuffer, if fresh { 0 } else { 1 }, elements, CLEAR_COLOR)
            .map_err(|err| format!("{err:?}"))?;
        // nothing changed on the monitor, or nothing in the recorded area
        let changed = fresh
            || result.damage.is_some_and(|damage| {
                let whole = active.area.size.w == size.w && active.area.size.h == size.h;
                !damage.is_empty() && (whole || damage.iter().any(|d| d.overlaps(active.area)))
            });
        if !changed {
            return Ok(None);
        }
        let mapping = renderer.copy_framebuffer(&framebuffer, region, Fourcc::Abgr8888)?;
        let bytes = renderer.map_texture(&mapping)?;
        let mut frame = active.recycled.try_recv().unwrap_or_default();
        frame.clear();
        frame.extend_from_slice(bytes);
        Ok(Some(frame))
    })();
    active.texture = Some(texture);
    match read {
        Ok(Some(frame)) => {
            active.last = Some(now);
            active.taken += 1;
            active.took += now.elapsed();
            match active.frames.try_send(frame) {
                Ok(()) => {}
                // the encoder is behind: this frame is lost, the desktop does not wait
                Err(TrySendError::Full(_)) => {
                    active.dropped.fetch_add(1, Ordering::Relaxed);
                }
                Err(TrySendError::Disconnected(_)) => {}
            }
        }
        Ok(None) => active.last = Some(now),
        Err(err) => eprintln!("Koema Comp: recording: {err}"),
    }
}

/// The arguments of the encoder: the frames in through the pipe, the sound from Pulse.
fn encoder_args(size: (i32, i32), fps: u32, sources: &[&str], mkv: &Path) -> Vec<OsString> {
    let name = gettext("Gravação de tela");
    let mut args: Vec<OsString> = Vec::new();
    let mut push = |items: &[&str]| args.extend(items.iter().map(OsString::from));
    push(&["-hide_banner", "-loglevel", "error", "-nostdin", "-y"]);
    // the raw frames, stamped as they arrive, in step with the sound, which the wall clock stamps
    push(&["-use_wallclock_as_timestamps", "1", "-f", "rawvideo", "-pixel_format", "rgba"]);
    push(&["-video_size", &format!("{}x{}", size.0, size.1), "-framerate", &fps.to_string(), "-i", "-"]);
    for source in sources {
        push(&["-f", "pulse", "-name", &name, "-stream_name", &name]);
        push(&["-i", source]);
    }
    match sources.len() {
        0 => push(&["-map", "0:v"]),
        1 => push(&["-map", "0:v", "-map", "1:a", "-af", "aresample=async=1:first_pts=0"]),
        _ => push(&[
            "-filter_complex",
            "[1:a][2:a]amix=inputs=2:duration=longest:normalize=0,aresample=async=1:first_pts=0[a]",
            "-map",
            "0:v",
            "-map",
            "[a]",
        ]),
    }
    // Main profile and no B-frames: the phones' players refuse more
    push(&["-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-profile:v", "main"]);
    push(&["-bf", "0", "-pix_fmt", "yuv420p", "-r", &fps.to_string(), "-fps_mode", "cfr", "-g", &(fps * 2).to_string()]);
    if !sources.is_empty() {
        push(&["-c:a", "aac", "-b:a", "160k"]);
    }
    // the sound is cut where the video ends, and the encoder ends with the video pipe
    push(&["-shortest", "-f", "matroska"]);
    args.push(mkv.into());
    args
}

/// What the worker needs.
struct Job {
    program: PathBuf,
    size: (i32, i32),
    mkv: PathBuf,
    mp4: PathBuf,
    sound: Sound,
    fps: u32,
    pulse: Option<PathBuf>,
    frames: Receiver<Vec<u8>>,
    recycle: Sender<Vec<u8>>,
    ctl: Receiver<Ctl>,
    done: Sender<Done>,
    written: Arc<AtomicU64>,
    pid: Arc<AtomicI32>,
}

/// The thread of a recording: finds out which sounds can be had, starts the child, paces the
/// frames by the wall clock, and at the end finishes the file.
fn work(job: Job) {
    let end = run(&job);
    job.pid.store(0, Ordering::SeqCst);
    let _ = job.done.send(end);
}

fn run(job: &Job) -> Done {
    let failed = || Done {
        path: None,
        end: End::Failed,
    };
    // the sounds there are: with no Pulse server, or no device behind it, the video has none
    let wanted = [
        (job.sound.computer, "@DEFAULT_MONITOR@"),
        (job.sound.microphone, "default"),
    ];
    let sources: Vec<&str> = wanted
        .iter()
        .filter(|(on, source)| *on && job.pulse.is_some() && probe(&job.program, source))
        .map(|(_, source)| *source)
        .collect();
    let mut command = Command::new(&job.program);
    command
        .args(encoder_args(job.size, job.fps, &sources, &job.mkv))
        .stdin(Stdio::piped())
        .stdout(Stdio::null());
    // SAFETY: only async-signal-safe calls between fork and exec
    unsafe {
        command.pre_exec(|| {
            // the child dies with whoever started it: this thread lives as long as the child
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
            // Koema Comp blocks SIGINT and SIGTERM to read them as events, and a child inherits
            // the mask: the encoder would never hear the signal that ends it
            let mut none: libc::sigset_t = std::mem::zeroed();
            libc::sigemptyset(&mut none);
            libc::sigprocmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
            Ok(())
        });
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(err) => {
            eprintln!("Koema Comp: recording: {}: {err}", job.program.display());
            return failed();
        }
    };
    job.pid.store(child.id() as i32, Ordering::SeqCst);
    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return failed();
    };
    let mut next: Option<Instant> = None;
    let mut ticks = 0u32;
    let mut latest: Option<Vec<u8>> = None;
    let mut asked_to_stop = false;
    let died = 'pace: loop {
        // what the compositor says; the newest frame of what it sent
        match job.ctl.try_recv() {
            Ok(Ctl::Kill) | Err(TryRecvError::Disconnected) => {
                let _ = child.kill();
                let _ = child.wait();
                return failed();
            }
            Ok(Ctl::Stop) => asked_to_stop = true,
            Err(TryRecvError::Empty) => {}
        }
        loop {
            match job.frames.try_recv() {
                Ok(frame) => {
                    if let Some(old) = latest.replace(frame) {
                        let _ = job.recycle.send(old);
                    }
                }
                Err(_) => break,
            }
        }
        if asked_to_stop {
            // stopped before its first frame's time: the one frame there is is the video
            if let (0, Some(frame)) = (ticks, &latest) {
                let _ = stdin.write_all(frame);
                job.written.fetch_add(1, Ordering::Relaxed);
            }
            break 'pace false;
        }
        if let Some(frame) = &latest {
            let start = *next.get_or_insert_with(Instant::now);
            // one frame for each frame's time of wall clock; behind it, no wait
            let due = start + Duration::from_nanos(1_000_000_000 / u64::from(job.fps) * u64::from(ticks));
            let now = Instant::now();
            if due > now {
                std::thread::sleep((due - now).min(Duration::from_millis(5)));
                continue;
            }
            if stdin.write_all(frame).is_err() {
                break 'pace true;
            }
            ticks += 1;
            job.written.fetch_add(1, Ordering::Relaxed);
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
        if let Ok(Some(_)) = child.try_wait() {
            break 'pace true;
        }
    };
    drop(stdin);
    if died {
        // the encoder is gone: what it wrote is finished into a file if it can be
        let _ = child.wait();
        return Done {
            end: End::Failed,
            ..finish_file(&job.program, &job.mkv, &job.mp4)
        };
    }
    // the video pipe is closed, and `-shortest` ends the encoder with it even while a sound is
    // live (without it, it would go on); a signal and a kill are for one that does not
    if !wait_for(&mut child, Duration::from_secs(5)) {
        // SAFETY: the pid of a child of ours that was not waited for
        unsafe { libc::kill(child.id() as i32, libc::SIGINT) };
        if !wait_for(&mut child, Duration::from_secs(8)) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
    finish_file(&job.program, &job.mkv, &job.mp4)
}

/// Waits for `child` to end, up to `limit`.
fn wait_for(child: &mut Child, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    while Instant::now() < until {
        if let Ok(Some(_)) = child.try_wait() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

/// Whether `source` can be opened for a moment, which a Pulse server with no device behind it
/// refuses.
fn probe(program: &Path, source: &str) -> bool {
    Command::new(program)
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-f", "pulse", "-i", source])
        .args(["-t", "0.05", "-f", "null", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// `mkv` remuxed into `mp4`: copied, with its index first, under a hidden name that becomes the
/// `.mp4` only once whole; then the Matroska file goes. One that could not be remuxed stays,
/// for [`recover_leftovers`].
fn finish_file(program: &Path, mkv: &Path, mp4: &Path) -> Done {
    let part = hidden(mp4, ".part");
    // nothing was recorded: nothing to keep
    if std::fs::metadata(mkv).is_ok_and(|meta| meta.len() == 0) {
        let _ = std::fs::remove_file(mkv);
    }
    let made = std::fs::metadata(mkv).is_ok_and(|meta| meta.len() > 0)
        && Command::new(program)
            .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y", "-i"])
            .arg(mkv)
            .args(["-c", "copy", "-movflags", "+faststart", "-f", "mp4"])
            .arg(&part)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
        && std::fs::rename(&part, mp4).is_ok();
    if made {
        let _ = std::fs::remove_file(mkv);
        Done {
            path: Some(mp4.to_path_buf()),
            end: End::Saved,
        }
    } else {
        let _ = std::fs::remove_file(&part);
        Done {
            path: None,
            end: End::Failed,
        }
    }
}

/// `path` with a dot before its name and `suffix` after it: where it is kept hidden.
fn hidden(path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(".");
    name.push(path.file_name().unwrap_or_default());
    name.push(suffix);
    path.with_file_name(name)
}

/// The names of the next recording in `folder`, made if it is not there: the hidden Matroska
/// file, reserved so that no other takes the name, and the `.mp4`; "(2)" and on if the name is
/// taken.
fn reserve(folder: &Path) -> Option<(PathBuf, PathBuf)> {
    std::fs::create_dir_all(folder).ok()?;
    let now = gio::glib::DateTime::now_local().ok()?;
    let stem = gettext("Gravação de tela de {}").replace("{}", &now.format("%Y-%m-%d %H-%M-%S").ok()?);
    for number in 1.. {
        let name = match number {
            1 => format!("{stem}.mp4"),
            n => format!("{stem} ({n}).mp4"),
        };
        let mp4 = folder.join(name);
        let mkv = hidden(&mp4, ".mkv");
        if mp4.exists() {
            continue;
        }
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&mkv) {
            Ok(_) => return Some((mkv, mp4)),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

/// The Pulse server's socket if there is one to talk to: the session's, or `socket`.
fn pulse_socket(socket: Option<PathBuf>) -> Option<PathBuf> {
    let socket = socket.or_else(|| {
        let server = std::env::var("PULSE_SERVER").ok().filter(|s| !s.is_empty());
        match server {
            Some(server) => server.strip_prefix("unix:").map(PathBuf::from),
            None => {
                let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty())?;
                Some(PathBuf::from(runtime).join("pulse/native"))
            }
        }
    })?;
    std::os::unix::net::UnixStream::connect(&socket).ok().map(|_| socket)
}

/// The bytes a user can still write where `path` is.
fn free_space(path: &Path) -> Option<u64> {
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::zeroed();
    // SAFETY: `path` is a C string and `stat` has room for the answer
    if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: statvfs filled it
    let stat = unsafe { stat.assume_init() };
    Some(u64::from(stat.f_bavail) * stat.f_frsize)
}

/// The Videos folder as `user-dirs.dirs` says (what `xdg-user-dir VIDEOS` reads), else
/// `~/Vídeos`. None without a home.
fn videos_folder() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME").filter(|home| !home.is_empty())?);
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from);
    Some(videos_folder_in(&home, config))
}

/// [`videos_folder`] for a `home` and a configuration folder (none: `home/.config`).
fn videos_folder_in(home: &Path, config: Option<PathBuf>) -> PathBuf {
    let config = config.unwrap_or_else(|| home.join(".config"));
    let listed = std::fs::read_to_string(config.join("user-dirs.dirs")).unwrap_or_default();
    let line = listed
        .lines()
        .find_map(|line| line.trim().strip_prefix("XDG_VIDEOS_DIR="))
        .map(|value| value.trim().trim_matches('"'));
    match line {
        Some(dir) => match dir.strip_prefix("$HOME") {
            Some(rest) => home.join(rest.trim_start_matches('/')),
            None => PathBuf::from(dir),
        },
        None => home.join(gettext("Vídeos")),
    }
}

/// At the start: a hidden Matroska file in the recordings' folder that nothing wrote to for a
/// minute is what a Koema Comp that died left, and still plays. It is finished into an `.mp4`
/// (named as the recording was, with the hidden name's dot taken off) and, only then, goes.
/// One that cannot be finished is left where it is, for the user to find: nothing the user
/// recorded is deleted without being saved. Off the loop; returns how many it finished.
pub fn recover_leftovers(program: &Path) -> usize {
    let Some(folder) = videos_folder().map(|base| base.join(gettext("Gravações de tela"))) else {
        return 0;
    };
    recover_in(program, &folder)
}

fn recover_in(program: &Path, folder: &Path) -> usize {
    let Ok(dir) = std::fs::read_dir(folder) else {
        return 0;
    };
    let mut finished = 0;
    for entry in dir.flatten() {
        let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
        let idle = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age >= LEFTOVER_AGE));
        let Some(stem) = name.strip_prefix('.').and_then(|name| name.strip_suffix(".mp4.mkv")) else {
            continue;
        };
        if !idle {
            continue;
        }
        let mp4 = folder.join(format!("{stem}.mp4"));
        if !mp4.exists() && finish_file(program, &path, &mp4).path.is_some() {
            finished += 1;
        }
    }
    finished
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in for the encoder's remux: it copies the input to the output.
    fn copier(dir: &Path) -> PathBuf {
        let script = dir.join("copier.sh");
        std::fs::write(
            &script,
            "#!/bin/sh\nprev=''; in=''\nfor a in \"$@\"; do [ \"$prev\" = '-i' ] && in=\"$a\"; prev=\"$a\"; done\nfor last; do :; done\ncp \"$in\" \"$last\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        script
    }

    #[test]
    fn a_leftover_of_a_dead_koema_comp_is_finished_into_an_mp4_and_a_fresh_one_is_left_alone() {
        let root = std::env::temp_dir().join(format!("koema-comp-leftover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("Gravações de tela");
        std::fs::create_dir_all(&folder).unwrap();
        let old = folder.join(".Gravação de tela de 2026-01-01 10-00-00.mp4.mkv");
        let fresh = folder.join(".Gravação de tela de 2026-01-01 11-00-00.mp4.mkv");
        for file in [&old, &fresh] {
            std::fs::write(file, b"matroska").unwrap();
        }
        let long_ago = std::time::SystemTime::now() - Duration::from_secs(3600);
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(long_ago).unwrap();
        assert_eq!(recover_in(&copier(&root), &folder), 1);
        let finished = folder.join("Gravação de tela de 2026-01-01 10-00-00.mp4");
        assert_eq!(std::fs::read(&finished).unwrap(), b"matroska");
        assert!(!old.exists(), "finished, so the hidden file goes");
        assert!(fresh.exists(), "one being written now may be another session's: left alone");
        // one that cannot be finished is never deleted
        let broken = folder.join(".Gravação de tela de 2026-01-01 12-00-00.mp4.mkv");
        std::fs::write(&broken, b"x").unwrap();
        std::fs::File::options().write(true).open(&broken).unwrap().set_modified(long_ago).unwrap();
        assert_eq!(recover_in(Path::new("/bin/false"), &folder), 0);
        assert!(broken.exists(), "kept for the user to find");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_videos_folder_is_the_one_user_dirs_names_else_videos() {
        let root = std::env::temp_dir().join(format!("koema-comp-videos-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (home, config) = (root.join("home"), root.join("config"));
        std::fs::create_dir_all(&config).unwrap();
        assert_eq!(videos_folder_in(&home, None), home.join("Vídeos"), "no file");
        std::fs::write(
            config.join("user-dirs.dirs"),
            "XDG_PICTURES_DIR=\"$HOME/Fotos\"\nXDG_VIDEOS_DIR=\"$HOME/Filmes\"\n",
        )
        .unwrap();
        assert_eq!(videos_folder_in(&home, Some(config.clone())), home.join("Filmes"));
        std::fs::write(config.join("user-dirs.dirs"), "XDG_VIDEOS_DIR=\"/media/filmes\"\n").unwrap();
        assert_eq!(videos_folder_in(&home, Some(config)), PathBuf::from("/media/filmes"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_hidden_names_are_the_files_with_a_dot() {
        let mp4 = Path::new("/v/Gravação de tela de 2026.mp4");
        assert_eq!(hidden(mp4, ".mkv"), Path::new("/v/.Gravação de tela de 2026.mp4.mkv"));
        assert_eq!(hidden(mp4, ".part"), Path::new("/v/.Gravação de tela de 2026.mp4.part"));
    }

    #[test]
    fn the_encoder_gets_the_sounds_asked_for_and_the_size() {
        let args = |sources: &[&str]| -> Vec<String> {
            encoder_args((1920, 1080), 30, sources, Path::new("/v/.a.mkv"))
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        };
        let silent = args(&[]);
        assert!(silent.contains(&"1920x1080".into()) && !silent.iter().any(|a| a == "pulse"));
        assert!(!silent.iter().any(|a| a == "aac"), "no sound track in a silent video");
        let both = args(&["@DEFAULT_MONITOR@", "default"]);
        assert_eq!(both.iter().filter(|a| *a == "pulse").count(), 2);
        assert!(both.iter().any(|a| a.contains("amix")), "mixed into one track");
        assert!(both.iter().any(|a| a == "Gravação de tela"), "a name the user understands");
        assert_eq!(both.last().unwrap(), "/v/.a.mkv");
    }
}
