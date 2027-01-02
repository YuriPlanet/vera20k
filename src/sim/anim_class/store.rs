//! `AnimStore`, the id-keyed animation storage with its touch logs, owner
//! counts and local-anim queue, and the effect-anim presentation choice.

use crate::sim::world::Simulation;

use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use super::follow_ups::AnimFollowUp;
use super::{AnimId, AnimObject, AnimRemap, AnimWorldCoord};
use crate::sim::intern::InternedId;
use crate::sim::touch_log::{TouchLog, Touched};
use crate::util::lookup_hash::{LookupMap, LookupSet};
use vera20k_sim_order::sim::{LOCAL_ANIM_ID_BASE, is_local_anim_id};
use vera20k_sim_storage::sim::dense_id_map::DenseIdMap;

/// Animation objects by id. Every `&mut AnimObject` goes through the store,
/// which records it for the pointer-expiry index.
pub struct AnimStore {
    anims: DenseIdMap<AnimObject>,
    /// VERA-only: how many stored anims name each owner at `+0xCC`
    /// (`owner_entity`), so [`Self::another_owned_by`] answers the Anim
    /// array scans without walking it. The anims' owners are the truth:
    /// [`Self::insert`] and [`Self::remove`] keep it, and
    /// [`Self::set_owner_entity`] is the owners' one writer. Rebuilt on load,
    /// never saved, compared or hashed; only looked up.
    owner_counts: LookupMap<u64, u32>,
    /// VERA-only: how many stored anims name each Techno as Phobos
    /// `AnimExt::Invoker` (`invoker`), so Techno destruction invalidates its
    /// anims without scanning the array when none names it. The anims'
    /// fields are the truth: `insert`, `remove`, `set_invoker` and
    /// `invalidate_invoker` keep it. Rebuilt on load, never saved, compared
    /// or hashed; only looked up.
    invoker_counts: LookupMap<u64, u32>,
    /// Which anims may have changed since each reader last took its log
    /// ([`Self::take_touched`]). Transient: never saved, compared or hashed.
    touched: TouchLog,
    /// Which anims may draw differently since the presentation last took the
    /// log ([`Self::take_looks`]): stored, or given a new colour remap or, by
    /// [`Self::note_look`], a new type. The simulation never reads it; never
    /// saved, compared or hashed.
    looks: TouchLog,
    /// The local anims, which only this game runs and draws: a LAN or online
    /// MoveFlash, which `FootClass::ClickedAction_Cell` moves out of
    /// AnimClass::Array (`0x00A8E9A8`) into its own list (`0x00A83E00`,
    /// `0x004D7FD7..0x004D8062`). They take ids from their own range
    /// ([`is_local_anim_id`]). The by-id reads and writes find them; the
    /// shared array's readers, comparisons, saves and the world hash leave
    /// them out. A local move flash has no owner. A presentation effect may
    /// follow a firer until it disappears, even temporarily.
    local: DenseIdMap<AnimObject>,
    /// Only attached presentation effects, indexed for O(1) owner expiry. They
    /// stay out of shared owner counts and the simulation listener list.
    presented_owners: LookupMap<u64, SmallVec<[AnimId; 2]>>,
    /// The id the next local anim takes.
    next_local: AnimId,
    /// Local anims Destroy has retired, which the end-of-frame drain removes
    /// ([`Self::drain_local_deletes`]): the shared pending-delete queue is
    /// hashed, so they stay out of it.
    local_deletes: Vec<AnimId>,
    /// Membership index for `local_deletes` so retirement and presentation
    /// filtering check queued deletion in O(1).
    local_delete_set: LookupSet<AnimId>,
    /// What the anims' constructors and Starts left for the world, in the
    /// order they left it ([`AnimFollowUp`]). Empty between frames: never
    /// saved, compared or hashed.
    follow_ups: Vec<AnimFollowUp>,
}

