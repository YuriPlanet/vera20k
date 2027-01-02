// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Row lifecycle. Loading and construction apply one placement to every
//! column, including the indexes readers need before the next tick.

use std::collections::BTreeMap;

use super::{Columns, EntityStore, GameEntity, HotRow};
use crate::sim::cloak_disguise_state::CloakRuntime;
use crate::sim::combat::BerserkState;
use crate::sim::game_entity::voxel_recoil_state::VoxelRecoil;
use crate::sim::game_entity_state::{GameEntityWire, GameEntityWireRef};
use crate::sim::movement::state::LowBridgeTubeMovementState;
use crate::sim::movement::fly_height::FlightAttitude;
use crate::util::sparse::Sparse;

impl Columns {
    fn reserve(&mut self, additional: usize) {
        self.slots.reserve(additional);
        self.entities.reserve(additional);
        self.owners.reserve(additional);
        self.classes.reserve(additional);
        self.rest.reserve(additional);
        self.hot.reserve(additional);
        self.cloaks.reserve(additional);
        self.damage_fires.reserve(additional);
        self.voxel_recoil.reserve(additional);
        self.rocking.reserve(additional);
        self.berserk.reserve(additional);
        self.low_bridge_tube_state.reserve(additional);
        self.gattling.reserve(additional);
        self.flight_attitude.reserve(additional);
        self.kratos_aircraft_attitude.reserve(additional);
        self.rare_links.reserve(additional);
        self.invulnerability.reserve(additional);
        self.foot_air.reserve(additional);
        self.parasite.reserve(additional);
        self.production_start_price.reserve(additional);
        self.nominal_survivor.reserve(additional);
    }

    /// The map key is authoritative for ordering even while loading a save
    /// that has yet to pass identity validation.
    fn put(
        &mut self,
        id: u64,
        entity: GameEntity,
        hot: HotRow,
        cloak: Option<CloakRuntime>,
        damage_fires: Sparse<crate::sim::anim_class::damage_fire_state::DamageFires>,
        voxel_recoil: Option<Box<VoxelRecoil>>,
        rocking: Option<Box<crate::sim::rocking::rocking_state::RockingState>>,
        berserk: BerserkState,
        low_bridge_tube_state: Option<Box<LowBridgeTubeMovementState>>,
        gattling: Sparse<crate::sim::combat::gattling_state::GattlingState>,
        flight_attitude: FlightAttitude,
        kratos_aircraft_attitude:
            Option<Box<crate::sim::aircraft::kratos_attitude_state::KratosAircraftAttitude>>,
        rare_links: Sparse<crate::sim::game_entity_state::RareEntityLinks>,
        invulnerability: Option<crate::sim::superweapon::invulnerability_state::InvulnerabilityState>,
        foot_air: Option<Box<crate::sim::game_entity::foot_air_state::FootAirState>>,
        parasite: crate::sim::combat::parasite_state::FootParasite,
        production_start_price: i32,
        nominal_survivor: bool,
    ) -> (usize, bool) {
        let edit = self.slots.place(id);
        let i = edit.index();
        let mut changed_owner = false;
        let old_grapple_anim = if edit.reuses_row() && i < self.parasite.len() {
            self.parasite[i]
                .class()
                .and_then(|class| class.grapple_anim())
        } else {
            None
        };
        if edit.reuses_row()
            && let Some(old) = &self.entities[i]
        {
            changed_owner = old.owner() != entity.owner();
            let old_foot_air = self.foot_air[i]
                .as_deref()
                .copied()
                .unwrap_or_else(|| {
                    crate::sim::game_entity::foot_air_state::FootAirState::new(id)
                });
            self.indexes.remove(id, old, old_foot_air, old_grapple_anim);
        }
        let foot_air_value = foot_air
            .as_deref()
            .copied()
            .unwrap_or_else(|| crate::sim::game_entity::foot_air_state::FootAirState::new(id));
        self.indexes.add(
            id,
            &entity,
            foot_air_value,
            parasite.class().and_then(|class| class.grapple_anim()),
        );
        edit.write(&mut self.owners, entity.owner());
        self.classes.write(edit, entity.category());
        self.rest.write(edit);
        self.hot.write(edit, hot);
        self.cloaks.write(edit, cloak);
        edit.write(&mut self.damage_fires, damage_fires);
        edit.write(&mut self.voxel_recoil, voxel_recoil);
        edit.write(&mut self.rocking, rocking);
        edit.write(&mut self.berserk, berserk);
        edit.write(&mut self.low_bridge_tube_state, low_bridge_tube_state);
        edit.write(&mut self.gattling, gattling);
        edit.write(&mut self.flight_attitude, flight_attitude);
        edit.write(&mut self.kratos_aircraft_attitude, kratos_aircraft_attitude);
        edit.write(&mut self.rare_links, rare_links);
        edit.write(&mut self.invulnerability, invulnerability);
        edit.write(&mut self.foot_air, foot_air);
        edit.write(&mut self.parasite, parasite);
        edit.write(&mut self.production_start_price, production_start_price);
        edit.write(&mut self.nominal_survivor, nominal_survivor);
        edit.write(&mut self.entities, Some(entity));
        (i, changed_owner)
    }
}

