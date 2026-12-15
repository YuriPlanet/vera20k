//! VERA-only: the client maps and each owner's reveal viewers, remembered
//! through the passes that ask them for every moving source.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::VisionConfig;
use crate::map::houses::HouseAllianceMap;
use crate::sim::intern::{InternedId, StringInterner};

/// The pass's client maps (`Simulation::fog_viewers`) and each owner's
/// [`super::direct_reveal_viewers`] and [`super::allied_viewers`], remembered
/// from [`Self::begin`] to [`Self::end`], which bracket the object pass and
/// the fog pass. The client maps depend on the game mode, the current House,
/// the House order, each House's human flags, which only scenario setup and
/// loads write, and the Wasm module seats, which change only outside the
/// object pass (`Simulation::settle_module_seats`). An answer depends on the
/// owner, the client maps, the ally graph, `AllyReveal=` and the interned
/// names. A change of client maps
/// forgets every answer; inside the bracket names only grow, so their count
/// keys the answers, with `AllyReveal=` beside each direct one; the ally
/// graph's writers (`install_house_alliances`, `set_ally_bit`) forget them.
/// Outside the bracket every ask computes afresh, so a graph written between
/// passes needs no forgetting. Callers pass the Simulation's own client maps,
/// alliances and interner. Debug builds check each remembered answer against
/// a fresh one. Never saved or hashed.
#[derive(Clone, Debug, Default)]
pub struct RevealViewers {
    /// The pass's client maps, from `begin` to `end`; answers are remembered
    /// while it is set.
    pass_clients: Option<Arc<[InternedId]>>,
    /// The pass's `VisionConfig` plus the house count when it was built,
    /// avoiding a 30-house scan on every moving unit's cell arrival.
    pass_config: Option<(usize, VisionConfig)>,
    /// The interned names the answers were computed with.
    names: usize,
    /// The client maps the answers were computed among.
    clients: Arc<[InternedId]>,
    direct: BTreeMap<(InternedId, bool), Arc<[InternedId]>>,
    allied: BTreeMap<InternedId, Arc<[InternedId]>>,
}

impl RevealViewers {
    /// Start remembering the pass's `clients`, and answers from none.
    pub(crate) fn begin(&mut self, clients: Arc<[InternedId]>) {
        debug_assert!(self.pass_clients.is_none(), "one pass remembers at a time");
        self.forget();
        self.pass_clients = Some(clients);
        self.pass_config = None;
    }

    /// [`Self::begin`], also remembering the pass's [`VisionConfig`] for
    /// `houses_len` houses so cell arrivals skip scanning houses every time.
    pub(crate) fn begin_with_config(
        &mut self,
        clients: Arc<[InternedId]>,
        houses_len: usize,
        config: VisionConfig,
    ) {
        self.begin(clients);
        self.pass_config = Some((houses_len, config));
    }

    /// Stop remembering, and drop the client maps and the answers.
    pub(crate) fn end(&mut self) {
        self.forget();
        self.pass_clients = None;
        self.pass_config = None;
    }

    /// The client maps [`Self::begin`] remembered, while the pass runs.
    pub(crate) fn pass_clients(&self) -> Option<Arc<[InternedId]>> {
        self.pass_clients.clone()
    }

    /// Borrow the client maps remembered for this pass without bumping the `Arc`.
    #[inline]
    pub(crate) fn pass_clients_slice(&self) -> Option<&[InternedId]> {
        self.pass_clients.as_deref()
    }

    /// Whether the object pass runs ([`Self::begin`] to [`Self::end`]).
    pub(crate) fn in_pass(&self) -> bool {
        self.pass_clients.is_some()
    }

    /// The [`VisionConfig`] remembered for this pass, if `houses_len` matches.
    #[inline]
    pub(crate) fn pass_config(&self, houses_len: usize) -> Option<&VisionConfig> {
        self.pass_config
            .as_ref()
            .filter(|(len, _)| *len == houses_len)
            .map(|(_, config)| config)
    }

    /// Drop the answers: the ally graph changed.
    pub(crate) fn forget(&mut self) {
        self.direct.clear();
        self.allied.clear();
    }

    /// [`super::direct_reveal_viewers`] of `owner` among `clients`.
    pub(crate) fn direct(
        &mut self,
        alliances: &HouseAllianceMap,
        owner: InternedId,
        config: &VisionConfig,
        interner: &StringInterner,
        clients: &[InternedId],
    ) -> Arc<[InternedId]> {
        let fresh =
            || super::direct_reveal_viewers(alliances, owner, config, interner, clients).into();
        if !self.current(interner, clients) {
            return fresh();
        }
        let answer = Arc::clone(
            self.direct
                .entry((owner, config.ally_reveal))
                .or_insert_with(fresh),
        );
        debug_assert_eq!(
            answer,
            fresh(),
            "{owner:?}'s remembered viewers are current"
        );
        answer
    }

    /// [`super::allied_viewers`] of `owner` among `clients`.
    pub(crate) fn allied(
        &mut self,
        alliances: &HouseAllianceMap,
        owner: InternedId,
        interner: &StringInterner,
        clients: &[InternedId],
    ) -> Arc<[InternedId]> {
        let fresh = || super::allied_viewers(alliances, owner, interner, clients).into();
        if !self.current(interner, clients) {
            return fresh();
        }
        let answer = Arc::clone(self.allied.entry(owner).or_insert_with(fresh));
        debug_assert_eq!(answer, fresh(), "{owner:?}'s remembered allies are current");
        answer
    }

    /// Whether answers are remembered now, after dropping any computed with
    /// fewer names than there are or among other client maps.
    fn current(&mut self, interner: &StringInterner, clients: &[InternedId]) -> bool {
        if self.pass_clients.is_none() {
            return false;
        }
        if interner.len() != self.names || *self.clients != *clients {
            self.forget();
            self.names = interner.len();
            self.clients = clients.into();
        }
        true
    }
}