/// How a world makes the effect anims (muzzle flashes, impacts, trailers)
/// that change nothing but their own picture: in native order, as a new world
/// does, or as presentation anims ([`AnimConstructorInput::Presentation`])
/// once [`Simulation::present_effect_anims`] has asked. The choice decides
/// the unique ids later objects take, so a save carries it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EffectAnims {
    presentation: bool,
}

impl AnimStore {
    pub fn get(&self, id: AnimId) -> Option<&AnimObject> {
        if is_local_anim_id(id) {
            return self.local.get(&id);
        }
        self.anims.get(&id)
    }

    /// Animation timing cannot change the owner or attached projectile.
    /// Keep frame advances out of the pointer-expiry listener's input.
    #[inline]
    pub(super) fn apply_clock(&mut self, id: AnimId, plan: &super::parallel_anim::AnimPlan) {
        let list = if is_local_anim_id(id) {
            &mut self.local
        } else {
            &mut self.anims
        };
        if let Some(anim) = list.get_mut(&id) {
            plan.apply_clock(&mut anim.runtime);
        }
    }

    pub fn get_mut(&mut self, id: AnimId) -> Option<&mut AnimObject> {
        if is_local_anim_id(id) {
            return self.local.get_mut(&id);
        }
        let stored = self.anims.len();
        let anim = self.anims.get_mut(&id)?;
        self.touched.note(id, stored);
        Some(anim)
    }

    /// A house's colour conversion as the anim's remap (`+0xD4`), frozen at
    /// the write; later disguise or owner changes must not recolor the anim.
    /// Unit deploy739C1A/739DFE store the one Techno705D70 returns (its
    /// custom-palette arm is unported there: no retail deploying Unit sets
    /// art `Palette=`); InfantryClass::ReceiveDamage's InfDeath 9 arm
    /// the house's colour scheme's (`0x00518AB5..0x00518AC9`,
    /// `0x00518AE4..0x00518AF9`).
    pub fn set_anim_house_remap(&mut self, id: AnimId, house: InternedId) -> bool {
        self.set_anim_remap(id, AnimRemap::House(house))
    }

    /// Assign the producer's frozen Convert identity (`Anim+0xD4`). Custom
    /// groups also retain their resource name, independently of any owner.
    pub fn set_anim_remap(&mut self, id: AnimId, remap: AnimRemap) -> bool {
        let Some(anim) = self.get_mut(id) else {
            return false;
        };
        anim.remap = Some(remap);
        self.looks.note(id, self.anims.len());
        true
    }

    /// Drop the anim's Convert (`Anim+0xD4 = 0`): Ares
    /// InfantryClass_ReceiveDamage_InfantryVirus2 (10025F50, hook 0x51887B).
    pub(crate) fn clear_anim_remap(&mut self, id: AnimId) -> bool {
        let Some(anim) = self.get_mut(id) else {
            return false;
        };
        anim.remap = None;
        true
    }

