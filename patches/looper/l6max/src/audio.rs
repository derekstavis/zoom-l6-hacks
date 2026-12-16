//! First SD playback slice. The storage task owns the file and supplies a
//! single-producer ring. Only AudioProcess consumes frames or touches the
//! firmware output planes.
use core::ptr::{self, NonNull};
use core::sync::atomic::{
    AtomicPtr, AtomicU32,
    Ordering::{Acquire, Relaxed, Release},
};

use super::*;

const RATE: u32 = 48_000;
const BLOCK: u32 = 64;
const CAPACITY: u32 = 8192;
const MASK: u32 = CAPACITY - 1;
const LOAD_CHUNK: u32 = 1024;
const SCALE: f32 = 2_147_483_648.0;
const PATH: [u16; 21] = {
    let bytes = b"A:\\LOOPER\\DEMO\\A.WAV\0";
    let mut path = [0; 21];
    let mut index = 0;
    while index < bytes.len() {
        path[index] = bytes[index] as u16;
        index += 1;
    }
    path
};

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
    let previous = REQUEST.load(Relaxed);
    if previous & 1 != 0 {
        state.stop();
        state.status = Status::None;
        return;
    }
    if !unsafe { ensure_worker() } {
        state.show_status(Status::ClipUnavailable, now);
        return;
    }
    MUTED.store(u32::from(state.take.parts[0].muted), Relaxed);
    MUTE_REQUEST.store(MUTED.load(Relaxed), Relaxed);
    LEVEL.store(u32::from(state.take.parts[0].level), Relaxed);
    REQUEST.store(previous.wrapping_add(1), Release);
    state.show_status(Status::LoadingClip, now);
    unsafe { (&*(&raw const WAKE)).as_ref().unwrap().give() };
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
        if spawn_task(worker, c"LoopSD", 768, ptr::null_mut(), 12).is_err() {
            (&mut *(&raw mut WAKE)).take().unwrap().delete();
            return false;
        }
        true
    }
}

pub(super) fn stop() {
    let request = REQUEST.load(Relaxed);
    REQUEST.store(request.wrapping_add(request & 1), Release);
}

pub(super) fn update(state: &mut State, now: u32) -> bool {
    let request = REQUEST.load(Relaxed);
    if request & 1 == 0 {
        return false;
    }
    if FAILED.load(Acquire) == request {
        state.stop();
        state.show_status(Status::ClipUnavailable, now);
        return true;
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
    state.phase = phase;
    state.elapsed_seconds = seconds;
    state.take.parts[0].muted = muted;
    state.pending_mute = pending;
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
    if request & 1 != 0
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
    loop {
        let request = REQUEST.load(Acquire);
        if request != handled && request & 1 != 0 {
            handled = request;
            let result = unsafe { play_file(wake, request) };
            // This task has lower priority than AudioProcess on single-core
            // MAIN. A block already using the ring finishes before we free it.
            ACTIVE.store(0, Release);
            let ring = RING.swap(ptr::null_mut(), Relaxed);
            if !ring.is_null() {
                unsafe { vPortFree(ring.cast()) };
            }
            if result.is_err() {
                FAILED.store(request, Release);
            }
        } else {
            unsafe { wake.take(10) };
        }
    }
}

unsafe fn play_file(wake: &Semaphore, request: u32) -> Result<(), ()> {
    if !playable() || unsafe { fs_ready() } == 0 {
        return Err(());
    }
    let mut file = unsafe { File::open_read(PATH.as_ptr()) }.map_err(|_| ())?;
    let result = unsafe { stream(&mut file, wake, request) };
    // Disable consumption before a blocking close.
    ACTIVE.store(0, Release);
    let close = unsafe { file.close() }.map_err(|_| ());
    result.and(close)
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

unsafe fn read_exact(file: &mut File, bytes: &mut [u8]) -> Result<(), ()> {
    match unsafe { file.read(bytes) } {
        Ok(count) if count == bytes.len() => Ok(()),
        _ => Err(()),
    }
}

unsafe fn read_wave(file: &mut File) -> Result<(u32, u32), ()> {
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
                float_mono = format == [3, 0, 1, 0, 128, 187, 0, 0, 0, 238, 2, 0, 4, 0, 32, 0];
            }
            b"data" if float_mono && bytes % 4 == 0 && (RATE / 4..=60 * RATE).contains(&(bytes / 4)) => {
                return Ok((offset, bytes / 4));
            }
            _ => {}
        }
        unsafe { file.seek_from_start(next as i32) }.map_err(|_| ())?;
        offset = next;
    }
    Err(())
}
