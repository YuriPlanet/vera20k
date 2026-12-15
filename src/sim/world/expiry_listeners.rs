//! Which listeners a pointer expiry reaches.
//!
//! When a Techno expires, `DispatchPointerExpiredCleanup @ 0x007258D0`
//! walks registered listeners (`0x00B0F720`) and calls PointerExpired
//! (`0x00725954`). Most listeners hold nothing the expiry changes.
//! This index names the entities, anims, particle systems, bullets and
//! waves whose callbacks use the expiring id. A smudge's callback changes
//! nothing. [`Simulation::entity_expiry_holds`] and the other stores'
//! `expiry_names` describe the fields each callback compares.
//!
//! Particle systems provide their own external links. The index reads the
//! other stores' touch logs. Of the entities it
//! names, only those noted since ([`EntityStore::take_unread_names`]): an
//! entity field takes an id only through a writer that notes its entity
//! (`GameEntity::note_names`), so an entity left out holds at most what the
//! index read, and an entity the index finds is asked before it is answered.
//! A fresh, cloned or restored store triggers a full rebuild
//! ([`ExpiryListeners::asked_of_every`]). The index is excluded from saves and
//! from the simulation hash.

use std::collections::BTreeSet;
use std::collections::hash_map::Entry;

use super::Simulation;
use super::substrate::ObjectKind;
use crate::sim::anim_class::{AnimStore, AnimTouchReader, is_local_anim_id};
use crate::sim::entity_store::EntityStore;
use crate::sim::particles::ParticleSystemStore;
use crate::sim::projectile::ProjectileStore;
use crate::sim::spawn_manager::SpawnManagerStore;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::touch_log::Touched;
use crate::sim::wave::WaveStore;
use crate::util::lookup_hash::LookupMap;
use crate::util::small_ids::SmallIds;

/// The fewest re-read entities a refresh hands to the worker pool.
const PARALLEL_FROM: usize = 256;

/// How many of them each of the pool's tasks re-reads.
const POOLED_TASK: usize = 128;

/// The stores whose objects listen to pointer expiry.
pub(crate) struct ListenerStores<'a> {
    pub(crate) entities: &'a mut EntityStore,
    pub(crate) anims: &'a mut AnimStore,
    pub(crate) particle_systems: &'a mut ParticleSystemStore,
    pub(crate) projectiles: &'a mut ProjectileStore,
    pub(crate) waves: &'a mut WaveStore,
    pub(crate) terrain: &'a mut TerrainObjectStore,
    pub(crate) spawn_managers: &'a SpawnManagerStore,
}

/// Sorted, deduplicated IDs held by a single listener: inline up to 2 IDs
/// (zero heap allocations for the common case of 0–2 targets/links),
/// overflowing to a sorted `Vec<u64>` only when 3+ distinct IDs are held.
#[derive(Debug, Clone)]
enum HeldNames {
    Inline { ids: [u64; 2], len: u8 },
    Heap(Vec<u64>),
}

impl HeldNames {
    #[inline]
    fn as_slice(&self) -> &[u64] {
        match self {
            Self::Inline { ids, len } => &ids[..usize::from(*len)],
            Self::Heap(vec) => vec.as_slice(),
        }
    }

    #[inline]
    fn from_sorted_dedup(names: &[u64]) -> Self {
        match names {
            [] => Self::Inline { ids: [0, 0], len: 0 },
            &[a] => Self::Inline { ids: [a, 0], len: 1 },
            &[a, b] => Self::Inline { ids: [a, b], len: 2 },
            more => Self::Heap(more.to_vec()),
        }
    }

    /// Replace contents in place, reusing an existing heap allocation when
    /// both old and new lists hold 3+ IDs.
    #[inline]
    fn assign_sorted_dedup(&mut self, names: &[u64]) {
        match (self, names) {
            (Self::Heap(vec), more) if more.len() > 2 => {
                vec.clear();
                vec.extend_from_slice(more);
            }
            (slot, other) => {
                *slot = Self::from_sorted_dedup(other);
            }
        }
    }
}

impl PartialEq for HeldNames {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for HeldNames {}

/// What one listener holds that an expiry can change.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Holds {
    /// The ids its compared fields name, ascending, without repeats.
    names: HeldNames,
    /// It holds an object a forward reaches whatever expires.
    every: bool,
}

impl Holds {
    /// The ids `holds` names: none for a listener an expiry passes over.
    #[inline]
    fn names_of(holds: Option<&Self>) -> &[u64] {
        match holds {
            Some(holds) => holds.names.as_slice(),
            None => &[],
        }
    }
}

/// Sort and deduplicate `names` with a branch-light fast path for 0–2 entries.
#[inline]
fn normalize_names(names: &mut Vec<u64>) {
    match names.len() {
        0 | 1 => {}
        2 => {
            if names[0] > names[1] {
                names.swap(0, 1);
            } else if names[0] == names[1] {
                names.pop();
            }
        }
        _ => {
            names.sort_unstable();
            names.dedup();
        }
    }
}

/// An object's re-read whose callback compares `held`: it names those ids,
/// and no object but an entity holds something any expiry reaches.
fn named(names: &mut Vec<u64>, held: impl IntoIterator<Item = Option<u64>>) -> bool {
    names.extend(held.into_iter().flatten());
    false
}

#[derive(Debug, Clone, Default)]
pub struct ExpiryListeners {
    entities: StoreIndex,
    anims: StoreIndex,
    projectiles: StoreIndex,
    waves: StoreIndex,
    terrain: StoreIndex,
    /// Scratch buffer reused across `reached_by` calls to avoid per-broadcast
    /// `Vec` allocations when collecting entity listeners.
    found_scratch: Vec<u64>,
    /// Scratch buffer reused by `broadcast_pointer_expired` to receive the
    /// acting listener list without a per-expiry heap allocation.
    reached_scratch: Vec<(u64, ObjectKind)>,
    /// Test builds: the fixture notes taken when the entities were last read
    /// ([`Self::after_fixture_notes`]).
    #[cfg(any(test, feature = "test-support"))]
    fixture_notes: u64,
    /// The empty stand-in of a presentation copy of the world
    /// ([`Self::detached`]). Debug builds refuse reads of it.
    detached: bool,
}

