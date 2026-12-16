//! The first saved audio take uses two manifest slots. Each commit references
//! a generation-specific file so the previous manifest and WAV stay readable.
use super::audio::{MAX_FRAMES, MIN_FRAMES, read_exact, read_wave};
use super::{
    File, FS_ATTR_DIRECTORY, FS_FIND_NOT_FOUND, fs_create_directory, fs_directory_defaults,
    fs_find_close, fs_find_first,
};

const MAGIC: &[u8; 8] = b"L6LOOP01";
const DIRECTORY: &[u8] = b"A:\\LOOPER\\DEMO\\";
const NAME: usize = DIRECTORY.len();
type Path = [u16; NAME + 13];

pub(super) const DEMO: Path = path(b"A.WAV");

const fn path(name: &[u8]) -> Path {
    let mut result = [0; NAME + 13];
    let mut index = 0;
    while index < NAME {
        result[index] = DIRECTORY[index] as u16;
        index += 1;
    }
    let mut index = 0;
    while index < name.len() {
        result[NAME + index] = name[index] as u16;
        index += 1;
    }
    result
}

pub(super) unsafe fn ensure_directory() -> Result<(), ()> {
    const ROOT: [u16; 10] = [65, 58, 92, 76, 79, 79, 80, 69, 82, 0];
    let mut directory = DEMO;
    directory[NAME - 1] = 0;
    unsafe { ensure_one_directory(ROOT.as_ptr())? };
    unsafe { ensure_one_directory(directory.as_ptr()) }
}

unsafe fn ensure_one_directory(path: *const u16) -> Result<(), ()> {
    // Match the recorder's aligned, 1,132-byte search workspace.
    let mut search = [0u32; 283];
    let search = search.as_mut_ptr().cast();
    let result = unsafe { fs_find_first(path, FS_ATTR_DIRECTORY, search) };
    // A search started for a missing directory still goes through find_close.
    unsafe { fs_find_close(search) };
    let status = if result == FS_FIND_NOT_FOUND {
        unsafe { fs_create_directory(path, fs_directory_defaults(), 0) }
    } else {
        result
    };
    if status == 0 { Ok(()) } else { Err(()) }
}

#[derive(Clone, Copy)]
pub(super) struct SavedTake {
    pub generation: u32,
    pub frames: u32,
    pub source: u8,
}

impl SavedTake {
    pub fn media(self) -> Path {
        let mut name = path(b"A0000000.WAV");
        let mut generation = self.generation;
        for digit in name[NAME + 1..NAME + 8].iter_mut().rev() {
            *digit = u16::from(b"0123456789ABCDEF"[(generation & 15) as usize]);
            generation >>= 4;
        }
        name
    }

    fn manifest(generation: u32) -> Path {
        let mut name = path(b"LOOP0.L6P");
        name[NAME + 4] += (generation & 1) as u16;
        name
    }

    pub fn next(previous: Option<Self>, source: u8) -> Result<Self, ()> {
        let generation = previous.map_or(1, |take| take.generation + 1);
        if generation > 0x0fff_ffff {
            return Err(());
        }
        Ok(Self { generation, frames: 0, source })
    }

    pub unsafe fn save(self) -> Result<(), ()> {
        let mut bytes = [0u8; 24];
        for (byte, value) in bytes[..8].iter_mut().zip(MAGIC.iter()) {
            *byte = *value;
        }
        for (byte, value) in bytes[8..12].iter_mut().zip(self.generation.to_le_bytes().iter()) {
            *byte = *value;
        }
        for (byte, value) in bytes[12..16].iter_mut().zip(self.frames.to_le_bytes().iter()) {
            *byte = *value;
        }
        bytes[16] = self.source;
        let checksum = checksum(&bytes[..20]).to_le_bytes();
        for (byte, value) in bytes[20..].iter_mut().zip(checksum.iter()) {
            *byte = *value;
        }
        let mut file =
            unsafe { File::create(Self::manifest(self.generation).as_ptr()) }.map_err(|_| ())?;
        let write = unsafe { file.write_all(&bytes) }.map_err(|_| ());
        write.and(unsafe { file.close() }.map_err(|_| ()))
    }

    unsafe fn load_slot(slot: u32) -> Option<Self> {
        let mut file = unsafe { File::open_read(Self::manifest(slot).as_ptr()) }.ok()?;
        let mut bytes = [0u8; 24];
        let read = unsafe { read_exact(&mut file, &mut bytes) };
        let close = unsafe { file.close() };
        if read.is_err() || close.is_err() || &bytes[..8] != MAGIC {
            return None;
        }
        let generation = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let frames = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
        let source = bytes[16];
        if generation == 0
            || generation > 0x0fff_ffff
            || (generation & 1) != slot
            || !(MIN_FRAMES..=MAX_FRAMES).contains(&frames)
            || !matches!(source, 1 | 2)
            || bytes[17..20] != [0; 3]
            || checksum(&bytes[..20]).to_le_bytes() != bytes[20..]
        {
            return None;
        }
        Some(Self { generation, frames, source })
    }

    unsafe fn validate_media(self) -> bool {
        let Ok(mut file) = (unsafe { File::open_read(self.media().as_ptr()) }) else {
            return false;
        };
        let result = (|| {
            let (offset, frames) = unsafe { read_wave(&mut file) }?;
            if frames != self.frames {
                return Err(());
            }
            unsafe { file.seek_from_start((offset + frames * 4 - 1) as i32) }.map_err(|_| ())?;
            unsafe { read_exact(&mut file, &mut [0]) }
        })();
        let close = unsafe { file.close() };
        result.is_ok() && close.is_ok()
    }

    pub unsafe fn load() -> Option<Self> {
        let mut slots = [unsafe { Self::load_slot(0) }, unsafe { Self::load_slot(1) }];
        if slots[0].map_or(0, |take| take.generation) < slots[1].map_or(0, |take| take.generation) {
            slots.swap(0, 1);
        }
        slots.into_iter().flatten().find(|take| unsafe { take.validate_media() })
    }
}

fn checksum(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}
