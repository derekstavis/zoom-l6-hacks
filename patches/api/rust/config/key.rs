//! Shared stable key format for the firmware ABI and on-NOR codec.

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct ConfigKey {
    pub namespace: u32,
    pub id: u16,
    pub version: u16,
}

impl ConfigKey {
    /// Two schema versions of the same logical preference occupy one slot.
    pub fn same_field(&self, other: &Self) -> bool {
        self.namespace == other.namespace && self.id == other.id
    }

    /// Use the patch package name as the namespace, and preserve ids and
    /// versions across builds that can interpret the same stored value.
    pub const fn new(namespace: &str, id: u16, version: u16) -> Self {
        let bytes = namespace.as_bytes();
        assert!(!bytes.is_empty() && bytes.len() < 32);
        assert!(id != 0 && version != 0);
        let mut index = 0;
        while index < bytes.len() {
            let byte = bytes[index];
            assert!(byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-');
            index += 1;
        }
        Self {
            namespace: namespace_id(namespace),
            id,
            version,
        }
    }

    pub const fn is_valid(&self) -> bool {
        self.id != 0 && self.version != 0
    }
}

/// FNV-1a over the namespace's ASCII bytes, with the standard 32-bit
/// offset basis and prime. Key declarations call this at compile time.
pub const fn namespace_id(namespace: &str) -> u32 {
    let bytes = namespace.as_bytes();
    let mut hash = 0x811c_9dc5u32;
    let mut index = 0;
    while index < bytes.len() {
        hash = (hash ^ bytes[index] as u32).wrapping_mul(0x0100_0193);
        index += 1;
    }
    hash
}
