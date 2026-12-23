//! The Ares StorageClass amounts a refinery or silo holds, one per tiberium
//! type index, which `ares_tiberium_storage` moves between buildings and the house.

use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF32Bits};

/// `OwnedTiberiumStruct::Size`: a StorageClass holds four slots, one per
/// tiberium type index.
pub const STORAGE_SLOTS: usize = 4;

pub const ZERO: NativeF32Bits = NativeF32Bits::POSITIVE_ZERO;

/// `amount > 0.0` as the x87 compare tests it.
pub fn positive(amount: NativeF32Bits) -> bool {
    X87::compare(X87::load_f32(amount), X87::load_i32(0)) == MaskedX87Ordering::Greater
}

/// `lhs - rhs` stored to a float.
pub fn minus(lhs: NativeF32Bits, rhs: NativeF32Bits) -> NativeF32Bits {
    X87::store_f32_masked_chop(X87::sub(X87::load_f32(lhs), X87::load_f32(rhs)))
}

/// A StorageClass: one float amount per tiberium type (Techno `+0x33C`,
/// House `+0x2FC`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TiberiumStore([NativeF32Bits; STORAGE_SLOTS]);

impl Default for TiberiumStore {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl TiberiumStore {
    /// The constructor's store (`0x006C95E0`).
    pub const EMPTY: Self = Self([ZERO; STORAGE_SLOTS]);

    pub const fn from_amounts(amounts: [NativeF32Bits; STORAGE_SLOTS]) -> Self {
        Self(amounts)
    }

    pub const fn amounts(self) -> [NativeF32Bits; STORAGE_SLOTS] {
        self.0
    }

    pub fn is_empty(self) -> bool {
        self.0.iter().all(|amount| amount.is_zero())
    }

    /// `StorageClass::GetTotalAmount @ 0x006C9650`: each slot joins an
    /// integer total through `ftol`, so every slot truncates (Ares' own
    /// `OwnedTiberiumStruct::GetTotalAmount @ 10048830` truncates each slot
    /// before adding: the same for the non-negative amounts stored). The one
    /// port: the refinery and silo art read their store through it too
    /// (`sim::building_art_storage`).
    pub fn total_amount(self) -> i32 {
        self.0.iter().fold(0, |total, &amount| {
            X87::ftol_i32_low_masked(X87::add(X87::load_i32(total), X87::load_f32(amount)))
        })
    }

    pub fn amount(self, slot: usize) -> NativeF32Bits {
        self.0[slot]
    }

    /// `StorageClass::AddAmount @ 0x006C9690`.
    pub fn add_amount(&mut self, amount: NativeF32Bits, slot: usize) {
        self.0[slot] = X87::store_f32_masked_chop(X87::add(
            X87::load_f32(amount),
            X87::load_f32(self.0[slot]),
        ));
    }

    /// `StorageClass::RemoveAmount @ 0x006C96B0`: at most the slot's
    /// amount leaves; returns what left.
    pub fn remove_amount(&mut self, amount: NativeF32Bits, slot: usize) -> NativeF32Bits {
        let held = self.0[slot];
        let removed = if X87::compare(X87::load_f32(held), X87::load_f32(amount))
            == MaskedX87Ordering::Less
        {
            held
        } else {
            amount
        };
        self.0[slot] = minus(held, removed);
        removed
    }

    /// `StorageClass::FindFirstNonEmptySlot @ 0x006C9820`.
    pub fn first_non_empty(self) -> Option<usize> {
        (0..STORAGE_SLOTS).find(|&slot| positive(self.0[slot]))
    }

    /// `StorageClass::AddFrom @ 0x006C9740` (`operator+=`).
    pub fn add_from(&mut self, other: Self) {
        for slot in 0..STORAGE_SLOTS {
            self.add_amount(other.0[slot], slot);
        }
    }

    /// `StorageClass::SubtractFrom` (`operator-=`), Removed_From_Game's
    /// flag-0 arm.
    pub fn subtract_from(&mut self, other: Self) {
        for slot in 0..STORAGE_SLOTS {
            self.0[slot] = minus(self.0[slot], other.0[slot]);
        }
    }

    /// `StorageClass::GetTotalAsInt @ 0x006C9600`: each positive slot adds
    /// `ftol(Value * amount + total)`.
    pub fn total_value(self, values: &[i32; STORAGE_SLOTS]) -> i32 {
        (0..STORAGE_SLOTS).fold(0, |total, slot| {
            if !positive(self.0[slot]) {
                return total;
            }
            X87::ftol_i32_low_masked(X87::add(
                X87::mul(X87::load_i32(values[slot]), X87::load_f32(self.0[slot])),
                X87::load_i32(total),
            ))
        })
    }
}