impl EntityStore {
    /// Insert or replace a constructed actor. The pointer-expiry index reads
    /// all its names, including any written before it entered this store.
    pub fn insert_with_hot(&mut self, entity: GameEntity, hot: HotRow) -> u64 {
        self.insert_with_hot_and_voxel_recoil(
            entity,
            hot,
            None,
            None,
            crate::sim::combat::parasite_state::FootParasite::UNLINKED,
        )
    }

    /// Insert or replace a constructed actor together with its staged
    /// voxel recoil, installed with the same row placement as every other
    /// column. Used only by `store_spawned_limbo`; presence is
    /// construction-only, so no other caller may set it.
    pub fn insert_with_hot_and_voxel_recoil(
        &mut self,
        mut entity: GameEntity,
        hot: HotRow,
        voxel_recoil: Option<Box<VoxelRecoil>>,
        invulnerability: Option<crate::sim::superweapon::invulnerability_state::InvulnerabilityState>,
        parasite: crate::sim::combat::parasite_state::FootParasite,
    ) -> u64 {
        let id = entity.stable_id();
        let _ = entity.note_names();
        let stored = self.len();
        self.touched.note(id, stored);
        self.looks.note(id, stored);
        // No construction installs gattling; a fresh actor reads
        // the sparse default.
        let (index, changed_owner) = self.cols.put(
            id,
            entity,
            hot,
            None,
            Sparse::EMPTY,
            voxel_recoil,
            None,
            BerserkState::CALM,
            None,
            Sparse::EMPTY,
            FlightAttitude::LEVEL,
            None,
            // No construction installs rare links; a fresh actor reads
            // the all-`None` sparse default.
            Sparse::EMPTY,
            invulnerability,
            None,
            parasite,
            0,
            false,
        );
        if changed_owner {
            self.owner_changes = self.owner_changes.wrapping_add(1);
        }
        self.blocker_changes.mark(index);
        id
    }

