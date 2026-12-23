//! State that `house_diplomacy` owns.

use crate::map::houses::{HouseAllianceMap, is_allied_with, with_house_key};
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::live_read_check_enabled;
use std::collections::BTreeSet;
use std::sync::{Arc, OnceLock};

/// The House ally graph (`HouseClass+0x5788` masks, see the module docs).
/// Only this module writes it: the install, MakeAlly and MakeEnemy, each of
/// which also forgets the reveal viewers. Serialized and hashed exactly as
/// the bare map it wraps.
///
/// Simulation readers ask it by house id ([`Self::is_allied`],
/// [`Self::allied_to`]) and get the by-name answer from a derived
/// [`AllyMatrix`], built at the first question after a change. The graph is
/// its source of truth: a replaced graph or the test accessor drops it, a
/// load or a new graph starts without it, and a bit write updates it in
/// place, or drops it when a new ally has no row. Debug builds check it
/// against the graph when it is built and at each answer it gives. Never
/// saved, hashed or compared.
///
/// Clones share both the graph and its matrix until a write changes one.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct HouseAlliances {
    #[serde(serialize_with = "save_graph", deserialize_with = "load_graph")]
    graph: Arc<HouseAllianceMap>,
    #[serde(skip)]
    matrix: OnceLock<Option<Arc<AllyMatrix>>>,
    /// Monotonic counter bumped on any alliance graph mutation; never
    /// serialized, compared, or hashed.
    #[serde(skip)]
    writes: u64,
}

impl std::fmt::Debug for HouseAlliances {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("HouseAlliances").field(&self.graph).finish()
    }
}

impl PartialEq for HouseAlliances {
    fn eq(&self, other: &Self) -> bool {
        self.graph == other.graph
    }
}

impl Eq for HouseAlliances {}

impl HouseAlliances {
    /// A copy that shares no storage with this one, for the presentation
    /// copy of the world (docs/en/sim-thread.md), whose interner `to` holds
    /// `from`'s ids for the same names. A matrix already built for `from` is
    /// copied in, read through `to`: ids are only ever added, so an id it
    /// covers names the same house in both, and one it does not cover asks
    /// the graph by name, as here. Otherwise the copy's matrix builds on
    /// demand.
    pub fn detached(&self, from: &StringInterner, to: &StringInterner) -> Self {
        let matrix = OnceLock::new();
        if let Some(built) = self
            .matrix
            .get()
            .and_then(Option::as_deref)
            .filter(|built| built.interner == from.serial())
        {
            let copied = AllyMatrix {
                interner: to.serial(),
                ..built.clone()
            };
            let _ = matrix.set(Some(Arc::new(copied)));
        }
        Self {
            graph: Arc::new((*self.graph).clone()),
            matrix,
            writes: self.writes,
        }
    }

