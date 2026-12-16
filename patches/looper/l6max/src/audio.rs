//! AudioProcess moves blocks between the firmware planes and the shared ring.
//! The lower-priority storage task owns file handles and the ring allocation.
use core::ptr::{self, NonNull};
use core::sync::atomic::{
    AtomicBool, AtomicPtr, AtomicU32,
    Ordering::{Acquire, Relaxed, Release},
};

use super::{
    project::{Folder, ProjectPage, SavedTake},
    *,
};

const RATE: u32 = 48_000;
const BLOCK: u32 = 64;
const CAPACITY: u32 = 8192;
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

#[derive(Clone, Copy)]
pub(super) enum ProjectCommand {
    Browse {
        anchor: Option<Folder>,
        reverse: bool,
    },
    Select(Folder),
    New,
}

#[derive(Clone, Copy)]
pub(super) enum ProjectReply {
    Page(ProjectPage),
    Selected(Folder, SavedTake),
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

pub(super) fn project_command(command: ProjectCommand) -> bool {
    if REQUEST.load(Relaxed) & KIND != 0 || BUSY.load(Acquire) || !unsafe { ensure_worker() } {
        return false;
    }
    let kind = match command {
        ProjectCommand::Browse { .. } => BROWSE,
        ProjectCommand::Select(_) => SELECT,
        ProjectCommand::New => NEW,
    };
    unsafe { (&raw mut PROJECT_COMMAND).write(command) };
    BUSY.store(true, Relaxed);
    start_request(kind);
    true
}

fn project_request() -> bool {
    matches!(REQUEST.load(Relaxed) & KIND, BROWSE | SELECT | NEW)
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
    LEVEL
);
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
            return;
        }
        RECORD => {
            finish(state, now, false);
            return;
        }
        FINISH | BROWSE | SELECT | NEW => return,
        _ => {}
    }
    if BUSY.load(Acquire) || !unsafe { ensure_worker() } {
        state.show_status(Status::ClipUnavailable, now);
        return;
    }
    MUTED.store(u32::from(state.take.parts[0].muted), Relaxed);
    MUTE_REQUEST.store(MUTED.load(Relaxed), Relaxed);
    LEVEL.store(u32::from(state.take.parts[0].level), Relaxed);
    start_request(PLAY);
    state.show_status(Status::LoadingClip, now);
}