    /// Remove one live actor. Leave its row in place until compaction.
    pub fn remove(&mut self, stable_id: u64) -> Option<GameEntity> {
        let slot = self.cols.slots.remove(stable_id)?;
        self.removals = self.removals.wrapping_add(1);
        self.cols.rest.wake(slot);
        self.blocker_changes.mark(slot);
        let cols = &mut self.cols;
        let removed = cols.entities[slot]
            .take()
            .expect("a live slot has an entity");
        cols.cloaks.clear(slot);
        let foot_air = cols.foot_air[slot]
            .as_deref()
            .copied()
            .unwrap_or_else(|| {
                crate::sim::game_entity::foot_air_state::FootAirState::new(stable_id)
            });
        let grapple_anim = cols.parasite[slot]
            .class()
            .and_then(|class| class.grapple_anim());
        cols.indexes
            .remove(stable_id, &removed, foot_air, grapple_anim);
        cols.classes.remove(slot);
        cols.hot.clear_selection(slot);
        // A Sparse is not Copy: drop the taken row before any compaction
        // can shift it, so a hole never resurrects a stored value.
        let _ = std::mem::replace(&mut cols.damage_fires[slot], Sparse::EMPTY);
        // Reset the recoil box before any compaction can shift the hole, so
        // a deferred hole never resurrects a stored recoil.
        let _ = std::mem::replace(&mut cols.voxel_recoil[slot], None);
        // Reset rocking before any compaction can shift the hole, so a
        // deferred hole never resurrects a stored rocking state.
        let _ = std::mem::replace(&mut cols.rocking[slot], None);
        // Reset berserk before any compaction can shift the hole, so a
        // deferred hole never resurrects a stored berserk state.
        cols.berserk[slot] = BerserkState::CALM;
        // Reset low-bridge tube state before any compaction can shift
        // the hole, so a deferred hole never resurrects a stored state.
        let _ = std::mem::replace(&mut cols.low_bridge_tube_state[slot], None);
        // Reset gattling before any compaction can shift the hole, so
        // a deferred hole never resurrects a stored value.
        let _ = std::mem::replace(&mut cols.gattling[slot], Sparse::EMPTY);
        // Reset flight attitude before any compaction can shift the
        // hole, so a deferred hole never resurrects a stored pitch.
        cols.flight_attitude[slot] = FlightAttitude::LEVEL;
        // Reset kratos aircraft attitude before any compaction can shift
        // the hole, so a deferred hole never resurrects a stored attitude.
        let _ = std::mem::replace(&mut cols.kratos_aircraft_attitude[slot], None);
        // Reset rare links before any compaction can shift the hole, so
        // a deferred hole never resurrects a stored value.
        let _ = std::mem::replace(&mut cols.rare_links[slot], Sparse::EMPTY);
        // Reset invulnerability before any compaction can shift the hole, so
        // a deferred hole never resurrects a stored curtain.
        cols.invulnerability[slot] = None;
        // Reset foot air before any compaction can shift the hole, so a
        // deferred hole never resurrects a stored foot air state.
        let _ = std::mem::replace(&mut cols.foot_air[slot], None);
        // Reset parasite before any compaction can shift the hole, so a
        // deferred hole never resurrects a stored parasite state.
        cols.parasite[slot] = crate::sim::combat::parasite_state::FootParasite::UNLINKED;
        // Reset production start price before any compaction can shift
        // the hole, so a deferred hole never resurrects a stored price.
        cols.production_start_price[slot] = 0;
        // Reset nominal survivor before any compaction can shift the hole,
        // so a deferred hole never resurrects a stored survivor flag.
        cols.nominal_survivor[slot] = false;
        self.touched.note(stable_id, cols.slots.len());
        if !self.defer_compaction {
            self.compact_if_needed();
        }
        Some(removed)
    }

    pub fn compact_if_needed(&mut self) {
        let rows = self.cols.slots.ids().len();
        let empty = rows - self.cols.slots.len();
        if empty >= 64 && empty >= rows.div_ceil(4) {
            self.compact();
        }
    }