/// The listeners of one store.
#[derive(Debug, Clone, Default)]
struct StoreIndex {
    /// What each listener holding anything held when last read. Only looked
    /// up; the one walk over it sorts what it finds.
    holds: LookupMap<u64, Holds>,
    /// The listeners naming each id, in no order: most ids are named by one
    /// or two, and a listener that stops naming one leaves in one step. Only
    /// looked up; [`Self::reaching`] sorts what it finds.
    named_by: LookupMap<u64, SmallIds<2>>,
    /// The listeners an expiry of anything reaches.
    every: BTreeSet<u64>,
    /// Whether every listener has been read.
    built: bool,
    /// Scratch for the ids a re-read listener names, kept from one refresh
    /// to the next so only a listener whose holdings changed allocates.
    /// Empty between refreshes.
    names: Vec<u64>,
}

impl ExpiryListeners {
    /// The empty index a presentation copy of the world holds in place of
    /// this one (`Simulation::presentation_copy`): only gameplay expires
    /// pointers. Debug builds panic on a read of it.
    pub(crate) fn detached() -> Self {
        Self {
            detached: true,
            ..Self::default()
        }
    }

    /// Debug builds: refuse a read of a [`Self::detached`] index.
    #[inline]
    fn check_attached(&self) {
        debug_assert!(
            !self.detached,
            "read of the pointer-expiry index of a presentation copy of the world: only the live world holds it"
        );
    }

    /// Take the reusable acting-listener scratch buffer, empty.
    #[inline]
    pub(crate) fn take_reached_scratch(&mut self) -> Vec<(u64, ObjectKind)> {
        let mut buf = std::mem::take(&mut self.reached_scratch);
        buf.clear();
        buf
    }

    /// Return a previously taken acting-listener scratch buffer, keeping the
    /// larger allocation across re-entrant broadcasts.
    #[inline]
    pub(crate) fn restore_reached_scratch(&mut self, mut buf: Vec<(u64, ObjectKind)>) {
        if buf.capacity() > self.reached_scratch.capacity() {
            buf.clear();
            self.reached_scratch = buf;
        }
    }

