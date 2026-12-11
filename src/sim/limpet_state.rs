//! Per-entity attached limpet component state owned by `vera20k-sim-world`.

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::sim::intern::InternedId;
use crate::util::native_x87::{MaskedX87Chop53 as X, NativeF32Bits, NativeF64Bits};

/// Limpets attached to one unit: the set of attaching houses and the resulting
/// speed factor.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Limpets(Option<Box<Attached>>);

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct Attached {
    houses: BTreeSet<InternedId>,
    speed_factor: NativeF32Bits,
}

impl Limpets {
    /// Whether any house has attached a limpet to this object.
    pub fn is_attached(&self) -> bool {
        self.0.is_some()
    }

    /// Whether `house` has attached a limpet to this object.
    pub fn attached_by(&self, house: InternedId) -> bool {
        self.0
            .as_ref()
            .is_some_and(|attached| attached.houses.contains(&house))
    }

    /// Current limpet speed multiplier, if any limpet is attached.
    pub fn current_speed_factor(&self) -> Option<NativeF32Bits> {
        self.0.as_ref().map(|attached| attached.speed_factor)
    }

    /// Join `viewers` with each client house that has attached a limpet.
    pub fn with_viewers(
        &self,
        clients: &[InternedId],
        viewers: Arc<[InternedId]>,
    ) -> Arc<[InternedId]> {
        let Some(attached) = &self.0 else {
            return viewers;
        };
        let mut joined = viewers.to_vec();
        joined.extend(
            clients
                .iter()
                .copied()
                .filter(|client| attached.houses.contains(client) && !viewers.contains(client)),
        );
        if joined.len() == viewers.len() {
            return viewers;
        }
        joined.sort_unstable();
        joined.dedup();
        joined.into()
    }

    /// Attach a limpet owned by `house` with the given `limpet_factor`.
    pub fn attach(&mut self, house: InternedId, limpet_factor: i32) {
        let factor = speed_factor(limpet_factor);
        match &mut self.0 {
            Some(attached) => {
                attached.houses.insert(house);
                attached.speed_factor = factor;
            }
            None => {
                self.0 = Some(Box::new(Attached {
                    houses: BTreeSet::from([house]),
                    speed_factor: factor,
                }));
            }
        }
    }

    /// Remove all attached limpets (on heal or depot repair).
    pub fn clear(&mut self) {
        self.0 = None;
    }
}

/// Compute the limpet speed factor `(100 - LimpetFactor) * 0.01` as f32 bits,
/// clamping factors above 100 to zero.
pub fn speed_factor(limpet_factor: i32) -> NativeF32Bits {
    if limpet_factor > 100 {
        return NativeF32Bits::POSITIVE_ZERO;
    }
    let remaining = (100 - i64::from(limpet_factor)) as f64;
    X::store_f32_masked_chop(X::mul(
        X::load_f64(NativeF64Bits::from_bits(remaining.to_bits())),
        X::load_f64(NativeF64Bits::from_bits(0.01_f64.to_bits())),
    ))
}