    pub(crate) fn insert(&mut self, object: AnimObject) -> Option<AnimObject> {
        let id = object.stable_id;
        self.looks.note(id, self.anims.len());
        if is_local_anim_id(id) {
            debug_assert!(object.owner_entity.is_none());
            let replaced = self.local.insert(id, object);
            if let Some(owner) = replaced.as_ref().and_then(|old| old.owner_entity) {
                remove_presented_owner(&mut self.presented_owners, owner, id);
            }
            return replaced;
        }
        self.touched.note(id, self.anims.len());
        count_owner(&mut self.owner_counts, object.owner_entity);
        count_invoker(&mut self.invoker_counts, object.invoker);
        let replaced = self.anims.insert(id, object);
        if let Some(replaced) = &replaced {
            uncount_owner(&mut self.owner_counts, replaced.owner_entity);
            uncount_invoker(&mut self.invoker_counts, replaced.invoker);
        }
        replaced
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_for_test(&mut self, object: AnimObject) -> Option<AnimObject> {
        self.insert(object)
    }

    /// Move an unattached shared anim into the local list so a test can
    /// exercise the `is_local_anim_id` gates (which skip the shared
    /// pending-delete pre-gate) without changing shared save/hash state.
    #[cfg(any(test, feature = "test-support"))]
    pub fn make_local_for_test(&mut self, id: AnimId) -> Option<AnimId> {
        if is_local_anim_id(id) {
            return self.local.contains_key(&id).then_some(id);
        }
        let mut anim = self.remove(id)?;
        let local = self.allocate_local_id();
        anim.stable_id = local;
        debug_assert!(anim.owner_entity.is_none());
        self.insert(anim);
        Some(local)
    }

    pub(crate) fn remove(&mut self, id: AnimId) -> Option<AnimObject> {
        if is_local_anim_id(id) {
            let removed = self.local.remove(&id);
            if let Some(removed) = &removed
                && let Some(owner) = removed.owner_entity
            {
                remove_presented_owner(&mut self.presented_owners, owner, id);
            }
            return removed;
        }
        let removed = self.anims.remove(&id);
        if let Some(removed) = &removed {
            uncount_owner(&mut self.owner_counts, removed.owner_entity);
            uncount_invoker(&mut self.invoker_counts, removed.invoker);
            self.touched.note(id, self.anims.len());
        }
        removed
    }

    /// Write `id`'s owner (`+0xCC`), returning the one it replaced, or `None`
    /// when `id` is not stored. The owners' one writer.
    pub(crate) fn set_owner_entity(
        &mut self,
        id: AnimId,
        owner: Option<u64>,
    ) -> Option<Option<u64>> {
        // A presentation anim follows its owner too. No Anim array scan
        // counts it ([`Self::another_owned_by`]): it raises no owner flag.
        if is_local_anim_id(id) {
            let anim = self.local.get_mut(&id)?;
            debug_assert!(anim.presentation.is_some() || owner.is_none());
            let replaced = std::mem::replace(&mut anim.owner_entity, owner);
            if let Some(old) = replaced {
                remove_presented_owner(&mut self.presented_owners, old, id);
            }
            if let Some(new) = owner {
                add_presented_owner(&mut self.presented_owners, new, id);
            }
            return Some(replaced);
        }
        let stored = self.anims.len();
        let anim = self.anims.get_mut(&id)?;
        self.touched.note(id, stored);
        let replaced = std::mem::replace(&mut anim.owner_entity, owner);
        uncount_owner(&mut self.owner_counts, replaced);
        count_owner(&mut self.owner_counts, owner);
        Some(replaced)
    }

    /// Write `id`'s Phobos invoker and invoker House together, keeping the
    /// reverse index in step. Returns false when `id` is not stored.
    pub(crate) fn set_invoker(
        &mut self,
        id: AnimId,
        invoker: Option<u64>,
        house: Option<InternedId>,
    ) -> bool {
        if is_local_anim_id(id) {
            let Some(anim) = self.local.get_mut(&id) else {
                return false;
            };
            anim.invoker = invoker;
            anim.invoker_house = house;
            return true;
        }
        let stored = self.anims.len();
        let Some(anim) = self.anims.get_mut(&id) else {
            return false;
        };
        self.touched.note(id, stored);
        let replaced = std::mem::replace(&mut anim.invoker, invoker);
        uncount_invoker(&mut self.invoker_counts, replaced);
        count_invoker(&mut self.invoker_counts, invoker);
        anim.invoker_house = house;
        true
    }

    pub(crate) fn mark_techno_trailer_anim(&mut self, id: AnimId) -> bool {
        if is_local_anim_id(id) {
            let Some(anim) = self.local.get_mut(&id) else {
                return false;
            };
            anim.is_techno_trailer_anim = true;
            return true;
        }
        let stored = self.anims.len();
        let Some(anim) = self.anims.get_mut(&id) else {
            return false;
        };
        self.touched.note(id, stored);
        anim.is_techno_trailer_anim = true;
        true
    }

    /// Phobos `AnimExt::InvalidateTechnoPointers` (`Ext/Anim/Body.cpp:488-503`):
    /// clear every stored anim whose `Invoker` names the destroyed Techno,
    /// keeping its cached `InvokerHouse`. The invoker count answers whether
    /// any anim can name it, like Phobos' `AnimRefCount > 0` guard.
    pub(crate) fn invalidate_invoker(&mut self, techno: u64) {
        if !self.invoker_counts.contains_key(&techno) {
            return;
        }
        let ids: Vec<AnimId> = self
            .anims
            .iter()
            .filter_map(|(&id, anim)| (anim.invoker == Some(techno)).then_some(id))
            .collect();
        for id in ids {
            if let Some(anim) = self.anims.get_mut(&id) {
                anim.invoker = None;
            }
        }
        self.invoker_counts.remove(&techno);
    }

    /// Write `id`'s terrain owner (`+0xCC` naming a TerrainClass), returning
    /// the one it replaced, or `None` when `id` is not stored.
    pub(crate) fn set_owner_terrain(
        &mut self,
        id: AnimId,
        owner: Option<u64>,
    ) -> Option<Option<u64>> {
        let stored = self.anims.len();
        let anim = self.anims.get_mut(&id)?;
        self.touched.note(id, stored);
        Some(std::mem::replace(&mut anim.owner_terrain, owner))
    }

    /// Whether a stored anim other than `id` names the terrain object
    /// `owner`: the Anim array scan of SetOwnerObject424B79..424BB6 for a
    /// terrain owner. Only burning trees own anims, so it walks the store.
    pub(crate) fn another_owned_by_terrain(&self, id: AnimId, owner: u64) -> bool {
        self.anims
            .iter()
            .any(|(&other, anim)| other != id && anim.owner_terrain == Some(owner))
    }

    /// Ares terrain fire: the anims a terrain object owns, in array order.
    #[cfg(test)]
    pub(crate) fn owned_by_terrain(&self, owner: u64) -> Vec<AnimId> {
        self.anims
            .iter()
            .filter(|(_, anim)| anim.owner_terrain == Some(owner))
            .map(|(&id, _)| id)
            .collect()
    }

    /// `AnimClass::ClearLoopsForOwner @ 0x00422B80`: every anim naming
    /// `owner` at `+0xCC` ends after its current loop (`+0x195 = 0`).
    pub(crate) fn clear_loops_for_terrain_owner(&mut self, owner: u64) {
        let stored = self.anims.len();
        for (&id, anim) in self.anims.iter_mut() {
            if anim.owner_terrain == Some(owner) {
                anim.end_loops();
                self.touched.note(id, stored);
            }
        }
    }

    /// The terrain object an anim is attached to (`+0xCC`).
    pub(crate) fn owner_terrain(&self, id: AnimId) -> Option<u64> {
        self.anims.get(&id).and_then(|anim| anim.owner_terrain)
    }

    /// Install a fixture's owner (`+0xCC`) on a stored anim.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_owner_entity_for_test(&mut self, id: AnimId, owner: Option<u64>) {
        self.set_owner_entity(id, owner)
            .expect("the fixture's anim is stored");
    }

