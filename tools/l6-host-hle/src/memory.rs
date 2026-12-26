//! The guest address space: one wasm linear memory that every payload
//! imports, holding the firmware image, its RAM regions and the payloads' own
//! data at their real addresses.

use crate::Error;

/// One past the last guest byte the L6max model maps: the end of SDRAM.
pub const L6MAX_END: u32 = 0x8400_0000;

// Payload modules link their data and stacks in the slots
// `patch_compile::hle::slot_base` places, at the top of SDRAM. Below the
// firmware's own memory the HLE keeps its scratch area (`machine`), the
// payloads' workspaces (`workspaces`), stock records without a firmware
// image (`stock`) and the tasks' stacks (`tasks`), in that order.

/// Little-endian access to guest memory by address.
pub struct Guest<'a> {
    bytes: &'a mut [u8],
}

impl<'a> Guest<'a> {
    pub fn new(bytes: &'a mut [u8]) -> Self {
        Self { bytes }
    }

    fn range(&self, address: u32, len: usize) -> Result<std::ops::Range<usize>, Error> {
        let start = address as usize;
        let end = start
            .checked_add(len)
            .filter(|&end| end <= self.bytes.len())
            .ok_or(Error::Unmapped { address, len })?;
        Ok(start..end)
    }

    pub fn bytes(&self, address: u32, len: usize) -> Result<&[u8], Error> {
        let range = self.range(address, len)?;
        Ok(&self.bytes[range])
    }

    pub fn write(&mut self, address: u32, data: &[u8]) -> Result<(), Error> {
        let range = self.range(address, data.len())?;
        self.bytes[range].copy_from_slice(data);
        Ok(())
    }

    pub fn fill(&mut self, address: u32, len: usize, value: u8) -> Result<(), Error> {
        let range = self.range(address, len)?;
        self.bytes[range].fill(value);
        Ok(())
    }

    pub fn u8(&self, address: u32) -> Result<u8, Error> {
        Ok(self.bytes(address, 1)?[0])
    }

    pub fn u16(&self, address: u32) -> Result<u16, Error> {
        Ok(u16::from_le_bytes(
            self.bytes(address, 2)?.try_into().unwrap(),
        ))
    }

    pub fn u32(&self, address: u32) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(
            self.bytes(address, 4)?.try_into().unwrap(),
        ))
    }

    pub fn set_u32(&mut self, address: u32, value: u32) -> Result<(), Error> {
        self.write(address, &value.to_le_bytes())
    }

    /// NUL-padded ASCII at `address`, at most `len` bytes.
    pub fn text(&self, address: u32, len: usize) -> Result<String, Error> {
        let field = self.bytes(address, len)?;
        let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
        Ok(String::from_utf8_lossy(&field[..end]).into_owned())
    }
}
