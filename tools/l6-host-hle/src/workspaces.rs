//! Buffers payloads declare with `static_buffers!`. On the device the
//! firmware composer assigns each one an address in boot-cleared SDRAM and
//! writes that address into the buffer's slot before boot. The HLE assigns
//! them from a region of guest memory of its own as it loads the payload.
//!
//! A `wasm32` build keeps each buffer's 48-byte record in its data, where
//! the ARM build has a section of them: the magic `L6SB`, the size, the
//! alignment, the slot's address and the NUL-padded name.

/// Guest memory between the HLE's scratch area and the tasks' stacks, below
/// the module slots, that no firmware or payload address reaches.
pub const REGION: u32 = 0x0081_0000;
pub const REGION_END: u32 = 0x0090_0000;

const RECORD_LEN: usize = 48;
const DATA_SECTION: u8 = 11;

/// One buffer a payload declares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub name: String,
    pub bytes: u32,
    pub align: u32,
    /// Where the buffer's address goes.
    pub slot: u32,
}

/// The buffers the payload `wasm` declares, from its active data segments.
pub fn declared(wasm: &[u8]) -> Result<Vec<Workspace>, String> {
    let mut found = Vec::new();
    for (address, bytes) in data_segments(wasm)? {
        // Records are word-aligned in guest memory.
        let skip = (4 - address % 4) % 4;
        let mut offset = skip as usize;
        while offset + RECORD_LEN <= bytes.len() {
            if let Some(workspace) = record(&bytes[offset..offset + RECORD_LEN]) {
                found.push(workspace);
                offset += RECORD_LEN;
            } else {
                offset += 4;
            }
        }
    }
    Ok(found)
}

fn record(bytes: &[u8]) -> Option<Workspace> {
    if &bytes[..4] != b"L6SB" {
        return None;
    }
    let word = |offset: usize| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
    let name = std::str::from_utf8(&bytes[16..])
        .ok()?
        .trim_end_matches('\0');
    let workspace = Workspace {
        name: name.to_owned(),
        bytes: word(4),
        align: word(8),
        slot: word(12),
    };
    let valid = !workspace.name.is_empty()
        && !workspace.name.contains('\0')
        && workspace.bytes != 0
        && workspace.align.is_power_of_two()
        && workspace.slot.is_multiple_of(4);
    valid.then_some(workspace)
}

/// Each active data segment for memory 0 with a constant address: the
/// address and its bytes.
fn data_segments(wasm: &[u8]) -> Result<Vec<(u32, &[u8])>, String> {
    let mut reader = Reader { bytes: wasm, at: 8 };
    if wasm.get(..4) != Some(b"\0asm".as_slice()) {
        return Err("not a wasm module".into());
    }
    let mut segments = Vec::new();
    while reader.at < wasm.len() {
        let id = reader.byte()?;
        let len = reader.leb()? as usize;
        let end = reader
            .at
            .checked_add(len)
            .filter(|&end| end <= wasm.len())
            .ok_or("truncated section")?;
        if id == DATA_SECTION {
            let mut section = Reader {
                bytes: &wasm[..end],
                at: reader.at,
            };
            for _ in 0..section.leb()? {
                let flags = section.leb()?;
                let address = match flags {
                    0 => section.const_address()?,
                    2 if section.leb()? == 0 => section.const_address()?,
                    // Passive segments, and those for other memories,
                    // place nothing at boot.
                    1 => None,
                    _ => return Err(format!("data segment with flags {flags}")),
                };
                let size = section.leb()? as usize;
                let bytes = section.take(size)?;
                if let Some(address) = address {
                    segments.push((address, bytes));
                }
            }
        }
        reader.at = end;
    }
    Ok(segments)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn byte(&mut self) -> Result<u8, String> {
        let byte = *self.bytes.get(self.at).ok_or("truncated module")?;
        self.at += 1;
        Ok(byte)
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let bytes = self
            .bytes
            .get(self.at..self.at + len)
            .ok_or("truncated data segment")?;
        self.at += len;
        Ok(bytes)
    }

    fn leb(&mut self) -> Result<u64, String> {
        let (mut value, mut shift) = (0u64, 0);
        loop {
            let byte = self.byte()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
            shift += 7;
            if shift > 63 {
                return Err("overlong LEB128".into());
            }
        }
    }

    fn signed_leb(&mut self) -> Result<i64, String> {
        let (mut value, mut shift) = (0i64, 0);
        loop {
            let byte = self.byte()?;
            value |= i64::from(byte & 0x7f) << shift;
            shift += 7;
            if byte & 0x80 == 0 {
                if shift < 64 && byte & 0x40 != 0 {
                    value |= -1 << shift;
                }
                return Ok(value);
            }
            if shift > 63 {
                return Err("overlong LEB128".into());
            }
        }
    }

    /// A segment's offset expression: `i32.const N; end`, or nothing for an
    /// expression this reader does not evaluate.
    fn const_address(&mut self) -> Result<Option<u32>, String> {
        const I32_CONST: u8 = 0x41;
        const END: u8 = 0x0b;
        if self.byte()? != I32_CONST {
            return Err("data segment offset is not a constant".into());
        }
        let value = self.signed_leb()? as u32;
        if self.byte()? != END {
            return Err("data segment offset is not a constant".into());
        }
        Ok(Some(value))
    }
}

