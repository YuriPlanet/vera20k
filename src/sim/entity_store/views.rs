//! Component reads by live slot and ordered sweeps for the checksum and
//! presentation. The store owns the slices and checks slot generations.

//! ## Dependency rules
//! - Part of `sim/`; depends only on `sim/` component types.
//! - `sim/` NEVER depends on `render/`, `ui/`, `audio/`, `net/`.

use super::{EntitySlot, EntityStore, HotComponents, HotCore, HotRow, HotStatus};
use crate::map::entities::EntityCategory;
use crate::sim::animation_state::Animation;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::combat::gattling_state::TurretAnimCounter;
use crate::sim::combat::{Health, TargetKind};
use crate::sim::game_entity_state::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionCom, MissionType};
use crate::sim::movement::FacingClass;
use crate::sim::movement::state::OccupationEnable;

/// The checksum visits live entities in ascending stable ID order.
#[derive(Clone, Copy)]
pub struct ChecksumColumns<'a> {
    categories: &'a [Option<EntityCategory>],
    core: &'a [HotCore],
    entities: &'a [Option<GameEntity>],
}

impl<'a> ChecksumColumns<'a> {
    /// Entities of `category` paired with their dense `FacingClass` and `Health`
    /// columns, yielded in exact ascending stable-ID order without hashing IDs.
    #[inline]
    pub fn iter_category(
        self,
        category: EntityCategory,
    ) -> impl Iterator<Item = (FacingClass, Health, &'a GameEntity)> {
        self.categories
            .iter()
            .zip(self.core)
            .zip(self.entities)
            .filter(move |&((&stored, _), _)| stored == Some(category))
            .filter_map(|((_, core), entity)| {
                Some((core.body_facing(), core.health(), entity.as_ref()?))
            })
    }

    /// Live entities' dense `Health` in exact ascending stable-ID order,
    /// without dereferencing any cold `GameEntity`.
    #[inline]
    pub fn healths_sorted(self) -> impl Iterator<Item = Health> + 'a {
        self.core
            .iter()
            .zip(self.categories)
            .filter_map(|(core, tag)| tag.is_some().then_some(core.health()))
    }
}