    /// The listeners `expired`'s expiry reaches, ascending, each with its
    /// store: the entity itself while stored, those naming it, and those any
    /// expiry reaches. The listeners that [`Self::asked_of_every`] selects.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn reached_by(
        &mut self,
        stores: ListenerStores<'_>,
        expired: u64,
    ) -> Vec<(u64, ObjectKind)> {
        let mut reached = Vec::new();
        self.reached_by_into(stores, expired, &mut reached);
        reached
    }

    /// Populate `reached` with the listeners `expired`'s expiry reaches,
    /// ascending without repeats, reusing `reached`'s allocation.
    pub(crate) fn reached_by_into(
        &mut self,
        stores: ListenerStores<'_>,
        expired: u64,
        reached: &mut Vec<(u64, ObjectKind)>,
    ) {
        self.check_attached();
        reached.clear();
        let ListenerStores {
            entities,
            anims,
            particle_systems,
            projectiles,
            waves,
            terrain,
            spawn_managers,
        } = stores;
        self.refresh_entities(entities, spawn_managers);
        let entities = &*entities;
        // A full scan visits shared anims. The touch log also names local
        // anims, including VERA's presentation anims, which keep their owner
        // link until UnInit. Use the same membership for incremental updates.
        let mut touched = anims.take_touched(AnimTouchReader::ExpiryListeners);
        if let Touched::Ids(ids) = &mut touched {
            ids.retain(|&id| !is_local_anim_id(id));
        }
        if anims.len() == 0 && self.anims.holds.is_empty() {
            self.anims.built = true;
        } else if !self.anims.built || !matches!(&touched, Touched::Ids(ids) if ids.is_empty()) {
            let ids = self.anims.rereads(touched, anims.len(), PARALLEL_FROM, || {
                anims.iter().map(|(&id, _)| id).collect()
            });
            self.anims.reread(&ids, |id, names| {
                anims.get(id).map(|anim| named(names, anim.expiry_names()))
            });
        }
        self.refresh_projectiles(projectiles);
        let touched = waves.take_touched();
        if waves.len() == 0 && self.waves.holds.is_empty() {
            self.waves.built = true;
        } else if !self.waves.built || !matches!(&touched, Touched::Ids(ids) if ids.is_empty()) {
            let ids = self
                .waves
                .rereads(touched, waves.len(), usize::MAX, || {
                    waves.iter().map(|(&id, _)| id).collect()
                });
            self.waves.reread(&ids, |id, names| {
                waves.get(id).map(|wave| named(names, wave.expiry_names()))
            });
        }
        let touched = terrain.take_touched();
        if terrain.objects().is_empty() && self.terrain.holds.is_empty() {
            self.terrain.built = true;
        } else if !self.terrain.built || !matches!(&touched, Touched::Ids(ids) if ids.is_empty()) {
            let ids = self.terrain.rereads(
                touched,
                terrain.objects().len(),
                usize::MAX,
                || terrain.objects().keys().copied().collect(),
            );
            self.terrain.reread(&ids, |id, names| {
                terrain
                    .get(id)
                    .map(|_| named(names, [terrain.next_in_cell(id)]))
            });
        }

        // A clear takes no note, so the index may still hold a name an entity
        // dropped: each entity it finds is asked, and one that no longer acts
        // is re-read, so the index forgets what it no longer holds.
        let has_entity_listeners = !self.entities.every.is_empty()
            || (!self.entities.named_by.is_empty()
                && self.entities.named_by.contains_key(&expired));
        if has_entity_listeners {
            let mut found = std::mem::take(&mut self.found_scratch);
            found.clear();
            self.entities.extend_reaching_ids(expired, &mut found);
            if found.len() > 1 {
                found.sort_unstable();
                found.dedup();
            }
            for &id in &found {
                if entities.get_in_hot_slot(id).is_some_and(|(slot, entity)| {
                    Simulation::entity_expiry_listener_acts(
                        entity,
                        entities.attack_target_at(slot),
                        id,
                        expired,
                        spawn_managers,
                    )
                }) {
                    reached.push((id, ObjectKind::Entity));
                } else {
                    self.entities.reread_one(id, |id, names| {
                        entities.get_in_hot_slot(id).map(|(slot, entity)| {
                            Simulation::entity_expiry_holds(
                                entity,
                                entities.attack_target_at(slot),
                                id,
                                spawn_managers,
                                |name| names.push(name),
                            )
                        })
                    });
                }
            }
            found.clear();
            self.found_scratch = found;
        }
        if entities.contains(expired) {
            reached.push((expired, ObjectKind::Entity));
        }
        for (index, kind) in [
            (&self.anims, ObjectKind::Anim),
            (&self.projectiles, ObjectKind::Projectile),
            (&self.waves, ObjectKind::Wave),
            (&self.terrain, ObjectKind::Terrain),
        ] {
            index.extend_reaching(expired, kind, reached);
        }
        // The global broadcast has resolved a separately stored body.
        // Attached particles only participate in their system's local
        // removal callback. Their IDs cannot alias a live external object.
        if !particle_systems.is_empty() {
            reached.extend(
                particle_systems
                    .external_listeners(expired)
                    .map(|id| (id, ObjectKind::ParticleSystem)),
            );
        }
        // Object ids are unique across stores; an entity can be reached more
        // than one way.
        if reached.len() > 1 {
            reached.sort_unstable_by_key(|&(id, _)| id);
            reached.dedup_by_key(|&mut (id, _)| id);
        }
    }

    /// The listeners `expired`'s expiry reaches, found by asking every stored
    /// object: what [`Self::reached_by`] answers, for checks.
    pub(crate) fn asked_of_every(
        stores: &ListenerStores<'_>,
        expired: u64,
    ) -> Vec<(u64, ObjectKind)> {
        let names = |names: &[Option<u64>]| names.contains(&Some(expired));
        let mut reached: Vec<(u64, ObjectKind)> = stores
            .entities
            .par_select(|id, entity| {
                Simulation::entity_expiry_listener_acts(
                    entity,
                    stores.entities.attack_target(id).unwrap_or_default(),
                    id,
                    expired,
                    stores.spawn_managers,
                )
            })
            .into_iter()
            .map(|id| (id, ObjectKind::Entity))
            .collect();
        reached.extend(
            stores
                .anims
                .iter()
                .filter(|(_, anim)| names(&anim.expiry_names()))
                .map(|(&id, _)| (id, ObjectKind::Anim)),
        );
        reached.extend(
            stores
                .particle_systems
                .iter()
                .filter(|(_, system)| system.expiry_names().any(|name| name == Some(expired)))
                .map(|(&id, _)| (id, ObjectKind::ParticleSystem)),
        );
        reached.extend(
            stores
                .projectiles
                .iter()
                .filter(|(_, bullet)| names(&bullet.expiry_names()))
                .map(|(&id, _)| (id, ObjectKind::Projectile)),
        );
        reached.extend(
            stores
                .waves
                .iter()
                .filter(|(_, wave)| names(&wave.expiry_names()))
                .map(|(&id, _)| (id, ObjectKind::Wave)),
        );
        reached.extend(
            stores
                .terrain
                .objects()
                .keys()
                .filter(|&&id| stores.terrain.next_in_cell(id) == Some(expired))
                .map(|&id| (id, ObjectKind::Terrain)),
        );
        reached.sort_unstable_by_key(|&(id, _)| id);
        reached
    }

    fn refresh_entities(&mut self, entities: &mut EntityStore, spawn_managers: &SpawnManagerStore) {
        let unread = entities.take_unread_names();
        #[cfg(any(test, feature = "test-support"))]
        let unread = self.after_fixture_notes(unread);
        if self.entities.built && matches!(&unread, Touched::Ids(ids) if ids.is_empty()) {
            return;
        }
        // The ids the worker pool takes stay as logged: sorting thousands
        // of them costs more than re-reading the few that repeat.
        let ids = self
            .entities
            .rereads(unread, entities.len(), PARALLEL_FROM, || {
                entities.keys_sorted()
            });
        self.entities.reread_pooled(&ids, |id, names| {
            entities.get_in_hot_slot(id).map(|(slot, entity)| {
                Simulation::entity_expiry_holds(
                    entity,
                    entities.attack_target_at(slot),
                    id,
                    spawn_managers,
                    |name| names.push(name),
                )
            })
        });
    }

    /// Test builds: every entity once a fixture took a note since the last
    /// read, since a fixture's note names no entity ([`NameNote::fixture`]).
    ///
    /// [`NameNote::fixture`]: crate::sim::game_entity::NameNote::fixture
    #[cfg(any(test, feature = "test-support"))]
    fn after_fixture_notes(&mut self, unread: Touched) -> Touched {
        let notes = crate::sim::game_entity::NameNote::fixture_notes();
        if std::mem::replace(&mut self.fixture_notes, notes) == notes {
            unread
        } else {
            Touched::All
        }
    }

    /// The Bullet subset of the same index, for Anim4's dedicated holder
    /// dispatch725A16..725A4C. No generic Object callbacks run on this route.
    pub(crate) fn projectiles_reached_by(
        &mut self,
        projectiles: &mut ProjectileStore,
        expired: u64,
    ) -> Vec<u64> {
        self.check_attached();
        self.refresh_projectiles(projectiles);
        self.projectiles.reaching(expired)
    }

    fn refresh_projectiles(&mut self, projectiles: &mut ProjectileStore) {
        let touched = projectiles.take_touched();
        if projectiles.len() == 0 && self.projectiles.holds.is_empty() {
            self.projectiles.built = true;
            return;
        }
        if self.projectiles.built && matches!(&touched, Touched::Ids(ids) if ids.is_empty()) {
            return;
        }
        let ids = self.projectiles.rereads(
            touched,
            projectiles.len(),
            PARALLEL_FROM,
            || projectiles.iter().map(|(&id, _)| id).collect(),
        );
        self.projectiles.reread(&ids, |id, names| {
            projectiles
                .get(id)
                .map(|bullet| named(names, bullet.expiry_names()))
        });
    }
}

