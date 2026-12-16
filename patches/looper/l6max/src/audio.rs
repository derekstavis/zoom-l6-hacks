//! AudioProcess moves blocks between the firmware planes and the shared ring.
//! The lower-priority storage task owns file handles and the ring allocation.
use core::ptr::{self, NonNull};
use core::sync::atomic::{
    AtomicBool, AtomicPtr, AtomicU32,
    Ordering::{Acquire, Relaxed, Release},
};

use super::{
    project::{Folder, ProjectPage, SavedPart, SavedProject},
    *,
};

const RATE: u32 = 48_000;
const BLOCK: u32 = 64;
const CAPACITY: u32 = 4096;
const MASK: u32 = CAPACITY - 1;
const LOAD_CHUNK: u32 = 1024;
const SCALE: f32 = 2_147_483_648.0;
pub(super) const MIN_FRAMES: u32 = RATE / 4;
pub(super) const MAX_FRAMES: u32 = RATE * 60;
const KIND: u32 = 7;
const PLAY: u32 = 1;
const RECORD: u32 = 2;
const FINISH: u32 = 3;
const BROWSE: u32 = 4;
const SELECT: u32 = 5;
const NEW: u32 = 6;
const MODIFY: u32 = 7;

#[derive(Clone, Copy)]
pub(super) enum Change {
    Save,
    Undo,
    Clear(u8),
}

#[derive(Clone, Copy)]
pub(super) struct Controls {
    levels: [u8; PART_COUNT],
    sources: [u8; PART_COUNT],
    muted: u8,
}

impl Controls {
    fn from_state(state: &State) -> Self {
        let mut muted = 0;
        for (index, part) in state.take.parts.iter().enumerate() {
            muted |= u8::from(part.muted) << index;
        }
        Self {
            levels: state.take.parts.map(|part| part.level),
            sources: state.take.parts.map(|part| part.source),
            muted,
        }
    }

