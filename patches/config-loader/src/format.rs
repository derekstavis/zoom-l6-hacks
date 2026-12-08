use super::ConfigKey;
use core::mem::{offset_of, size_of};

#[cfg(not(target_endian = "little"))]
compile_error!("the settings page uses the little-endian firmware layout");

pub const PAGE_LEN: usize = 256;
pub const CAPACITY: usize = 20;
const MAGIC: [u8; 4] = *b"L6CF";
const VERSION: u16 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Entry {
    pub key: ConfigKey,
    pub value: u32,
}

impl Entry {
    pub const EMPTY: Self = Self {
        key: ConfigKey {
            namespace: 0,
            id: 0,
            version: 0,
        },
        value: 0,
    };
}

#[repr(C)]
pub struct Page {
    magic: [u8; 4],
    version: u16,
    count: u16,
    crc: u32,
    reserved: u32,
    entries: [Entry; CAPACITY],
}

const HEADER_LEN: usize = 16;
const _: () = {
    assert!(size_of::<ConfigKey>() == 8);
    assert!(offset_of!(ConfigKey, id) == 4);
    assert!(offset_of!(ConfigKey, version) == 6);
    assert!(size_of::<Entry>() == 12);
    assert!(offset_of!(Entry, value) == 8);
    assert!(offset_of!(Page, version) == 4);
    assert!(offset_of!(Page, count) == 6);
    assert!(offset_of!(Page, crc) == 8);
    assert!(offset_of!(Page, reserved) == 12);
    assert!(offset_of!(Page, entries) == HEADER_LEN);
    assert!(size_of::<Page>() == PAGE_LEN);
};

impl Page {
    pub const fn empty() -> Self {
        Self {
            magic: [0; 4],
            version: 0,
            count: 0,
            crc: 0,
            reserved: 0,
            entries: [Entry::EMPTY; CAPACITY],
        }
    }

    pub fn as_bytes(&self) -> &[u8; PAGE_LEN] {
        // The layout assertions prove there is no padding and all fields are
        // initialized integers or byte arrays.
        unsafe { &*core::ptr::from_ref(self).cast() }
    }

    pub fn as_bytes_mut(&mut self) -> &mut [u8; PAGE_LEN] {
        // All bit patterns are valid. Validate the page before using its data.
        unsafe { &mut *core::ptr::from_mut(self).cast() }
    }

    /// Capture the mutable table under the settings lock. The caller owns
    /// this page exclusively and can finish it after releasing the lock.
    pub fn snapshot(&mut self, entries: &[Entry], count: usize) {
        let count = count.min(entries.len()).min(CAPACITY);
        self.entries[..count].copy_from_slice(&entries[..count]);
        self.count = count as u16;
    }

    pub fn seal(&mut self) {
        self.magic = MAGIC;
        self.version = VERSION;
        self.reserved = 0;
        self.entries[self.count as usize..].fill(Entry::EMPTY);
        self.crc = checksum(&self.as_bytes()[HEADER_LEN..]);
    }

    pub fn validated_entries(&self) -> Option<&[Entry]> {
        let (entries, tail) = self.entries.split_at_checked(self.count as usize)?;
        if self.magic != MAGIC
            || self.version != VERSION
            || self.reserved != 0
            || self.crc != checksum(&self.as_bytes()[HEADER_LEN..])
            || tail.iter().any(|entry| *entry != Entry::EMPTY)
        {
            return None;
        }
        for (index, entry) in entries.iter().enumerate() {
            if !entry.key.is_valid()
                || entries[..index]
                    .iter()
                    .any(|previous| previous.key.same_field(&entry.key))
            {
                return None;
            }
        }
        Some(entries)
    }
}

impl Default for Page {
    fn default() -> Self {
        Self::empty()
    }
}

fn checksum(body: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in body {
        crc ^= byte as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}
