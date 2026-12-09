//! L6max MAIN 1.10 settings-bank commit order. The stock save worker
//! supplies the stock payload and the patch owns only the extension buffers.
use super::format::PAGE_LEN;

pub const BANK_A: u32 = 0x1f_9000;
pub const BANK_B: u32 = 0x1f_c000;
pub const BANK_LEN: usize = 0x2000;
pub const MARKER_LEN: usize = 4;
pub const STOCK_LEN: usize = 0x17e0;
pub const EXT_OFFSET: u32 = 0x1e00;

// Leave the last page free for a future extension without moving this one.
const _: () = assert!(EXT_OFFSET as usize >= MARKER_LEN + STOCK_LEN);
const _: () = assert!(EXT_OFFSET as usize + 2 * PAGE_LEN == BANK_LEN);

pub trait BankIo {
    fn erase(&mut self, offset: u32) -> bool;
    fn program_stock(&mut self, offset: u32) -> bool;
    fn program(&mut self, offset: u32, data: &[u8]) -> bool;
    fn read(&mut self, offset: u32, data: &mut [u8]) -> bool;
    fn select(&mut self, slot: u32, marker: u32);
}

/// A true result means the new marker was read back and the new bank
/// selected. A false result leaves the previous bank untouched. A marker
/// read failure is unconfirmed, not proof that the marker was not written.
pub fn commit(
    io: &mut impl BankIo,
    [active, previous]: [u32; 2],
    page: &[u8; PAGE_LEN],
    readback: &mut [u8; PAGE_LEN],
) -> bool {
    let (target, selected, old) = match active {
        1 => (BANK_B, 2, Some(BANK_A)),
        2 => (BANK_A, 1, Some(BANK_B)),
        _ => (BANK_A, 1, None),
    };
    let marker: u32 = match previous {
        1 => 2,
        2 => 3,
        _ => 1,
    };
    if !io.erase(target)
        || !io.program_stock(target + MARKER_LEN as u32)
        || !io.program(target + EXT_OFFSET, page)
        || !io.read(target + EXT_OFFSET, readback)
        || page != readback
    {
        return false;
    }
    // A write error can still leave a valid marker. Confirm through the same
    // NOR read the stock loader uses before selecting or erasing anything.
    let _ = io.program(target, &marker.to_le_bytes());
    let mut marker_readback = [0; MARKER_LEN];
    if !io.read(target, &mut marker_readback) || u32::from_le_bytes(marker_readback) != marker {
        return false;
    }
    io.select(selected, marker);
    if let Some(old) = old {
        let _ = io.erase(old);
    }
    true
}