impl StoreIndex {
    /// The listeners to re-read: those `touched` names, or every stored one
    /// (`stored_ids`, ascending) when the log cannot say which or names as
    /// many ids as the store holds (its ids repeat, so sorting them would
    /// cost more), after dropping what the removed ones held. Fewer than
    /// `sort_below` logged ids come back ascending without repeats; more
    /// come back as logged, where a repeat is re-read and reports what its
    /// first reading did.
    fn rereads(
        &mut self,
        touched: Touched,
        stored: usize,
        sort_below: usize,
        stored_ids: impl FnOnce() -> Vec<u64>,
    ) -> Vec<u64> {
        match touched {
            Touched::Ids(mut ids)
                if self.built && (ids.is_empty() || ids.len() <= stored.saturating_mul(2).max(64)) =>
            {
                if ids.len() > 1 && ids.len() < sort_below {
                    ids.sort_unstable();
                    ids.dedup();
                }
                ids
            }
            _ => {
                self.built = true;
                let ids = if stored == 0 {
                    Vec::new()
                } else {
                    stored_ids()
                };
                if !self.holds.is_empty() {
                    let mut gone: Vec<u64> = self
                        .holds
                        .keys()
                        .copied()
                        .filter(|id| ids.binary_search(id).is_err())
                        .collect();
                    gone.sort_unstable();
                    for id in gone {
                        self.replace(id, None);
                    }
                }
                ids
            }
        }
    }

    /// Re-read a single listener `id` with `read` using one map entry lookup.
    fn reread_one(&mut self, id: u64, read: impl FnOnce(u64, &mut Vec<u64>) -> Option<bool>) {
        let mut names = std::mem::take(&mut self.names);
        self.reread_into_entry(id, &mut names, |names| read(id, names));
        names.clear();
        self.names = names;
    }

    /// Re-read `ids` with `read`, which pushes the ids a stored listener
    /// names (repeats possible) and says whether any expiry reaches it, or
    /// answers `None` for a removed one, and record what changed.
    fn reread(&mut self, ids: &[u64], read: impl Fn(u64, &mut Vec<u64>) -> Option<bool>) {
        if ids.is_empty() {
            return;
        }
        let mut names = std::mem::take(&mut self.names);
        for &id in ids {
            self.reread_into_entry(id, &mut names, |names| read(id, names));
        }
        names.clear();
        self.names = names;
    }

    /// Re-read listener `id` and update `self.holds`, `self.named_by`, and
    /// `self.every` in a single `self.holds` lookup, without allocating when
    /// holdings are unchanged or fit inline.
    fn reread_into_entry(
        &mut self,
        id: u64,
        names: &mut Vec<u64>,
        read: impl FnOnce(&mut Vec<u64>) -> Option<bool>,
    ) {
        names.clear();
        let every = read(names);
        normalize_names(names);
        let new_holds = every.filter(|&every| every || !names.is_empty());
        match self.holds.entry(id) {
            Entry::Occupied(mut entry) => {
                let old = entry.get();
                if let Some(new_every) = new_holds {
                    if old.every == new_every && old.names.as_slice() == names.as_slice() {
                        return;
                    }
                    Self::sync_named_by(&mut self.named_by, id, old.names.as_slice(), names);
                    match (old.every, new_every) {
                        (true, false) => {
                            self.every.remove(&id);
                        }
                        (false, true) => {
                            self.every.insert(id);
                        }
                        _ => {}
                    }
                    let slot = entry.get_mut();
                    slot.names.assign_sorted_dedup(names);
                    slot.every = new_every;
                } else {
                    Self::sync_named_by(&mut self.named_by, id, old.names.as_slice(), &[]);
                    if old.every {
                        self.every.remove(&id);
                    }
                    entry.remove();
                }
            }
            Entry::Vacant(entry) => {
                if let Some(new_every) = new_holds {
                    for &named in names.iter() {
                        self.named_by.entry(named).or_default().add(id);
                    }
                    if new_every {
                        self.every.insert(id);
                    }
                    entry.insert(Holds {
                        names: HeldNames::from_sorted_dedup(names),
                        every: new_every,
                    });
                }
            }
        }
    }

    /// Update `named_by` for the symmetric difference of sorted, deduplicated
    /// `old` and `new` name slices for listener `id`.
    fn sync_named_by(
        named_by: &mut LookupMap<u64, SmallIds<2>>,
        id: u64,
        mut left: &[u64],
        mut came: &[u64],
    ) {
        loop {
            match (left.first(), came.first()) {
                (None, None) => break,
                (Some(&was), Some(&is)) if was == is => {
                    left = &left[1..];
                    came = &came[1..];
                }
                (Some(&was), Some(&is)) if was < is => {
                    Self::unname(named_by, was, id);
                    left = &left[1..];
                }
                (Some(&was), None) => {
                    Self::unname(named_by, was, id);
                    left = &left[1..];
                }
                (_, Some(&is)) => {
                    named_by.entry(is).or_default().add(id);
                    came = &came[1..];
                }
            }
        }
    }