    /// Whether the derived ally matrix is built, for tests that check when a
    /// write keeps or drops it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn matrix_built_for_test(&self) -> bool {
        self.matrix.get().is_some_and(Option::is_some)
    }

    /// A graph with no matrix built yet.
    #[cfg(any(test, feature = "test-support"))]
    pub fn new(graph: HouseAllianceMap) -> Self {
        Self {
            graph: Arc::new(graph),
            matrix: OnceLock::new(),
            writes: 0,
        }
    }

    /// Monotonic counter bumped whenever the alliance graph mutates.
    #[inline]
    pub const fn writes(&self) -> u64 {
        self.writes
    }

    /// The graph by normalized house name, as saved and hashed.
    pub fn as_map(&self) -> &HouseAllianceMap {
        &self.graph
    }

    /// `HouseClass::IsAlliedWith @ 0x004F9A50`: whether `asker`'s own ally
    /// mask holds `other`, one-way; a house is its own ally. It answers as
    /// `is_allied_with` does for the two names.
    #[inline]
    pub fn is_allied(
        &self,
        interner: &StringInterner,
        asker: InternedId,
        other: InternedId,
    ) -> bool {
        if asker == other {
            return true;
        }
        let Some(matrix) = self.matrix(interner) else {
            return self.by_name(interner, asker, other);
        };
        let Some(row) = matrix.row(asker) else {
            return self.by_name(interner, asker, other);
        };
        if row == NO_ROW {
            debug_assert!(
                !live_read_check_enabled() || !self.by_name(interner, asker, other),
                "ally matrix differs from the graph: {} -> {}",
                interner.resolve(asker),
                interner.resolve(other),
            );
            return false;
        }
        let Some(other_row) = matrix.row(other) else {
            return self.by_name(interner, asker, other);
        };
        let (word, mask) = row_bit(other_row);
        let allied = matrix.allies[usize::from(row) * matrix.words + word] & mask != 0;
        debug_assert!(
            !live_read_check_enabled() || allied == self.by_name(interner, asker, other),
            "ally matrix differs from the graph: {} -> {}",
            interner.resolve(asker),
            interner.resolve(other),
        );
        allied
    }

    /// Pre-resolved row of `asker` in the cached [`AllyMatrix`] for repeated
    /// one-way alliance queries from the same house (e.g. per-mover A* entry).
    #[inline]
    pub fn asker_allies<'a>(
        &'a self,
        interner: &'a StringInterner,
        asker: InternedId,
    ) -> AskerAllies<'a> {
        let (matrix, asker_row, inline_mask) = match self.matrix(interner) {
            Some(matrix) => {
                let row = matrix.row(asker);
                let inline_mask = match row {
                    Some(NO_ROW) => Some(0),
                    Some(r) if matrix.words == 1 => {
                        let mask = matrix.allies[usize::from(r)];
                        // If the only bit set in `mask` is `r` itself (e.g. a
                        // self-ally entry in the launch graph) and no other
                        // interner id shares `r`, every distinct other id is
                        // non-allied; `is_allied` handles `other == asker`
                        // first, so we still keep the real mask for exact
                        // parity with mixed-case aliases.
                        Some(mask)
                    }
                    Some(r) => {
                        let base = usize::from(r) * matrix.words;
                        matrix.allies[base..base + matrix.words]
                            .iter()
                            .all(|&w| w == 0)
                            .then_some(0)
                    }
                    None => None,
                };
                (Some(matrix), row, inline_mask)
            }
            None => (None, None, None),
        };
        AskerAllies {
            alliances: self,
            interner,
            asker,
            matrix,
            asker_row,
            inline_mask,
        }
    }

    /// [`Self::is_allied`] of many askers about one `other`, which looks up
    /// `other`'s matrix bit once: whether each asker counts `other` an ally.
    pub fn allied_to<'a>(
        &'a self,
        interner: &'a StringInterner,
        other: InternedId,
    ) -> impl Fn(InternedId) -> bool + 'a {
        let other_bit = self
            .matrix(interner)
            .and_then(|matrix| Some((matrix, row_bit(matrix.row(other)?))));
        move |asker| {
            // The by-name test's case-insensitive self arm: one interner's
            // distinct ids never name strings equal under ASCII case folding.
            if asker == other {
                return true;
            }
            let Some(allied) = other_bit.and_then(|(matrix, bit)| matrix.holds_bit(asker, bit))
            else {
                return self.by_name(interner, asker, other);
            };
            debug_assert!(
                !live_read_check_enabled() || allied == self.by_name(interner, asker, other),
                "ally matrix differs from the graph: {} -> {}",
                interner.resolve(asker),
                interner.resolve(other),
            );
            allied
        }
    }

    /// The graph's answer by name (`is_allied_with`).
    #[cold]
    #[inline(never)]
    pub fn by_name(&self, interner: &StringInterner, asker: InternedId, other: InternedId) -> bool {
        is_allied_with(
            &self.graph,
            interner.resolve(asker),
            interner.resolve(other),
        )
    }

    /// The matrix, built on first use, when it answers for `interner`'s ids.
    pub fn matrix(&self, interner: &StringInterner) -> Option<&AllyMatrix> {
        self.matrix
            .get_or_init(|| AllyMatrix::build(&self.graph, interner).map(Arc::new))
            .as_deref()
            .filter(|matrix| matrix.interner == interner.serial())
    }

    pub fn replace(&mut self, alliances: HouseAllianceMap) {
        self.writes = self.writes.wrapping_add(1);
        self.graph = Arc::new(alliances);
        self.matrix = OnceLock::new();
    }

    /// Write `owner_key`'s ally bit for `other_key` (normalized house names).
    pub fn set_ally_bit(&mut self, owner_key: String, other_key: String, allied: bool) {
        self.writes = self.writes.wrapping_add(1);
        let kept = self.matrix.get_mut().is_none_or(|built| {
            built
                .as_mut()
                .is_some_and(|matrix| Arc::make_mut(matrix).set(&owner_key, &other_key, allied))
        });
        if !kept {
            self.matrix = OnceLock::new();
        }
        let allies = Arc::make_mut(&mut self.graph).entry(owner_key).or_default();
        if allied {
            allies.insert(other_key);
        } else {
            allies.remove(&other_key);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn as_map_mut_for_test(&mut self) -> &mut HouseAllianceMap {
        self.writes = self.writes.wrapping_add(1);
        self.matrix = OnceLock::new();
        Arc::make_mut(&mut self.graph)
    }
}

/// Pre-resolved one-way alliance lookup for a fixed asking house.
///
/// On FFA maps where `asker` has no allies (`asker_row == Some(NO_ROW)`),
/// `is_allied(other)` answers in two integer comparisons without touching the
/// matrix or `OnceLock`.
#[derive(Clone, Copy)]
pub struct AskerAllies<'a> {
    alliances: &'a HouseAlliances,
    interner: &'a StringInterner,
    asker: InternedId,
    matrix: Option<&'a AllyMatrix>,
    asker_row: Option<u16>,
    /// Pre-fetched 64-bit ally mask when `asker` has no allies (`Some(0)`) or
    /// the matrix fits in one 64-bit word (`words == 1`, <= 64 houses).
    inline_mask: Option<u64>,
}

