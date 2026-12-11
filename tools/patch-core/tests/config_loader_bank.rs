#[path = "../../../patches/config-loader/src/bank.rs"]
mod bank;
#[path = "../../../patches/config-loader/src/format.rs"]
mod format;
#[path = "../../../patches/api/rust/config/key.rs"]
mod key;

use bank::{BANK_A, BANK_B, BANK_LEN, BankIo, EXT_OFFSET, STOCK_LEN, commit};
use format::{Entry, PAGE_LEN, Page};
use key::ConfigKey;

const RATE: ConfigKey = ConfigKey::new("rate-select", 1, 1);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fault {
    None,
    StockProgram,
    ExtensionReadback,
    BeforeOldErase,
    MarkerReadback,
}

struct Nor {
    banks: [[u8; BANK_LEN]; 2],
    active: [u32; 2],
    fault: Fault,
}

impl Nor {
    fn new(fault: Fault) -> Self {
        let mut banks = [[0xff; BANK_LEN]; 2];
        banks[0][..4].copy_from_slice(&3u32.to_le_bytes());
        banks[0][4..4 + STOCK_LEN].fill(0x5a);
        banks[0][EXT_OFFSET as usize..][..PAGE_LEN].copy_from_slice(page(44_100).as_bytes());
        Self {
            banks,
            active: [1, 3],
            fault,
        }
    }

    fn address(address: u32) -> (usize, usize) {
        let base = if address >= BANK_B { BANK_B } else { BANK_A };
        (usize::from(base == BANK_B), (address - base) as usize)
    }

    fn marker(&self, bank: usize) -> u32 {
        u32::from_le_bytes(self.banks[bank][..4].try_into().unwrap())
    }

    // Stock boot selection for the valid-marker and erased-bank cases exercised here.
    fn boot(&self) -> (u8, u32) {
        let [a, b] = [self.marker(0), self.marker(1)];
        let valid = |marker| (1..=3).contains(&marker);
        let selected = if valid(b) && (!valid(a) || a == b || b == a % 3 + 1) {
            1
        } else {
            assert!(valid(a));
            0
        };
        let image = &self.banks[selected];
        let mut extension = Page::empty();
        extension
            .as_bytes_mut()
            .copy_from_slice(&image[EXT_OFFSET as usize..][..PAGE_LEN]);
        let entries = extension.validated_entries().unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].key == RATE);
        (image[4], entries[0].value)
    }
}

impl BankIo for Nor {
    fn erase(&mut self, offset: u32) -> bool {
        if self.fault == Fault::BeforeOldErase && offset == BANK_A {
            return false;
        }
        self.banks[Self::address(offset).0].fill(0xff);
        true
    }

    fn program_stock(&mut self, offset: u32) -> bool {
        if self.fault == Fault::StockProgram {
            return false;
        }
        self.program(offset, &[0xa5; STOCK_LEN])
    }

    fn program(&mut self, offset: u32, data: &[u8]) -> bool {
        let (bank, start) = Self::address(offset);
        for (byte, value) in self.banks[bank][start..][..data.len()].iter_mut().zip(data) {
            *byte &= *value;
        }
        true
    }

    fn read(&mut self, offset: u32, data: &mut [u8]) -> bool {
        if self.fault == Fault::MarkerReadback && offset == BANK_B {
            return false;
        }
        let (bank, start) = Self::address(offset);
        data.copy_from_slice(&self.banks[bank][start..][..data.len()]);
        if self.fault == Fault::ExtensionReadback && offset == BANK_B + EXT_OFFSET {
            data[0] ^= 1;
        }
        true
    }

    fn select(&mut self, slot: u32, marker: u32) {
        self.active = [slot, marker];
    }
}

fn page(value: u32) -> Page {
    let mut page = Page::empty();
    page.snapshot(&[Entry { key: RATE, value }], 1);
    page.seal();
    page
}

fn save(nor: &mut Nor, value: u32) -> bool {
    let active = nor.active;
    commit(nor, active, page(value).as_bytes(), &mut [0; PAGE_LEN])
}

#[test]
fn stock_program_failure_leaves_old_stock_settings_and_preference_bootable() {
    let mut nor = Nor::new(Fault::StockProgram);
    assert!(!save(&mut nor, 48_000));
    assert_eq!(nor.active, [1, 3]);
    assert_eq!(nor.marker(1), u32::MAX);
    assert_eq!(nor.boot(), (0x5a, 44_100));
}

#[test]
fn extension_readback_mismatch_leaves_old_bank_bootable() {
    let mut nor = Nor::new(Fault::ExtensionReadback);
    assert!(!save(&mut nor, 48_000));
    assert_eq!(nor.active, [1, 3]);
    assert_eq!(nor.marker(1), u32::MAX);
    assert_eq!(nor.boot(), (0x5a, 44_100));
}

#[test]
fn interruption_before_old_erase_leaves_new_generation_bootable() {
    let mut nor = Nor::new(Fault::BeforeOldErase);
    assert!(save(&mut nor, 48_000));
    assert_eq!(nor.active, [2, 1]);
    assert_eq!([nor.marker(0), nor.marker(1)], [3, 1]);
    assert_eq!(nor.boot(), (0xa5, 48_000));
}

#[test]
fn marker_readback_failure_keeps_old_bank_and_does_not_confirm_save() {
    let mut nor = Nor::new(Fault::MarkerReadback);
    assert!(!save(&mut nor, 48_000));
    assert_eq!(nor.active, [1, 3]);
    assert_eq!([nor.marker(0), nor.marker(1)], [3, 1]);
    // The write may already have committed on flash even though the running
    // firmware could not verify it and must not authorize a restart.
    assert_eq!(nor.boot(), (0xa5, 48_000));
}

#[test]
fn stock_save_carries_the_current_patch_preference_through_both_slots() {
    let mut nor = Nor::new(Fault::None);
    assert!(save(&mut nor, 44_100));
    assert_eq!(nor.active, [2, 1]);
    assert_eq!(nor.marker(0), u32::MAX);
    assert!(save(&mut nor, 44_100));
    assert_eq!(nor.active, [1, 2]);
    assert_eq!(nor.marker(1), u32::MAX);
    assert_eq!(nor.boot(), (0xa5, 44_100));
}

#[test]
fn extension_uses_the_penultimate_page_and_leaves_the_last_page_erased() {
    let mut nor = Nor::new(Fault::None);
    assert!(save(&mut nor, 48_000));
    let bank = &nor.banks[1];
    assert!(bank[4 + STOCK_LEN..0x1e00].iter().all(|&byte| byte == 0xff));
    assert_eq!(&bank[0x1e00..0x1e04], b"L6CF");
    assert!(bank[0x1f00..].iter().all(|&byte| byte == 0xff));
}