    /// Whether a stored anim other than `id` names `owner` at `+0xCC`: the
    /// Anim array scan of SetOwnerObject424B79..424BB6 and the destructor
    ///42291A..42295B, which counts every retained entry (inactive,
    /// concealed and pending-delete ones too), answered from the owners'
    /// counts. Debug builds check it against that scan (the live-read check).
    pub(crate) fn another_owned_by(&self, id: AnimId, owner: u64) -> bool {
        let own = u32::from(self.get(id).and_then(|anim| anim.owner_entity) == Some(owner));
        let another = self
            .owner_counts
            .get(&owner)
            .is_some_and(|&count| count > own);
        debug_assert!(
            !crate::sim::live_read_check_enabled()
                || another
                    == self
                        .anims
                        .iter()
                        .any(|(&other, anim)| other != id && anim.owner_entity == Some(owner)),
            "the Anim owner counts disagree with the Anim array for owner {owner}"
        );
        another
    }

    /// Every animation attached to `owner`, shared anims in Anim array order
    /// and then attached presentation anims. Phobos
    /// `TechnoExt::UpdateAttachedAnimLayers` scans the Anim array this way
    /// after a parent resubmits its display, so `Layer.UseObjectLayer=`
    /// follows a parent that changes layer.
    pub(crate) fn attached_anim_ids(&self, owner: u64) -> SmallVec<[AnimId; 4]> {
        let mut ids = SmallVec::new();
        if self.owner_counts.get(&owner).is_some() {
            ids.extend(
                self.anims
                    .iter()
                    .filter(|(_, anim)| anim.owner_entity == Some(owner))
                    .map(|(&id, _)| id),
            );
        }
        if let Some(presented) = self.presented_owners.get(&owner) {
            ids.extend(presented.iter().copied());
        }
        ids
    }

