//! Guarded startup workspace reservations declared by individual patches.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Workspace {
    pub row_address: u32,
    pub workspace_address: u32,
    pub workspace_bytes: u32,
    pub stock_row_sha256: String,
}

impl Workspace {
    pub fn from_elf_section(bytes: &[u8]) -> Result<Vec<Self>, String> {
        const RECORD_LEN: usize = 76;
        if !bytes.len().is_multiple_of(RECORD_LEN) {
            return Err("invalid startup workspace section size".into());
        }
        bytes
            .chunks_exact(RECORD_LEN)
            .map(|record| {
                let word =
                    |offset| u32::from_le_bytes(record[offset..offset + 4].try_into().unwrap());
                let workspace = Self {
                    row_address: word(0),
                    workspace_address: word(4),
                    workspace_bytes: word(8),
                    stock_row_sha256: std::str::from_utf8(&record[12..])
                        .map_err(|e| e.to_string())?
                        .to_owned(),
                };
                workspace.validate()?;
                Ok(workspace)
            })
            .collect()
    }

    fn validate(&self) -> Result<(), String> {
        if !self.row_address.is_multiple_of(4)
            || !self.workspace_address.is_multiple_of(4)
            || self.workspace_bytes == 0
            || !self.workspace_bytes.is_multiple_of(4)
            || self
                .workspace_address
                .checked_add(self.workspace_bytes)
                .is_none()
            || self.stock_row_sha256.len() != 64
            || !self
                .stock_row_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit())
        {
            return Err("invalid startup workspace declaration".into());
        }
        Ok(())
    }

    pub(crate) fn apply(&self, firmware: &mut [u8], firmware_base: u32) -> Result<(), String> {
        self.validate()?;
        let offset = self
            .row_address
            .checked_sub(firmware_base)
            .ok_or("startup workspace row precedes MAIN")? as usize;
        let row = firmware
            .get_mut(offset..offset + 16)
            .ok_or("startup workspace row is outside MAIN")?;
        if !format!("{:x}", Sha256::digest(&*row)).eq_ignore_ascii_case(&self.stock_row_sha256) {
            return Err(format!(
                "startup workspace row guard failed at {:#x}",
                self.row_address
            ));
        }
        let destination = u32::from_le_bytes(row[4..8].try_into().unwrap());
        let stock_length = u32::from_le_bytes(row[8..12].try_into().unwrap());
        if destination.checked_add(stock_length) != Some(self.workspace_address) {
            return Err("workspace must start at the end of the stock zero-fill range".into());
        }
        let length = stock_length
            .checked_add(self.workspace_bytes)
            .ok_or("startup workspace length overflows")?;
        row[8..12].copy_from_slice(&length.to_le_bytes());
        Ok(())
    }
}