    /// [`Self::reread`], on the worker pool when there are many.
    fn reread_pooled(
        &mut self,
        ids: &[u64],
        read: impl Fn(u64, &mut Vec<u64>) -> Option<bool> + Sync,
    ) {
        // Handing a few ids to the worker pool costs more than reading them.
        if ids.len() < PARALLEL_FROM {
            return self.reread(ids, read);
        }
        let index = &*self;
        let tasks: Vec<&[u64]> = ids.chunks(POOLED_TASK).collect();
        // Each worker names into its own scratch, and each task answers only
        // the listeners whose holdings changed, in the order of its ids.
        let changes = crate::sim::parallel::map_with(&tasks, Vec::new(), |names, task| {
            task.iter()
                .filter_map(|&id| {
                    index
                        .change(id, names, |names| read(id, names))
                        .map(|now| (id, now))
                })
                .collect::<Vec<_>>()
        });
        for (id, now) in changes.into_iter().flatten() {
            self.replace(id, now);
        }
    }

    /// What re-reading listener `id` with `read` changes: `None` when it
    /// holds what the index holds for it, else what it holds now (`None`
    /// when an expiry passes it over). A listener that holds what it held
    /// allocates nothing; `names` is scratch.
    fn change(
        &self,
        id: u64,
        names: &mut Vec<u64>,
        read: impl FnOnce(&mut Vec<u64>) -> Option<bool>,
    ) -> Option<Option<Holds>> {
        names.clear();
        let every = read(names);
        normalize_names(names);
        let held = self.holds.get(&id);
        let unchanged = match every {
            Some(every) => held.map_or(!every && names.is_empty(), |held| {
                held.every == every && held.names.as_slice() == names.as_slice()
            }),
            None => held.is_none(),
        };
        (!unchanged).then(|| {
            every
                .filter(|&every| every || !names.is_empty())
                .map(|every| Holds {
                    names: HeldNames::from_sorted_dedup(names),
                    every,
                })
        })
    }

    /// The listeners an expiry of `expired` reaches: those any expiry
    /// reaches, then those naming it, each part ascending.
    fn reaching(&self, expired: u64) -> Vec<u64> {
        let mut reaching: Vec<u64> = self.every.iter().copied().collect();
        let every = reaching.len();
        if !self.named_by.is_empty()
            && let Some(named) = self.named_by.get(&expired)
        {
            reaching.extend(named.iter());
        }
        if reaching.len() > every + 1 {
            reaching[every..].sort_unstable();
        }
        reaching
    }

    fn extend_reaching_ids(&self, expired: u64, out: &mut Vec<u64>) {
        if !self.every.is_empty() {
            out.extend(self.every.iter().copied());
        }
        if !self.named_by.is_empty()
            && let Some(named) = self.named_by.get(&expired)
        {
            out.extend(named.iter());
        }
    }

    /// [`Self::reaching`] onto the end of `reached`, each with `kind`,
    /// without a list of its own.
    fn extend_reaching(
        &self,
        expired: u64,
        kind: ObjectKind,
        reached: &mut Vec<(u64, ObjectKind)>,
    ) {
        if !self.every.is_empty() {
            reached.extend(self.every.iter().map(|&id| (id, kind)));
        }
        let named_start = reached.len();
        if !self.named_by.is_empty()
            && let Some(named) = self.named_by.get(&expired)
        {
            reached.extend(named.iter().map(|id| (id, kind)));
        }
        if reached.len() > named_start + 1 {
            reached[named_start..].sort_unstable_by_key(|&(id, _)| id);
        }
    }

    /// Listener `listener` no longer names `named` in `named_by`.
    fn unname(named_by: &mut LookupMap<u64, SmallIds<2>>, named: u64, listener: u64) {
        let listed = match named_by.entry(named) {
            Entry::Occupied(mut by) => {
                let listed = by.get_mut().remove(listener);
                if by.get().is_empty() {
                    by.remove();
                }
                listed
            }
            Entry::Vacant(_) => false,
        };
        debug_assert!(listed, "listener {listener} was not listed under {named}");
    }

    /// Record that listener `id` holds `now`, changing only the names and
    /// the flag that differ from what it held.
    fn replace(&mut self, id: u64, now: Option<Holds>) {
        match self.holds.entry(id) {
            Entry::Occupied(mut entry) => {
                if Some(entry.get()) == now.as_ref() {
                    return;
                }
                let old = entry.get();
                Self::sync_named_by(
                    &mut self.named_by,
                    id,
                    old.names.as_slice(),
                    Holds::names_of(now.as_ref()),
                );
                let new_every = now.as_ref().is_some_and(|holds| holds.every);
                match (old.every, new_every) {
                    (true, false) => {
                        self.every.remove(&id);
                    }
                    (false, true) => {
                        self.every.insert(id);
                    }
                    _ => {}
                }
                match now {
                    Some(now) => {
                        *entry.get_mut() = now;
                    }
                    None => {
                        entry.remove();
                    }
                }
            }
            Entry::Vacant(entry) => {
                let Some(now) = now else {
                    return;
                };
                for &named in now.names.as_slice() {
                    self.named_by.entry(named).or_default().add(id);
                }
                if now.every {
                    self.every.insert(id);
                }
                entry.insert(now);
            }
        }
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;
    use crate::sim::anim_class::{AnimObject, AnimRuntime, AnimWorldCoord};
    use crate::sim::capture_manager::CaptureManagerState;
    use crate::sim::combat::{RAD_NO_ATTACKER, TargetKind};
    use crate::sim::components::NavTargetRef;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::intern::InternedId;
    use crate::sim::projectile::{ProjectilePayload, ProjectileTarget};
    use crate::sim::spawn_manager::{
        SpawnManagerState, SpawnManagerStore, SpawnSlot, SpawnSlotState,
    };
    use crate::sim::timer::CdTimer;

    /// Every listener store.
    #[derive(Default)]
    struct Stores {
        entities: EntityStore,
        anims: AnimStore,
        particle_systems: ParticleSystemStore,
        projectiles: ProjectileStore,
        waves: WaveStore,
        terrain: TerrainObjectStore,
        spawn_managers: SpawnManagerStore,
    }

    impl Stores {
        fn listeners(&mut self) -> ListenerStores<'_> {
            ListenerStores {
                entities: &mut self.entities,
                anims: &mut self.anims,
                particle_systems: &mut self.particle_systems,
                projectiles: &mut self.projectiles,
                waves: &mut self.waves,
                terrain: &mut self.terrain,
                spawn_managers: &self.spawn_managers,
            }
        }
    }