impl AskerAllies<'_> {
    #[inline(always)]
    pub fn is_allied(&self, other: InternedId) -> bool {
        if other == self.asker {
            return true;
        }
        if let Some(mask) = self.inline_mask {
            if mask == 0 {
                debug_assert!(
                    !live_read_check_enabled()
                        || !self.alliances.by_name(self.interner, self.asker, other),
                    "ally matrix differs from the graph: {} -> {}",
                    self.interner.resolve(self.asker),
                    self.interner.resolve(other),
                );
                return false;
            }
            let matrix = self.matrix.expect("inline_mask implies matrix");
            let Some(other_row) = matrix.row(other) else {
                return self.alliances.by_name(self.interner, self.asker, other);
            };
            let allied = other_row != NO_ROW && (mask & (1u64 << other_row)) != 0;
            debug_assert!(
                !live_read_check_enabled()
                    || allied == self.alliances.by_name(self.interner, self.asker, other),
                "ally matrix differs from the graph: {} -> {}",
                self.interner.resolve(self.asker),
                self.interner.resolve(other),
            );
            return allied;
        }
        self.is_allied_multiword(other)
    }

    #[cold]
    #[inline(never)]
    pub fn is_allied_multiword(&self, other: InternedId) -> bool {
        let Some(row) = self.asker_row else {
            return self.alliances.by_name(self.interner, self.asker, other);
        };
        if row == NO_ROW {
            return false;
        }
        let matrix = self.matrix.expect("asker_row implies matrix");
        let Some(other_row) = matrix.row(other) else {
            return self.alliances.by_name(self.interner, self.asker, other);
        };
        let (word, mask) = row_bit(other_row);
        let allied = matrix.allies[usize::from(row) * matrix.words + word] & mask != 0;
        debug_assert!(
            !live_read_check_enabled()
                || allied == self.alliances.by_name(self.interner, self.asker, other),
            "ally matrix differs from the graph: {} -> {}",
            self.interner.resolve(self.asker),
            self.interner.resolve(other),
        );
        allied
    }
}

/// [`HouseAlliances`]' graph as ally masks, read through one interner: a row
/// per house name with an ally or in an ally set (the launch graph also keys
/// every slot, most with no ally) and the row of each id the
/// interner held at the build, by the same key (`with_house_key`) the
/// by-name test uses. It cannot answer for an id interned later or from
/// another interner; those questions go to the graph by name. A row's mask
/// takes one `u64` per 64 names, so it covers every house of a 120-player
/// match.
#[derive(Debug, Clone)]
pub struct AllyMatrix {
    /// The `StringInterner::serial` the id rows were read through.
    interner: u64,
    /// Those house names in graph order; a name's index is its row.
    names: Vec<String>,
    /// By `InternedId::index`: the row of the id's name, or [`NO_ROW`].
    rows: Vec<u16>,
    /// `u64`s per row's mask.
    words: usize,
    /// Row `r`'s mask is `allies[r * words..][..words]`; its bit for row `c`
    /// ([`row_bit`]) says whether row `r`'s ally set holds row `c`'s name.
    allies: Vec<u64>,
}

