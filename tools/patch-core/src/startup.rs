//! Allocate patch buffers in a verified extension to a stock zero-fill row.
use l6fw::Model;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Workspace {
    pub name: String,
    pub bytes: u32,
    pub align: u32,
    pub slot_offset: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct PlacedWorkspace {
    pub name: String,
    pub workspace_address: u32,
    pub workspace_bytes: u32,
    pub alignment: u32,
}

impl Workspace {
    pub fn from_elf_section(bytes: &[u8], payload_base: u32) -> Result<Vec<Self>, String> {
        const RECORD_LEN: usize = 48;
        if !bytes.len().is_multiple_of(RECORD_LEN) {
            return Err("invalid static buffer section size".into());
        }
        bytes
            .chunks_exact(RECORD_LEN)
            .map(|record| {
                if &record[..4] != b"L6SB" {
                    return Err("invalid static buffer record marker".into());
                }
                let word =
                    |offset| u32::from_le_bytes(record[offset..offset + 4].try_into().unwrap());
                let slot_offset = word(12)
                    .checked_sub(payload_base)
                    .ok_or("static buffer address slot precedes payload")?;
                let name = std::str::from_utf8(&record[16..])
                    .map_err(|e| e.to_string())?
                    .trim_end_matches('\0')
                    .to_owned();
                let workspace = Self {
                    name,
                    bytes: word(4),
                    align: word(8),
                    slot_offset,
                };
                workspace.validate()?;
                Ok(workspace)
            })
            .collect()
    }

    fn validate(&self) -> Result<(), String> {
        if self.name.is_empty()
            || self.name.contains('\0')
            || self.bytes == 0
            || !self.align.is_power_of_two()
            || !self.slot_offset.is_multiple_of(4)
        {
            return Err(format!(
                "invalid static buffer declaration for {}",
                self.name
            ));
        }
        Ok(())
    }
}

pub(crate) struct Arena {
    start: u32,
    limit: u32,
    row_address: u32,
    row_sha256: &'static str,
}

impl Arena {
    pub(crate) fn for_model(model: Model) -> Result<Self, String> {
        match model {
            Model::L6max => Ok(Self {
                start: 0x83be_4000,
                limit: 0x83ce_4000,
                row_address: firmware_api::l6max::startup_high_zi_row,
                row_sha256: "2c6812a6ca5dad564692196cd1802a95881a8562a7c1761355ec97be8bfe7500",
            }),
            Model::L6 => Err("L6 has no verified startup buffer arena".into()),
        }
    }
}

pub(crate) struct StaticBuffers {
    arena: Arena,
    cursor: u32,
}

impl StaticBuffers {
    pub(crate) fn new(model: Model) -> Result<Self, String> {
        let arena = Arena::for_model(model)?;
        Ok(Self {
            cursor: arena.start,
            arena,
        })
    }

    pub(crate) fn assign(
        &mut self,
        patch: &str,
        requests: &mut [Workspace],
        payload: &mut [u8],
    ) -> Result<Vec<PlacedWorkspace>, String> {
        requests.sort_by_key(|request| request.slot_offset);
        requests.iter().map(|request| {
            request.validate()?;
            let label = format!("{patch}::{}", request.name);
            let offset = request.slot_offset as usize;
            let slot = payload.get_mut(offset..)
                    .and_then(|tail| tail.get_mut(..4))
                .ok_or_else(|| format!("{label} address slot is outside payload"))?;
            if slot != [0; 4] {
                return Err(format!("{label} address slot is already filled"));
            }
            let mask = u64::from(request.align - 1);
            let address = (u64::from(self.cursor) + mask) & !mask;
            let end = address + u64::from(request.bytes);
            if end > u64::from(self.arena.limit) {
                return Err(format!(
                    "{label} requires {} bytes aligned to {}, bringing static buffer usage to {} of {} available bytes",
                    request.bytes,
                    request.align,
                    end - u64::from(self.arena.start),
                    self.arena.limit - self.arena.start
                ));
            }
            self.cursor = end as u32;
            let address = address as u32;
            slot.copy_from_slice(&address.to_le_bytes());
            Ok(PlacedWorkspace {
                name: request.name.clone(),
                workspace_address: address,
                workspace_bytes: request.bytes,
                alignment: request.align,
            })
        }).collect()
    }

    pub(crate) fn extend_startup(
        &self,
        firmware: &mut [u8],
        firmware_base: u32,
    ) -> Result<(), String> {
        let offset = self
            .arena
            .row_address
            .checked_sub(firmware_base)
            .ok_or("static buffer startup row precedes MAIN")? as usize;
        let row = firmware
            .get_mut(offset..offset + 16)
            .ok_or("static buffer startup row is outside MAIN")?;
        if format!("{:x}", Sha256::digest(&*row)) != self.arena.row_sha256 {
            return Err(format!(
                "startup row guard failed at {:#x}",
                self.arena.row_address
            ));
        }
        let destination = u32::from_le_bytes(row[4..8].try_into().unwrap());
        let stock_length = u32::from_le_bytes(row[8..12].try_into().unwrap());
        if destination.checked_add(stock_length) != Some(self.arena.start) {
            return Err("static buffers must start at the end of the stock zero-fill range".into());
        }
        // The descriptor operates in words, including any gaps between requests.
        let extra = (self.cursor - self.arena.start).next_multiple_of(4);
        let length = stock_length
            .checked_add(extra)
            .ok_or("static buffer startup length overflows")?;
        row[8..12].copy_from_slice(&length.to_le_bytes());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (StaticBuffers, [u8; 16]) {
        const START: u32 = 0x8300_0000;
        let mut row = [0; 16];
        row[4..8].copy_from_slice(&(START - 0x100).to_le_bytes());
        row[8..12].copy_from_slice(&0x100u32.to_le_bytes());
        let arena = Arena {
            start: START,
            limit: START + 0x100,
            row_address: 0x8000_0010,
            row_sha256: Box::leak(format!("{:x}", Sha256::digest(row)).into_boxed_str()),
        };
        (
            StaticBuffers {
                arena,
                cursor: START,
            },
            row,
        )
    }

    fn request(name: &str, bytes: u32, align: u32) -> Workspace {
        Workspace {
            name: name.into(),
            bytes,
            align,
            slot_offset: 4,
        }
    }

    #[test]
    fn two_patches_get_aligned_addresses_and_one_startup_extension() {
        let (mut buffers, row) = fixture();
        let mut first = [0; 8];
        let mut second = [0; 8];
        buffers
            .assign("first", &mut [request("CAPTURE", 17, 4)], &mut first)
            .unwrap();
        buffers
            .assign("second", &mut [request("PLAYBACK", 15, 32)], &mut second)
            .unwrap();
        assert_eq!(&first[4..], &0x8300_0000u32.to_le_bytes());
        assert_eq!(&second[4..], &0x8300_0020u32.to_le_bytes());
        let mut firmware = [0; 32];
        firmware[16..].copy_from_slice(&row);
        buffers.extend_startup(&mut firmware, 0x8000_0000).unwrap();
        assert_eq!(&firmware[24..28], &0x130u32.to_le_bytes());
        assert_eq!(&firmware[16..24], &row[..8]);
        assert_eq!(&firmware[28..], &row[12..]);
    }

    #[test]
    fn rejects_short_slots_stale_descriptors_and_exceeding_the_arena() {
        let (mut buffers, mut row) = fixture();
        let mut slot = [0; 8];
        let mut full = [request("MEDIA", 0x100, 4)];
        assert!(
            buffers
                .assign("first", &mut full, &mut slot[..7])
                .unwrap_err()
                .contains("outside payload")
        );
        buffers.assign("first", &mut full, &mut slot).unwrap();
        assert!(
            buffers
                .assign("first", &mut full, &mut slot)
                .unwrap_err()
                .contains("already filled")
        );
        assert!(
            buffers
                .assign("second", &mut [request("EXTRA", 1, 1)], &mut [0; 8])
                .unwrap_err()
                .contains("257 of 256 available bytes")
        );
        row[15] ^= 1;
        let mut firmware = [0; 32];
        firmware[16..].copy_from_slice(&row);
        assert!(
            buffers
                .extend_startup(&mut firmware, 0x8000_0000)
                .unwrap_err()
                .contains("guard failed")
        );
    }
}
