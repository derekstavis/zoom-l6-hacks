use super::{
    ConfigKey,
    format::{CAPACITY, Entry, Page},
};

/// Dense live records. Only entries below count are visible or saved.
pub struct Entries {
    records: [Entry; CAPACITY],
    count: usize,
}

impl Entries {
    #[cfg(test)]
    pub const fn empty() -> Self {
        Self {
            records: [Entry::EMPTY; CAPACITY],
            count: 0,
        }
    }

    // Keep one search body in the payload. Setting keys ignores schema so
    // a schema upgrade replaces the slot instead of allocating another one.
    #[inline(never)]
    fn index(&self, key: &ConfigKey, exact: bool) -> usize {
        for (index, entry) in self.records[..self.count].iter().enumerate() {
            if entry.key.same_field(key) {
                if !exact || entry.key.version == key.version {
                    return index;
                }
                break;
            }
        }
        self.count
    }

    pub fn get(&self, key: &ConfigKey) -> Option<u32> {
        let index = self.index(key, true);
        (index < self.count).then(|| self.records[index].value)
    }

    /// Returns None when full, false for an unchanged value, true for an edit.
    pub fn set(&mut self, key: &ConfigKey, value: u32) -> Option<bool> {
        let index = self.index(key, false);
        let slot = self.records.get_mut(index)?;
        if index == self.count {
            self.count += 1;
        } else if slot.key.version == key.version && slot.value == value {
            return Some(false);
        }
        *slot = Entry { key: *key, value };
        Some(true)
    }

    /// Remove only the requested schema. The write page zeros unused records.
    pub fn remove(&mut self, key: &ConfigKey) -> bool {
        let index = self.index(key, true);
        if index == self.count {
            return false;
        }
        self.count -= 1;
        if index != self.count {
            // Splitting the array lets this use stock memcpy, not memmove.
            let (live, tail) = self.records.split_at_mut(self.count);
            live[index..index + 1].copy_from_slice(&tail[..1]);
        }
        true
    }

    pub fn clear(&mut self) {
        self.count = 0;
    }

    pub fn restore(&mut self, entries: &[Entry]) {
        self.records[..entries.len()].copy_from_slice(entries);
        self.count = entries.len();
    }

    pub fn snapshot(&self, page: &mut Page) {
        page.snapshot(&self.records, self.count);
    }
}
