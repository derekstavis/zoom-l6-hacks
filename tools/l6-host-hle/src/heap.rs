//! The firmware's FreeRTOS heap_4 allocator, modeled over the real arena so
//! returned pointers, block headers and the free counters match the device.

use crate::Error;
use crate::memory::Guest;
use firmware_api::{l6, l6max};

/// heap_4's block header: next free block and block size.
const HEADER: u32 = 8;
/// A remainder larger than this is split off as a new free block.
const MINIMUM_BLOCK: u32 = 2 * HEADER;
/// heap_4 marks allocated blocks with the size word's top bit.
const ALLOCATED: u32 = 0x8000_0000;

/// Who made an allocation.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Owner {
    /// Stock firmware on its own behalf; `caller` is the device return address.
    Stock { caller: u32 },
    /// A payload's own `pvPortMalloc` call.
    Payload(String),
    /// Stock firmware a payload called, such as `xTaskCreate`.
    Service { caller: u32, payload: String },
}

impl Owner {
    /// The payload the allocation is charged to, if any.
    pub fn payload(&self) -> Option<&str> {
        match self {
            Self::Stock { .. } => None,
            Self::Payload(payload) | Self::Service { payload, .. } => Some(payload),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Allocation {
    /// The size passed to `pvPortMalloc`.
    pub request: u32,
    /// The bytes the block takes from the arena, header included.
    pub cost: u32,
    /// The pointer returned, or 0 when the heap could not satisfy it.
    pub address: u32,
    pub owner: Owner,
}

#[derive(Clone, Debug)]
pub struct Heap {
    start: u32,
    end: u32,
    counters: u32,
    /// Free blocks as (address, size), in address order.
    free: Vec<(u32, u32)>,
    free_bytes: u32,
    minimum_ever_free: u32,
    allocations: u32,
    frees: u32,
    ledger: Vec<Allocation>,
}

/// The block size `pvPortMalloc` takes for a request, in L6 1.20 and L6max
/// 1.10 alike: the header is added, then the size is padded up to the next
/// multiple of 8 even when it is already aligned.
pub fn l6max_cost(request: u32) -> u32 {
    let wanted = request + HEADER;
    wanted + (8 - (wanted & 7))
}

impl Heap {
    /// An empty heap over `model`'s arena, as its first allocation sets it
    /// up.
    pub fn new(model: l6fw::Model) -> Self {
        let (start, end, counters) = match model {
            l6fw::Model::L6 => (
                l6::heap_first_block,
                l6::heap_end_block,
                l6::xFreeBytesRemaining,
            ),
            l6fw::Model::L6max => (
                l6max::heap_first_block,
                l6max::heap_end_block,
                l6max::xFreeBytesRemaining,
            ),
        };
        let size = end - start;
        Self {
            start,
            end,
            counters,
            free: vec![(start, size)],
            free_bytes: size,
            minimum_ever_free: size,
            allocations: 0,
            frees: 0,
            ledger: Vec::new(),
        }
    }

    pub fn size(&self) -> u32 {
        self.end - self.start
    }

    pub fn free_bytes(&self) -> u32 {
        self.free_bytes
    }

    pub fn peak_used(&self) -> u32 {
        self.size() - self.minimum_ever_free
    }

    pub fn minimum_ever_free(&self) -> u32 {
        self.minimum_ever_free
    }

    /// Successful allocations, as the firmware counts them.
    pub fn allocations(&self) -> u32 {
        self.allocations
    }

    pub fn frees(&self) -> u32 {
        self.frees
    }

    pub fn ledger(&self) -> &[Allocation] {
        &self.ledger
    }

    /// First-fit allocation, as heap_4 walks its address-ordered free list.
    pub fn malloc(&mut self, guest: &mut Guest, request: u32, owner: Owner) -> Result<u32, Error> {
        let cost = l6max_cost(request);
        let found = (request != 0 && cost & ALLOCATED == 0)
            .then(|| self.free.iter().position(|&(_, size)| size >= cost))
            .flatten();
        let address = match found {
            None => 0,
            Some(index) => {
                let (block, size) = self.free[index];
                let taken = if size - cost > MINIMUM_BLOCK {
                    self.free[index] = (block + cost, size - cost);
                    guest.set_u32(block + cost + 4, size - cost)?;
                    cost
                } else {
                    self.free.remove(index);
                    size
                };
                guest.set_u32(block, 0)?;
                guest.set_u32(block + 4, taken | ALLOCATED)?;
                self.free_bytes -= taken;
                self.minimum_ever_free = self.minimum_ever_free.min(self.free_bytes);
                self.allocations += 1;
                block + HEADER
            }
        };
        self.ledger.push(Allocation {
            request,
            cost,
            address,
            owner,
        });
        self.write_counters(guest)?;
        Ok(address)
    }

    /// Return a block and merge it with free neighbours.
    pub fn free(&mut self, guest: &mut Guest, pointer: u32) -> Result<(), Error> {
        if pointer == 0 {
            return Ok(());
        }
        let block = pointer - HEADER;
        let word = guest.u32(block + 4)?;
        if word & ALLOCATED == 0 || block < self.start || block >= self.end {
            return Err(Error::Heap(format!(
                "vPortFree({pointer:#010x}) of a block not allocated"
            )));
        }
        let size = word & !ALLOCATED;
        guest.set_u32(block + 4, size)?;
        let index = self.free.partition_point(|&(address, _)| address < block);
        self.free.insert(index, (block, size));
        if index + 1 < self.free.len() && block + size == self.free[index + 1].0 {
            self.free[index].1 += self.free.remove(index + 1).1;
        }
        if index > 0 && self.free[index - 1].0 + self.free[index - 1].1 == block {
            self.free[index - 1].1 += self.free.remove(index).1;
        }
        self.free_bytes += size;
        self.frees += 1;
        self.write_counters(guest)
    }

    /// `xFreeBytesRemaining` and the three counters after it.
    fn write_counters(&self, guest: &mut Guest) -> Result<(), Error> {
        guest.set_u32(self.counters, self.free_bytes)?;
        guest.set_u32(self.counters + 4, self.minimum_ever_free)?;
        guest.set_u32(self.counters + 8, self.allocations)?;
        guest.set_u32(self.counters + 12, self.frees)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_block_cost_matches_every_traced_request() {
        // (request, cost) pairs seen in QEMU heap traces of L6max 1.10.
        for (request, cost) in [
            (8, 24),
            (18, 32),
            (40, 56),
            (80, 96),
            (148, 160),
            (360, 376),
            (4096, 4112),
        ] {
            assert_eq!(l6max_cost(request), cost, "request {request}");
        }
    }
}