/// An id whose name has no ally and is in no ally set: it is allied with
/// nobody but itself, and nobody else is allied with it.
pub const NO_ROW: u16 = u16::MAX;

/// Row `row`'s bit in a mask: its word and the bit in that word; no bit for
/// [`NO_ROW`].
pub fn row_bit(row: u16) -> (usize, u64) {
    if row == NO_ROW {
        return (0, 0);
    }
    (usize::from(row) / 64, 1 << (row % 64))
}

impl AllyMatrix {
    pub fn build(graph: &HouseAllianceMap, interner: &StringInterner) -> Option<Self> {
        let names: BTreeSet<&String> = graph
            .iter()
            .filter(|(_, allies)| !allies.is_empty())
            .flat_map(|(house, allies)| std::iter::once(house).chain(allies))
            .collect();
        if names.len() > MAX_MATRIX_ROWS {
            return None;
        }
        let words = names.len().div_ceil(64);
        let mut matrix = Self {
            interner: interner.serial(),
            allies: vec![0; names.len() * words],
            names: names.into_iter().cloned().collect(),
            rows: Vec::new(),
            words,
        };
        matrix.rows = (0..interner.len() as u32)
            .map(|index| {
                let name = interner.resolve(InternedId::from_index(index));
                with_house_key(name, |key| matrix.name_row(key)).unwrap_or(NO_ROW)
            })
            .collect();
        for (house, allies) in graph {
            for ally in allies {
                matrix.set(house, ally, true);
            }
        }
        if live_read_check_enabled() {
            let housed: Vec<_> = (0..matrix.rows.len() as u32)
                .map(InternedId::from_index)
                .filter(|&id| matrix.row(id) != Some(NO_ROW))
                .collect();
            for &asker in &housed {
                for &other in &housed {
                    assert_eq!(
                        asker == other || matrix.holds(asker, other) == Some(true),
                        is_allied_with(graph, interner.resolve(asker), interner.resolve(other)),
                        "ally matrix built unlike the graph: {} -> {}",
                        interner.resolve(asker),
                        interner.resolve(other),
                    );
                }
            }
        }
        Some(matrix)
    }

    pub fn name_row(&self, name: &str) -> Option<u16> {
        self.names
            .binary_search_by(|probe| probe.as_str().cmp(name))
            .ok()
            .map(|row| row as u16)
    }

    /// `id`'s row, when the matrix covers it.
    pub fn row(&self, id: InternedId) -> Option<u16> {
        self.rows.get(id.index() as usize).copied()
    }

    /// Whether `asker`'s ally set holds `other`, when both are covered.
    pub fn holds(&self, asker: InternedId, other: InternedId) -> Option<bool> {
        let bit = row_bit(self.row(other)?);
        self.holds_bit(asker, bit)
    }

    /// Whether `asker`'s ally set holds the name whose [`row_bit`] is `bit`,
    /// when `asker` is covered.
    pub fn holds_bit(&self, asker: InternedId, (word, mask): (usize, u64)) -> Option<bool> {
        let row = self.row(asker)?;
        let allies = if row == NO_ROW {
            0
        } else {
            self.allies[usize::from(row) * self.words + word]
        };
        Some(allies & mask != 0)
    }

    /// Write the bit; false for a new ally without a row. A name without a
    /// row has no ally and is in no set, so it has no bit to clear.
    pub fn set(&mut self, owner: &str, other: &str, allied: bool) -> bool {
        let (Some(owner), Some(other)) = (self.name_row(owner), self.name_row(other)) else {
            return !allied;
        };
        let (word, mask) = row_bit(other);
        let allies = &mut self.allies[usize::from(owner) * self.words + word];
        if allied {
            *allies |= mask;
        } else {
            *allies &= !mask;
        }
        true
    }
}

fn save_graph<S: serde::Serializer>(
    graph: &Arc<HouseAllianceMap>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&**graph, serializer)
}

fn load_graph<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Arc<HouseAllianceMap>, D::Error> {
    <HouseAllianceMap as serde::Deserialize>::deserialize(deserializer).map(Arc::new)
}

// A dense bitmap for 4,096 named houses uses 2 MiB. Larger scenario or
// saved-game graphs keep their by-name queries instead of allocating quadratically.
const MAX_MATRIX_ROWS: usize = 4096;
const _: () = assert!(MAX_MATRIX_ROWS < NO_ROW as usize);