    fn apply(self, project: &mut SavedProject) {
        for (index, part) in project.parts.iter_mut().enumerate() {
            part.level = self.levels[index];
            part.muted = self.muted & (1 << index) != 0;
            if part.revision == 0 && matches!(self.sources[index], 1..=4) {
                part.source = self.sources[index];
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct History {
    index: usize,
    before: SavedPart,
    after: SavedPart,
    undone: bool,
}

impl History {
    fn new(index: usize, before: SavedPart, after: SavedPart) -> Self {
        Self {
            index,
            before,
            after,
            undone: false,
        }
    }

    fn toggle(self, project: &mut SavedProject) -> Self {
        let part = &mut project.parts[self.index];
        let target = if self.undone { self.after } else { self.before };
        part.revision = target.revision;
        part.source = target.source;
        Self {
            undone: !self.undone,
            ..self
        }
    }
}

pub(super) fn update_edit(state: &mut State, project: SavedProject, history: History, now: u32) {
    let index = history.index;
    let media = project.parts[index];
    state.take.parts[index].source = media.source;
    state.take.parts[index].passes = u8::from(media.revision != 0);
    state.undo_part = index;
    state.can_undo = true;
    state.redo = history.undone;
    state.show_status(
        if history.undone {
            Status::Undo
        } else {
            Status::Redo
        },
        now,
    );
}

#[derive(Clone, Copy)]
pub(super) enum ProjectCommand {
    Browse {
        anchor: Option<Folder>,
        reverse: bool,
    },
    Select(Folder),
    New,
    Modify(Change, Controls),
}

#[derive(Clone, Copy)]
pub(super) enum ProjectReply {
    Page(ProjectPage),
    Selected(Folder, SavedProject),
    Edited(SavedProject, History),
    Saved(SavedProject, Change),
    Empty,
    Unavailable,
}

// UI publishes the arguments before REQUEST. The worker publishes its reply
// before releasing BUSY. A cancelled request keeps its slot until that release.
#[unsafe(link_section = ".data.looper")]
static BUSY: AtomicBool = AtomicBool::new(false);
#[unsafe(link_section = ".data.looper")]
static mut PROJECT_COMMAND: ProjectCommand = ProjectCommand::New;
#[unsafe(link_section = ".data.looper")]
static mut PROJECT_REPLY: ProjectReply = ProjectReply::Unavailable;
#[unsafe(link_section = ".data.looper")]
static mut SAVED_FOLDER: Folder = Folder::DEMO;
#[unsafe(link_section = ".data.looper")]
static mut CREATED_PROJECT: SavedProject = SavedProject::EMPTY;
#[unsafe(link_section = ".data.looper")]
static LEVELS: [AtomicU32; PART_COUNT] = [const { AtomicU32::new(10) }; PART_COUNT];

pub(super) fn project_command(command: ProjectCommand) -> bool {
    if REQUEST.load(Relaxed) & KIND != 0 || BUSY.load(Acquire) || !unsafe { ensure_worker() } {
        return false;
    }
    let kind = match command {
        ProjectCommand::Browse { .. } => BROWSE,
        ProjectCommand::Select(_) => SELECT,
        ProjectCommand::New => NEW,
        ProjectCommand::Modify(..) => MODIFY,
    };
    unsafe { (&raw mut PROJECT_COMMAND).write(command) };
    BUSY.store(true, Relaxed);
    start_request(kind);
    true
}

fn project_request() -> bool {
    matches!(REQUEST.load(Relaxed) & KIND, BROWSE | SELECT | NEW | MODIFY)
}

pub(super) fn project_busy() -> bool {
    project_request() || BUSY.load(Acquire)
}

pub(super) fn project_reply() -> Option<&'static ProjectReply> {
    if !project_request() || BUSY.load(Acquire) {
        return None;
    }
    let reply = unsafe { &*(&raw const PROJECT_REPLY) };
    REQUEST.store(REQUEST.load(Relaxed) & !KIND, Release);
    Some(reply)
}

const MONO_FORMAT: [u8; 16] = [3, 0, 1, 0, 128, 187, 0, 0, 0, 238, 2, 0, 4, 0, 32, 0];

macro_rules! counter {
    ($($name:ident),+) => {$(
        #[unsafe(link_section = ".data.looper")]
        static $name: AtomicU32 = AtomicU32::new(0);
    )+};
}
counter!(
    REQUEST,
    ACTIVE,
    FAILED,
    SAVED,
    SOURCE,
    OVERRUN,
    RESTART,
    LENGTH,
    POSITION,
    READ,
    WRITTEN,
    MUTED,
    MUTE_REQUEST,
    CAPTURE_PART,
    RESTORE_SETTINGS,
    PLAY_APPLIED,
    WORKING
);
#[path = "overdub.rs"]
mod overdub;

#[unsafe(link_section = ".data.looper")]
static RING: AtomicPtr<f32> = AtomicPtr::new(ptr::null_mut());

// Only the UI task creates the worker. Its semaphore is never deleted while
// the worker can use it. A failed spawn gives ownership back to the UI.
#[unsafe(link_section = ".data.looper")]
static mut WAKE: Option<Semaphore> = None;

fn playable() -> bool {
    unsafe { sd_card_reader_mode.read() == 0 && rec_mode.read() == 0 }
}

pub(super) fn play_stop(state: &mut State, now: u32) {
    match REQUEST.load(Relaxed) & KIND {
        PLAY => {
            state.stop();
            state.status = Status::None;
            if state.project_dirty {
                modify(state, Change::Save);
            }
            return;
        }
        RECORD => {
            finish(state, now, false);
            return;
        }
        FINISH | BROWSE | SELECT | NEW | MODIFY => return,
        _ => {}
    }
    if BUSY.load(Acquire) || WORKING.load(Acquire) != 0 || !unsafe { ensure_worker() } {
        state.show_status(Status::ClipUnavailable, now);
        return;
    }
    start_playback(state);
    state.show_status(Status::LoadingClip, now);
}

pub(super) fn modify(state: &State, change: Change) -> bool {
    project_command(ProjectCommand::Modify(change, Controls::from_state(state)))
}

pub(super) fn undo(state: &State) {
    if !state.can_undo {
        return;
    }
    match REQUEST.load(Relaxed) & KIND {
        0 => {
            modify(state, Change::Undo);
        }
        PLAY => overdub::undo(),
        _ => {}
    }
}

fn start_playback(state: &State) {
    let mut muted = 0;
    for (index, part) in state.take.parts.iter().enumerate() {
        muted |= u32::from(part.muted) << index;
        LEVELS[index].store(u32::from(part.level), Relaxed);
    }
    RESTORE_SETTINGS.store(u32::from(state.take.length == 0), Relaxed);
    PLAY_APPLIED.store(0, Relaxed);
    MUTED.store(muted, Relaxed);
    MUTE_REQUEST.store(muted, Relaxed);
    start_request(PLAY);
}

pub(super) fn record(state: &mut State, now: u32) {
    match REQUEST.load(Relaxed) & KIND {
        RECORD => {
            finish(state, now, true);
            return;
        }
        PLAY if overdub::toggle() => return,
        FINISH => return,
        _ => {}
    }
    let index = state.target;
    let source = state.take.parts[index].source;
    if BUSY.load(Acquire) || !matches!(source, 1..=4) || !unsafe { ensure_worker() } {
        state.show_status(Status::CaptureUnavailable, now);
        return;
    }
    state.capture_part = index;
    match REQUEST.load(Relaxed) & KIND {
        PLAY => overdub::queue(index, source),
        0 if WORKING.load(Acquire) != 0 => return,
        0 if state.take.length != 0 => {
            overdub::queue(index, source);
            start_playback(state);
        }
        0 => {
            CAPTURE_PART.store(index as u32, Relaxed);
            SOURCE.store(u32::from(source), Relaxed);
            LEVELS[index].store(u32::from(state.take.parts[index].level), Relaxed);
            start_request(RECORD);
            state.show_status(Status::PreparingCapture, now);
        }
        _ => {}
    }
}

fn start_request(kind: u32) {
    let sequence = (REQUEST.load(Relaxed) & !KIND)
        .wrapping_add(KIND + 1)
        .max(KIND + 1);
    REQUEST.store(sequence | kind, Release);
    unsafe { (&*(&raw const WAKE)).as_ref().unwrap().give() };
}

fn finish(state: &mut State, now: u32, restart: bool) {
    RESTART.store(u32::from(restart), Relaxed);
    let request = REQUEST.load(Relaxed);
    REQUEST.store((request & !KIND) | FINISH, Release);
    state.show_status(Status::SavingTake, now);
}

unsafe fn ensure_worker() -> bool {
    unsafe {
        if (&*(&raw const WAKE)).is_some() {
            return true;
        }
        let Some(wake) = Semaphore::new_empty() else {
            return false;
        };
        (&raw mut WAKE).write(Some(wake));
        if spawn_task(worker, c"LoopSD", 2048, ptr::null_mut(), 12).is_err() {
            (&mut *(&raw mut WAKE)).take().unwrap().delete();
            return false;
        }
        true
    }
}

pub(super) fn stop() {
    let request = REQUEST.load(Relaxed);
    if !matches!(request & KIND, BROWSE | SELECT | NEW | MODIFY) {
        REQUEST.store(request & !KIND, Release);
    }
}

pub(super) fn update(state: &mut State, now: u32) -> bool {
    let request = REQUEST.load(Relaxed);
    let kind = request & KIND;
    if kind == 0 || project_request() {
        return false;
    }
    let sequence = request & !KIND;
    if FAILED.load(Acquire) == sequence {
        state.stop();
        state.show_status(
            if kind == PLAY {
                Status::ClipUnavailable
            } else {
                Status::SaveFailed
            },
            now,
        );
        return true;
    }
    if kind != PLAY {
        return update_capture(state, now, sequence, kind);
    }
    if ACTIVE.load(Acquire) != request {
        let changed = state.status != Status::LoadingClip;
        state.status = Status::LoadingClip;
        return changed;
    }
    let length = LENGTH.load(Relaxed);
    let position = POSITION.load(Relaxed);
    let phase = (position * 24 / length) as u8;
    let seconds = position / RATE;
    let muted = MUTED.load(Relaxed) as u8;
    let pending = muted ^ MUTE_REQUEST.load(Relaxed) as u8;
    let starting = PLAY_APPLIED.swap(1, Relaxed) == 0;
    if starting {
        let loaded = unsafe { (&raw const CREATED_PROJECT).read() }.take();
        if RESTORE_SETTINGS.load(Relaxed) != 0 {
            state.take = loaded;
        } else {
            for (part, saved) in state.take.parts.iter_mut().zip(loaded.parts) {
                if saved.passes != 0 {
                    part.source = saved.source;
                    part.passes = part.passes.max(1);
                }
            }
            state.take.length = loaded.length;
        }
    }
    let (transport, finished) = overdub::update(state, now);
    let mut changed = starting
        || finished
        || state.transport != transport
        || state.phase != phase
        || state.elapsed_seconds != seconds
        || state.pending_mute != pending;
    if state.status == Status::LoadingClip {
        state.status = Status::None;
        changed = true;
    }
    state.transport = transport;
    state.phase = phase;
    state.elapsed_seconds = seconds;
    state.pending_mute = pending;
    for (index, part) in state.take.parts.iter_mut().enumerate() {
        let value = muted & (1 << index) != 0;
        changed |= part.muted != value;
        state.project_dirty |= part.muted != value;
        part.muted = value;
        LEVELS[index].store(u32::from(part.level), Relaxed);
    }
    changed
}

fn update_capture(state: &mut State, now: u32, sequence: u32, kind: u32) -> bool {
    if SAVED.load(Acquire) == sequence {
        let restart = kind == FINISH && RESTART.load(Relaxed) != 0;
        state.project = Some(unsafe { (&raw const SAVED_FOLDER).read() });
        state.stop();
        state.take = unsafe { (&raw const CREATED_PROJECT).read() }.take();
        state.project_dirty = false;
        state.can_undo = true;
        state.redo = false;
        state.undo_part = state.capture_part;
        state.show_status(Status::TakeSaved, now);
        if restart {
            play_stop(state, now);
        }
        return true;
    }
    let active = ACTIVE.load(Acquire) == sequence | RECORD;
    let (transport, status) = if kind == FINISH || (active && WRITTEN.load(Relaxed) == MAX_FRAMES) {
        (Transport::Stopped, Status::SavingTake)
    } else if active {
        (Transport::Recording, Status::None)
    } else {
        (Transport::Stopped, Status::PreparingCapture)
    };
    let seconds = if transport == Transport::Recording {
        WRITTEN.load(Relaxed) / RATE
    } else {
        0
    };
    let changed =
        state.transport != transport || state.status != status || state.elapsed_seconds != seconds;
    state.transport = transport;
    state.status = status;
    state.elapsed_seconds = seconds;
    changed
}

pub(super) fn mute(state: &mut State, index: usize) {
    let part = &mut state.take.parts[index];
    if part.passes == 0 {
        return;
    }
    if REQUEST.load(Relaxed) & KIND == PLAY {
        MUTE_REQUEST.fetch_xor(1 << index, Relaxed);
    } else if state.transport == Transport::Stopped {
        part.muted = !part.muted;
        state.project_dirty = true;
    }
}

#[function_entry_hook(dsp_live_ainr_veneer)]
unsafe fn looper_output(input: *mut f32, output: *mut f32, plane: u32) -> u32 {
    let result = hook_continue(input, output, plane);
    let request = REQUEST.load(Acquire);
    if request & KIND == PLAY
        && ACTIVE.load(Acquire) == request
        && plane == 1
        && input == output
        && output
            == dsp_live_ainr_planes
                .address()
                .wrapping_add(BLOCK as usize * 4) as *mut f32
        && playable()
    {
        unsafe { mix_block(output) };
    }
    result
}

#[function_entry_hook(dsp_live_frame_mixer)]
unsafe fn looper_input() {
    let request = REQUEST.load(Acquire);
    if request & KIND == RECORD && ACTIVE.load(Acquire) == request && playable() {
        let written = WRITTEN.load(Relaxed);
        if written < MAX_FRAMES {
            if written.wrapping_sub(READ.load(Acquire)) <= CAPACITY - BLOCK {
                let ring = RING.load(Relaxed);
                let source = SOURCE.load(Relaxed) - 1;
                let plane = (dsp_live_input_planes.address() as *const f32)
                    .wrapping_add((source * BLOCK) as usize);
                let destination = ring.wrapping_add((written & MASK) as usize);
                for frame in 0..BLOCK as usize {
                    unsafe {
                        destination
                            .add(frame)
                            .write(plane.add(frame).read() * (1.0 / SCALE))
                    };
                }
                WRITTEN.store(written + BLOCK, Release);
            } else {
                OVERRUN.store(1, Release);
            }
        }
    } else if request & KIND == PLAY && ACTIVE.load(Acquire) == request {
        unsafe { overdub::tap_input() };
    }
    hook_continue()
}

unsafe fn mix_block(right: *mut f32) {
    let read = READ.load(Relaxed);
    if WRITTEN.load(Acquire).wrapping_sub(read) < BLOCK {
        return;
    }
    let left = dsp_live_ainr_planes.address() as *mut f32;
    let ring = RING.load(Relaxed);
    let length = LENGTH.load(Relaxed);
    let mut position = POSITION.load(Relaxed);
    let mut muted = MUTED.load(Relaxed);
    let scales = LEVELS
        .each_ref()
        .map(|level| SCALE * (level.load(Relaxed) as f32 * 0.1));
    unsafe { overdub::capture_block(position, length) };
    for frame in 0..BLOCK {
        let slot = ((read.wrapping_add(frame)) & MASK) as usize;
        let mut sample = 0.0;
        for (part, scale) in scales.iter().enumerate() {
            if muted & (1 << part) == 0 {
                sample += unsafe { *ring.add(part * CAPACITY as usize + slot) } * scale;
            }
        }
        unsafe {
            *left.add(frame as usize) += sample;
            *right.add(frame as usize) += sample;
        }
        position += 1;
        if position == length {
            position = 0;
            muted = MUTE_REQUEST.load(Relaxed);
        }
    }
    POSITION.store(position, Relaxed);
    MUTED.store(muted, Relaxed);
    let read = read.wrapping_add(BLOCK);
    READ.store(read, Release);
    overdub::audible(read);
}

unsafe extern "C" fn worker(_: *mut u8) {
    let wake = unsafe { (&*(&raw const WAKE)).as_ref().unwrap() };
    let mut handled = 0;
    let mut folder = Some(Folder::DEMO);
    let mut history = None;
    loop {
        let request = REQUEST.load(Acquire);
        let sequence = request & !KIND;
        let kind = request & KIND;
        if sequence != handled && matches!(kind, BROWSE | SELECT | NEW | MODIFY) {
            handled = sequence;
            unsafe { handle_project(request, &mut folder, &mut history) };
        } else if sequence != handled && kind != 0 {
            handled = sequence;
            WORKING.store(1, Release);
            let result = match kind {
                PLAY => match folder {
                    Some(name) => unsafe { play_file(wake, request, name, &mut history) },
                    None => Err(()),
                },
                RECORD => unsafe { record_file(wake, request, &mut folder, &mut history) },
                _ => Err(()),
            };
            // This task has lower priority than AudioProcess on single-core
            // MAIN. A block already using the ring finishes before we free it.
            ACTIVE.store(0, Release);
            if kind == PLAY {
                unsafe { overdub::release() };
            }
            let ring = RING.swap(ptr::null_mut(), Relaxed);
            if !ring.is_null() {
                unsafe { vPortFree(ring.cast()) };
            }
            WORKING.store(0, Release);
            if result.is_err() {
                FAILED.store(sequence, Release);
            } else if kind == RECORD && REQUEST.load(Acquire) & KIND != 0 {
                SAVED.store(sequence, Release);
            }
        } else {
            unsafe { wake.take(10) };
        }
    }
}

unsafe fn handle_project(
    request: u32,
    current: &mut Option<Folder>,
    history: &mut Option<History>,
) {
    let command = unsafe { (&raw const PROJECT_COMMAND).read() };
    let result = match command {
        ProjectCommand::New => ProjectReply::Empty,
        _ if !playable() || unsafe { fs_ready() } == 0 => ProjectReply::Unavailable,
        ProjectCommand::Browse { anchor, reverse } => {
            match unsafe { ProjectPage::load(anchor, reverse) } {
                Ok(page) => ProjectReply::Page(page),
                Err(()) => ProjectReply::Unavailable,
            }
        }
        ProjectCommand::Select(name) => match unsafe { SavedProject::load(name) } {
            Some(take) => ProjectReply::Selected(name, take),
            None => ProjectReply::Unavailable,
        },
        ProjectCommand::Modify(change, controls) => {
            match unsafe { modify_project(*current, history, change, controls) } {
                Ok(reply) => reply,
                Err(()) => ProjectReply::Unavailable,
            }
        }
    };
    if REQUEST.load(Acquire) == request {
        match result {
            ProjectReply::Empty => {
                *current = None;
                *history = None;
            }
            ProjectReply::Selected(folder, _) => {
                *current = Some(folder);
                *history = None;
            }
            _ => {}
        }
        unsafe { (&raw mut PROJECT_REPLY).write(result) };
    }
    BUSY.store(false, Release);
    // Native menus can reclaim the recorder timer while they are displayed.
    // Deliver the result through the same UI queue used by that timer.
    refresh();
}

unsafe fn modify_project(
    folder: Option<Folder>,
    history: &mut Option<History>,
    change: Change,
    controls: Controls,
) -> Result<ProjectReply, ()> {
    let folder = folder.ok_or(())?;
    let project = unsafe { SavedProject::load(folder) }.ok_or(())?;
    let mut next = project.next()?;
    controls.apply(&mut next);
    let edit = match change {
        Change::Save => None,
        Change::Clear(mask) => {
            for (index, part) in next.parts.iter_mut().enumerate() {
                if mask & (1 << index) != 0 {
                    part.revision = 0;
                    part.muted = false;
                }
            }
            None
        }
        Change::Undo => Some(history.ok_or(())?.toggle(&mut next)),
    };
    unsafe { next.save(folder)? };
    match edit {
        Some(edit) => {
            *history = Some(edit);
            Ok(ProjectReply::Edited(next, edit))
        }
        _ => {
            if matches!(change, Change::Clear(_)) {
                *history = None;
            }
            Ok(ProjectReply::Saved(next, change))
        }
    }
}

struct Reader {
    file: Option<File>,
    start: u32,
}

impl Reader {
    unsafe fn open(path: &[u16], expected: u32) -> Result<(Self, u32), ()> {
        let file = unsafe { File::open_read(path.as_ptr()) }.map_err(|_| ())?;
        let mut reader = Self {
            file: Some(file),
            start: 0,
        };
        let (start, length) = unsafe { read_wave(reader.file.as_mut().unwrap()) }?;
        if expected != 0 && expected != length {
            return Err(());
        }
        reader.start = start;
        Ok((reader, length))
    }

    unsafe fn read(&mut self, position: u32, samples: &mut [f32]) -> Result<(), ()> {
        let file = self.file.as_mut().unwrap();
        if position == 0 {
            unsafe { file.seek_from_start(self.start as i32) }.map_err(|_| ())?;
        }
        let bytes = unsafe {
            core::slice::from_raw_parts_mut(samples.as_mut_ptr().cast(), samples.len() * 4)
        };
        unsafe { read_exact(file, bytes) }?;
        if samples
            .iter()
            .any(|sample| !sample.is_finite() || sample.abs() > 8.0)
        {
            return Err(());
        }
        Ok(())
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            let _ = unsafe { file.close() };
        }
    }
}

unsafe fn play_file(
    wake: &Semaphore,
    request: u32,
    folder: Folder,
    history: &mut Option<History>,
) -> Result<(), ()> {
    if !playable() || unsafe { fs_ready() } == 0 {
        return Err(());
    }
    let mut readers: [Option<Reader>; PART_COUNT] = [const { None }; PART_COUNT];
    let project = if let Some(project) = unsafe { SavedProject::load(folder) } {
        for (index, part) in project.parts.iter().enumerate() {
            if part.revision != 0 {
                readers[index] =
                    Some(unsafe { Reader::open(&part.media(folder, index), project.frames) }?.0);
            }
        }
        project
    } else if folder == Folder::DEMO {
        let (reader, frames) = unsafe { Reader::open(&folder.path(b"A.WAV"), 0) }?;
        readers[0] = Some(reader);
        let mut project = SavedProject {
            frames,
            ..SavedProject::EMPTY
        };
        // The imported demo is a playback fallback, not a saved generation.
        project.parts[0].revision = 1;
        project
    } else {
        return Err(());
    };
    if RESTORE_SETTINGS.load(Relaxed) != 0 {
        let mut muted = 0;
        for (index, part) in project.parts.iter().enumerate() {
            LEVELS[index].store(u32::from(part.level), Relaxed);
            muted |= u32::from(part.muted) << index;
        }
        MUTED.store(muted, Relaxed);
        MUTE_REQUEST.store(muted, Relaxed);
    }
    unsafe { (&raw mut CREATED_PROJECT).write(project) };
    let result = unsafe { stream(&mut readers, wake, request, folder, project, history) };
    ACTIVE.store(0, Release);
    result
}

unsafe fn record_file(
    wake: &Semaphore,
    request: u32,
    current: &mut Option<Folder>,
    history: &mut Option<History>,
) -> Result<(), ()> {
    if !playable() || unsafe { fs_ready() } == 0 {
        return Err(());
    }
    let folder = match *current {
        Some(existing) => existing,
        None => unsafe { project::new_folder()? },
    };
    unsafe { project::ensure_directory(folder)? };
    if unsafe { SavedProject::load(folder) }.is_some() {
        return Err(());
    }
    let mut project = SavedProject::EMPTY.next()?;
    let index = CAPTURE_PART.load(Relaxed) as usize;
    project.parts[index] = SavedPart {
        revision: project.generation,
        source: SOURCE.load(Relaxed) as u8,
        level: LEVELS[index].load(Relaxed) as u8,
        muted: false,
    };
    if REQUEST.load(Acquire) != request {
        return Err(());
    }
    let mut file = unsafe { File::create(project.parts[index].media(folder, index).as_ptr()) }
        .map_err(|_| ())?;
    let result = unsafe { write_take(&mut file, wake, request) };
    ACTIVE.store(0, Release);
    let close = unsafe { file.close() }.map_err(|_| ());
    project.frames = result.and_then(|frames| close.map(|()| frames))?;
    let pending = REQUEST.load(Acquire);
    if pending & !KIND != request & !KIND
        || pending & KIND == 0
        || !playable()
        || unsafe { fs_ready() } == 0
    {
        return Err(());
    }
    unsafe { project.save(folder)? };
    *current = Some(folder);
    *history = Some(History::new(
        index,
        SavedProject::EMPTY.parts[index],
        project.parts[index],
    ));
    unsafe { (&raw mut SAVED_FOLDER).write(folder) };
    unsafe { (&raw mut CREATED_PROJECT).write(project) };
    Ok(())
}

unsafe fn write_take(file: &mut File, wake: &Semaphore, request: u32) -> Result<u32, ()> {
    // A provisional file has no valid RIFF header and no manifest reference.
    unsafe { file.write_all(&[0; 44]) }.map_err(|_| ())?;
    let ring =
        NonNull::new(unsafe { pvPortMalloc((CAPACITY * 4) as usize) }.cast::<f32>()).ok_or(())?;
    RING.store(ring.as_ptr(), Relaxed);
    READ.store(0, Relaxed);
    WRITTEN.store(0, Relaxed);
    OVERRUN.store(0, Relaxed);
    ACTIVE.store(request, Release);

    let mut read = 0;
    loop {
        let pending = REQUEST.load(Acquire);
        let written = WRITTEN.load(Acquire);
        let finishing = pending == (request & !KIND) | FINISH || written == MAX_FRAMES;
        if (pending != request && !finishing)
            || OVERRUN.load(Acquire) != 0
            || !playable()
            || unsafe { fs_ready() } == 0
        {
            return Err(());
        }
        let available = written - read;
        if available == 0 && finishing {
            break;
        }
        if available < LOAD_CHUNK && !finishing {
            unsafe { wake.take(2) };
            continue;
        }
        let slot = read & MASK;
        let count = available.min(CAPACITY - slot).min(LOAD_CHUNK);
        let samples = unsafe {
            core::slice::from_raw_parts(
                ring.as_ptr().add(slot as usize).cast::<u8>(),
                (4 * count) as usize,
            )
        };
        unsafe { file.write_all(samples) }.map_err(|_| ())?;
        read += count;
        READ.store(read, Release);
    }
    if read < MIN_FRAMES {
        return Err(());
    }
    unsafe { write_header(file, read)? };
    Ok(read)
}

unsafe fn write_header(file: &mut File, frames: u32) -> Result<(), ()> {
    let mut header = *b"RIFF....WAVEfmt ....................data....";
    for (byte, value) in header[4..8]
        .iter_mut()
        .zip((36 + frames * 4).to_le_bytes().iter())
    {
        *byte = *value;
    }
    for (byte, value) in header[16..20].iter_mut().zip(16u32.to_le_bytes().iter()) {
        *byte = *value;
    }
    for (byte, value) in header[20..36].iter_mut().zip(MONO_FORMAT.iter()) {
        *byte = *value;
    }
    for (byte, value) in header[40..44]
        .iter_mut()
        .zip((frames * 4).to_le_bytes().iter())
    {
        *byte = *value;
    }
    unsafe { file.seek_from_start(0) }.map_err(|_| ())?;
    unsafe { file.write_all(&header) }.map_err(|_| ())
}

unsafe fn stream(
    readers: &mut [Option<Reader>; PART_COUNT],
    wake: &Semaphore,
    request: u32,
    folder: Folder,
    mut project: SavedProject,
    history: &mut Option<History>,
) -> Result<(), ()> {
    let length = project.frames;
    let ring =
        NonNull::new(unsafe { pvPortMalloc(CAPACITY as usize * PART_COUNT * 4) }.cast::<f32>())
            .ok_or(())?;
    RING.store(ring.as_ptr(), Relaxed);
    LENGTH.store(length, Relaxed);
    POSITION.store(0, Relaxed);
    READ.store(0, Relaxed);
    WRITTEN.store(0, Relaxed);
    let mut written = 0u32;
    let mut position = 0;
    let mut job = overdub::Job::new();
    while REQUEST.load(Acquire) == request {
        if !playable() || unsafe { fs_ready() } == 0 {
            return Err(());
        }
        unsafe { job.cycle(folder, &mut project, history, request) };
        let free = CAPACITY - written.wrapping_sub(READ.load(Acquire));
        if free < LOAD_CHUNK {
            ACTIVE.store(request, Release);
            unsafe { wake.take(2) };
            continue;
        }
        if position == 0 {
            unsafe { job.switch(folder, &mut project, readers, written)? };
        }
        let slot = written & MASK;
        let count = LOAD_CHUNK.min(CAPACITY - slot).min(length - position);
        for (index, reader) in readers.iter_mut().enumerate() {
            let samples = unsafe {
                core::slice::from_raw_parts_mut(
                    ring.as_ptr().add(index * CAPACITY as usize + slot as usize),
                    count as usize,
                )
            };
            match reader {
                Some(input) => unsafe { input.read(position, samples)? },
                None => samples.fill(0.0),
            }
        }
        position = (position + count) % length;
        written = written.wrapping_add(count);
        WRITTEN.store(written, Release);
    }
    Ok(())
}

pub(super) unsafe fn read_exact(file: &mut File, bytes: &mut [u8]) -> Result<(), ()> {
    match unsafe { file.read(bytes) } {
        Ok(count) if count == bytes.len() => Ok(()),
        _ => Err(()),
    }
}

pub(super) unsafe fn read_wave(file: &mut File) -> Result<(u32, u32), ()> {
    let mut riff = [0; 12];
    unsafe { read_exact(file, &mut riff) }?;
    if &riff[..4] != b"RIFF" || &riff[8..] != b"WAVE" {
        return Err(());
    }
    let end = u32::from_le_bytes(riff[4..8].try_into().unwrap())
        .checked_add(8)
        .ok_or(())?;
    let mut offset = 12u32;
    let mut float_mono = false;
    for _ in 0..64 {
        let mut header = [0; 8];
        offset = offset
            .checked_add(8)
            .filter(|offset| *offset <= end)
            .ok_or(())?;
        unsafe { read_exact(file, &mut header) }?;
        let bytes = u32::from_le_bytes(header[4..].try_into().unwrap());
        let next = offset
            .checked_add(bytes)
            .and_then(|end| end.checked_add(bytes & 1))
            .filter(|next| *next <= end && *next <= i32::MAX as u32)
            .ok_or(())?;
        match &header[..4] {
            b"fmt " if bytes >= 16 => {
                let mut format = [0; 16];
                unsafe { read_exact(file, &mut format) }?;
                float_mono = format == MONO_FORMAT;
            }
            b"data"
                if float_mono
                    && bytes % 4 == 0
                    && (MIN_FRAMES..=MAX_FRAMES).contains(&(bytes / 4)) =>
            {
                return Ok((offset, bytes / 4));
            }
            _ => {}
        }
        unsafe { file.seek_from_start(next as i32) }.map_err(|_| ())?;
        offset = next;
    }
    Err(())
}