pub(super) fn record(state: &mut State, now: u32) {
    match REQUEST.load(Relaxed) & KIND {
        RECORD => {
            finish(state, now, true);
            return;
        }
        FINISH => return,
        _ => {}
    }
    let source = state.take.parts[0].source;
    if REQUEST.load(Relaxed) & KIND != 0
        || BUSY.load(Acquire)
        || state.transport != Transport::Stopped
        || state.target != 0
        || !matches!(source, 1 | 2)
        || !unsafe { ensure_worker() }
    {
        state.show_status(Status::CaptureUnavailable, now);
        return;
    }
    SOURCE.store(u32::from(source), Relaxed);
    state.capture_part = 0;
    start_request(RECORD);
    state.show_status(Status::PreparingCapture, now);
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
    if !matches!(request & KIND, BROWSE | SELECT | NEW) {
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
    LEVEL.store(u32::from(state.take.parts[0].level), Relaxed);
    let length = LENGTH.load(Relaxed);
    let position = POSITION.load(Relaxed);
    let phase = (position * 24 / length) as u8;
    let seconds = position / RATE;
    let muted = MUTED.load(Relaxed) != 0;
    let pending = u8::from(muted != (MUTE_REQUEST.load(Relaxed) != 0));
    let changed = state.transport != Transport::Playing
        || state.phase != phase
        || state.elapsed_seconds != seconds
        || state.take.parts[0].muted != muted
        || state.pending_mute != pending;
    if state.transport != Transport::Playing {
        state.status = Status::None;
    }
    state.transport = Transport::Playing;
    state.take.length = length.div_ceil(RATE / 1000);
    state.take.parts[0].passes = 1;
    state.take.parts[0].source = SOURCE.load(Relaxed) as u8;
    state.phase = phase;
    state.elapsed_seconds = seconds;
    state.take.parts[0].muted = muted;
    state.pending_mute = pending;
    changed
}

fn update_capture(state: &mut State, now: u32, sequence: u32, kind: u32) -> bool {
    if SAVED.load(Acquire) == sequence {
        let restart = kind == FINISH && RESTART.load(Relaxed) != 0;
        let frames = WRITTEN.load(Relaxed);
        state.project = Some(unsafe { (&raw const SAVED_FOLDER).read() });
        state.stop();
        state.take.length = frames.div_ceil(RATE / 1000);
        state.take.parts[0].passes = 1;
        state.take.parts[0].muted = false;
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
    if index == 0 && state.take.parts[0].passes != 0 {
        let next = MUTE_REQUEST.fetch_xor(1, Relaxed) ^ 1;
        if state.transport == Transport::Stopped {
            state.take.parts[0].muted = next != 0;
            MUTED.store(next, Relaxed);
        }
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
    let scale = SCALE * (LEVEL.load(Relaxed) as f32 * 0.1);
    for frame in 0..BLOCK {
        if muted == 0 {
            unsafe {
                let sample = *ring.add(((read.wrapping_add(frame)) & MASK) as usize) * scale;
                *left.add(frame as usize) += sample;
                *right.add(frame as usize) += sample;
            }
        }
        position += 1;
        if position == length {
            position = 0;
            muted = MUTE_REQUEST.load(Relaxed);
        }
    }
    POSITION.store(position, Relaxed);
    MUTED.store(muted, Relaxed);
    READ.store(read.wrapping_add(BLOCK), Release);
}

unsafe extern "C" fn worker(_: *mut u8) {
    let wake = unsafe { (&*(&raw const WAKE)).as_ref().unwrap() };
    let mut handled = 0;
    let mut folder = Some(Folder::DEMO);
    loop {
        let request = REQUEST.load(Acquire);
        let sequence = request & !KIND;
        let kind = request & KIND;
        if sequence != handled && matches!(kind, BROWSE | SELECT | NEW) {
            handled = sequence;
            unsafe { handle_project(request, &mut folder) };
        } else if sequence != handled && kind != 0 {
            handled = sequence;
            let result = match kind {
                PLAY => match folder {
                    Some(name) => unsafe { play_file(wake, request, name) },
                    None => Err(()),
                },
                RECORD => unsafe { record_file(wake, request, &mut folder) },
                _ => Err(()),
            };
            // This task has lower priority than AudioProcess on single-core
            // MAIN. A block already using the ring finishes before we free it.
            ACTIVE.store(0, Release);
            let ring = RING.swap(ptr::null_mut(), Relaxed);
            if !ring.is_null() {
                unsafe { vPortFree(ring.cast()) };
            }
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

unsafe fn handle_project(request: u32, current: &mut Option<Folder>) {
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
        ProjectCommand::Select(name) => match unsafe { SavedTake::load(name) } {
            Some(take) => ProjectReply::Selected(name, take),
            None => ProjectReply::Unavailable,
        },
    };
    if REQUEST.load(Acquire) == request {
        match result {
            ProjectReply::Empty => *current = None,
            ProjectReply::Selected(folder, _) => *current = Some(folder),
            _ => {}
        }
        unsafe { (&raw mut PROJECT_REPLY).write(result) };
    }
    BUSY.store(false, Release);
    // Native menus can reclaim the recorder timer while they are displayed.
    // Deliver the result through the same UI queue used by that timer.
    refresh();
}

unsafe fn play_file(wake: &Semaphore, request: u32, folder: Folder) -> Result<(), ()> {
    if !playable() || unsafe { fs_ready() } == 0 {
        return Err(());
    }
    let path = match unsafe { SavedTake::load(folder) } {
        Some(take) => {
            SOURCE.store(u32::from(take.source), Relaxed);
            take.media(folder)
        }
        None if folder == Folder::DEMO => {
            SOURCE.store(1, Relaxed);
            folder.path(b"A.WAV")
        }
        None => return Err(()),
    };
    let mut file = unsafe { File::open_read(path.as_ptr()) }.map_err(|_| ())?;
    let result = unsafe { stream(&mut file, wake, request) };
    // Disable consumption before a blocking close.
    ACTIVE.store(0, Release);
    let close = unsafe { file.close() }.map_err(|_| ());
    result.and(close)
}

unsafe fn record_file(
    wake: &Semaphore,
    request: u32,
    current: &mut Option<Folder>,
) -> Result<(), ()> {
    if !playable() || unsafe { fs_ready() } == 0 {
        return Err(());
    }
    let folder = match *current {
        Some(existing) => existing,
        None => unsafe { project::new_folder()? },
    };
    unsafe { project::ensure_directory(folder)? };
    let previous = unsafe { SavedTake::load(folder) };
    let mut take = SavedTake::next(previous, SOURCE.load(Relaxed) as u8)?;
    if REQUEST.load(Acquire) != request {
        return Err(());
    }
    let mut file = unsafe { File::create(take.media(folder).as_ptr()) }.map_err(|_| ())?;
    let result = unsafe { write_take(&mut file, wake, request) };
    ACTIVE.store(0, Release);
    let close = unsafe { file.close() }.map_err(|_| ());
    take.frames = result.and_then(|frames| close.map(|()| frames))?;
    let pending = REQUEST.load(Acquire);
    if pending & !KIND != request & !KIND
        || pending & KIND == 0
        || !playable()
        || unsafe { fs_ready() } == 0
    {
        return Err(());
    }
    unsafe { take.save(folder)? };
    *current = Some(folder);
    unsafe { (&raw mut SAVED_FOLDER).write(folder) };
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
    let mut header = *b"RIFF....WAVEfmt ....................data....";
    for (byte, value) in header[4..8]
        .iter_mut()
        .zip((36 + read * 4).to_le_bytes().iter())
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
        .zip((read * 4).to_le_bytes().iter())
    {
        *byte = *value;
    }
    unsafe { file.seek_from_start(0) }.map_err(|_| ())?;
    unsafe { file.write_all(&header) }.map_err(|_| ())?;
    Ok(read)
}

unsafe fn stream(file: &mut File, wake: &Semaphore, request: u32) -> Result<(), ()> {
    let (offset, length) = unsafe { read_wave(file) }?;
    let ring =
        NonNull::new(unsafe { pvPortMalloc((CAPACITY * 4) as usize) }.cast::<f32>()).ok_or(())?;
    unsafe { ring.as_ptr().write_bytes(0, CAPACITY as usize) };
    RING.store(ring.as_ptr(), Relaxed);
    LENGTH.store(length, Relaxed);
    POSITION.store(0, Relaxed);
    READ.store(0, Relaxed);
    WRITTEN.store(0, Relaxed);
    let mut written = 0u32;
    let mut position = 0;
    while REQUEST.load(Acquire) == request {
        if !playable() || unsafe { fs_ready() } == 0 {
            return Err(());
        }
        let free = CAPACITY - written.wrapping_sub(READ.load(Acquire));
        if free < LOAD_CHUNK {
            // The initial fill makes the repeat independent of SD seek time.
            ACTIVE.store(request, Release);
            unsafe { wake.take(2) };
            continue;
        }
        let slot = written & MASK;
        let count = LOAD_CHUNK.min(CAPACITY - slot).min(length - position);
        let samples = unsafe {
            core::slice::from_raw_parts_mut(
                ring.as_ptr().add(slot as usize).cast::<u8>(),
                (4 * count) as usize,
            )
        };
        unsafe { read_exact(file, samples) }?;
        if samples.chunks_exact(4).any(|sample| {
            let sample = f32::from_le_bytes(sample.try_into().unwrap());
            !sample.is_finite() || sample.abs() > 8.0
        }) {
            return Err(());
        }
        position += count;
        if position == length {
            unsafe { file.seek_from_start(offset as i32) }.map_err(|_| ())?;
            position = 0;
        }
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
