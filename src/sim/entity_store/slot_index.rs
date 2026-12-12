//! Reverse index of the live entity slots. Objects of all kinds share the
//! increasing ID sequence. Allocate pages only for ranges containing an
//! entity and release the page when its last entity goes away.

use super::{EntitySlot, LookupMap};

const PAGE_BITS: u32 = 6;
const PAGE_LEN: usize = 1 << PAGE_BITS;
/// Bound the directory to 2 MiB on a 64-bit host, even for sparse saves.
/// Larger IDs use the same sparse lookup as the original index.
const PAGE_LIMIT: u64 = 1 << 18;

#[derive(Debug, Clone)]
struct Page {
    entries: [Option<EntitySlot>; PAGE_LEN],
    live: u8,
}

#[derive(Debug, Clone, Default)]
pub(super) struct SlotIndex {
    pages: Vec<Option<Box<Page>>>,
    sparse: LookupMap<u64, EntitySlot>,
    len: usize,
}

impl SlotIndex {
    #[inline]
    pub(super) fn len(&self) -> usize {
        self.len
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline]
    pub(super) fn get(&self, &id: &u64) -> Option<&EntitySlot> {
        let page = id >> PAGE_BITS;
        if page >= PAGE_LIMIT {
            return self.sparse.get(&id);
        }
        let block = self.pages.get(page as usize)?.as_ref()?;
        block.entries[id as usize & (PAGE_LEN - 1)].as_ref()
    }

    pub(super) fn insert(&mut self, id: u64, slot: EntitySlot) {
        let page = id >> PAGE_BITS;
        if page >= PAGE_LIMIT {
            self.len += usize::from(self.sparse.insert(id, slot).is_none());
            return;
        }
        let page = page as usize;
        if self.pages.len() <= page {
            self.pages.resize_with(page + 1, || None);
        }
        let block = self.pages[page].get_or_insert_with(|| {
            Box::new(Page {
                entries: [None; PAGE_LEN],
                live: 0,
            })
        });
        if block.entries[id as usize & (PAGE_LEN - 1)]
            .replace(slot)
            .is_none()
        {
            block.live += 1;
            self.len += 1;
        }
    }

    pub(super) fn remove(&mut self, &id: &u64) {
        let page = id >> PAGE_BITS;
        if page >= PAGE_LIMIT {
            self.len -= usize::from(self.sparse.remove(&id).is_some());
        } else if let Some(entry) = self.pages.get_mut(page as usize)
            && let Some(block) = entry
            && block.entries[id as usize & (PAGE_LEN - 1)].take().is_some()
        {
            block.live -= 1;
            self.len -= 1;
            if block.live == 0 {
                *entry = None;
            }
        }
    }
}
