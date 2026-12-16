//! Revision-guarded extension of the stock L6max zero-fill descriptor.
use firmware_api::l6max::{LOOPER_WORKSPACE_BYTES, looper_workspace, startup_high_zi_row};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub(super) fn reserve_looper_workspace(
    firmware: &mut [u8],
    firmware_base: u32,
) -> Result<Value, Box<dyn std::error::Error>> {
    const STOCK_ROW_SHA256: &str =
        "2c6812a6ca5dad564692196cd1802a95881a8562a7c1761355ec97be8bfe7500";
    let offset = startup_high_zi_row
        .checked_sub(firmware_base)
        .ok_or("Looper high ZI row precedes MAIN")? as usize;
    let row = firmware
        .get_mut(offset..offset + 16)
        .ok_or("Looper high ZI row is outside MAIN")?;
    if format!("{:x}", Sha256::digest(&*row)) != STOCK_ROW_SHA256 {
        return Err("Looper high ZI row guard failed".into());
    }
    let dest = u32::from_le_bytes(row[4..8].try_into()?);
    let length = u32::from_le_bytes(row[8..12].try_into()?);
    if dest.checked_add(length) != Some(looper_workspace) {
        return Err("Looper workspace must start at the end of stock high ZI".into());
    }
    let extra = u32::try_from(LOOPER_WORKSPACE_BYTES)?;
    row[8..12].copy_from_slice(
        &length
            .checked_add(extra)
            .ok_or("high ZI length overflow")?
            .to_le_bytes(),
    );
    Ok(json!({
        "row_address": startup_high_zi_row,
        "stock_length": length,
        "workspace_address": looper_workspace,
        "workspace_bytes": extra,
        "stock_row_sha256": STOCK_ROW_SHA256,
    }))
}