    /// Store the independently owned attached-Bullet pointer (+0x17C).
    pub(super) fn set_attached_bullet(&mut self, id: AnimId, bullet: Option<u64>) -> bool {
        let Some(anim) = self.get_mut(id) else {
            return false;
        };
        anim.attached_bullet = bullet;
        true
    }

    fn from_anims(anims: DenseIdMap<AnimObject>) -> Self {
        let mut owner_counts = LookupMap::default();
        let mut invoker_counts = LookupMap::default();
        for anim in anims.values() {
            count_owner(&mut owner_counts, anim.owner_entity);
            count_invoker(&mut invoker_counts, anim.invoker);
        }
        Self {
            anims,
            owner_counts,
            invoker_counts,
            touched: TouchLog::default(),
            looks: TouchLog::default(),
            local: DenseIdMap::new(),
            presented_owners: LookupMap::default(),
            next_local: LOCAL_ANIM_ID_BASE,
            local_deletes: Vec::new(),
            local_delete_set: LookupSet::default(),
            follow_ups: Vec::new(),
        }
    }

    /// The id for a new local anim.
    pub(crate) fn allocate_local_id(&mut self) -> AnimId {
        let id = self.next_local;
        self.next_local += 1;
        id
    }

    /// The local anims, in the order they were made (the local list's).
    #[cfg(test)]
    pub(crate) fn local_ids(&self) -> Vec<AnimId> {
        self.local.keys().copied().collect()
    }

    /// Update only the private clocks of picture-only effects. No writer
    /// can append to the list while it is split, so new trailers first run
    /// next tick. The returned ids are the ordered callback queue. Keep
    /// owner checks, local orders, starts, sounds and retirement together
    /// on the caller, including any presentation whose owner has gone.
    pub(crate) fn advance_local_clocks(
        &mut self,
        interner: &crate::sim::intern::StringInterner,
        rules: &crate::rules::ruleset::RuleSet,
        binary_frame: u32,
        has_overlay_registry: bool,
    ) -> Vec<AnimId> {
        use super::parallel_anim::plan_clock;

        let mut runs: SmallVec<[_; 1]> = self
            .local
            .live_chunks_mut(128)
            .map(|rows| (rows, SmallVec::<[AnimId; 16]>::new()))
            .collect();
        crate::sim::parallel::for_each_mut(&mut runs, |(rows, ids)| {
            let mut cached: Option<(
                InternedId,
                Option<(&crate::rules::art_data::AnimTypeRuntimeConfig, bool)>,
            )> = None;
            for (id, anim) in rows {
                if !anim.is_presentation() || anim.owner_dead_on_attach {
                    ids.push(id);
                    continue;
                }
                let resolved = match cached {
                    Some((cached_type, entry)) if cached_type == anim.type_id => entry,
                    _ => {
                        let entry =
                            interner
                                .anim_type_config_handle(anim.type_id, rules)
                                .map(|handle| {
                                    (
                                        rules.art().anim_config(handle),
                                        interner.is_drop_zone_anim(handle, rules),
                                    )
                                });
                        cached = Some((anim.type_id, entry));
                        entry
                    }
                };
                let Some((config, is_drop_zone)) = resolved else {
                    ids.push(id);
                    continue;
                };
                let plan = plan_clock(
                    anim,
                    config,
                    is_drop_zone,
                    rules,
                    binary_frame,
                    has_overlay_registry,
                    || false,
                );
                if !plan.apply_clock(&mut anim.runtime) {
                    ids.push(id);
                }
            }
        });
        let mut callbacks = Vec::with_capacity(runs.iter().map(|(_, ids)| ids.len()).sum());
        for (_, ids) in runs {
            callbacks.extend_from_slice(&ids);
        }
        callbacks
    }