    /// Copy the small parallel columns together. Retain the large records
    /// in place in the same order, avoiding full actor swaps.
    pub(super) fn compact(&mut self) {
        let cols = &mut self.cols;
        cols.slots.compact(|src, dest| {
            cols.owners[dest] = cols.owners[src];
            cols.rest.move_row(src, dest);
            cols.hot.move_row(src, dest);
            cols.cloaks.move_row(src, dest);
            cols.damage_fires[dest] = std::mem::take(&mut cols.damage_fires[src]);
            cols.voxel_recoil[dest] = std::mem::take(&mut cols.voxel_recoil[src]);
            cols.rocking[dest] = std::mem::take(&mut cols.rocking[src]);
            cols.berserk[dest] = std::mem::take(&mut cols.berserk[src]);
            cols.low_bridge_tube_state[dest] =
                std::mem::take(&mut cols.low_bridge_tube_state[src]);
            cols.gattling[dest] = std::mem::take(&mut cols.gattling[src]);
            // `FlightAttitude` is not `Copy`: move the value with
            // `mem::replace`, leaving `LEVEL` in the source row.
            cols.flight_attitude[dest] =
                std::mem::replace(&mut cols.flight_attitude[src], FlightAttitude::LEVEL);
            cols.kratos_aircraft_attitude[dest] =
                std::mem::take(&mut cols.kratos_aircraft_attitude[src]);
            cols.rare_links[dest] = std::mem::take(&mut cols.rare_links[src]);
            cols.invulnerability[dest] = std::mem::take(&mut cols.invulnerability[src]);
            cols.foot_air[dest] = std::mem::take(&mut cols.foot_air[src]);
            cols.parasite[dest] = std::mem::take(&mut cols.parasite[src]);
            cols.production_start_price[dest] = cols.production_start_price[src];
            cols.nominal_survivor[dest] = std::mem::take(&mut cols.nominal_survivor[src]);
        });
        let kept = cols.slots.len();
        cols.entities.retain(Option::is_some);
        debug_assert_eq!(cols.entities.len(), kept);
        cols.owners.truncate(kept);
        cols.classes.compact();
        cols.rest.truncate(kept);
        cols.hot.truncate(kept);
        cols.cloaks.truncate(kept);
        cols.damage_fires.truncate(kept);
        cols.voxel_recoil.truncate(kept);
        cols.rocking.truncate(kept);
        cols.berserk.truncate(kept);
        cols.low_bridge_tube_state.truncate(kept);
        cols.gattling.truncate(kept);
        cols.flight_attitude.truncate(kept);
        cols.kratos_aircraft_attitude.truncate(kept);
        cols.rare_links.truncate(kept);
        cols.invulnerability.truncate(kept);
        cols.foot_air.truncate(kept);
        cols.parasite.truncate(kept);
        cols.production_start_price.truncate(kept);
        cols.nominal_survivor.truncate(kept);
    }
}

impl serde::Serialize for EntityStore {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.len()))?;
        for index in 0..self.slot_count() {
            let Some((slot, id)) = self.live_slot_at(index) else {
                continue;
            };
            let Some(entity) = self.get_slot(slot) else {
                continue;
            };
            map.serialize_entry(
                &id,
                &GameEntityWireRef::from_parts(
                    entity,
                    self.hot_at(slot),
                    self.cloak_at(slot),
                    self.damage_fires_sparse_at(slot),
                    self.voxel_recoil_slot_at(slot).as_deref(),
                    self.rocking_at(slot),
                    self.berserk_at(slot),
                    self.low_bridge_tube_slot_at(slot).as_deref(),
                    self.gattling_sparse_at(slot),
                    self.flight_attitude_at(slot),
                    self.kratos_aircraft_attitude_slot_at(slot).as_deref(),
                    self.rare_links_sparse_at(slot),
                    self.invulnerability_slot_at(slot).as_ref(),
                    self.foot_air_slot_at(slot).as_deref(),
                    self.parasite_at(slot),
                    self.production_start_price_at(slot),
                    self.nominal_survivor_at(slot),
                ),
            )?;
        }
        map.end()
    }
}

impl<'de> serde::Deserialize<'de> for EntityStore {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let entities = BTreeMap::<u64, Box<GameEntityWire>>::deserialize(deserializer)?;
        let mut store = Self::new();
        store.cols.reserve(entities.len());
        for (id, wire) in entities {
            let (
                entity,
                hot,
                cloak,
                damage_fires,
                voxel_recoil,
                rocking,
                berserk,
                low_bridge_tube_state,
                gattling,
                flight_attitude,
                kratos_aircraft_attitude,
                rare_links,
                invulnerability,
                foot_air,
                parasite,
                production_start_price,
                nominal_survivor,
            ) = wire.into_parts();
            store.cols.put(
                id,
                entity,
                hot,
                cloak.map(|cloak| *cloak),
                damage_fires,
                voxel_recoil,
                rocking,
                berserk,
                low_bridge_tube_state,
                gattling,
                flight_attitude,
                kratos_aircraft_attitude,
                rare_links,
                invulnerability,
                foot_air,
                parasite,
                production_start_price,
                nominal_survivor,
            );
        }
        Ok(store)
    }
}