    /// Reach `expired` through the index and check it against asking every
    /// stored object.
    fn reach(index: &mut ExpiryListeners, stores: &mut Stores, expired: u64) -> Vec<u64> {
        let reached = index.reached_by(stores.listeners(), expired);
        assert_eq!(
            reached,
            ExpiryListeners::asked_of_every(&stores.listeners(), expired),
            "index and stores disagree on {expired}"
        );
        reached.into_iter().map(|(id, _)| id).collect()
    }

    fn anim(id: u64) -> AnimObject {
        AnimObject::new_unattached_for_test(
            id,
            id as i32,
            InternedId::from_index(0),
            AnimWorldCoord { x: 0, y: 0, z: 0 },
            AnimRuntime {
                current_frame: 0,
                frame_step: 1,
                delay_remaining: 0,
                rate_reload: 1,
                frame_timer: crate::sim::timer::CdTimer::started(0, 1),
                loop_remaining: 0,
                first_ai_guard: false,
                constructor_reverse: false,
                inactive: false,
                paused: false,
                is_veins: false,
                temporal_paused: false,
            },
        )
    }

    /// A local anim: a VERA presentation anim, which rides its owner but is
    /// not in the Anim array.
    fn presentation_anim(id: u64) -> AnimObject {
        let mut anim = anim(id);
        anim.mark_presentation_for_test();
        anim
    }

    fn bullet(stores: &mut Stores, id: u64, source: u64, target: ProjectileTarget) {
        let payload = ProjectilePayload::new(40, InternedId::from_index(3), None, false);
        stores
            .projectiles
            .construct(id, 0, 0, source, target, payload);
    }

    /// Retarget a stored entity through the class setter's store.
    fn retarget(entities: &mut EntityStore, id: u64, target: u64) {
        let (entity, attack_target) = entities.get_mut_with_attack_target(id).unwrap();
        let note = entity.note_names();
        attack_target.set(Some(TargetKind::Entity(target)), note);
    }

    fn attacker(id: u64, target: u64) -> (GameEntity, crate::sim::entity_store::HotRow) {
        let entity = GameEntity::test_default(id, "MTNK", "Americans", 10, 10);
        let base = crate::sim::entity_store::HotRow::constructed(0, 100);
        let mut attack_target = crate::sim::combat::TarCom::default();
        attack_target.set_for_test(Some(TargetKind::Entity(target)));
        let hot = crate::sim::entity_store::HotRow::from_parts(
            base.body_frame_counter(),
            base.unit_firing_counter(),
            base.unit_death_counter(),
            base.estimated_health(),
            base.turret_rotation_latch(),
            base.last_fire_frame(),
            base.turret_rotate_latch(),
            base.airstrike_tint(),
            base.mover_facts(),
            base.move_sound(),
            base.passive_scan(),
            base.produce_cash(),
            base.turret_anim_frame(),
            base.cached_spatial_threat(),
            base.foot_occupation_enabled(),
            base.ion_blast_lift_pixels(),
            base.flashing(),
            base.stage(),
            base.rearm_timer(),
            base.body_facing(),
            attack_target,
            base.status(),
            base.health(),
            base.mission(),
        );
        (entity, hot)
    }

    #[test]
    fn the_index_reaches_what_asking_every_entity_reaches() {
        let mut entities = EntityStore::new();
        let (e1, hot1) = attacker(1, 3);
        entities.insert_with_hot_for_test(e1, hot1);
        let mut controller = GameEntity::test_default(2, "YURI", "Russians", 12, 12);
        controller.install_capture_manager(Box::new(CaptureManagerState::with_victims_for_test(
            3,
            false,
            &[3],
        )));
        entities.insert(controller);
        entities.insert(GameEntity::test_default(3, "HTNK", "Russians", 14, 14));
        let (mut docked, docked_hot) = attacker(4, 3);
        docked.mark_live_contact_with(3);
        entities.insert_with_hot_for_test(docked, docked_hot);
        let mut infested = GameEntity::test_default(6, "HTNK", "Russians", 16, 16);
        infested.parasite_mut().set_eater_for_test(Some(8));
        entities.insert(infested);
        let mut stores = Stores {
            entities,
            ..Stores::default()
        };
        let mut index = ExpiryListeners::default();

        // Itself, the entities naming it once or twice (one through its
        // CaptureManager), and the one that any expiry reaches.
        assert_eq!(reach(&mut index, &mut stores, 3), [1, 2, 3, 4, 6]);
        assert_eq!(reach(&mut index, &mut stores, 9), [6]);
        // A retarget is read back on the next expiry.
        retarget(&mut stores.entities, 1, 4);
        assert_eq!(reach(&mut index, &mut stores, 3), [2, 3, 4, 6]);
        assert_eq!(reach(&mut index, &mut stores, 4), [1, 4, 6]);
        // An entity inserted after the index was built.
        let (e5, hot5) = attacker(5, 3);
        stores.entities.insert_with_hot_for_test(e5, hot5);
        assert_eq!(reach(&mut index, &mut stores, 3), [2, 3, 4, 5, 6]);
        // A removed entity reaches nothing and is no listener itself.
        stores.entities.remove(4);
        assert_eq!(reach(&mut index, &mut stores, 4), [1, 6]);
        assert_eq!(reach(&mut index, &mut stores, 3), [2, 3, 5, 6]);
        // A walk over every entity makes it re-read them all.
        for entity in stores.entities.values_mut() {
            entity.clear_capture_manager();
            if let Some(parasite) = entity.parasite_if_stored_mut() {
                parasite.set_eater_for_test(None);
            }
        }
        assert_eq!(reach(&mut index, &mut stores, 3), [3, 5]);
        assert_eq!(reach(&mut index, &mut stores, 4), [1]);
    }

