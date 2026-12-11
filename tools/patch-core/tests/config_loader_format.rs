#[path = "../../../patches/config-loader/src/format.rs"]
mod format;
#[path = "../../../patches/api/rust/config/key.rs"]
mod key;
#[path = "../../../patches/config-loader/src/table.rs"]
mod table;

use format::{CAPACITY, Entry, Page};
use key::{ConfigKey, namespace_id};
use table::Entries;

const A: ConfigKey = ConfigKey::new("mixer-extension", 1, 1);
const A_V2: ConfigKey = ConfigKey::new("mixer-extension", 1, 2);
const B: ConfigKey = ConfigKey::new("test-patch", 1, 1);

fn page(entries: &[Entry]) -> Page {
    let mut page = Page::empty();
    page.snapshot(entries, entries.len());
    page.seal();
    page
}

#[test]
fn namespace_uses_stable_fnv1a_and_schema_does_not_change_the_field() {
    assert_eq!(namespace_id("foobar"), 0xbf9c_f968);
    assert_eq!(A.namespace, namespace_id("mixer-extension"));
    assert_eq!(A.namespace, A_V2.namespace);
    assert!(A.same_field(&A_V2));
    assert!(A != A_V2);
    assert!(!A.same_field(&B));
}

#[test]
fn config_page_uses_twelve_byte_little_endian_records() {
    let entries = [
        Entry {
            key: B,
            value: 0x1234_5678,
        },
        Entry {
            key: A,
            value: 44_100,
        },
    ];
    let page = page(&entries);
    let bytes = page.as_bytes();
    assert_eq!(&bytes[..8], b"L6CF\x02\x00\x02\x00");
    assert_eq!(&bytes[12..16], &[0; 4]);
    assert_eq!(&bytes[16..20], &B.namespace.to_le_bytes());
    assert_eq!(&bytes[20..28], &[1, 0, 1, 0, 0x78, 0x56, 0x34, 0x12]);
    assert_eq!(&bytes[28..32], &A.namespace.to_le_bytes());
    assert!(bytes[40..].iter().all(|&byte| byte == 0));
    assert!(page.validated_entries() == Some(entries.as_slice()));
}

#[test]
fn page_holds_twenty_entries_and_sealing_clears_retired_records() {
    let entries = core::array::from_fn::<_, CAPACITY, _>(|index| Entry {
        key: ConfigKey::new("test-patch", (index + 1) as u16, 1),
        value: index as u32,
    });
    let mut page = page(&entries);
    assert_eq!(page.validated_entries().unwrap().len(), 20);
    assert_eq!(&page.as_bytes()[252..], &19u32.to_le_bytes());
    page.snapshot(&entries, 1);
    page.seal();
    assert!(page.validated_entries() == Some(&entries[..1]));
    assert!(page.as_bytes()[28..].iter().all(|&byte| byte == 0));
}

#[test]
fn rejects_erased_old_corrupt_and_duplicate_records() {
    let mut erased = Page::empty();
    erased.as_bytes_mut().fill(0xff);
    assert!(erased.validated_entries().is_none());
    let a = Entry { key: A, value: 1 };
    assert!(
        page(&[
            a,
            Entry {
                key: A_V2,
                value: 2
            }
        ])
        .validated_entries()
        .is_none()
    );
    let mut corrupt = page(&[a]);
    corrupt.as_bytes_mut()[20] ^= 1;
    assert!(corrupt.validated_entries().is_none());
    let mut old = page(&[a]);
    old.as_bytes_mut()[4] = 1;
    assert!(old.validated_entries().is_none());
}

#[test]
fn live_table_replaces_schema_but_reads_and_removes_only_exact_keys() {
    let mut table = Entries::empty();
    assert_eq!(table.get(&A), None);
    assert_eq!(table.set(&A, 1), Some(true));
    assert_eq!(table.set(&A, 1), Some(false));
    assert_eq!(table.get(&A_V2), None);
    assert!(!table.remove(&A_V2));
    assert_eq!(table.set(&A_V2, 1), Some(true));
    assert_eq!(table.get(&A), None);
    assert!(!table.remove(&A));
    assert_eq!(table.get(&A_V2), Some(1));

    let mut page = Page::empty();
    table.snapshot(&mut page);
    page.seal();
    assert_eq!(page.validated_entries().unwrap().len(), 1);
    let mut restored = Entries::empty();
    restored.restore(page.validated_entries().unwrap());
    assert_eq!(restored.get(&A_V2), Some(1));
    assert!(restored.remove(&A_V2));
    assert_eq!(restored.get(&A_V2), None);
}

#[test]
fn live_table_updates_a_full_table_and_reuses_removed_slots() {
    let mut table = Entries::empty();
    let key = |index| ConfigKey::new("table-test", index as u16 + 1, 1);
    for index in 0..CAPACITY {
        assert_eq!(table.set(&key(index), index as u32), Some(true));
    }
    assert_eq!(table.set(&key(CAPACITY), 99), None);
    assert_eq!(table.set(&key(0), 99), Some(true));
    assert!(table.remove(&key(0)));
    assert_eq!(table.get(&key(0)), None);
    assert_eq!(table.get(&key(CAPACITY - 1)), Some((CAPACITY - 1) as u32));
    assert_eq!(table.set(&key(CAPACITY), 99), Some(true));
    assert_eq!(table.get(&key(CAPACITY)), Some(99));
    table.clear();
    assert_eq!(table.get(&key(CAPACITY)), None);
    assert_eq!(table.set(&key(0), 99), Some(true));
}