/// Assigns buffers upward from `REGION`.
#[derive(Debug)]
pub struct Arena {
    next: u32,
}

impl Default for Arena {
    fn default() -> Self {
        Self { next: REGION }
    }
}

impl Arena {
    /// The address for `workspace`, aligned as it asks.
    pub fn assign(&mut self, workspace: &Workspace) -> Result<u32, String> {
        let address = self
            .next
            .checked_next_multiple_of(workspace.align)
            .ok_or("workspace overflow")?;
        let end = address
            .checked_add(workspace.bytes)
            .filter(|&end| end <= REGION_END)
            .ok_or_else(|| {
                format!(
                    "no room for {}'s {} workspace bytes",
                    workspace.name, workspace.bytes
                )
            })?;
        self.next = end;
        Ok(address)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leb(mut value: u64, out: &mut Vec<u8>) {
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            out.push(if value == 0 { byte } else { byte | 0x80 });
            if value == 0 {
                return;
            }
        }
    }

    fn signed_leb(mut value: i64, out: &mut Vec<u8>) {
        loop {
            let byte = (value & 0x7f) as u8;
            value >>= 7;
            let done = (value == 0 && byte & 0x40 == 0) || (value == -1 && byte & 0x40 != 0);
            out.push(if done { byte } else { byte | 0x80 });
            if done {
                return;
            }
        }
    }

    /// A module with one active segment at `address` holding `data`.
    fn module(address: u32, data: &[u8]) -> Vec<u8> {
        let mut segment = vec![1, 0, 0x41];
        signed_leb(i64::from(address), &mut segment);
        segment.push(0x0b);
        leb(data.len() as u64, &mut segment);
        segment.extend_from_slice(data);
        let mut wasm = b"\0asm\x01\0\0\0".to_vec();
        wasm.push(DATA_SECTION);
        leb(segment.len() as u64, &mut wasm);
        wasm.extend(segment);
        wasm
    }

    fn record_bytes(name: &str, bytes: u32, align: u32, slot: u32) -> Vec<u8> {
        let mut out = b"L6SB".to_vec();
        for word in [bytes, align, slot] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        let mut padded = [0u8; 32];
        padded[..name.len()].copy_from_slice(name.as_bytes());
        out.extend_from_slice(&padded);
        out
    }

    #[test]
    fn finds_records_among_other_data_and_assigns_aligned_space() {
        let mut data = vec![0xaa; 12];
        data.extend(record_bytes("MEDIA", 128 * 1024, 16, 0x0140_0010));
        data.extend([0x55; 8]);
        data.extend(record_bytes("SMALL", 10, 4, 0x0140_0020));
        let found = declared(&module(0x0140_0100, &data)).unwrap();
        assert_eq!(
            found,
            vec![
                Workspace {
                    name: "MEDIA".into(),
                    bytes: 128 * 1024,
                    align: 16,
                    slot: 0x0140_0010
                },
                Workspace {
                    name: "SMALL".into(),
                    bytes: 10,
                    align: 4,
                    slot: 0x0140_0020
                },
            ]
        );
        let mut arena = Arena::default();
        assert_eq!(arena.assign(&found[1]).unwrap(), REGION);
        assert_eq!(arena.assign(&found[0]).unwrap(), REGION + 16);
        let huge = Workspace {
            name: "HUGE".into(),
            bytes: REGION_END,
            align: 4,
            slot: 0,
        };
        assert!(arena.assign(&huge).is_err());
    }

    #[test]
    fn ignores_a_magic_without_a_valid_record() {
        let mut data = record_bytes("", 16, 4, 0x0140_0000);
        data.extend(record_bytes("ODD", 16, 3, 0x0140_0000));
        assert!(declared(&module(0x0140_0000, &data)).unwrap().is_empty());
    }
}