    /// Retire a pure presentation local animation in one lookup: detach from
    /// any owner index, conceal from presentation layers, clear sound/display
    /// flags, and queue for end-of-frame local drain.
    pub(super) fn retire_presentation(
        &mut self,
        id: AnimId,
        detached: Option<(AnimWorldCoord, Option<u64>)>,
        mark_completed: bool,
    ) {
        if let Some(anim) = self.local.get_mut(&id) {
            if let Some(owner) = anim.owner_entity.take() {
                remove_presented_owner(&mut self.presented_owners, owner, id);
            }
            if let Some((world, order)) = detached {
                anim.world_coord = world;
                if let Some(order) = order {
                    anim.presentation_order = order;
                }
            }
            if mark_completed {
                anim.completed = true;
            }
            anim.owner_dead_on_attach = false;
            anim.start_sound_active = false;
            anim.presentation = Some(None);
            anim.display.marked_on_map = false;
        }
        self.queue_local_delete(id);
    }

    /// The local anims and their ids, in the local list's order.
    pub(crate) fn local_iter(&self) -> impl Iterator<Item = (&AnimId, &AnimObject)> {
        self.local.iter()
    }

    /// Take presentation anim `id` out of its layer, as Display's remove
    /// takes an ordinary anim out of its vector.
    pub(crate) fn conceal_presentation(&mut self, id: AnimId) {
        if let Some(anim) = self.local.get_mut(&id)
            && anim.presentation.is_some()
        {
            anim.presentation = Some(None);
        }
    }

    /// The local equivalent of an attached animation losing its owner.
    /// Hide it at detach time so a same-frame return cannot bring it back.
    pub(crate) fn presented_pointer_expired(&mut self, owner: u64) {
        let Some(ids) = self.presented_owners.remove(&owner) else {
            return;
        };
        let mut kept = SmallVec::new();
        for id in ids {
            if self
                .local
                .get(&id)
                .is_some_and(|anim| anim.cloak_detach_exempt)
            {
                kept.push(id);
                continue;
            }
            if let Some(anim) = self.local.get_mut(&id) {
                anim.owner_entity = None;
                anim.owner_dead_on_attach = false;
                if anim.presentation.is_some() {
                    anim.presentation = Some(None);
                }
                anim.runtime.inactive = true;
            }
        }
        if !kept.is_empty() {
            self.presented_owners.insert(owner, kept);
        }
    }

    /// The presentation anims, in the order they were made.
    pub(crate) fn presentation_iter(&self) -> impl Iterator<Item = (&AnimId, &AnimObject)> {
        self.local.iter().filter(|(_, anim)| anim.is_presentation())
    }

    /// Retire the local anim `id` for the end-of-frame drain.
    pub(crate) fn queue_local_delete(&mut self, id: AnimId) {
        if self.local_delete_set.insert(id) {
            self.local_deletes.push(id);
        }
    }

    /// Whether Destroy has retired the local anim `id`.
    pub(crate) fn local_delete_queued(&self, id: AnimId) -> bool {
        self.local_delete_set.contains(&id)
    }