impl EntityStore {
    /// Narrow column view for multiplayer frame checksum folds (slot-indexed,
    /// ascending stable-ID order, zero per-entity ID lookups).
    #[inline]
    pub fn checksum_columns(&self) -> ChecksumColumns<'_> {
        self.check_attached();
        ChecksumColumns {
            categories: self.cols.classes.tags(),
            core: self.cols.hot.core_slice(),
            entities: &self.cols.entities,
        }
    }

    /// Primary hot cohort for `stable_id` in one lookup and one cache line.
    #[inline]
    pub fn core_of(&self, stable_id: u64) -> Option<HotCore> {
        self.read_col_of(stable_id, HotComponents::core)
    }

    /// Primary hot cohort at a live [`EntitySlot`] in one cache line.
    #[inline]
    pub fn core_at(&self, slot: EntitySlot) -> HotCore {
        self.read_col_at(slot, HotComponents::core)
    }

    /// Borrow the two columns used in a cell entry check. Many occupants
    /// only need their owner and category, so defer loading either column.
    #[inline]
    pub fn entry_columns_at(&self, slot: EntitySlot) -> (&HotCore, &MissionCom) {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        let index = slot.index();
        (
            &self.cols.hot.core_slice()[index],
            &self.cols.hot.missions_slice()[index],
        )
    }

    /// Whether `stable_id` is stored with positive health (`health > 0`),
    /// without touching its cold record.
    #[inline]
    pub fn is_alive(&self, stable_id: u64) -> bool {
        self.health(stable_id).is_some_and(Health::is_alive)
    }

    /// Dense [`MissionCom`] for `stable_id` without touching its cold record.
    #[inline]
    pub fn mission(&self, stable_id: u64) -> Option<MissionCom> {
        self.read_col_of(stable_id, HotComponents::mission)
    }

    /// Dense [`MissionCom`] at a live [`EntitySlot`] without hashing `stable_id`.
    #[inline]
    pub fn mission_at(&self, slot: EntitySlot) -> MissionCom {
        self.read_col_at(slot, HotComponents::mission)
    }

    /// Committed known [`MissionType`] for `stable_id` without touching its
    /// cold record.
    #[inline]
    pub fn current_mission(&self, stable_id: u64) -> Option<MissionType> {
        Some(self.mission(stable_id)?.known_current())
    }

    /// Borrow both `stable_id`'s cold `GameEntity` and its packed [`HotCore`]
    /// in a single lookup.
    #[inline]
    pub fn get_with_core(&self, stable_id: u64) -> Option<(&GameEntity, HotCore)> {
        let slot = self.slot(stable_id)?;
        let entity = self.cols.entities[slot].as_ref()?;
        Some((entity, self.cols.hot.core(slot)))
    }

    /// One lookup for a member's record, combat state and mission. Team
    /// movement does not need the timers and effects in the other columns.
    #[inline]
    pub fn get_with_core_and_mission(
        &self,
        stable_id: u64,
    ) -> Option<(&GameEntity, &HotCore, &MissionCom)> {
        let slot = self.slot(stable_id)?;
        Some((
            self.cols.entities[slot].as_ref()?,
            &self.cols.hot.core_slice()[slot],
            &self.cols.hot.missions_slice()[slot],
        ))
    }

    /// Borrow both `stable_id`'s cold `GameEntity` and its complete [`HotRow`]
    /// in a single lookup.
    #[inline]
    pub fn get_with_hot(&self, stable_id: u64) -> Option<(&GameEntity, HotRow)> {
        let slot = self.slot(stable_id)?;
        let entity = self.cols.entities[slot].as_ref()?;
        Some((entity, self.cols.hot.row(slot)))
    }

    /// Borrow both `stable_id`'s cold `GameEntity` and its packed [`HotStatus`]
    /// in a single lookup.
    #[inline]
    pub fn get_with_status(&self, stable_id: u64) -> Option<(&GameEntity, HotStatus)> {
        let slot = self.slot(stable_id)?;
        let entity = self.cols.entities[slot].as_ref()?;
        Some((entity, self.cols.hot.status(slot)))
    }

    #[inline]
    pub fn is_object_alive(&self, stable_id: u64) -> bool {
        self.status(stable_id)
            .is_some_and(HotStatus::is_object_alive)
    }

    #[inline]
    pub fn in_limbo(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::in_limbo)
    }

    #[inline]
    pub fn is_active(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::is_active)
    }

    #[inline]
    pub fn is_warped_out(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::is_warped_out)
    }

    #[inline]
    pub fn on_bridge(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::on_bridge)
    }

    #[inline]
    pub fn in_playfield(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::in_playfield)
    }

    #[inline]
    pub fn is_offline(&self, stable_id: u64) -> bool {
        self.status(stable_id).is_some_and(HotStatus::is_offline)
    }

    #[inline]
    pub fn is_live_on_map(&self, stable_id: u64) -> bool {
        let Some(slot) = self.slot(stable_id) else {
            return false;
        };
        let core = self.cols.hot.core(slot);
        core.status().is_live_on_map(core.is_alive())
    }

    #[inline]
    pub fn is_ai_alive(&self, stable_id: u64) -> bool {
        let Some(idx) = self.slot(stable_id) else {
            return false;
        };
        let core = self.cols.hot.core(idx);
        if !core.status().is_active() {
            return false;
        }
        if core.is_alive() {
            return true;
        }
        self.cols.entities[idx]
            .as_ref()
            .is_some_and(|entity| entity.crash.is_crashing())
    }

    /// Mission handler dispatch gate directly from dense hot columns without
    /// loading the cold `GameEntity` record.
    #[inline]
    pub fn mission_handler_due_at(&self, slot: EntitySlot, now: u32) -> bool {
        self.check_attached();
        debug_assert!(
            self.slot_matches(slot),
            "stale EntitySlot {slot:?} read from EntityStore::mission_handler_due_at"
        );
        let idx = slot.index();
        let core = self.cols.hot.core(idx);
        core.status().is_active()
            && core.is_alive()
            && self.cols.hot.mission(idx).dispatch_timer().due(now)
    }

    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn mission_handler_due(&self, stable_id: u64, now: u32) -> bool {
        self.slot_of(stable_id)
            .is_some_and(|slot| self.mission_handler_due_at(slot, now))
    }
    /// Direct-slot owner read without hashing `stable_id`.
    #[inline]
    pub fn owner_at(&self, slot: EntitySlot) -> InternedId {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.owners[slot.index()]
    }

    /// Direct-slot category read without hashing `stable_id`.
    #[inline]
    pub fn category_at(&self, slot: EntitySlot) -> EntityCategory {
        debug_assert!(self.slot_matches(slot), "stale EntitySlot {slot:?}");
        self.cols.classes.live(slot.index())
    }

    /// Look up `stable_id`'s owner using a generational slot hint when valid,
    /// avoiding id-index hashing and cold entity loads on hot grid scans.
    #[inline]
    pub fn owner_with_slot_hint(
        &self,
        hint: Option<EntitySlot>,
        stable_id: u64,
    ) -> Option<InternedId> {
        let idx = self.resolve_slot(hint, stable_id)?.index();
        let owner = self.cols.owners[idx];
        debug_assert!(
            !crate::sim::live_read_check_enabled()
                || self.cols.entities[idx].as_ref().map(GameEntity::owner) == Some(owner),
            "the owner column disagrees with entity {stable_id}"
        );
        Some(owner)
    }

    /// Look up `stable_id`'s slot and cold entity using a generational slot
    /// hint when valid.
    #[inline]
    pub fn get_with_slot_hint(
        &self,
        hint: Option<EntitySlot>,
        stable_id: u64,
    ) -> Option<(EntitySlot, &GameEntity)> {
        let slot = self.resolve_slot(hint, stable_id)?;
        Some((slot, self.cols.entities[slot.index()].as_ref()?))
    }

    /// `stable_id`'s owner, read from the owner column without touching the
    /// entity. Debug builds check it against the entity (the live-read check).
    #[inline]
    pub fn owner_of(&self, stable_id: u64) -> Option<InternedId> {
        self.owner_with_slot_hint(None, stable_id)
    }

    /// `stable_id`'s category, read from the category column without touching
    /// the entity. Debug builds check it against the entity (the live-read
    /// check).
    #[inline]
    pub fn category_of(&self, stable_id: u64) -> Option<EntityCategory> {
        let slot = self.slot(stable_id)?;
        let category = self.cols.classes.live(slot);
        debug_assert!(
            !crate::sim::live_read_check_enabled()
                || self.cols.entities[slot].as_ref().map(GameEntity::category) == Some(category),
            "the category column disagrees with entity {stable_id}"
        );
        Some(category)
    }

    /// `stable_id`'s entity and the slot it is stored in. Slots stay put
    /// while the store is borrowed, so tables built under one borrow may
    /// index by them; every slot is below [`Self::slot_count`].
    #[cfg(any(test, feature = "test-support"))]
    pub fn get_in_slot(&self, stable_id: u64) -> Option<(usize, &GameEntity)> {
        let slot = self.slot(stable_id)?;
        Some((slot, self.cols.entities[slot].as_ref()?))
    }

    /// `stable_id`'s generational storage slot and cold entity record in one lookup.
    #[inline]
    pub fn get_in_hot_slot(&self, stable_id: u64) -> Option<(EntitySlot, &GameEntity)> {
        self.get_with_slot_hint(None, stable_id)
    }

    /// The hot SoA components stored at `slot`.
    #[inline]
    pub fn hot_at(&self, slot: EntitySlot) -> HotRow {
        self.read_col_at(slot, HotComponents::row)
    }

    /// Single-column `TurretAnimCounter` read at `slot`.
    #[cfg(any(test, feature = "test-support"))]
    #[inline]
    pub fn turret_anim_frame_at(&self, slot: EntitySlot) -> TurretAnimCounter {
        self.read_col_at(slot, HotComponents::turret_anim_frame)
    }

    /// Single-column `Foot+0x6B6` occupation enable read at `slot`.
    #[inline]
    pub fn foot_occupation_enabled_at(&self, slot: EntitySlot) -> bool {
        self.read_col_at(slot, HotComponents::foot_occupation_enabled)
            .get()
    }

    /// Single-column `Foot+0x6B4` transient ion-blast draw lift read at `slot`.
    #[inline]
    pub fn ion_blast_lift_pixels_at(&self, slot: EntitySlot) -> i8 {
        self.read_col_at(slot, HotComponents::ion_blast_lift)
    }

    /// Single-column body facing current 16-bit direction read at `slot`.
    #[inline]
    pub fn body_facing_current_at(&self, slot: EntitySlot, frame: u32) -> u16 {
        self.body_facing_at(slot).current(frame)
    }

    /// Snapshot of `stable_id`'s hot per-frame SoA components.
    #[inline]
    pub fn hot_of(&self, stable_id: u64) -> Option<HotRow> {
        self.read_col_of(stable_id, HotComponents::row)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn cached_spatial_threat_for_test(&self, stable_id: u64) -> Option<i32> {
        self.cached_spatial_threat(stable_id)
    }

    /// `stable_id`'s `SpatialThreat` (`Techno+0x508`).
    #[inline]
    pub fn cached_spatial_threat(&self, stable_id: u64) -> Option<i32> {
        self.read_col_of(stable_id, HotComponents::cached_spatial_threat)?
            .get()
    }

    /// `stable_id`'s `Foot+0x6B6` occupation enable (`false` if absent).
    #[inline]
    pub fn foot_occupation_enabled(&self, stable_id: u64) -> bool {
        self.read_col_of(stable_id, HotComponents::foot_occupation_enabled)
            .is_some_and(OccupationEnable::get)
    }

    /// `stable_id`'s `Foot+0x6B4` transient ion-blast draw lift (`0` if absent).
    #[inline]
    pub fn ion_blast_lift_pixels(&self, stable_id: u64) -> i8 {
        self.read_col_of(stable_id, HotComponents::ion_blast_lift)
            .unwrap_or(0)
    }

    /// `stable_id`'s body heading at `frame` (16-bit DirStruct).
    #[inline]
    pub fn body_facing_current(&self, stable_id: u64, frame: u32) -> Option<u16> {
        Some(self.body_facing(stable_id)?.current(frame))
    }

    /// `stable_id`'s body heading at `frame` using Ares's current formula.
    #[inline]
    pub fn body_facing_current_ares(&self, stable_id: u64, frame: u32) -> Option<u16> {
        Some(self.body_facing(stable_id)?.current_ares(frame))
    }

    /// `stable_id`'s body heading high byte at `frame`.
    #[inline]
    pub fn body_facing_byte(&self, stable_id: u64, frame: u32) -> Option<u8> {
        Some((self.body_facing(stable_id)?.current(frame) >> 8) as u8)
    }

    /// `stable_id`'s rounded 8-bit direction byte at `frame`.
    #[inline]
    pub fn body_facing_dir(&self, stable_id: u64, frame: u32) -> Option<u8> {
        Some(crate::util::direction_tables::round_facing16_to_8(
            self.body_facing(stable_id)?.current(frame),
        ))
    }

    /// `stable_id`'s held attack target kind, if present and non-null.
    #[inline]
    pub fn attack_target_of(&self, stable_id: u64) -> Option<TargetKind> {
        self.attack_target(stable_id)?.target()
    }

    /// `stable_id`'s native `StageClass` value (`+0xF8`).
    #[inline]
    pub fn construction_stage_value(&self, stable_id: u64) -> Option<i32> {
        self.stage(stable_id).map(|stage| stage.value())
    }

    /// `stable_id`'s infantry sprite `(doing, stage_value)` pose for SHP draw.
    #[inline]
    pub fn infantry_sprite_pose(&self, stable_id: u64) -> Option<(i32, i32)> {
        let (slot, entity) = self.get_in_hot_slot(stable_id)?;
        entity.infantry_sprite_pose(self.stage_at(slot))
    }

    /// `vt+0x37C IsUnderEMP` for `stable_id`, reading `emp` from the emp
    /// column and `unit_death_counter` from the dense hot column.
    #[inline]
    pub fn is_under_emp(&self, stable_id: u64) -> bool {
        self.get_in_hot_slot(stable_id).is_some_and(|(slot, entity)| {
            GameEntity::under_emp(
                self.emp_at(slot).remaining(),
                (entity.category().is_unit())
                    .then(|| self.unit_death_counter_at(slot).get()),
            )
        })
    }

    /// Firestorm 2.0 `Is_Immobilized` (`vt+0x2A4`) for `stable_id`.
    #[inline]
    pub fn is_immobilized(&self, stable_id: u64, frame: i32) -> bool {
        self.get_in_hot_slot(stable_id).is_some_and(|(slot, entity)| {
            GameEntity::under_emp(
                self.emp_at(slot).remaining(),
                (entity.category().is_unit())
                    .then(|| self.unit_death_counter_at(slot).get()),
            ) || entity.is_webbed(frame)
        })
    }

    #[inline]
    pub fn animation_at(&self, slot: EntitySlot) -> Option<Animation> {
        self.read_col_at(slot, HotComponents::animation)
    }
}