    /// Entities 1..=5, read once by `index`.
    fn read_entities(index: &mut ExpiryListeners) -> Stores {
        let mut stores = Stores::default();
        for id in 1..=5 {
            stores
                .entities
                .insert(GameEntity::test_default(id, "MTNK", "Americans", 10, 10));
        }
        assert!(reach(index, &mut stores, 20).is_empty());
        stores
    }

    #[test]
    fn a_cleared_name_is_not_found() {
        let mut index = ExpiryListeners::default();
        let mut stores = read_entities(&mut index);
        let entity = stores.entities.get_mut(1).unwrap();
        let note = entity.note_names();
        entity
            .navigation
            .publish_nav_com(Some(NavTargetRef::object(20)), note);
        assert!(reach(&mut index, &mut stores, 30).is_empty());
        // A clear takes no note: the index still names 1 for 20, asks it,
        // and forgets it.
        stores.entities.get_mut(1).unwrap().navigation.stop_moving();
        assert!(reach(&mut index, &mut stores, 20).is_empty());
        assert!(index.entities.named_by.get(&20).is_none());
    }

    #[test]
    fn a_spawn_manager_reaches_its_owner_by_its_targets_and_children() {
        let mut launcher = GameEntity::test_default(1, "V3", "Russians", 10, 10);
        let mut manager = SpawnManagerState::for_test(
            InternedId::from_index(0),
            vec![SpawnSlot::for_test(
                Some(5),
                SpawnSlotState::InFlight,
                CdTimer::default(),
                true,
            )],
        );
        manager.set_current_target_for_test(Some(TargetKind::Entity(6)));
        manager.set_queued_target_for_test(Some(TargetKind::Cell(3, 3)));
        launcher.install_spawn_manager(Box::new(manager));
        let mut entities = EntityStore::new();
        entities.insert(launcher);
        let mut stores = Stores {
            entities,
            ..Stores::default()
        };
        let mut index = ExpiryListeners::default();

        assert_eq!(reach(&mut index, &mut stores, 1), [1]);
        assert_eq!(reach(&mut index, &mut stores, 5), [1]);
        assert_eq!(reach(&mut index, &mut stores, 6), [1]);
        assert!(reach(&mut index, &mut stores, 7).is_empty());
        // A queued entity target is read back on the next expiry.
        let launcher = stores.entities.get_mut(1).unwrap();
        let note = launcher.note_names();
        launcher
            .spawn_manager_mut_for_test()
            .unwrap()
            .queue_target(Some(TargetKind::Entity(7)), note);
        assert_eq!(reach(&mut index, &mut stores, 7), [1]);
    }

    #[test]
    fn a_stored_spawn_manager_reaches_its_owner_without_an_entity_cache() {
        let mut launcher = GameEntity::test_default(1, "V3", "Russians", 10, 10);
        launcher.clear_spawn_manager();
        let manager = SpawnManagerState::for_test(
            InternedId::from_index(0),
            vec![SpawnSlot::for_test(
                Some(5),
                SpawnSlotState::InFlight,
                CdTimer::default(),
                true,
            )],
        );
        let mut entities = EntityStore::new();
        entities.insert(launcher);
        let mut stores = Stores {
            entities,
            ..Stores::default()
        };
        stores.spawn_managers.insert_for_test(1, manager);
        let mut index = ExpiryListeners::default();

        assert_eq!(reach(&mut index, &mut stores, 5), [1]);
    }

    #[test]
    fn a_reread_changes_only_the_names_that_came_and_left() {
        let mut index = StoreIndex::default();
        let holds = |names: &[u64], every| {
            Some(Holds {
                names: HeldNames::from_sorted_dedup(names),
                every,
            })
        };
        let pairs = |index: &StoreIndex| {
            let mut pairs: Vec<(u64, u64)> = index
                .named_by
                .iter()
                .flat_map(|(&named, by)| by.iter().map(move |listener| (named, listener)))
                .collect();
            pairs.sort_unstable();
            pairs
        };
        index.replace(5, holds(&[10, 20, 30], false));
        index.replace(6, holds(&[20], true));
        assert_eq!(pairs(&index), [(10, 5), (20, 5), (20, 6), (30, 5)]);
        // 10 and 30 leave, 15 and 40 come, 20 stays; the other listener's
        // pair on 20 is not touched.
        index.replace(5, holds(&[15, 20, 40], true));
        assert_eq!(pairs(&index), [(15, 5), (20, 5), (20, 6), (40, 5)]);
        assert_eq!(index.reaching(20), [5, 6, 5, 6]);
        // The flag alone, then everything.
        index.replace(6, holds(&[20], false));
        assert_eq!(index.every.iter().copied().collect::<Vec<_>>(), [5]);
        index.replace(5, None);
        assert_eq!(pairs(&index), [(20, 6)]);
        assert!(index.every.is_empty() && !index.holds.contains_key(&5));
    }