    /// Remove the retired local anims. Their Destroy already released the
    /// sound and left Display; the destructor removes each out of the local
    /// list.
    pub(crate) fn drain_local_deletes(&mut self) -> Vec<AnimId> {
        self.local_delete_set.clear();
        let drained = std::mem::take(&mut self.local_deletes);
        for &id in &drained {
            self.remove(id);
        }
        drained
    }

    /// Leave `follow_up` for the world ([`AnimFollowUp`]).
    pub(crate) fn push_follow_up(&mut self, follow_up: AnimFollowUp) {
        self.follow_ups.push(follow_up);
    }

    /// Whether anything is left for the world.
    #[inline]
    pub(crate) fn has_follow_ups(&self) -> bool {
        !self.follow_ups.is_empty()
    }

    /// What is left for the world, in order, leaving none.
    pub(crate) fn take_follow_ups(&mut self) -> Vec<AnimFollowUp> {
        std::mem::take(&mut self.follow_ups)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&AnimId, &AnimObject)> {
        self.anims.iter()
    }

    /// The reference validator has already established that each of these
    /// IDs is a shared animation and belongs to exactly one building slot.
    pub(crate) fn restore_building_links(
        &mut self,
        claims: impl IntoIterator<Item = (AnimId, (u64, u8))>,
    ) {
        use super::object::BuildingLink;
        use crate::sim::building_art::BUILDING_ANIM_SLOTS;
        self.touched.note_all();
        self.looks.note_all();
        for anim in self.anims.values_mut() {
            anim.building_link = None;
        }
        // The saved references are numbered in art order, then damage fires.
        for (id, (owner, slot)) in claims {
            let link = if usize::from(slot) < BUILDING_ANIM_SLOTS {
                BuildingLink::Art(owner, slot)
            } else {
                BuildingLink::DamageFire(owner, slot - BUILDING_ANIM_SLOTS as u8)
            };
            self.anims
                .get_mut(&id)
                .expect("validated building animation")
                .building_link = Some(link);
        }
    }

    pub fn contains_key(&self, id: AnimId) -> bool {
        if is_local_anim_id(id) {
            return self.local.contains_key(&id);
        }
        self.contains_shared(id)
    }

    /// The same namespace as `iter`. Presentation-only animations are
    /// absent from the saved simulation and cannot satisfy its references.
    pub(crate) fn contains_shared(&self, id: AnimId) -> bool {
        self.anims.contains_key(&id)
    }

    pub(crate) fn len(&self) -> usize {
        self.anims.len()
    }

    pub(crate) fn key_at(&self, index: usize) -> Option<AnimId> {
        self.anims.nth_key(index)
    }

    /// Take the pointer-expiry log, leaving it empty.
    pub(crate) fn take_touched(&mut self) -> Touched {
        self.touched.take()
    }

    /// Take the look log, leaving it empty.
    pub(crate) fn take_looks(&mut self) -> Touched {
        self.looks.take()
    }

    /// Note that an in-place write gave `id` a new type.
    pub(crate) fn note_look(&mut self, id: AnimId) {
        self.looks.note(id, self.anims.len());
    }
}

impl Default for AnimStore {
    fn default() -> Self {
        Self::from_anims(DenseIdMap::new())
    }
}

impl Clone for AnimStore {
    /// A clone starts with an everything-touched log: whatever was derived
    /// from the original says nothing certain about the copy's future. The
    /// local anims come along, so the presentation copy draws them.
    fn clone(&self) -> Self {
        Self {
            local: self.local.clone(),
            presented_owners: self.presented_owners.clone(),
            next_local: self.next_local,
            local_deletes: self.local_deletes.clone(),
            local_delete_set: self.local_delete_set.clone(),
            follow_ups: self.follow_ups.clone(),
            ..Self::from_anims(self.anims.clone())
        }
    }
}

/// The local anims are left out, as they are from saves and the hash.
impl PartialEq for AnimStore {
    fn eq(&self, other: &Self) -> bool {
        self.anims == other.anims
    }
}

impl Eq for AnimStore {}

impl std::fmt::Debug for AnimStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("AnimStore").field(&self.anims).finish()
    }
}

/// The saved form is the former newtype `AnimStore(map)`; the log and the
/// local anims are not saved.
impl Serialize for AnimStore {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_newtype_struct("AnimStore", &self.anims)
    }
}

impl<'de> Deserialize<'de> for AnimStore {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename = "AnimStore")]
        struct Saved(DenseIdMap<AnimObject>);
        let Saved(anims) = Saved::deserialize(deserializer)?;
        Ok(Self::from_anims(anims))
    }
}

/// Count one more stored anim naming `owner`.
fn count_owner(counts: &mut LookupMap<u64, u32>, owner: Option<u64>) {
    if let Some(owner) = owner {
        *counts.entry(owner).or_default() += 1;
    }
}

/// Count one fewer stored anim naming `owner`, forgetting an owner none names.
fn uncount_owner(counts: &mut LookupMap<u64, u32>, owner: Option<u64>) {
    if let Some(owner) = owner
        && let std::collections::hash_map::Entry::Occupied(mut count) = counts.entry(owner)
    {
        *count.get_mut() -= 1;
        if *count.get() == 0 {
            count.remove();
        }
    }
}

/// Count one more stored anim naming `invoker`.
fn count_invoker(counts: &mut LookupMap<u64, u32>, invoker: Option<u64>) {
    if let Some(invoker) = invoker {
        *counts.entry(invoker).or_default() += 1;
    }
}

/// Count one fewer stored anim naming `invoker`, forgetting one none names.
fn uncount_invoker(counts: &mut LookupMap<u64, u32>, invoker: Option<u64>) {
    if let Some(invoker) = invoker
        && let std::collections::hash_map::Entry::Occupied(mut count) = counts.entry(invoker)
    {
        *count.get_mut() -= 1;
        if *count.get() == 0 {
            count.remove();
        }
    }
}

fn add_presented_owner(index: &mut LookupMap<u64, SmallVec<[AnimId; 2]>>, owner: u64, id: AnimId) {
    let ids = index.entry(owner).or_default();
    if !ids.contains(&id) {
        ids.push(id);
    }
}

fn remove_presented_owner(
    index: &mut LookupMap<u64, SmallVec<[AnimId; 2]>>,
    owner: u64,
    id: AnimId,
) {
    if let std::collections::hash_map::Entry::Occupied(mut entry) = index.entry(owner) {
        let ids = entry.get_mut();
        if let Some(pos) = ids.iter().position(|&existing| existing == id) {
            ids.swap_remove(pos);
        }
        if ids.is_empty() {
            entry.remove();
        }
    }
}

impl Simulation {
    /// Run the effect anims that change nothing but their picture as
    /// presentation anims from now on ([`AnimConstructorInput::Presentation`]),
    /// and such particle systems as presentation systems
    /// ([`Self::spawn_effect_particle_system`]).
    /// Simulations start without, in native order, so a comparison with
    /// gamemd's unique ids, Logic order and anim rows holds; real matches,
    /// replays of them and sim-bench turn it on.
    pub fn present_effect_anims(&mut self) {
        present_effect_anims(&mut self.effect_anims)
    }
}

/// Run the effect anims that change nothing but their picture as
/// presentation anims from now on ([`AnimConstructorInput::Presentation`]),
/// and such particle systems as presentation systems
/// ([`Self::spawn_effect_particle_system`]).
/// Simulations start without, in native order, so a comparison with
/// gamemd's unique ids, Logic order and anim rows holds; real matches,
/// replays of them and sim-bench turn it on.
pub fn present_effect_anims(effect_anims: &mut crate::sim::anim_class::EffectAnims) {
    effect_anims.presentation = true;
}

/// Whether picture-only effect anims and particle systems run as
/// presentation objects ([`Self::present_effect_anims`]).
pub(crate) fn effect_anims_presented(effect_anims: &crate::sim::anim_class::EffectAnims) -> bool {
    effect_anims.presentation
}