    /// The listeners an expiry reaches go onto the caller's list as
    /// [`StoreIndex::reaching`] lists them: those any expiry reaches, then
    /// those naming it, each part ascending.
    #[test]
    fn reaching_onto_a_list_lists_as_reaching() {
        let mut index = StoreIndex::default();
        let holds = |names: &[u64], every| {
            Some(Holds {
                names: HeldNames::from_sorted_dedup(names),
                every,
            })
        };
        index.replace(9, holds(&[20], true));
        index.replace(7, holds(&[20], false));
        index.replace(3, holds(&[20, 30], true));
        index.replace(5, holds(&[30], false));
        for expired in [20, 30, 40] {
            let mut reached = vec![(1, ObjectKind::Entity)];
            index.extend_reaching(expired, ObjectKind::Wave, &mut reached);
            let listed: Vec<(u64, ObjectKind)> = std::iter::once((1, ObjectKind::Entity))
                .chain(
                    index
                        .reaching(expired)
                        .into_iter()
                        .map(|id| (id, ObjectKind::Wave)),
                )
                .collect();
            assert_eq!(reached, listed, "expired {expired}");
        }
    }

    #[test]
    fn a_local_anim_is_not_a_pointer_expiry_listener() {
        let mut stores = Stores::default();
        stores
            .entities
            .insert(GameEntity::test_default(3, "HTNK", "Russians", 14, 14));
        // Two anims in the Anim array, so the index re-reads after the first
        // expiry only what the touch log names.
        stores.anims.insert(anim(10));
        stores.anims.insert(anim(11));
        let mut index = ExpiryListeners::default();
        assert_eq!(reach(&mut index, &mut stores, 3), [3]);

        // A presentation anim rides its owner. It is a local anim, outside the
        // Anim array, so the expiry of its owner does not reach it: it ends
        // with the owner's UnInit instead.
        let local = stores.anims.allocate_local_id();
        stores.anims.insert(presentation_anim(local));
        stores.anims.set_owner_entity_for_test(local, Some(3));
        let _ = stores
            .anims
            .get_mut(local)
            .expect("the local anim is stored");
        assert_eq!(reach(&mut index, &mut stores, 3), [3]);
    }

    #[test]
    fn listeners_that_name_an_object_later_still_come_in_id_order() {
        let mut stores = Stores::default();
        for id in [30, 31, 32] {
            bullet(&mut stores, id, RAD_NO_ATTACKER, ProjectileTarget::None);
        }
        stores.projectiles.await_anim(31, Some(7));
        stores.projectiles.await_anim(32, Some(7));
        let mut index = ExpiryListeners::default();
        assert_eq!(reach(&mut index, &mut stores, 7), [31, 32]);
        // Only bullet 30 is re-read, so the index lists it after the other
        // two, beyond the two kept in place; what it reaches still ascends.
        stores.projectiles.await_anim(30, Some(7));
        assert_eq!(reach(&mut index, &mut stores, 7), [30, 31, 32]);
        assert_eq!(
            index.projectiles_reached_by(&mut stores.projectiles, 7),
            [30, 31, 32]
        );
    }

    #[test]
    fn awaited_anim_names_share_the_existing_bullet_index_and_rebuilds() {
        let mut stores = Stores::default();
        // An awaited-only holder, and one with all three compared fields
        // aliasing. Membership follows +154 independently of the wait flag.
        bullet(&mut stores, 30, RAD_NO_ATTACKER, ProjectileTarget::None);
        bullet(&mut stores, 31, 7, ProjectileTarget::Entity(7));
        stores.projectiles.await_anim(30, Some(7));
        stores.projectiles.await_anim(31, Some(7));
        let mut index = ExpiryListeners::default();
        assert_eq!(reach(&mut index, &mut stores, 7), [30, 31]);
        assert_eq!(
            index.projectiles_reached_by(&mut stores.projectiles, 7),
            [30, 31]
        );
        assert!(
            index
                .projectiles_reached_by(&mut stores.projectiles, 8)
                .is_empty()
        );
        // Replacement removes the old relation, and an awaited-only clear
        // reports changed. The aliased holder occurs just once.
        stores.projectiles.await_anim(30, Some(8));
        assert_eq!(reach(&mut index, &mut stores, 7), [31]);
        assert_eq!(reach(&mut index, &mut stores, 8), [30]);
        assert_eq!(
            stores
                .projectiles
                .pointer_expired(30, 8, ProjectileTarget::None, false),
            Some((true, false))
        );
        assert!(reach(&mut index, &mut stores, 8).is_empty());
        assert_eq!(
            stores
                .projectiles
                .pointer_expired(31, 7, ProjectileTarget::None, false),
            Some((true, false))
        );
        assert!(reach(&mut index, &mut stores, 7).is_empty());
        stores.projectiles.await_anim(30, Some(9));
        assert_eq!(reach(&mut index, &mut stores, 9), [30]);
        stores.projectiles.remove(30);
        assert!(reach(&mut index, &mut stores, 9).is_empty());
        stores.projectiles.await_anim(31, Some(10));
        let restored: ProjectileStore = crate::util::save_codec::deserialize(
            &crate::util::save_codec::serialize(&stores.projectiles).unwrap(),
        )
        .unwrap();
        stores.projectiles.await_anim(31, None);
        assert!(reach(&mut index, &mut stores, 10).is_empty());
        stores.projectiles = restored;
        assert_eq!(reach(&mut index, &mut stores, 10), [31]);
        let cloned = stores.projectiles.clone();
        stores.projectiles.await_anim(31, None);
        assert!(reach(&mut index, &mut stores, 10).is_empty());
        stores.projectiles = cloned;
        assert_eq!(reach(&mut index, &mut stores, 10), [31]);
    }
}
